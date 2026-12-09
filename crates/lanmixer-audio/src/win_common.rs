//! COM and WASAPI plumbing shared by the Windows backends: the render
//! stream (`win_playback`, story 9e27ae) and the loopback capture with its
//! silent keepalive render stream (`win_capture`, story 534d97).
//!
//! Every item here is used on one backend thread, which owns it from
//! creation to release (Gate 1 decision D3). The guards hold raw handles or
//! COM interfaces that are not `Send`, so the compiler keeps them on that
//! thread; there is no `unsafe impl Send`/`Sync`.
//!
//! | Item | What |
//! | :--- | :--- |
//! | [`ComApartment`] | `CoInitializeEx(MTA)` on the calling thread, `CoUninitialize` on drop |
//! | [`Event`] | auto-reset Win32 event: the stream's event handle and its bounded wait |
//! | [`Mmcss`] | MMCSS "Pro Audio" registration, reverted on drop |
//! | [`MixFormat`] | the `GetMixFormat` allocation, freed on drop, read as a [`RawFormat`] |
//! | [`select_endpoint`] | an active endpoint by `"default"` or friendly name |
//! | [`endpoint_by_id`] | an endpoint by ID (the keepalive's second stream) |
//! | [`init_shared_event`] | the SPEC §6.1 period chain for an event-driven shared stream (D6) |
//! | [`init_default_period`] | the same stream at the default device period (`IAudioClient`) |
//! | [`prefill_silence`] | a stopped render stream's whole buffer released as silence |
//! | [`check_consumption`] | the open-time consumption check's start, measure, stop and reset (stories e96666, 36d3c4) |
//! | [`AbortOnPanic`] | aborts the process if the backend thread unwinds |
//! | [`os_error`], [`Ctx`] | HRESULT failures as [`OsError`] / [`AudioError`] |
//!
//! Nothing here changes a device setting: no default device, volume, mute
//! or format setter is called.

use std::marker::PhantomData;
use std::ptr::NonNull;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_ENGINE_PERIODICITY_LOCKED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE_ACTIVE, EDataFlow, IAudioClient, IAudioClient3,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eCapture, eConsole,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, ResetEvent,
    WaitForSingleObject,
};
use windows::core::{HRESULT, HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::wasapi_core::{
    Consumption, DEFAULT_DEVICE, EXTENSIBLE_CB_SIZE, EndpointError, Extensible, InitPath,
    LoopParams, OsError, PERIOD_CHECK_WINDOW_NS, RawFormat, RenderDevice, WAVE_FORMAT_EXTENSIBLE,
    hns_to_frames, is_no_default_endpoint, match_endpoint, measure_consumption,
};
use crate::{AudioError, monotonic_ns};

/// The [`OsError`] of a failed `windows` call.
pub(crate) fn os_error(call: &'static str, e: &windows::core::Error) -> OsError {
    OsError {
        call,
        code: e.code().0,
    }
}

/// Adds the call name to a `windows` result: `.ctx("IAudioClient::Start")`.
/// The success path is allocation-free. On the error path the returned
/// [`OsError`] is `Copy` and keeps only the call name and the HRESULT, but
/// the `windows::core::Error` it is built from (windows 0.101.0) also holds
/// an `IErrorInfo` object when the thread had one (taking it calls
/// `GetErrorInfo`), and dropping that error releases it. An error ends the audio loop anyway (the stream faults), so
/// the error path is not part of the steady-state real-time path.
pub(crate) trait Ctx<T> {
    /// The result with its error as an [`OsError`] for `call`.
    fn ctx(self, call: &'static str) -> Result<T, OsError>;
}

impl<T> Ctx<T> for windows::core::Result<T> {
    #[inline]
    fn ctx(self, call: &'static str) -> Result<T, OsError> {
        self.map_err(|e| os_error(call, &e))
    }
}

impl From<OsError> for AudioError {
    /// Runs off the audio thread: looks up the system text for the code.
    fn from(e: OsError) -> Self {
        let message = match OsError::code_name(e.code) {
            Some(name) => name.to_owned(),
            None => HRESULT(e.code).message().trim().to_owned(),
        };
        AudioError::Os {
            call: e.call,
            code: e.code,
            message,
        }
    }
}

/// Aborts the process when dropped during a panic. The first local of a
/// backend thread, so a panic anywhere on it (in the backend or in a
/// callback) aborts instead of unwinding (SPEC §5.1, PLAN §4).
pub(crate) struct AbortOnPanic;

impl Drop for AbortOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("lanmixer: an audio backend thread panicked; aborting");
            std::process::abort();
        }
    }
}

/// COM initialized for the multithreaded apartment on the calling thread;
/// `CoUninitialize` on drop, on the same thread (`!Send`).
pub(crate) struct ComApartment {
    _not_send: PhantomData<*const ()>,
}

impl ComApartment {
    /// `CoInitializeEx(NULL, COINIT_MULTITHREADED)`.
    pub(crate) fn init_mta() -> Result<Self, OsError> {
        // SAFETY: CoInitializeEx has no pointer arguments here (the reserved
        // pointer is NULL). It initializes COM for the calling thread only.
        // S_OK and S_FALSE (already initialized as MTA) both succeed and
        // both must be balanced by one CoUninitialize, which `Drop` does on
        // this thread: the PhantomData raw pointer makes the guard !Send.
        // RPC_E_CHANGED_MODE (the thread is an STA) is an error and is not
        // balanced.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        hr.ok().ctx("CoInitializeEx(COINIT_MULTITHREADED)")?;
        Ok(Self {
            _not_send: PhantomData,
        })
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx of `init_mta` on
        // the same thread (the guard is !Send). Every COM interface this
        // thread created is a local declared after the guard or inside a
        // callee, so it has been released by the time the guard drops.
        unsafe { CoUninitialize() };
    }
}

/// An unnamed auto-reset Win32 event, owned and closed on drop (`!Send`:
/// `HANDLE` holds a raw pointer).
pub(crate) struct Event(HANDLE);

impl Event {
    /// `CreateEventW(NULL, FALSE, FALSE, NULL)`.
    pub(crate) fn new() -> Result<Self, OsError> {
        // SAFETY: no security attributes and no name (NULL pointers), so the
        // call reads no memory of ours. On success it returns a new handle
        // that this `Event` owns and closes exactly once in `Drop`.
        let h = unsafe { CreateEventW(None, false, false, None) }.ctx("CreateEventW")?;
        Ok(Self(h))
    }

    /// The handle, for `IAudioClient::SetEventHandle`. It stays owned by
    /// `self`, which must outlive the stream that signals it.
    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }

    /// `ResetEvent`: clears a pending signal, so the next wait waits for a
    /// new one ([`check_consumption`]: the streams of one open share one
    /// event).
    pub(crate) fn reset(&self) -> Result<(), OsError> {
        // SAFETY: `self.0` is the live event handle this `Event` owns; it
        // is closed only in `Drop`, which cannot run during this borrow.
        // ResetEvent only changes the event's state.
        unsafe { ResetEvent(self.0) }.ctx("ResetEvent")
    }

    /// Waits up to `timeout_ms`. `Ok(true)` when signalled, `Ok(false)` on
    /// timeout. Allocation-free; a bounded wait (SPEC §5.1).
    #[inline]
    pub(crate) fn wait(&self, timeout_ms: u32) -> Result<bool, OsError> {
        // SAFETY: `self.0` is the live event handle this `Event` owns; it
        // is closed only in `Drop`, which cannot run during this borrow.
        let r = unsafe { WaitForSingleObject(self.0, timeout_ms) };
        if r == WAIT_OBJECT_0 {
            Ok(true)
        } else if r == WAIT_TIMEOUT {
            Ok(false)
        } else {
            // WAIT_FAILED (an abandoned wait cannot happen on an event).
            // `from_thread` reads GetLastError and does not allocate.
            Err(OsError {
                call: "WaitForSingleObject",
                code: HRESULT::from_thread().0,
            })
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: `self.0` is the handle `CreateEventW` returned, owned by
        // this `Event` and closed exactly once, here. Every stream that
        // signals it was stopped and released before (field and local
        // order in the backend), and a failed close only leaks the handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// MMCSS "Pro Audio" registration of the calling thread, reverted on drop
/// on the same thread (`!Send`: `HANDLE`).
pub(crate) struct Mmcss(Option<HANDLE>);

impl Mmcss {
    /// Registers the calling thread with MMCSS "Pro Audio" (SPEC §5.1). A
    /// failure is not fatal: the guard is then empty and the error is
    /// returned beside it for the open info.
    pub(crate) fn pro_audio() -> (Self, Result<(), OsError>) {
        let mut task_index = 0u32;
        // SAFETY: `w!` yields a static NUL-terminated UTF-16 string, and
        // `task_index` is a live, writable u32 on this frame. The returned
        // handle belongs to the calling thread and is reverted on this
        // thread in `Drop` (the guard is !Send).
        match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &raw mut task_index) } {
            Ok(h) => (Self(Some(h)), Ok(())),
            Err(e) => (
                Self(None),
                Err(os_error("AvSetMmThreadCharacteristicsW(\"Pro Audio\")", &e)),
            ),
        }
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            // SAFETY: `h` was returned by AvSetMmThreadCharacteristicsW on
            // this thread (the guard is !Send) and is reverted once.
            let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
        }
    }
}

/// The `WAVEFORMATEX` that `GetMixFormat` allocated with the COM task
/// allocator; freed on drop.
pub(crate) struct MixFormat(NonNull<WAVEFORMATEX>);

impl MixFormat {
    /// `IAudioClient::GetMixFormat`.
    pub(crate) fn of(client: &IAudioClient) -> Result<Self, OsError> {
        // SAFETY: `client` is a live interface. GetMixFormat returns a
        // CoTaskMemAlloc'd format that the caller owns: it is wrapped at
        // once and freed exactly once in `Drop`.
        let p = unsafe { client.GetMixFormat() }.ctx("IAudioClient::GetMixFormat")?;
        NonNull::new(p).map(Self).ok_or(OsError {
            call: "IAudioClient::GetMixFormat (null format)",
            code: windows::Win32::Foundation::E_POINTER.0,
        })
    }

    /// The pointer, for the `Initialize` calls; valid while `self` lives.
    pub(crate) fn as_ptr(&self) -> *const WAVEFORMATEX {
        self.0.as_ptr()
    }

    /// The format's fields.
    pub(crate) fn raw(&self) -> RawFormat {
        let p = self.0.as_ptr();
        // SAFETY: `p` is non-null and points to the format GetMixFormat
        // returned, which lives until `Drop`; WASAPI allocates at least a
        // whole WAVEFORMATEX. `read_unaligned` copies it without assuming
        // alignment (the struct is packed).
        let base = unsafe { p.read_unaligned() };
        let ext = if base.wFormatTag == WAVE_FORMAT_EXTENSIBLE && base.cbSize >= EXTENSIBLE_CB_SIZE
        {
            // SAFETY: the tag is WAVE_FORMAT_EXTENSIBLE and cbSize says at
            // least 22 bytes follow the WAVEFORMATEX, so the allocation
            // holds a whole WAVEFORMATEXTENSIBLE (18 + 22 bytes). It is
            // copied unaligned (packed struct).
            let x = unsafe { p.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
            // SAFETY: every member of the `Samples` union is a u16, so
            // reading `wValidBitsPerSample` reads initialized bytes as a
            // valid u16 whichever member the driver meant.
            let valid_bits = unsafe { x.Samples.wValidBitsPerSample };
            // Copies out of the packed struct (no reference to a field).
            let (channel_mask, sub_format) = (x.dwChannelMask, x.SubFormat);
            Some(Extensible {
                valid_bits,
                channel_mask,
                sub_format: sub_format.to_u128(),
            })
        } else {
            None
        };
        RawFormat {
            tag: base.wFormatTag,
            channels: base.nChannels,
            rate: base.nSamplesPerSec,
            bits: base.wBitsPerSample,
            block_align: base.nBlockAlign,
            cb_size: base.cbSize,
            ext,
        }
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: the pointer came from the COM task allocator
        // (GetMixFormat or GetCurrentSharedModeEnginePeriod) and is freed
        // exactly once, here.
        unsafe { CoTaskMemFree(Some(self.0.as_ptr().cast_const().cast())) };
    }
}

/// Reads a COM task-allocated wide string and frees it.
fn take_pwstr(p: PWSTR, call: &'static str) -> Result<String, OsError> {
    if p.is_null() {
        return Err(OsError {
            call,
            code: windows::Win32::Foundation::E_POINTER.0,
        });
    }
    // SAFETY: `p` is non-null (checked above) and is a NUL-terminated
    // UTF-16 string that a COM call just returned for us to own. It is
    // read once, then freed exactly once with the task allocator that
    // allocated it.
    unsafe {
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast_const().cast()));
        s.map_err(|_| OsError {
            call,
            code: windows::Win32::Foundation::E_UNEXPECTED.0,
        })
    }
}

/// An active audio endpoint.
pub(crate) struct Endpoint {
    /// The device.
    pub device: IMMDevice,
    /// `IMMDevice::GetId`.
    pub id: String,
    /// `PKEY_Device_FriendlyName`, or a placeholder when unreadable.
    pub name: String,
    /// It is the default console endpoint of its direction.
    pub is_default: bool,
}

/// `CoCreateInstance(MMDeviceEnumerator)`.
pub(crate) fn device_enumerator() -> Result<IMMDeviceEnumerator, OsError> {
    // SAFETY: standard in-process creation of the system's device
    // enumerator on a thread with COM initialized (the caller holds a
    // ComApartment). The returned interface is reference-counted and
    // released on drop.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
        .ctx("CoCreateInstance(MMDeviceEnumerator)")
}

/// `IMMDevice::GetId`.
pub(crate) fn device_id(device: &IMMDevice) -> Result<String, OsError> {
    // SAFETY: `device` is a live interface; GetId returns a task-allocated
    // string that `take_pwstr` frees.
    let p = unsafe { device.GetId() }.ctx("IMMDevice::GetId")?;
    take_pwstr(p, "IMMDevice::GetId")
}

fn friendly_name(device: &IMMDevice) -> Result<String, OsError> {
    // SAFETY: read-only property store of a live device. `pv` is a
    // PROPVARIANT that GetValue initialized; PropVariantToStringAlloc reads
    // it and returns a task-allocated string (freed by `take_pwstr`), and
    // PropVariantClear releases what `pv` owns. It runs twice: once
    // explicitly below (its result is checked) and once more when `pv` is
    // dropped (the `windows` crate's `PROPVARIANT` clears itself in `Drop`);
    // the second call sees an empty variant and does nothing.
    unsafe {
        let store = device
            .OpenPropertyStore(STGM_READ)
            .ctx("IMMDevice::OpenPropertyStore")?;
        let mut pv = store
            .GetValue(&PKEY_Device_FriendlyName)
            .ctx("IPropertyStore::GetValue(PKEY_Device_FriendlyName)")?;
        let s = PropVariantToStringAlloc(&raw const pv).ctx("PropVariantToStringAlloc");
        let cleared = PropVariantClear(&raw mut pv).ctx("PropVariantClear");
        let name = take_pwstr(s?, "PropVariantToStringAlloc")?;
        cleared.map(|()| name)
    }
}

fn direction_word(flow: EDataFlow) -> &'static str {
    if flow == eCapture {
        "capture"
    } else {
        "render"
    }
}

/// The active endpoints of `flow` (`eRender` or `eCapture`), with the
/// default console endpoint marked. Read-only.
///
/// With `need_default` (the request is `"default"`), only `E_NOTFOUND`
/// from the default lookup means "no default endpoint"
/// ([`is_no_default_endpoint`]); any other failure of it is returned. Without
/// it (a named request), a failed lookup only leaves no endpoint marked.
pub(crate) fn active_endpoints(
    en: &IMMDeviceEnumerator,
    flow: EDataFlow,
    need_default: bool,
) -> Result<Vec<Endpoint>, OsError> {
    // SAFETY: read-only enumeration on a live enumerator; the returned
    // collection and devices are reference-counted interfaces.
    let coll = unsafe { en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }
        .ctx("IMMDeviceEnumerator::EnumAudioEndpoints")?;
    // SAFETY: as above.
    let default_id = match unsafe { en.GetDefaultAudioEndpoint(flow, eConsole) } {
        Ok(d) => match device_id(&d) {
            Ok(id) => Some(id),
            Err(e) if need_default => return Err(e),
            Err(_) => None,
        },
        Err(e) if need_default && !is_no_default_endpoint(e.code().0) => {
            return Err(os_error("IMMDeviceEnumerator::GetDefaultAudioEndpoint", &e));
        }
        Err(_) => None,
    };
    // SAFETY: live collection.
    let n = unsafe { coll.GetCount() }.ctx("IMMDeviceCollection::GetCount")?;
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        // SAFETY: live collection, index below its count.
        let device = unsafe { coll.Item(i) }.ctx("IMMDeviceCollection::Item")?;
        let id = device_id(&device)?;
        let name = friendly_name(&device).unwrap_or_else(|e| format!("<name unavailable: {e}>"));
        out.push(Endpoint {
            is_default: default_id.as_deref() == Some(id.as_str()),
            device,
            id,
            name,
        });
    }
    Ok(out)
}

/// The endpoint for `request`: [`DEFAULT_DEVICE`] selects the default
/// console endpoint, anything else a friendly name ([`match_endpoint`]:
/// case-insensitive exact, then unique substring).
///
/// # Errors
///
/// [`AudioError::DeviceNotFound`] listing the active endpoints (for
/// [`DEFAULT_DEVICE`]: only when the default lookup says `E_NOTFOUND`), or
/// [`AudioError::Os`] naming the failed call of the enumeration or of the
/// default lookup.
pub(crate) fn select_endpoint(
    en: &IMMDeviceEnumerator,
    flow: EDataFlow,
    request: &str,
) -> Result<Endpoint, AudioError> {
    let mut all = active_endpoints(en, flow, request == DEFAULT_DEVICE)?;
    let names: Vec<String> = all.iter().map(|e| e.name.clone()).collect();
    let index = if request == DEFAULT_DEVICE {
        all.iter()
            .position(|e| e.is_default)
            .ok_or_else(|| EndpointError {
                direction: direction_word(flow),
                request: request.to_owned(),
                ambiguous: Vec::new(),
                available: names,
            })
    } else {
        match_endpoint(direction_word(flow), request, &names)
    }
    .map_err(|e| AudioError::DeviceNotFound(e.to_string()))?;
    Ok(all.swap_remove(index))
}

/// The endpoint with ID `id` (`IMMDeviceEnumerator::GetDevice`), for a
/// second stream on an endpoint another thread selected (the loopback
/// keepalive). Read-only.
pub(crate) fn endpoint_by_id(en: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice, OsError> {
    let wide = HSTRING::from(id);
    // SAFETY: `wide` is a NUL-terminated UTF-16 copy of `id` that outlives
    // the call; GetDevice only reads it and returns a new, reference-counted
    // interface.
    unsafe { en.GetDevice(PCWSTR(wide.as_ptr())) }.ctx("IMMDeviceEnumerator::GetDevice")
}

/// An initialized (not started) event-driven shared-mode stream.
pub(crate) struct SharedStream {
    /// The client (`IAudioClient3` cast to `IAudioClient` on the
    /// `IAudioClient3` paths).
    pub client: IAudioClient,
    /// The mix format the stream was initialized with.
    pub format: MixFormat,
    /// The stream's period, frames.
    pub period_frames: u32,
    /// The engine's default period for the format, frames
    /// (`GetSharedModeEnginePeriod`; the stream's own period on the
    /// `IAudioClient` paths).
    pub default_frames: u32,
    /// Which branch of the period chain was taken.
    pub path: InitPath,
}

/// `IMMDevice::Activate` for interface `T` (`IAudioClient`,
/// `IAudioClient3`).
pub(crate) fn activate<T: Interface>(device: &IMMDevice, call: &'static str) -> Result<T, OsError> {
    // SAFETY: `device` is a live interface; Activate creates a new,
    // reference-counted interface of type T (its IID comes from T).
    unsafe { device.Activate::<T>(CLSCTX_ALL, None) }.ctx(call)
}

/// Initializes an event-driven shared-mode stream on `device` in its mix
/// format, with the SPEC §6.1 period chain (decision D6):
/// `IAudioClient3::InitializeSharedAudioStream` at the engine minimum; on
/// `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` at
/// `GetCurrentSharedModeEnginePeriod` on a fresh client; if
/// `IAudioClient3` is unavailable, `IAudioClient::Initialize` at the
/// default period. `check` sees the mix format before anything is
/// initialized and may refuse it. `extra_flags` are or-ed into the stream
/// flags (0 for a plain render stream).
///
/// # Errors
///
/// `check`'s error, or the OS error of the first failed call.
pub(crate) fn init_shared_event(
    device: &IMMDevice,
    extra_flags: u32,
    check: &dyn Fn(&RawFormat) -> Result<(), AudioError>,
) -> Result<SharedStream, AudioError> {
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | extra_flags;
    let c3 = match activate::<IAudioClient3>(device, "IMMDevice::Activate(IAudioClient3)") {
        Ok(c3) => c3,
        Err(e) => {
            return init_default_period(device, flags, check, |_| InitPath::Fallback {
                client3_error: e.code,
            });
        }
    };
    let format = MixFormat::of(&c3)?;
    check(&format.raw())?;
    let (default_frames, _fundamental, min, _max) = shared_mode_engine_period(&c3, &format)?;
    // SAFETY: live, uninitialized client; shared mode only; `format` is
    // valid for the call; no session GUID.
    let first = unsafe { c3.InitializeSharedAudioStream(flags, min, format.as_ptr(), None) };
    let (client3, period_frames, path) = match first {
        Ok(()) => (c3, min, InitPath::Minimum { min }),
        Err(e) if e.code() == AUDCLNT_E_ENGINE_PERIODICITY_LOCKED => {
            let current = current_engine_period(&c3)?;
            drop(c3);
            let fresh: IAudioClient3 =
                activate(device, "IMMDevice::Activate(IAudioClient3, second)")?;
            // SAFETY: as for the first InitializeSharedAudioStream, on a
            // fresh uninitialized client.
            unsafe { fresh.InitializeSharedAudioStream(flags, current, format.as_ptr(), None) }
                .ctx("IAudioClient3::InitializeSharedAudioStream(current engine period)")?;
            (fresh, current, InitPath::Locked { min, current })
        }
        Err(e) => {
            return Err(os_error("IAudioClient3::InitializeSharedAudioStream", &e).into());
        }
    };
    let client: IAudioClient = client3
        .cast()
        .ctx("IAudioClient3::QueryInterface(IAudioClient)")?;
    Ok(SharedStream {
        client,
        format,
        period_frames,
        default_frames,
        path,
    })
}

/// `IAudioClient3::GetSharedModeEnginePeriod` for `format`, frames:
/// `(default, fundamental, min, max)`. Read-only: it initializes nothing.
pub(crate) fn shared_mode_engine_period(
    c3: &IAudioClient3,
    format: &MixFormat,
) -> Result<(u32, u32, u32, u32), OsError> {
    let (mut default, mut fundamental, mut min, mut max) = (0u32, 0u32, 0u32, 0u32);
    // SAFETY: live client; `format` is a valid WAVEFORMATEX that outlives
    // the call; the four out pointers are live, writable u32 locals.
    unsafe {
        c3.GetSharedModeEnginePeriod(
            format.as_ptr(),
            &raw mut default,
            &raw mut fundamental,
            &raw mut min,
            &raw mut max,
        )
    }
    .ctx("IAudioClient3::GetSharedModeEnginePeriod")?;
    Ok((default, fundamental, min, max))
}

/// `IAudioClient3::GetCurrentSharedModeEnginePeriod`, frames.
pub(crate) fn current_engine_period(c3: &IAudioClient3) -> Result<u32, OsError> {
    let mut p: *mut WAVEFORMATEX = std::ptr::null_mut();
    let mut frames = 0u32;
    // SAFETY: live client; both out pointers are live, writable locals. The
    // returned format is task-allocated and freed by the MixFormat below.
    unsafe { c3.GetCurrentSharedModeEnginePeriod(&raw mut p, &raw mut frames) }
        .ctx("IAudioClient3::GetCurrentSharedModeEnginePeriod")?;
    drop(NonNull::new(p).map(MixFormat));
    Ok(frames)
}

/// An event-driven shared-mode stream on `device` at the default device
/// period (`IAudioClient::Initialize`): the `IAudioClient` fallback of
/// [`init_shared_event`], and the stream the render open falls back to when
/// the stream at a smaller period ran fast (story e96666). `path` gets the
/// period, frames.
///
/// # Errors
///
/// `check`'s error, or the OS error of the first failed call.
pub(crate) fn init_default_period(
    device: &IMMDevice,
    flags: u32,
    check: &dyn Fn(&RawFormat) -> Result<(), AudioError>,
    path: impl FnOnce(u32) -> InitPath,
) -> Result<SharedStream, AudioError> {
    let client: IAudioClient = activate(device, "IMMDevice::Activate(IAudioClient)")?;
    let format = MixFormat::of(&client)?;
    let raw = format.raw();
    check(&raw)?;
    let mut default_hns = 0i64;
    // SAFETY: live client; the out pointer is a live, writable local.
    unsafe { client.GetDevicePeriod(Some(&raw mut default_hns), None) }
        .ctx("IAudioClient::GetDevicePeriod")?;
    // SAFETY: live, uninitialized client; shared mode; buffer duration and
    // periodicity 0 (the defaults; periodicity must be 0 in shared mode);
    // `format` is valid for the call; no session GUID.
    unsafe { client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, format.as_ptr(), None) }
        .ctx("IAudioClient::Initialize(AUDCLNT_SHAREMODE_SHARED)")?;
    let period_frames = hns_to_frames(default_hns, raw.rate);
    Ok(SharedStream {
        client,
        format,
        period_frames,
        default_frames: period_frames,
        path: path(period_frames),
    })
}

/// Prefills the whole buffer of a stopped render stream with silence
/// (decision D5): the flag alone makes the engine treat the frames as
/// silence; no sample is written.
pub(crate) fn prefill_silence(
    render: &IAudioRenderClient,
    buffer_frames: u32,
) -> Result<(), OsError> {
    // SAFETY: the stream is initialized and not started (or stopped and
    // reset), so the whole buffer is free; the returned pointer is not
    // used.
    unsafe { render.GetBuffer(buffer_frames) }.ctx("IAudioRenderClient::GetBuffer(prefill)")?;
    // SAFETY: releases exactly the frames just obtained.
    unsafe { render.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) }
        .ctx("IAudioRenderClient::ReleaseBuffer(prefill)")
}

/// The open-time consumption check of an initialized, prefilled, stopped
/// render stream (SPEC §6.1; the `measure` of both `PeriodOpener`s: the
/// render open of `win_playback`, story e96666, and the loopback keepalive
/// of `win_capture`, story 36d3c4): resets `event`, starts `client`, runs
/// [`measure_consumption`] on `device` for [`PERIOD_CHECK_WINDOW_NS`],
/// stops the stream (even after a failed wake), resets `event` and the
/// stream and calls `prefill`, so the stream is returned as it was.
///
/// `event` is the one `client` signals and `device` waits on. Every stream
/// of an open signals the same auto-reset event: a signal left by an
/// earlier stream, or by this one before `Stop`, would make the reference
/// wake stale and the count one period high (e96666 Gate 2 finding 1),
/// hence both resets.
///
/// Runs at open, on the thread that will run the stream's loop, before the
/// loop exists; it may take as long as the window.
///
/// # Errors
///
/// The first failed call (the measured wake's error before `Stop`'s).
pub(crate) fn check_consumption<D: RenderDevice<Error = OsError> + ?Sized>(
    client: &IAudioClient,
    event: &Event,
    device: &mut D,
    params: LoopParams,
    prefill: impl FnOnce() -> Result<(), OsError>,
) -> Result<Consumption, AudioError> {
    event.reset()?;
    // SAFETY: live, initialized, prefilled client; Start has no pointer
    // arguments.
    unsafe { client.Start() }.ctx("IAudioClient::Start(period check)")?;
    let mut now = monotonic_ns;
    let measured = measure_consumption(device, params, &mut now, PERIOD_CHECK_WINDOW_NS);
    // SAFETY: live client; Stop has no pointer arguments and is valid on a
    // running stream. It runs even after a failed wake.
    let stopped = unsafe { client.Stop() }.ctx("IAudioClient::Stop(period check)");
    let c = measured?;
    stopped?;
    // A signal between the last wake and Stop must not reach the next
    // check or the stream's first wake.
    event.reset()?;
    // SAFETY: live, stopped client; Reset has no pointer arguments.
    unsafe { client.Reset() }.ctx("IAudioClient::Reset(period check)")?;
    prefill()?;
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Threading::SetEvent;

    /// A pending signal is cleared by `reset` (Gate 2 finding 1 of
    /// e96666): the next zero-timeout wait times out.
    #[test]
    fn event_reset_clears_a_pending_signal() {
        let e = Event::new().expect("event");
        assert!(!e.wait(0).expect("wait"), "a new event is not signalled");
        // SAFETY: `e.handle()` is the live event handle `e` owns.
        unsafe { SetEvent(e.handle()) }.expect("SetEvent");
        e.reset().expect("reset");
        assert!(!e.wait(0).expect("wait"), "reset cleared the signal");
        // Without a reset, an auto-reset event keeps the signal for one wait.
        // SAFETY: as above.
        unsafe { SetEvent(e.handle()) }.expect("SetEvent");
        assert!(e.wait(0).expect("wait"));
        assert!(!e.wait(0).expect("wait"));
    }
}
