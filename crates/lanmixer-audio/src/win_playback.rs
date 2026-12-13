//! Windows WASAPI playback backend: event-driven shared-mode render (SPEC
//! §6.1, story 9e27ae).
//!
//! [`WasapiPlayback::open`] opens the render endpoint named by
//! `server.output_device` (`"default"`, or a friendly name: exact, then
//! unique substring, both case-insensitive) in the device mix format, which
//! must be 32-bit float (Gate 1 decision D7), and returns it stopped.
//! [`WasapiPlayback::open_info`] says what was opened, for the log.
//!
//! The open has two phases (story 06af49): [`WasapiPlayback::begin_open`]
//! spawns the backend thread and returns a [`PendingOpen`] at once, and
//! [`PendingOpen::poll`] checks, without blocking, whether the thread has
//! reported; [`WasapiPlayback::open`] is the two with a wait. The server's
//! host thread polls a reopen once per 10 ms tick, so a slow or failing
//! open never pauses its service loop. A pending open times out
//! [`OPEN_TIMEOUT`] after it began.
//!
//! # Threads (decision D3)
//!
//! Each stream has one backend thread, `lanmixer-wasapi-render`, that does
//! all COM work: `CoInitializeEx(MTA)`, every interface created, used and
//! released, `CoUninitialize` last. Nothing COM crosses threads, so there
//! is no `unsafe impl Send`. The thread:
//!
//! 1. registers MMCSS "Pro Audio", sets FTZ/DAZ and opens the stream
//!    (endpoint, the period chain of decision D6, `SetEventHandle`,
//!    `GetBufferSize`, the whole buffer prefilled with silence); a stream
//!    below the engine default period is measured first (the consumption
//!    check below), then it reports the [`OpenInfo`] (or the error) to
//!    `open`;
//! 2. waits for `start`'s callback, calls `IAudioClient::Start` and runs
//!    the render loop;
//! 3. after the loop: `IAudioClient::Stop`, then releases everything,
//!    reverts MMCSS and uninitializes COM, and returns the callback to the
//!    thread that joins it.
//!
//! A panic on the thread aborts the process (an abort-on-panic guard).
//!
//! # The render loop (decisions D5, OI-3)
//!
//! Per wake: a bounded wait on the event (2 × period), `monotonic_ns()`
//! read at once as the block's [`BlockInfo::timestamp_ns`](crate::BlockInfo::timestamp_ns), then
//! `GetCurrentPadding`, and the free space (`buffer − padding` frames) is
//! handed to the callback as one block written directly into the device
//! buffer (zeroed first), so the buffer is kept full. No space: no
//! callback. A timeout is not an error (the buffer is still topped up).
//! Between waits the loop does not allocate, lock or log; the pure loop is
//! `wasapi_core::run_render_loop`.
//!
//! # The wake log (story c59652, SPEC §6.1)
//!
//! [`WasapiPlayback::begin_open_with_log`] with a
//! [`WakeLog`] records every wake of the render loop
//! ([`crate::wake_log`]): the ring is allocated in `begin_open_with_log`,
//! before `IAudioClient::Start`; the render loop adds one clock read and
//! one wait-free push per wake; a writer thread, spawned when the open
//! succeeds, writes the file and is joined in `stop` after the render
//! thread, with a last drain. [`OpenInfo::wake_log`] says whether the log
//! is written. Without a log there is no ring and no writer thread.
//!
//! # The consumption check (story e96666, SPEC §6.1)
//!
//! Some endpoints take frames faster than their nominal rate at their
//! advertised minimum period (the measured case: 128 frames every 2 ms at
//! 48 kHz, one third too fast). So a stream initialized below the engine
//! default period is started on the backend thread before it is handed
//! over, renders silence through the ordinary wake for
//! `PERIOD_CHECK_WINDOW_NS` (200 ms) and is judged by
//! `wasapi_core::open_checked`: when it consumed more than 10 % above the
//! nominal rate it is released and a stream at the default period
//! (`IAudioClient::Initialize`) is opened and measured the same way;
//! [`OpenInfo::refused_period`] then says so. When that one runs fast too,
//! the open fails with [`AudioError::DeviceRate`]. A passing stream is
//! stopped, reset and prefilled again, so `start` sees it as without the
//! check. A stream at the default period or above is not measured. The
//! start, measure, stop and reset sequence is `win_common::check_consumption`,
//! which the loopback keepalive's open uses too (story 36d3c4).
//!
//! # Stop and faults (decision D4)
//!
//! `stop` sets an atomic stop flag, which the loop checks after every wake,
//! and joins the thread, so it returns within about two periods; no lock
//! is taken around callbacks. The callback comes back through the join and
//! is dropped on the thread that called `stop` (or dropped the stream).
//!
//! Any failed call in the loop (for example `AUDCLNT_E_DEVICE_INVALIDATED`
//! on unplug) ends the loop and sets the fault flag, which
//! [`AudioPlayback::is_faulted`] reads. The owner then calls `stop`, which
//! returns the error, and reopens (every 1 s, or at once on a device
//! notification, without blocking; see the server runtime). The
//! notifications come from [`DeviceWatch`](crate::device_watch::DeviceWatch),
//! which the server also uses to follow the default endpoint; this stream
//! itself never watches the endpoints.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, channel, sync_channel,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient,
    IAudioRenderClient, IMMDevice, eRender,
};

use crate::wake_log::{
    WAKE_RING_CAPACITY, WakeDrain, WakeHeader, WakeLog, WakeTracer, WakeWriter, wake_ring,
};
use crate::wasapi_core::{
    Consumption, InitPath, LoopParams, OsError, PeriodOpener, RawFormat, Refused, RenderDevice,
    StreamPeriod, classify_render_format, open_checked, run_render_loop_traced, wait_timeout_ms,
};
use crate::win_common::{
    AbortOnPanic, ComApartment, Ctx, Event, Mmcss, SharedStream, check_consumption,
    device_enumerator, init_default_period, init_shared_event, prefill_silence, select_endpoint,
};
use crate::{
    AudioError, AudioPlayback, DeviceInfo, PlaybackCallback, StreamFormat, denormals, monotonic_ns,
};

/// Longest time from [`WasapiPlayback::begin_open`] until the open resolves
/// (in [`WasapiPlayback::open`], [`PendingOpen::poll`] or
/// [`PendingOpen::wait`]). A thread that takes longer is left to finish on
/// its own; it releases everything when it finds the open gone.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Name of the backend thread.
const THREAD_NAME: &str = "lanmixer-wasapi-render";

/// What [`WasapiPlayback::open`] opened, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpenInfo {
    /// The endpoint's friendly name.
    pub name: String,
    /// The endpoint ID.
    pub id: String,
    /// The endpoint is the default console render endpoint.
    pub is_default: bool,
    /// The rate and channel count the callback renders.
    pub format: StreamFormat,
    /// The device mix format, described (for example `32-bit float, 48000
    /// Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask
    /// 0x3)`).
    pub mix_format: String,
    /// The initialized period, frames.
    pub period_frames: u32,
    /// The device buffer, frames (`GetBufferSize`).
    pub buffer_frames: u32,
    /// How the stream was initialized (decision D6).
    pub init: String,
    /// MMCSS "Pro Audio" registration of the render thread: `Ok`, or the
    /// error (not fatal).
    pub mmcss: Result<(), String>,
    /// `Some` when the stream at a period below the engine default ran
    /// fast in the open-time check and this stream is at the default
    /// period instead (story e96666, SPEC §6.1).
    pub refused_period: Option<RefusedPeriod>,
    /// The wake log (story c59652): `None` when the stream was opened
    /// without one, `Some(Ok(()))` when its writer runs, `Some(Err(_))`
    /// (the file and the error) when the writer could not start; the
    /// stream then runs without the log.
    pub wake_log: Option<Result<(), String>>,
}

/// A period the open refused because the endpoint consumed audio more than
/// 10 % faster than its nominal rate there: the render stream's
/// ([`OpenInfo::refused_period`], story e96666) and the loopback
/// keepalive's
/// ([`KeepaliveInfo::refused_period`](crate::win_capture::KeepaliveInfo::refused_period),
/// story 36d3c4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RefusedPeriod {
    /// The refused period, frames.
    pub period_frames: u32,
    /// It was the engine minimum (else the locked current engine period).
    pub minimum: bool,
    /// What the endpoint consumed at that period, frames per second.
    pub consumed_fps: u32,
}

/// A WASAPI shared-mode render stream. See the [module docs](self).
pub struct WasapiPlayback {
    info: OpenInfo,
    /// The backend thread's command channel; `None` once started or
    /// stopped.
    commands: Option<Sender<Command>>,
    /// `None` once stopped.
    thread: Option<JoinHandle<Exit>>,
    stop: Arc<AtomicBool>,
    fault: Arc<AtomicBool>,
    phase: Phase,
    /// The wake log's writer; joined in `stop` after the render thread.
    writer: Option<WakeWriter>,
}

impl std::fmt::Debug for WasapiPlayback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasapiPlayback")
            .field("info", &self.info)
            .field("phase", &self.phase)
            .field("faulted", &self.is_faulted())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Open,
    Running,
    Stopped,
}

/// A command to the backend thread. Dropping the sender without one closes
/// the stream.
enum Command {
    Start {
        callback: PlaybackCallback,
        reply: SyncSender<StartReply>,
    },
}

/// `Err` hands the callback back so it is dropped on the caller's thread.
type StartReply = Result<(), (PlaybackCallback, AudioError)>;

/// What the backend thread returns through its join.
struct Exit {
    /// The callback, to be dropped by the joining thread.
    callback: Option<PlaybackCallback>,
    /// The error that ended the loop, or of `IAudioClient::Stop`.
    result: Result<(), OsError>,
}

impl Exit {
    fn idle() -> Self {
        Self {
            callback: None,
            result: Ok(()),
        }
    }
}

impl WasapiPlayback {
    /// Opens the render endpoint `device` (`"default"` or a friendly name)
    /// in shared mode, stopped. Blocks until the backend thread has opened
    /// it, at most [`OPEN_TIMEOUT`]: [`WasapiPlayback::begin_open`], then
    /// [`PendingOpen::wait`].
    ///
    /// # Errors
    ///
    /// [`AudioError::DeviceNotFound`] (listing the active render
    /// endpoints), [`AudioError::UnsupportedFormat`] (stating the mix
    /// format), [`AudioError::Os`] for a failed call, or
    /// [`AudioError::Io`] when the thread cannot be spawned or the open
    /// times out.
    pub fn open(device: &str) -> Result<Self, AudioError> {
        Self::begin_open(device)?.wait()
    }

    /// Begins opening the render endpoint `device` without waiting (story
    /// 06af49): spawns the backend thread and returns at once. The result
    /// comes from [`PendingOpen::poll`] (or [`PendingOpen::wait`]).
    ///
    /// # Errors
    ///
    /// [`AudioError::Io`] when the thread cannot be spawned.
    pub fn begin_open(device: &str) -> Result<PendingOpen, AudioError> {
        Self::begin_open_with_log(device, None)
    }

    /// [`WasapiPlayback::begin_open`] with the wake log (story c59652):
    /// with `Some(log)` the stream records every render wake into `log`
    /// (see the [module docs](self)). The ring is allocated here, on the
    /// calling thread. With `None` this is `begin_open`.
    ///
    /// # Errors
    ///
    /// [`AudioError::Io`] when the thread cannot be spawned.
    pub fn begin_open_with_log(
        device: &str,
        wake_log: Option<&WakeLog>,
    ) -> Result<PendingOpen, AudioError> {
        let (trace, wake) = match wake_log {
            Some(log) => {
                let (tracer, drain) = wake_ring(WAKE_RING_CAPACITY);
                (Some(tracer), Some((log.clone(), drain)))
            }
            None => (None, None),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let fault = Arc::new(AtomicBool::new(false));
        let (opened_tx, opened_rx) = sync_channel(1);
        let (commands_tx, commands_rx) = channel();
        let request = device.to_owned();
        let (s, f) = (Arc::clone(&stop), Arc::clone(&fault));
        let began = Instant::now();
        let thread = std::thread::Builder::new()
            .name(THREAD_NAME.to_owned())
            .spawn(move || backend_thread(&request, &opened_tx, &commands_rx, &s, &f, trace))?;
        Ok(PendingOpen {
            device: device.to_owned(),
            began,
            opened: opened_rx,
            rest: Some(Rest {
                commands: commands_tx,
                thread,
                stop,
                fault,
                wake,
            }),
        })
    }

    /// What was opened (device, format, period, buffer, MMCSS).
    #[must_use]
    pub fn open_info(&self) -> &OpenInfo {
        &self.info
    }
}

fn thread_gone() -> AudioError {
    AudioError::Io(std::io::Error::other(
        "the WASAPI render thread ended unexpectedly",
    ))
}

/// A render stream being opened by its backend thread
/// ([`WasapiPlayback::begin_open`]). Dropping it while pending abandons the
/// open without waiting: the thread finds both channels closed and
/// releases what it opened.
pub struct PendingOpen {
    device: String,
    began: Instant,
    opened: Receiver<Result<OpenInfo, AudioError>>,
    /// `None` once a result has been returned.
    rest: Option<Rest>,
}

/// The parts of the stream that wait for the open.
struct Rest {
    commands: Sender<Command>,
    thread: JoinHandle<Exit>,
    stop: Arc<AtomicBool>,
    fault: Arc<AtomicBool>,
    /// The wake log and the ring's writer end, when the log is on.
    wake: Option<(WakeLog, WakeDrain)>,
}

impl std::fmt::Debug for PendingOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingOpen")
            .field("device", &self.device)
            .field("began", &self.began)
            .field("resolved", &self.rest.is_none())
            .finish_non_exhaustive()
    }
}

impl PendingOpen {
    /// Does not block: `None` while the open is pending, else the stream
    /// (stopped) or the error, as from [`WasapiPlayback::open`]. Once
    /// [`OPEN_TIMEOUT`] has passed since [`WasapiPlayback::begin_open`],
    /// the open times out (the thread is left to release what it opened).
    /// After a result has been returned, every later call returns
    /// [`AudioError::Stopped`].
    pub fn poll(&mut self) -> Option<Result<WasapiPlayback, AudioError>> {
        if self.rest.is_none() {
            return Some(Err(AudioError::Stopped));
        }
        let got = match self.opened.try_recv() {
            Ok(r) => Ok(r),
            Err(TryRecvError::Empty) if self.began.elapsed() < OPEN_TIMEOUT => return None,
            Err(TryRecvError::Empty) => Err(RecvTimeoutError::Timeout),
            Err(TryRecvError::Disconnected) => Err(RecvTimeoutError::Disconnected),
        };
        Some(self.resolve(got))
    }

    /// Blocks until the open resolves, at most until [`OPEN_TIMEOUT`] after
    /// [`WasapiPlayback::begin_open`].
    ///
    /// # Errors
    ///
    /// As [`WasapiPlayback::open`].
    pub fn wait(mut self) -> Result<WasapiPlayback, AudioError> {
        let left = OPEN_TIMEOUT.saturating_sub(self.began.elapsed());
        let got = self.opened.recv_timeout(left);
        self.resolve(got)
    }

    /// Turns what the backend thread reported into the stream or the error.
    fn resolve(
        &mut self,
        got: Result<Result<OpenInfo, AudioError>, RecvTimeoutError>,
    ) -> Result<WasapiPlayback, AudioError> {
        let Some(rest) = self.rest.take() else {
            return Err(AudioError::Stopped);
        };
        match got {
            Ok(Ok(mut info)) => {
                let writer = rest.wake.and_then(|(log, drain)| {
                    let header = WakeHeader {
                        device: info.name.clone(),
                        fs: info.format.sample_rate,
                        period_frames: info.period_frames,
                        buffer_frames: info.buffer_frames,
                    };
                    match WakeWriter::spawn(&log, header, drain) {
                        Ok(w) => {
                            info.wake_log = Some(Ok(()));
                            Some(w)
                        }
                        Err(e) => {
                            info.wake_log = Some(Err(format!("{}: {e}", log.path().display())));
                            None
                        }
                    }
                });
                Ok(WasapiPlayback {
                    info,
                    commands: Some(rest.commands),
                    thread: Some(rest.thread),
                    stop: rest.stop,
                    fault: rest.fault,
                    phase: Phase::Open,
                    writer,
                })
            }
            Ok(Err(e)) => {
                // The thread has reported its error and is returning.
                drop(rest.commands);
                let _ = rest.thread.join();
                Err(e)
            }
            Err(RecvTimeoutError::Timeout) => {
                // Not joined. Only the command channel is closed here
                // (`rest` drops when this returns); the `opened` channel
                // closes when the `PendingOpen` drops. The thread's one
                // result fits its buffer (`sync_channel(1)`), so its send
                // does not block, and it then releases what it opened.
                Err(AudioError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "opening render endpoint {:?} did not finish in {} s",
                        self.device,
                        OPEN_TIMEOUT.as_secs()
                    ),
                )))
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = rest.thread.join();
                Err(thread_gone())
            }
        }
    }
}

impl DeviceInfo for WasapiPlayback {
    fn name(&self) -> &str {
        &self.info.name
    }

    fn id(&self) -> &str {
        &self.info.id
    }

    fn is_default(&self) -> bool {
        self.info.is_default
    }
}

impl AudioPlayback for WasapiPlayback {
    fn format(&self) -> StreamFormat {
        self.info.format
    }

    fn period_frames(&self) -> u32 {
        self.info.period_frames
    }

    fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
        match self.phase {
            Phase::Open => {}
            Phase::Running => return Err(AudioError::AlreadyStarted),
            Phase::Stopped => return Err(AudioError::Stopped),
        }
        let Some(commands) = self.commands.take() else {
            return Err(AudioError::Stopped);
        };
        let (reply_tx, reply_rx) = sync_channel(1);
        let sent = commands.send(Command::Start {
            callback,
            reply: reply_tx,
        });
        if let Err(unsent) = sent {
            // The thread is gone; the callback comes back in the error
            // and is dropped here.
            drop(unsent);
            let _ = self.stop();
            return Err(thread_gone());
        }
        match reply_rx.recv() {
            Ok(Ok(())) => {
                self.phase = Phase::Running;
                Ok(())
            }
            Ok(Err((callback, e))) => {
                drop(callback);
                let _ = self.stop();
                Err(e)
            }
            Err(_) => {
                let _ = self.stop();
                Err(thread_gone())
            }
        }
    }

    fn stop(&mut self) -> Result<(), AudioError> {
        self.phase = Phase::Stopped;
        self.stop.store(true, Ordering::Release);
        // An unstarted thread sees the closed channel and closes.
        self.commands = None;
        let result = match self.thread.take().map(JoinHandle::join) {
            None => Ok(()),
            Some(Ok(exit)) => {
                // The callback is dropped here, on the stopping thread.
                drop(exit.callback);
                exit.result.map_err(AudioError::from)
            }
            // Unreachable: the thread aborts on panic.
            Some(Err(_)) => Err(thread_gone()),
        };
        // After the render thread: the writer's last drain sees every
        // record. A write error only ends the diagnostic.
        if let Some(w) = self.writer.take() {
            let _ = w.finish();
        }
        result
    }

    fn is_faulted(&self) -> bool {
        self.fault.load(Ordering::Acquire)
    }
}

impl Drop for WasapiPlayback {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// An open (initialized, prefilled, not started) render stream. Every
/// field lives and dies on the backend thread. Field order is drop order:
/// the render client and the audio client are released before the event
/// they signal is closed, and MMCSS is reverted last.
struct RenderStream {
    render: IAudioRenderClient,
    shared: SharedStream,
    event: Event,
    _mmcss: Mmcss,
    channels: usize,
    params: LoopParams,
}

/// The render format rule as the period chain's `check`.
fn check_render_format(raw: &RawFormat) -> Result<(), AudioError> {
    classify_render_format(raw)
        .map(|_| ())
        .map_err(|e| AudioError::UnsupportedFormat(e.to_string()))
}

/// An initialized, prefilled, stopped stream of the open, before the
/// [`RenderStream`] is assembled. Field order is drop order (render client
/// before audio client).
struct Initialized {
    render: IAudioRenderClient,
    shared: SharedStream,
    format: StreamFormat,
    buffer_frames: u32,
    params: LoopParams,
}

/// The WASAPI side of [`open_checked`]: every stream signals `event`,
/// which outlives them all.
struct Opener<'a> {
    device: &'a IMMDevice,
    event: &'a Event,
}

impl Opener<'_> {
    /// Event handle, render client, buffer size and prefill on an
    /// initialized `shared`.
    fn finish(&self, shared: SharedStream) -> Result<Initialized, AudioError> {
        let format = classify_render_format(&shared.format.raw())
            .map_err(|e| AudioError::UnsupportedFormat(e.to_string()))?;
        // SAFETY: live, initialized event-driven client; the handle stays
        // valid until the client is released: `event` outlives the opener
        // and every stream it returns (declared before them in
        // `open_stream`, and RenderStream drops `shared` before `event`).
        unsafe { shared.client.SetEventHandle(self.event.handle()) }
            .ctx("IAudioClient::SetEventHandle")?;
        // SAFETY: live, initialized client; GetService returns a new
        // reference-counted interface.
        let render: IAudioRenderClient = unsafe { shared.client.GetService() }
            .ctx("IAudioClient::GetService(IAudioRenderClient)")?;
        // SAFETY: live, initialized client.
        let buffer_frames =
            unsafe { shared.client.GetBufferSize() }.ctx("IAudioClient::GetBufferSize")?;
        prefill_silence(&render, buffer_frames)?;
        let params = LoopParams {
            buffer_frames,
            timeout_ms: wait_timeout_ms(shared.period_frames, format.sample_rate),
        };
        Ok(Initialized {
            render,
            shared,
            format,
            buffer_frames,
            params,
        })
    }
}

impl PeriodOpener for Opener<'_> {
    type Stream = Initialized;

    fn open_chain(&mut self) -> Result<Initialized, AudioError> {
        let shared = init_shared_event(self.device, 0, &check_render_format)?;
        self.finish(shared)
    }

    fn open_default(&mut self, refused: &Refused) -> Result<Initialized, AudioError> {
        let shared = init_default_period(
            self.device,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            &check_render_format,
            |default| InitPath::DefaultAfterFast {
                default,
                refused: refused.period_frames,
                minimum: refused.minimum,
                consumed_fps: refused.consumed_fps,
                rate: refused.rate,
            },
        )?;
        self.finish(shared)
    }

    fn period(&self, s: &Initialized) -> StreamPeriod {
        StreamPeriod {
            period_frames: s.shared.period_frames,
            default_frames: s.shared.default_frames,
            minimum: matches!(s.shared.path, InitPath::Minimum { .. }),
            rate: s.format.sample_rate,
        }
    }

    fn measure(&mut self, s: &mut Initialized) -> Result<Consumption, AudioError> {
        let mut device = Device {
            client: &s.shared.client,
            render: &s.render,
            event: self.event,
            channels: usize::from(s.format.channels),
        };
        check_consumption(&s.shared.client, self.event, &mut device, s.params, || {
            prefill_silence(&s.render, s.buffer_frames)
        })
    }
}

/// Opens the stream for `request` on the calling thread, which must have
/// COM initialized ([`ComApartment`]) and becomes the render thread
/// (MMCSS is registered on it).
fn open_stream(request: &str) -> Result<(RenderStream, OpenInfo), AudioError> {
    // MMCSS and FTZ/DAZ first, so the consumption check wakes as the
    // render loop will.
    let (mmcss, mmcss_result) = Mmcss::pro_audio();
    denormals::enable();
    let en = device_enumerator()?;
    let endpoint = select_endpoint(&en, eRender, request)?;
    // Declared before every stream, so it outlives them (see
    // `Opener::finish`).
    let event = Event::new()?;
    let mut opener = Opener {
        device: &endpoint.device,
        event: &event,
    };
    let (s, refused) = open_checked(&mut opener, &endpoint.name)?;
    let Initialized {
        render,
        shared,
        format,
        buffer_frames,
        params,
    } = s;
    let info = OpenInfo {
        name: endpoint.name,
        id: endpoint.id,
        is_default: endpoint.is_default,
        format,
        mix_format: shared.format.raw().to_string(),
        period_frames: shared.period_frames,
        buffer_frames,
        init: shared.path.to_string(),
        mmcss: mmcss_result.map_err(|e| AudioError::from(e).to_string()),
        refused_period: refused.map(|r| RefusedPeriod {
            period_frames: r.period_frames,
            minimum: r.minimum,
            consumed_fps: r.consumed_fps,
        }),
        // Set by `PendingOpen::resolve` when the log is on.
        wake_log: None,
    };
    let stream = RenderStream {
        render,
        shared,
        event,
        _mmcss: mmcss,
        channels: usize::from(format.channels),
        params,
    };
    Ok((stream, info))
}

/// The backend thread's body. See the module docs.
fn backend_thread(
    request: &str,
    opened: &SyncSender<Result<OpenInfo, AudioError>>,
    commands: &Receiver<Command>,
    stop: &AtomicBool,
    fault: &AtomicBool,
    trace: Option<WakeTracer>,
) -> Exit {
    let _abort = AbortOnPanic;
    let com = match ComApartment::init_mta() {
        Ok(c) => c,
        Err(e) => {
            let _ = opened.send(Err(e.into()));
            return Exit::idle();
        }
    };
    let exit = serve(request, opened, commands, stop, fault, trace);
    // Every interface was released inside `serve`.
    drop(com);
    exit
}

/// Open, wait for start, render, stop. Returns with every COM object
/// released.
fn serve(
    request: &str,
    opened: &SyncSender<Result<OpenInfo, AudioError>>,
    commands: &Receiver<Command>,
    stop: &AtomicBool,
    fault: &AtomicBool,
    mut trace: Option<WakeTracer>,
) -> Exit {
    let (stream, info) = match open_stream(request) {
        Ok(x) => x,
        Err(e) => {
            let _ = opened.send(Err(e));
            return Exit::idle();
        }
    };
    if opened.send(Ok(info)).is_err() {
        // `open` timed out and is gone.
        return Exit::idle();
    }
    let Ok(Command::Start {
        mut callback,
        reply,
    }) = commands.recv()
    else {
        // Closed without a start.
        return Exit::idle();
    };
    // SAFETY: live, initialized, prefilled client; Start has no pointer
    // arguments.
    if let Err(e) = unsafe { stream.shared.client.Start() }.ctx("IAudioClient::Start") {
        // `start` is waiting on the reply, so the callback goes back to
        // its thread.
        let _ = reply.send(Err((callback, e.into())));
        return Exit::idle();
    }
    let _ = reply.send(Ok(()));
    let mut device = Device::of(&stream);
    let result = run_render_loop_traced(
        &mut device,
        stream.params,
        stop,
        fault,
        monotonic_ns,
        &mut *callback,
        trace.as_mut(),
    );
    // SAFETY: live client; Stop has no pointer arguments and is valid on a
    // running or stopped stream.
    let stopped = unsafe { stream.shared.client.Stop() }.ctx("IAudioClient::Stop");
    drop(stream);
    Exit {
        callback: Some(callback),
        result: result.and(stopped.map(|_| ())),
    }
}

/// The WASAPI side of the render loop (and of the consumption check).
struct Device<'a> {
    client: &'a IAudioClient,
    render: &'a IAudioRenderClient,
    event: &'a Event,
    channels: usize,
}

impl<'a> Device<'a> {
    fn of(stream: &'a RenderStream) -> Self {
        Self {
            client: &stream.shared.client,
            render: &stream.render,
            event: &stream.event,
            channels: stream.channels,
        }
    }
}

impl RenderDevice for Device<'_> {
    type Error = OsError;

    #[inline]
    fn wait(&mut self, timeout_ms: u32) -> Result<bool, OsError> {
        self.event.wait(timeout_ms)
    }

    #[inline]
    fn padding(&mut self) -> Result<u32, OsError> {
        // SAFETY: live, started client; no pointer arguments.
        unsafe { self.client.GetCurrentPadding() }.ctx("IAudioClient::GetCurrentPadding")
    }

    fn write(&mut self, frames: u32, fill: &mut dyn FnMut(&mut [f32])) -> Result<(), OsError> {
        let render = self.render;
        let samples = (frames as usize)
            .checked_mul(self.channels)
            .ok_or(OsError {
                call: "IAudioRenderClient::GetBuffer (size overflow)",
                code: E_POINTER.0,
            })?;
        // SAFETY: live, started render client; `frames` is at most the free
        // space (buffer − padding) the loop just read.
        let data = unsafe { render.GetBuffer(frames) }.ctx("IAudioRenderClient::GetBuffer")?;
        let data = data.cast::<f32>();
        if data.is_null() || !data.is_aligned() {
            // SAFETY: releases, as silence, exactly the frames obtained
            // above, so the stream stays consistent before the error.
            let _ = unsafe { render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) };
            return Err(OsError {
                call: "IAudioRenderClient::GetBuffer (null or misaligned buffer)",
                code: E_POINTER.0,
            });
        }
        // SAFETY: GetBuffer succeeded for `frames` frames, so `data` points
        // to frames × nBlockAlign writable bytes, owned by this stream
        // until ReleaseBuffer. The mix format was checked at open: 32-bit
        // float with nBlockAlign = 4 × channels, so that is exactly
        // `samples` f32 values. `data` is non-null and f32-aligned (checked
        // above). The memory is zeroed first, so every f32 is initialized,
        // and no other reference to it exists. The slice is not used after
        // `fill` returns, before ReleaseBuffer.
        let out = unsafe {
            std::ptr::write_bytes(data, 0, samples);
            std::slice::from_raw_parts_mut(data, samples)
        };
        fill(out);
        // SAFETY: releases exactly the frames obtained above, all written.
        unsafe { render.ReleaseBuffer(frames, 0) }.ctx("IAudioRenderClient::ReleaseBuffer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockInfo;
    use crate::wasapi_core::render_wake;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    /// A name no endpoint has.
    const NO_SUCH_DEVICE: &str = "lanmixer-test-no-such-endpoint-6d1f0c";

    /// Runs in CI (no audio endpoints, maybe no audio service): an unknown
    /// name is an error, promptly, with no hang and no panic. On a machine
    /// with endpoints only the read-only enumeration runs.
    #[test]
    fn open_unknown_device_fails_promptly() {
        let t = Instant::now();
        let e = WasapiPlayback::open(NO_SUCH_DEVICE).unwrap_err();
        let elapsed = t.elapsed();
        assert!(elapsed < OPEN_TIMEOUT, "took {elapsed:?}");
        let text = e.to_string();
        eprintln!("open({NO_SUCH_DEVICE:?}) after {elapsed:?}: {text}");
        assert!(!text.is_empty());
        match e {
            AudioError::DeviceNotFound(m) => {
                assert!(m.contains(NO_SUCH_DEVICE), "{m}");
                assert!(m.contains("render endpoint"), "{m}");
            }
            // No audio service on the runner: the enumeration fails.
            AudioError::Os { .. } => {}
            other => panic!("unexpected error: {other}"),
        }
    }

    /// The two-phase open (06af49): `begin_open` returns at once, and
    /// `poll` yields the error within `OPEN_TIMEOUT` without blocking.
    /// Runs in CI like the test above (no audio service there: an OS
    /// error instead of `DeviceNotFound`).
    #[test]
    fn pending_open_of_an_unknown_device_fails_without_blocking() {
        let t = Instant::now();
        let mut pending = WasapiPlayback::begin_open(NO_SUCH_DEVICE).expect("spawn");
        let began = t.elapsed();
        assert!(began < Duration::from_secs(1), "begin_open took {began:?}");
        let mut polls = 0u32;
        let mut slowest = Duration::ZERO;
        let result = loop {
            let p = Instant::now();
            let r = pending.poll();
            slowest = slowest.max(p.elapsed());
            polls += 1;
            if let Some(r) = r {
                break r;
            }
            assert!(t.elapsed() < OPEN_TIMEOUT + Duration::from_secs(1));
            std::thread::sleep(Duration::from_millis(1));
        };
        let elapsed = t.elapsed();
        eprintln!("resolved after {elapsed:?}, {polls} polls, slowest poll {slowest:?}");
        assert!(elapsed < OPEN_TIMEOUT, "took {elapsed:?}");
        match result {
            Err(AudioError::DeviceNotFound(m)) => assert!(m.contains(NO_SUCH_DEVICE), "{m}"),
            Err(AudioError::Os { .. }) => {}
            Err(other) => panic!("unexpected error: {other}"),
            Ok(_) => panic!("opened {NO_SUCH_DEVICE:?}"),
        }
        assert!(matches!(pending.poll(), Some(Err(AudioError::Stopped))));
    }

    /// A pending open dropped before it resolves does not block the drop.
    #[test]
    fn dropping_a_pending_open_does_not_wait() {
        let pending = WasapiPlayback::begin_open(NO_SUCH_DEVICE).expect("spawn");
        let t = Instant::now();
        drop(pending);
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }

    // ---- hardware tests (hw:win-a): run by hand on A, never in CI ----
    //
    //   set LANMIXER_HW_DAC=<a unique part of the DAC's friendly name>
    //   cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw

    /// One hardware test at a time (one device, timing checks).
    static HW: Mutex<()> = Mutex::new(());

    fn dac_name() -> String {
        std::env::var("LANMIXER_HW_DAC")
            .expect("set LANMIXER_HW_DAC to a unique part of the DAC's friendly name")
    }

    /// What the callback saw, without allocating or locking.
    #[derive(Default)]
    struct Seen {
        calls: AtomicU64,
        frames: AtomicU64,
        first_ns: AtomicU64,
        last_ns: AtomicU64,
        backwards: AtomicBool,
        bad_lengths: AtomicU64,
    }

    /// Opens `device`, renders silence for 5 s, checks the cadence and
    /// timestamps, stops, and opens it once more.
    fn render_silence(device: &str) {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut s = WasapiPlayback::open(device).expect("open");
        let info = s.open_info().clone();
        eprintln!("opened: {info:#?}");
        assert!(info.period_frames > 0);
        assert!(info.buffer_frames >= info.period_frames);
        let ch = usize::from(info.format.channels);
        let seen = Arc::new(Seen::default());
        let sn = Arc::clone(&seen);
        s.start(Box::new(move |out: &mut [f32], b: &BlockInfo| {
            out.fill(0.0);
            if out.is_empty() || !out.len().is_multiple_of(ch) {
                sn.bad_lengths.fetch_add(1, Ordering::Relaxed);
            }
            let t = b.timestamp_ns;
            if sn.calls.fetch_add(1, Ordering::Relaxed) == 0 {
                sn.first_ns.store(t, Ordering::Relaxed);
            } else if t < sn.last_ns.load(Ordering::Relaxed) {
                sn.backwards.store(true, Ordering::Relaxed);
            }
            sn.last_ns.store(t, Ordering::Relaxed);
            sn.frames
                .fetch_add((out.len() / ch) as u64, Ordering::Relaxed);
        }))
        .expect("start");
        std::thread::sleep(Duration::from_secs(5));
        assert!(!s.is_faulted(), "faulted while rendering");
        let t = Instant::now();
        s.stop().expect("stop");
        let stop_took = t.elapsed();
        let calls = seen.calls.load(Ordering::Relaxed);
        let frames = seen.frames.load(Ordering::Relaxed);
        let span_ns = seen.last_ns.load(Ordering::Relaxed) - seen.first_ns.load(Ordering::Relaxed);
        let rate = f64::from(info.format.sample_rate);
        let period_ns = f64::from(info.period_frames) / rate * 1e9;
        let mean_ns = span_ns as f64 / (calls.max(2) - 1) as f64;
        eprintln!(
            "calls {calls}, frames {frames}, mean interval {:.3} ms (period {:.3} ms), stop {stop_took:?}",
            mean_ns / 1e6,
            period_ns / 1e6
        );
        assert!(
            !seen.backwards.load(Ordering::Relaxed),
            "timestamps went backwards"
        );
        assert_eq!(seen.bad_lengths.load(Ordering::Relaxed), 0);
        assert!(calls > 100, "{calls} callbacks in 5 s");
        assert!(
            (mean_ns / period_ns - 1.0).abs() < 0.05,
            "mean interval {mean_ns} ns vs period {period_ns} ns"
        );
        let expected = 5.0 * rate;
        assert!(
            (frames as f64 / expected - 1.0).abs() < 0.1,
            "{frames} frames in 5 s at {rate} Hz"
        );
        assert!(
            stop_took < Duration::from_secs_f64(2.0 * period_ns / 1e9 + 0.1),
            "stop took {stop_took:?}"
        );
        s.stop().expect("second stop is a no-op");
        drop(s);
        let again = WasapiPlayback::open(device).expect("second open");
        assert_eq!(again.open_info().id, info.id);
    }

    #[test]
    #[ignore = "hw:win-a: needs the DAC (LANMIXER_HW_DAC) and a quiet machine"]
    fn wasapi_hw_dac_by_name_renders_silence() {
        render_silence(&dac_name());
    }

    #[test]
    #[ignore = "hw:win-a: needs a default render endpoint and a quiet machine"]
    fn wasapi_hw_default_endpoint_renders_silence() {
        render_silence("default");
    }

    /// The wake log (story c59652) on the real device: 5 s of silence
    /// with the log on give one header and one record per wake, at the
    /// period's rate within 5 % (95 to 105 per second at 480 frames and
    /// 48 kHz), with no drops.
    #[test]
    #[ignore = "hw:win-a: needs the DAC (LANMIXER_HW_DAC) and a quiet machine"]
    fn wasapi_hw_wake_trace_writes_a_log() {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join("lanmixer-audio-tests");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("wake-log-hw-{}.log", std::process::id()));
        let log = WakeLog::create(&path).expect("create the log");
        let mut s = WasapiPlayback::begin_open_with_log(&dac_name(), Some(&log))
            .expect("spawn")
            .wait()
            .expect("open");
        let info = s.open_info().clone();
        eprintln!("opened: {info:#?}");
        assert_eq!(info.wake_log, Some(Ok(())));
        s.start(Box::new(|out: &mut [f32], _: &BlockInfo| out.fill(0.0)))
            .expect("start");
        std::thread::sleep(Duration::from_secs(5));
        assert!(!s.is_faulted(), "faulted while rendering");
        s.stop().expect("stop");
        drop(s);

        let text = std::fs::read_to_string(&path).expect("read the log");
        let mut lines = text.lines();
        let header = lines.next().expect("header");
        eprintln!("{header}");
        assert!(header.starts_with("# open unix_ns="), "{header}");
        assert!(
            header.contains(&format!("device={:?}", info.name)),
            "{header}"
        );
        let mut wakes = Vec::new();
        for l in lines {
            assert!(!l.starts_with('#'), "unexpected line {l:?}");
            let f: Vec<u64> = l.split(',').map(|x| x.parse().expect("number")).collect();
            assert_eq!(f.len(), 5, "{l}");
            assert!(f[1] >= f[0], "t_done before t_wake: {l}");
            wakes.push((f[0], f[4]));
        }
        assert!(
            wakes.windows(2).all(|w| w[1].0 > w[0].0),
            "times not increasing"
        );
        let n = wakes.len();
        assert!(n > 100, "{n} records");
        let span_s = (wakes[n - 1].0 - wakes[0].0) as f64 / 1e9;
        let per_s = (n - 1) as f64 / span_s;
        let nominal = f64::from(info.format.sample_rate) / f64::from(info.period_frames);
        let timeouts = wakes.iter().filter(|w| w.1 == 1).count();
        eprintln!(
            "{n} records over {span_s:.3} s: {per_s:.2} per second (nominal {nominal:.2}), {timeouts} timeouts"
        );
        assert!(
            (per_s / nominal - 1.0).abs() <= 0.05,
            "{per_s} records per second, nominal {nominal}"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The per-wake path on the real device, driven on the test thread, is
    /// allocation-free.
    #[test]
    #[ignore = "hw:win-a: needs the DAC (LANMIXER_HW_DAC) and a quiet machine"]
    fn wasapi_hw_per_wake_path_does_not_allocate() {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let com = ComApartment::init_mta().expect("COM");
        let (stream, info) = open_stream(&dac_name()).expect("open");
        eprintln!("opened: {info:#?}");
        // SAFETY: live, initialized, prefilled client on this thread.
        unsafe { stream.shared.client.Start() }.expect("Start");
        let mut device = Device::of(&stream);
        let mut last = 0u64;
        let mut backwards = false;
        let mut cb = |out: &mut [f32], b: &BlockInfo| {
            out.fill(0.0);
            backwards |= b.timestamp_ns < last;
            last = b.timestamp_ns;
        };
        let mut now = monotonic_ns;
        // Warm-up outside the check (first wakes after Start).
        for _ in 0..20 {
            render_wake(&mut device, stream.params, &mut now, &mut cb).expect("wake");
        }
        let mut rendered = 0u64;
        for _ in 0..500 {
            let w = assert_no_alloc(|| render_wake(&mut device, stream.params, &mut now, &mut cb))
                .expect("wake");
            rendered += u64::from(w.frames);
        }
        // SAFETY: live client.
        unsafe { stream.shared.client.Stop() }.expect("Stop");
        drop(stream);
        drop(com);
        assert!(!backwards);
        assert!(rendered > 0);
    }
}
