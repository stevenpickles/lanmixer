//! The Windows backend of [`DeviceWatch`](crate::device_watch::DeviceWatch)
//! (story e89c32): an `IMMNotificationClient` and the
//! `lanmixer-device-watch` thread that owns it.
//!
//! # The watch thread
//!
//! Like the render backend thread, it owns all of its COM work (no COM
//! interface crosses a thread, no `unsafe impl Send`/`Sync`): the
//! [`ComApartment`] (MTA), the device enumerator, the callback object and
//! its registration. After registering it reads the default console render
//! endpoint once, writes it to the [`DeviceSignal`] and reports to
//! [`Watch::start`] (which waits at most [`START_WAIT`]). Then it parks
//! until a callback or the stop wakes it. Each wake with new callbacks is
//! one lookup (`GetDefaultAudioEndpoint(eRender, eConsole)`, then
//! `GetId`) and one [`DeviceSignal::notify`]: `E_NOTFOUND` means no
//! default endpoint (`None`), any other error keeps the stored ID. Several
//! callbacks for one user action (one `OnDefaultDeviceChanged` per role,
//! state changes around a plug) coalesce into one wake or a few, so no
//! debounce is needed. At stop it unregisters (only this thread does: the
//! call waits for callbacks in flight and must not run inside one),
//! releases everything, and uninitializes COM last.
//!
//! # The callbacks
//!
//! They run on a system thread. Each does at most an atomic increment and
//! one `Thread::unpark` of the watch thread: no allocation, lock, logging
//! or COM call, and the endpoint ID argument is never read. An
//! [`AbortOnPanic`] guard turns a panic into an abort (SPEC §5.1). Every
//! callback returns `S_OK`. `OnDeviceAdded`, `OnDeviceRemoved`,
//! `OnDeviceStateChanged` (any new state: an endpoint that leaves can
//! change the default) and `OnDefaultDeviceChanged` (any flow and role;
//! the thread's own lookup decides whether the console render default
//! changed) wake the thread; `OnPropertyValueChanged` (volume and other
//! property writes) does nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::thread::{JoinHandle, Thread};
use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, eConsole, eRender,
};
use windows::core::{PCWSTR, implement};

use crate::AudioError;
use crate::device_watch::DeviceSignal;
use crate::wasapi_core::is_no_default_endpoint;
use crate::win_common::{AbortOnPanic, ComApartment, Ctx, device_enumerator, device_id};

/// How long [`Watch::start`] waits for the thread's report.
pub(crate) const START_WAIT: Duration = Duration::from_secs(2);

/// The watch thread's name.
const THREAD_NAME: &str = "lanmixer-device-watch";

/// What the callbacks share with the watch thread.
#[derive(Debug)]
struct Wake {
    /// Callbacks that woke the thread.
    count: AtomicU64,
    /// The watch thread.
    thread: Thread,
}

impl Wake {
    /// One wake: an atomic increment and a non-blocking unpark.
    #[inline]
    fn wake(&self) {
        self.count.fetch_add(1, Ordering::AcqRel);
        self.thread.unpark();
    }
}

/// The `IMMNotificationClient` (module docs, "The callbacks").
#[implement(IMMNotificationClient)]
struct Client {
    shared: Arc<Wake>,
}

impl Client {
    /// The body of the callbacks that wake the thread.
    #[inline]
    fn wake(&self) -> windows::core::Result<()> {
        let _guard = AbortOnPanic;
        self.shared.wake();
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Client_Impl {
    fn OnDeviceStateChanged(
        &self,
        _device_id: &PCWSTR,
        _new_state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        self.wake()
    }

    fn OnDeviceAdded(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        self.wake()
    }

    fn OnDeviceRemoved(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        self.wake()
    }

    fn OnDefaultDeviceChanged(
        &self,
        _flow: EDataFlow,
        _role: ERole,
        _default_device_id: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.wake()
    }

    fn OnPropertyValueChanged(
        &self,
        _device_id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        let _guard = AbortOnPanic;
        Ok(())
    }
}

/// The running watch thread; dropping it stops and joins the thread.
#[derive(Debug)]
pub(crate) struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    /// Spawns the watch thread and waits (at most [`START_WAIT`]) for its
    /// registration and first lookup.
    pub(crate) fn start(signal: Arc<DeviceSignal>) -> Result<Self, AudioError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (report, outcome) = sync_channel(1);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || {
                let _guard = AbortOnPanic;
                run(&signal, &thread_stop, &report);
            })?;
        match outcome.recv_timeout(START_WAIT) {
            Ok(Ok(())) => Ok(Self {
                stop,
                thread: Some(handle),
            }),
            Ok(Err(e)) => {
                // The thread returns right after an error report.
                let _ = handle.join();
                Err(e)
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                // Left behind: it stops by itself once it gets that far.
                stop.store(true, Ordering::Release);
                handle.thread().unpark();
                Err(AudioError::Io(std::io::Error::other(format!(
                    "{THREAD_NAME} did not report within {START_WAIT:?}"
                ))))
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.thread.take() {
            h.thread().unpark();
            let _ = h.join();
        }
    }
}

/// The ID of the default console render endpoint now. `E_NOTFOUND` is
/// `None`; any other failure keeps `stored`.
fn default_render(en: &IMMDeviceEnumerator, signal: &DeviceSignal) -> Option<String> {
    // SAFETY: read-only lookup on a live enumerator of this thread; the
    // returned device is a reference-counted interface.
    match unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(device) => device_id(&device)
            .ok()
            .or_else(|| signal.default_render_id()),
        Err(e) if is_no_default_endpoint(e.code().0) => None,
        Err(_) => signal.default_render_id(),
    }
}

/// The watch thread's body (module docs, "The watch thread").
fn run(signal: &DeviceSignal, stop: &AtomicBool, report: &SyncSender<Result<(), AudioError>>) {
    // Declared first, dropped last: every interface below is released
    // before CoUninitialize.
    let _com = match ComApartment::init_mta() {
        Ok(c) => c,
        Err(e) => {
            let _ = report.send(Err(e.into()));
            return;
        }
    };
    let en = match device_enumerator() {
        Ok(en) => en,
        Err(e) => {
            let _ = report.send(Err(e.into()));
            return;
        }
    };
    let wake = Arc::new(Wake {
        count: AtomicU64::new(0),
        thread: std::thread::current(),
    });
    let client: IMMNotificationClient = Client {
        shared: Arc::clone(&wake),
    }
    .into();
    // SAFETY: `client` is a live interface implemented above; the
    // enumerator keeps its own reference until the unregistration below,
    // which this thread makes before it releases `en`.
    if let Err(e) = unsafe { en.RegisterEndpointNotificationCallback(&client) }
        .ctx("IMMDeviceEnumerator::RegisterEndpointNotificationCallback")
    {
        let _ = report.send(Err(e.into()));
        return;
    }
    // Callbacks from here on wake a lookup after this one.
    let mut seen = wake.count.load(Ordering::Acquire);
    signal.notify(default_render(&en, signal));
    let _ = report.send(Ok(()));
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let now = wake.count.load(Ordering::Acquire);
        if now == seen {
            // A spurious return only goes round the loop again.
            std::thread::park();
            continue;
        }
        seen = now;
        signal.notify(default_render(&en, signal));
    }
    // SAFETY: the registration above, undone on the same thread and
    // outside any callback (the call waits for callbacks in flight).
    let _ = unsafe { en.UnregisterEndpointNotificationCallback(&client) };
    drop(client);
    drop(en);
}

#[cfg(test)]
mod tests {
    use super::*;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, eCapture, eCommunications, eMultimedia,
    };
    use windows::core::w;

    /// A callback object whose wakes go to the test thread (an unpark of
    /// it only leaves a token).
    fn client() -> (IMMNotificationClient, Arc<Wake>) {
        let wake = Arc::new(Wake {
            count: AtomicU64::new(0),
            thread: std::thread::current(),
        });
        let c: IMMNotificationClient = Client {
            shared: Arc::clone(&wake),
        }
        .into();
        (c, wake)
    }

    /// The in-process fake notification: every callback called through the
    /// COM interface. Returns the wake count after each call.
    fn call_all(c: &IMMNotificationClient, wake: &Wake) -> [u64; 8] {
        let id = w!("{0.0.0.00000000}.{fake-endpoint}");
        let n = || wake.count.load(Ordering::Acquire);
        // SAFETY: `c` is a live interface of the object above; the string
        // arguments are static NUL-terminated UTF-16 or null, which the
        // callbacks never read.
        unsafe {
            let mut out = [0u64; 8];
            c.OnDeviceAdded(id).expect("OnDeviceAdded");
            out[0] = n();
            c.OnDeviceRemoved(id).expect("OnDeviceRemoved");
            out[1] = n();
            c.OnDeviceStateChanged(id, DEVICE_STATE_ACTIVE)
                .expect("OnDeviceStateChanged(active)");
            out[2] = n();
            c.OnDeviceStateChanged(id, DEVICE_STATE_DISABLED)
                .expect("OnDeviceStateChanged(disabled)");
            out[3] = n();
            c.OnDefaultDeviceChanged(eRender, eConsole, id)
                .expect("OnDefaultDeviceChanged(id)");
            out[4] = n();
            c.OnDefaultDeviceChanged(eCapture, eCommunications, PCWSTR::null())
                .expect("OnDefaultDeviceChanged(null)");
            out[5] = n();
            c.OnDefaultDeviceChanged(eRender, eMultimedia, PCWSTR::null())
                .expect("OnDefaultDeviceChanged(null, render)");
            out[6] = n();
            c.OnPropertyValueChanged(id, PROPERTYKEY::default())
                .expect("OnPropertyValueChanged");
            out[7] = n();
            out
        }
    }

    #[test]
    fn callbacks_through_the_com_interface_wake_the_watch() {
        let (c, wake) = client();
        let counts = call_all(&c, &wake);
        // One wake each; the property change none.
        assert_eq!(counts, [1, 2, 3, 4, 5, 6, 7, 7]);
    }

    #[test]
    fn callbacks_do_not_allocate() {
        let (c, wake) = client();
        // Warm-up outside the check.
        let _ = call_all(&c, &wake);
        let counts = assert_no_alloc(|| call_all(&c, &wake));
        assert_eq!(counts, [8, 9, 10, 11, 12, 13, 14, 14]);
    }

    /// A started watch has run its first lookup and its thread is named.
    #[test]
    fn the_watch_thread_is_named_and_reports_first() {
        let signal = Arc::new(DeviceSignal::new());
        let Ok(watch) = Watch::start(Arc::clone(&signal)) else {
            eprintln!("no audio service: skipped");
            return;
        };
        // The first lookup (a real notification since may add one).
        assert!(signal.events() >= 1, "{}", signal.events());
        let name = watch
            .thread
            .as_ref()
            .and_then(|h| h.thread().name().map(str::to_owned));
        assert_eq!(name.as_deref(), Some(THREAD_NAME));
        drop(watch);
    }

    // ---- hardware test (hw:win-a): run by hand on A, never in CI ----
    //
    //   cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw

    /// On A the watch registers, and its first lookup is the endpoint that
    /// `--list-devices` marks as default.
    #[test]
    #[ignore = "hw:win-a: needs the audio service and a default render endpoint"]
    fn wasapi_hw_device_watch_registers() {
        use crate::device_watch::DeviceWatch;
        let signal = Arc::new(DeviceSignal::new());
        let t = std::time::Instant::now();
        let watch = DeviceWatch::start(Arc::clone(&signal)).expect("DeviceWatch::start");
        let started = t.elapsed();
        let listed = crate::win_devices::list_render_endpoints().expect("list");
        let default = listed
            .iter()
            .find(|e| e.is_default)
            .expect("an endpoint marked default");
        let id = signal.default_render_id();
        eprintln!(
            "start {started:?}; watch default {id:?}; listed default {:?} ({})",
            default.id, default.name
        );
        assert_eq!(id.as_deref(), Some(default.id.as_str()));
        let t = std::time::Instant::now();
        drop(watch);
        eprintln!("drop {:?}", t.elapsed());
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
