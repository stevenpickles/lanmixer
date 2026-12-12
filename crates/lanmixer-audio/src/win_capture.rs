//! Windows WASAPI loopback capture backend with the silent render keepalive
//! (SPEC §6.2, story 534d97).
//!
//! [`WasapiCapture::open`] opens loopback capture on the render endpoint
//! named by `client.capture_device` (`"default"`, or a friendly name: exact,
//! then unique substring, both case-insensitive, as `server.output_device`)
//! and returns it stopped, with its keepalive already running.
//! [`WasapiCapture::open_info`] says what was opened, for the log.
//!
//! # Format (Gate 1 decisions D7, D10)
//!
//! The loopback delivers the endpoint's mix format, which must be 32-bit
//! float at a SPEC §4.C rate; anything else is refused with an
//! [`AudioError::UnsupportedFormat`] that states the format (the client
//! retries it every 5 s, SPEC §4.C; story fc1f21). One or two channels
//! pass through; more are downmixed to stereo per SPEC §4.C
//! (mask-driven, LFE dropped, no normalization) into a scratch buffer
//! allocated at open.
//!
//! # Threads (decisions D3, D8)
//!
//! Two backend threads, each doing all of its own COM work
//! (`CoInitializeEx(MTA)` first, `CoUninitialize` last), registered with
//! MMCSS "Pro Audio" and guarded by an abort-on-panic guard. Nothing COM
//! crosses threads, so there is no `unsafe impl Send`.
//!
//! * `lanmixer-wasapi-loopback` (the capture thread) selects the endpoint,
//!   checks the mix format, starts the keepalive thread and waits until
//!   the keepalive is running, then initializes the loopback stream
//!   (`AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK`,
//!   shared mode, mix format), reads the engine's current period and
//!   reports the [`OpenInfo`]. On `start` it starts the stream and runs the
//!   capture loop. After the loop it stops and releases the loopback
//!   stream, then stops and joins the keepalive thread.
//! * `lanmixer-wasapi-keepalive` registers MMCSS, opens a render stream on
//!   the same endpoint (by endpoint ID) with the 9e27ae period chain
//!   (`IAudioClient3` minimum period, the `PERIODICITY_LOCKED` and
//!   `IAudioClient` fallbacks) and the e96666 consumption check (below),
//!   prefills its buffer, starts it, and keeps it full with
//!   `AUDCLNT_BUFFERFLAGS_SILENT` (no sample is written) until the capture
//!   thread stops it. Without it the loopback stalls when nothing plays
//!   (SPEC §6.2). If it cannot open, the capture open fails; if it fails
//!   later, the stream's fault flag is set.
//!
//! # The keepalive's consumption check (story 36d3c4, SPEC §6.2)
//!
//! The loopback packets follow the engine period the keepalive sets, and
//! an endpoint can consume audio faster than its nominal rate at its
//! advertised minimum period (measured on A: "Sonic Studio Virtual
//! Mixer", 128 frames every 2 ms at 48 kHz, so the loopback delivered
//! 64,000 frames/s). So the keepalive opens through
//! `wasapi_core::open_checked`, as the server's render stream does
//! (`win_playback`): a keepalive below the engine default period is
//! started before `ready` is sent, measured for 200 ms
//! (`win_common::check_consumption`, the same function the render open
//! uses) and, when it consumed more than 10 % above the nominal rate,
//! replaced by one at the default period, which is measured the same way;
//! [`KeepaliveInfo::refused_period`] then says so. When that one runs fast
//! too, the capture open fails with [`AudioError::DeviceRate`] (with the
//! keepalive prefix), which the client retries like any open error. The
//! check runs once, at open, before the loopback is initialized; the
//! render and capture loops are unchanged. It judges the keepalive's own
//! stream, not the captured rate.
//!
//! # The capture loop (decision D9, OI-3)
//!
//! Per wake: a bounded wait on the event (2 × period). A timeout sends
//! nothing (there is no timer-clocked fallback). Otherwise `monotonic_ns()`
//! is read once as the wake's [`BlockInfo::timestamp_ns`](crate::BlockInfo::timestamp_ns)
//! and packets are drained until `GetNextPacketSize` is 0, one callback per
//! packet. A packet flagged `AUDCLNT_BUFFERFLAGS_SILENT` is delivered as
//! zeros without reading its data pointer. `DATA_DISCONTINUITY` (the first
//! packet of every stream carries it) is only counted
//! ([`WasapiCapture::discontinuities`]). The pure loop is
//! `wasapi_core::run_capture_loop`; between waits it does not allocate,
//! lock or log.
//!
//! # Stop and faults (decision D4)
//!
//! `stop` sets the stop flag, which the loop checks after every wake, and
//! joins the capture thread, which stops the loopback stream and then the
//! keepalive (its own stop flag and join) before it returns; no lock is
//! taken around callbacks. The callback comes back through the join and is
//! dropped on the thread that called `stop` (or dropped the stream).
//!
//! A failed call in the capture loop or in the keepalive sets the fault
//! flag ([`AudioCapture::is_faulted`]); the capture loop ends at its own
//! error. The owner then calls `stop`, which returns the error. A stream
//! never follows a change by itself: the client's capture thread re-opens
//! a faulted stream (a format change in Sound settings or an unplug ends
//! in a fault; story fc1f21), and a re-open with `"default"` picks the
//! default endpoint of that moment. A default-endpoint change does not
//! fault the stream: the client's capture thread follows it (story
//! 95f520), leaving a stream whose endpoint is no longer the default.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
    IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice, eRender,
};
use windows::core::Interface;

use crate::wasapi_core::{
    CaptureDevice, Consumption, Converter, InitPath, LoopParams, OsError, Packet, PeriodOpener,
    RawFormat, Refused, RenderDevice, StreamPeriod, classify_capture_format, hns_to_frames,
    open_checked, run_capture_loop, run_render_loop, wait_timeout_ms,
};
use crate::win_common::{
    AbortOnPanic, ComApartment, Ctx, Event, MixFormat, Mmcss, SharedStream, activate,
    check_consumption, current_engine_period, device_enumerator, endpoint_by_id,
    init_default_period, init_shared_event, prefill_silence, select_endpoint,
};
use crate::win_playback::RefusedPeriod;
use crate::{
    AudioCapture, AudioError, BlockInfo, CaptureCallback, DeviceInfo, StreamFormat, monotonic_ns,
};

/// Longest wait for one backend thread to open its stream: the capture
/// thread waits this long for the keepalive, and [`WasapiCapture::open`]
/// waits twice this long for both. A thread that takes longer is left to
/// finish on its own; it releases everything when it finds its opener gone.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Name of the capture thread.
const CAPTURE_THREAD: &str = "lanmixer-wasapi-loopback";
/// Name of the keepalive thread.
const KEEPALIVE_THREAD: &str = "lanmixer-wasapi-keepalive";

/// The loopback buffer requested from `IAudioClient::Initialize`: 100 ms
/// (100-ns units), as the S1 probe measured on A and C.
const LOOPBACK_BUFFER_HNS: i64 = 1_000_000;

/// What [`WasapiCapture::open`] opened, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct OpenInfo {
    /// The endpoint's friendly name.
    pub name: String,
    /// The endpoint ID.
    pub id: String,
    /// The endpoint is the default console render endpoint.
    pub is_default: bool,
    /// The rate and channel count delivered to the callback (1 or 2
    /// channels).
    pub format: StreamFormat,
    /// The endpoint's mix format, described (for example `32-bit float,
    /// 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel
    /// mask 0x3)`).
    pub mix_format: String,
    /// The mix format has more than 2 channels and is downmixed (SPEC
    /// §4.C).
    pub downmix: bool,
    /// The engine's current shared-mode period, frames, read with the
    /// keepalive running: the loopback packet size, sent as
    /// `capture_block_frames`. Where `IAudioClient3` is unavailable, the
    /// default device period.
    pub period_frames: u32,
    /// The loopback buffer, frames (`GetBufferSize`).
    pub buffer_frames: u32,
    /// MMCSS "Pro Audio" registration of the capture thread: `Ok`, or the
    /// error (not fatal).
    pub mmcss: Result<(), String>,
    /// What the keepalive render stream opened.
    pub keepalive: KeepaliveInfo,
}

/// What the silent keepalive render stream opened.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeepaliveInfo {
    /// Its initialized period, frames.
    pub period_frames: u32,
    /// Its buffer, frames (`GetBufferSize`).
    pub buffer_frames: u32,
    /// How it was initialized (the 9e27ae period chain, or the default
    /// period after a refused one, for example `IAudioClient at the default
    /// period (480; minimum 128 refused: it consumed 64000 frames/s at 48000
    /// Hz)`).
    pub init: String,
    /// MMCSS "Pro Audio" registration of the keepalive thread: `Ok`, or the
    /// error (not fatal).
    pub mmcss: Result<(), String>,
    /// `Some` when the keepalive at a period below the engine default ran
    /// fast in the open-time consumption check and runs at the default
    /// period instead, so the loopback packets follow that period (story
    /// 36d3c4, SPEC §6.2).
    pub refused_period: Option<RefusedPeriod>,
}

/// A WASAPI loopback capture stream with its keepalive. See the
/// [module docs](self).
pub struct WasapiCapture {
    info: OpenInfo,
    /// The capture thread's command channel; `None` once started or
    /// stopped.
    commands: Option<Sender<Command>>,
    /// `None` once stopped.
    thread: Option<JoinHandle<Exit>>,
    stop: Arc<AtomicBool>,
    fault: Arc<AtomicBool>,
    discontinuities: Arc<AtomicU64>,
    phase: Phase,
}

impl std::fmt::Debug for WasapiCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasapiCapture")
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

/// A command to the capture thread. Dropping the sender without one closes
/// the stream.
enum Command {
    Start {
        callback: CaptureCallback,
        reply: SyncSender<StartReply>,
    },
}

/// `Err` hands the callback back so it is dropped on the caller's thread.
type StartReply = Result<(), (CaptureCallback, AudioError)>;

/// What the capture thread returns through its join.
struct Exit {
    /// The callback, to be dropped by the joining thread.
    callback: Option<CaptureCallback>,
    /// The error that ended the capture loop, or of `IAudioClient::Stop`,
    /// or of the keepalive (in that order of precedence).
    result: Result<(), OsError>,
}

impl Exit {
    fn idle(keepalive: Result<(), OsError>) -> Self {
        Self {
            callback: None,
            result: keepalive,
        }
    }
}

impl WasapiCapture {
    /// Opens loopback capture on the render endpoint `device` (`"default"`
    /// or a friendly name), stopped, with the keepalive running. Blocks
    /// until both backend threads have opened their streams, at most about
    /// twice [`OPEN_TIMEOUT`].
    ///
    /// # Errors
    ///
    /// [`AudioError::DeviceNotFound`] (listing the active render
    /// endpoints), [`AudioError::UnsupportedFormat`] (stating the mix
    /// format), [`AudioError::Os`] for a failed call, or
    /// [`AudioError::Io`] when a thread cannot be spawned, the keepalive
    /// cannot be opened, or the open times out.
    pub fn open(device: &str) -> Result<Self, AudioError> {
        // The time base starts before any audio thread.
        let _ = monotonic_ns();
        let stop = Arc::new(AtomicBool::new(false));
        let fault = Arc::new(AtomicBool::new(false));
        let discontinuities = Arc::new(AtomicU64::new(0));
        let (opened_tx, opened_rx) = sync_channel(1);
        let (commands_tx, commands_rx) = channel();
        let request = device.to_owned();
        let shared = Shared {
            stop: Arc::clone(&stop),
            fault: Arc::clone(&fault),
            discontinuities: Arc::clone(&discontinuities),
        };
        let thread = std::thread::Builder::new()
            .name(CAPTURE_THREAD.to_owned())
            .spawn(move || capture_thread(&request, &opened_tx, &commands_rx, &shared))?;
        // The capture thread waits up to OPEN_TIMEOUT for the keepalive
        // itself; allow for that plus its own open.
        match opened_rx.recv_timeout(OPEN_TIMEOUT * 2) {
            Ok(Ok(info)) => Ok(Self {
                info,
                commands: Some(commands_tx),
                thread: Some(thread),
                stop,
                fault,
                discontinuities,
                phase: Phase::Open,
            }),
            Ok(Err(e)) => {
                drop(commands_tx);
                let _ = thread.join();
                Err(e)
            }
            Err(RecvTimeoutError::Timeout) => {
                // Not joined: the thread finds both channels closed and
                // releases what it opened, the keepalive included.
                stop.store(true, Ordering::Release);
                Err(AudioError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "opening loopback capture on render endpoint {device:?} did not finish \
                         in {} s",
                        (OPEN_TIMEOUT * 2).as_secs()
                    ),
                )))
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
                Err(thread_gone())
            }
        }
    }

    /// What was opened (device, formats, periods, keepalive, MMCSS).
    #[must_use]
    pub fn open_info(&self) -> &OpenInfo {
        &self.info
    }

    /// Packets flagged `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` so far. Only
    /// counted: such a packet is delivered like any other (the first packet
    /// of every stream carries the flag, SPEC §6.2).
    #[must_use]
    pub fn discontinuities(&self) -> u64 {
        self.discontinuities.load(Ordering::Relaxed)
    }
}

fn thread_gone() -> AudioError {
    AudioError::Io(std::io::Error::other(
        "the WASAPI loopback thread ended unexpectedly",
    ))
}

impl DeviceInfo for WasapiCapture {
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

impl AudioCapture for WasapiCapture {
    fn format(&self) -> StreamFormat {
        self.info.format
    }

    fn period_frames(&self) -> u32 {
        self.info.period_frames
    }

    fn start(&mut self, callback: CaptureCallback) -> Result<(), AudioError> {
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
            // The thread is gone; the callback comes back in the error and
            // is dropped here.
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
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        match thread.join() {
            Ok(exit) => {
                // The callback is dropped here, on the stopping thread.
                drop(exit.callback);
                exit.result.map_err(AudioError::from)
            }
            // Unreachable: the thread aborts on panic.
            Err(_) => Err(thread_gone()),
        }
    }

    fn is_faulted(&self) -> bool {
        self.fault.load(Ordering::Acquire)
    }
}

impl Drop for WasapiCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// The flags and counter the capture thread shares with [`WasapiCapture`].
struct Shared {
    stop: Arc<AtomicBool>,
    fault: Arc<AtomicBool>,
    discontinuities: Arc<AtomicU64>,
}

// ---------------------------------------------------------------------------
// Keepalive
// ---------------------------------------------------------------------------

/// The running keepalive thread, owned by the capture thread. Dropping it
/// stops and joins the thread.
struct Keepalive {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), OsError>>>,
}

impl Keepalive {
    /// Spawns the keepalive thread on endpoint `id` (friendly name
    /// `name`) and waits until its render stream is running. Errors are
    /// mapped by [`keepalive_open_error`].
    fn start(
        id: &str,
        name: &str,
        fault: &Arc<AtomicBool>,
    ) -> Result<(Self, KeepaliveInfo), AudioError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = sync_channel(1);
        let (id, name) = (id.to_owned(), name.to_owned());
        let (s, f) = (Arc::clone(&stop), Arc::clone(fault));
        let thread = std::thread::Builder::new()
            .name(KEEPALIVE_THREAD.to_owned())
            .spawn(move || keepalive_thread(&id, &name, &ready_tx, &s, &f))?;
        let mut keepalive = Self {
            stop,
            thread: Some(thread),
        };
        match ready_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(info)) => Ok((keepalive, info)),
            Ok(Err(e)) => {
                let _ = keepalive.finish();
                Err(keepalive_open_error(e))
            }
            Err(RecvTimeoutError::Timeout) => {
                // Not joined: the thread stops at the flag once it runs.
                keepalive.stop.store(true, Ordering::Release);
                keepalive.thread = None;
                Err(keepalive_open_error(AudioError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("not running after {} s", OPEN_TIMEOUT.as_secs()),
                ))))
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = keepalive.finish();
                Err(keepalive_open_error(thread_gone()))
            }
        }
    }

    /// Stops the keepalive and joins its thread; returns the error that
    /// ended its render loop or its `Stop`. Idempotent.
    fn finish(&mut self) -> Result<(), OsError> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take().map(JoinHandle::join) {
            None => Ok(()),
            Some(Ok(r)) => r,
            // Unreachable: the thread aborts on panic.
            Some(Err(_)) => Err(OsError {
                call: "keepalive thread (panicked)",
                code: windows::Win32::Foundation::E_UNEXPECTED.0,
            }),
        }
    }
}

/// The capture open's error when the keepalive did not open: the text gets
/// the keepalive prefix; [`AudioError::DeviceRate`] (the endpoint consumed
/// audio too fast at both periods, story 36d3c4) keeps its variant, every
/// other error becomes [`AudioError::Io`] as before.
fn keepalive_open_error(e: AudioError) -> AudioError {
    let text = format!("the silent keepalive render stream (SPEC §6.2) failed to open: {e}");
    match e {
        AudioError::DeviceRate(_) => AudioError::DeviceRate(text),
        _ => AudioError::Io(std::io::Error::other(text)),
    }
}

impl Drop for Keepalive {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// The keepalive's open render stream. Field order is drop order: the
/// render client and the audio client are released before the event they
/// signal is closed, and MMCSS is reverted last.
struct KeepaliveStream {
    render: IAudioRenderClient,
    shared: SharedStream,
    event: Event,
    _mmcss: Mmcss,
    params: LoopParams,
}

/// The keepalive thread's body.
fn keepalive_thread(
    id: &str,
    name: &str,
    ready: &SyncSender<Result<KeepaliveInfo, AudioError>>,
    stop: &AtomicBool,
    fault: &AtomicBool,
) -> Result<(), OsError> {
    let _abort = AbortOnPanic;
    let com = match ComApartment::init_mta() {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(e.into()));
            return Ok(());
        }
    };
    let result = keepalive_serve(id, name, ready, stop, fault);
    // Every interface was released inside `keepalive_serve`.
    drop(com);
    result
}

/// An initialized, prefilled, stopped keepalive stream of the open, before
/// the [`KeepaliveStream`] is assembled. Field order is drop order (render
/// client before audio client).
struct KeepaliveInit {
    render: IAudioRenderClient,
    shared: SharedStream,
    buffer_frames: u32,
    rate: u32,
    params: LoopParams,
}

/// The keepalive's side of [`open_checked`] (story 36d3c4, SPEC §6.2):
/// every stream signals `event`, which outlives them all.
struct KeepaliveOpener<'a> {
    device: &'a IMMDevice,
    event: &'a Event,
}

/// Any mix format will do: the keepalive never writes a sample.
fn accept_any(_: &RawFormat) -> Result<(), AudioError> {
    Ok(())
}

impl KeepaliveOpener<'_> {
    /// Event handle, render client, buffer size and prefill on an
    /// initialized `shared`.
    fn finish(&self, shared: SharedStream) -> Result<KeepaliveInit, AudioError> {
        // SAFETY: live, initialized event-driven client; the handle stays
        // valid until the client is released: `event` outlives the opener
        // and every stream it returns (declared before them in
        // `open_keepalive`, and KeepaliveStream drops `shared` before
        // `event`).
        unsafe { shared.client.SetEventHandle(self.event.handle()) }
            .ctx("IAudioClient::SetEventHandle(keepalive)")?;
        // SAFETY: live, initialized client; GetService returns a new
        // reference-counted interface.
        let render: IAudioRenderClient = unsafe { shared.client.GetService() }
            .ctx("IAudioClient::GetService(IAudioRenderClient, keepalive)")?;
        // SAFETY: live, initialized client.
        let buffer_frames = unsafe { shared.client.GetBufferSize() }
            .ctx("IAudioClient::GetBufferSize(keepalive)")?;
        prefill_silence(&render, buffer_frames)?;
        let rate = shared.format.raw().rate;
        let params = LoopParams {
            buffer_frames,
            timeout_ms: wait_timeout_ms(shared.period_frames, rate),
        };
        Ok(KeepaliveInit {
            render,
            shared,
            buffer_frames,
            rate,
            params,
        })
    }
}

impl PeriodOpener for KeepaliveOpener<'_> {
    type Stream = KeepaliveInit;

    fn open_chain(&mut self) -> Result<KeepaliveInit, AudioError> {
        let shared = init_shared_event(self.device, 0, &accept_any)?;
        self.finish(shared)
    }

    fn open_default(&mut self, refused: &Refused) -> Result<KeepaliveInit, AudioError> {
        let shared = init_default_period(
            self.device,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            &accept_any,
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

    fn period(&self, s: &KeepaliveInit) -> StreamPeriod {
        StreamPeriod {
            period_frames: s.shared.period_frames,
            default_frames: s.shared.default_frames,
            minimum: matches!(s.shared.path, InitPath::Minimum { .. }),
            rate: s.rate,
        }
    }

    fn measure(&mut self, s: &mut KeepaliveInit) -> Result<Consumption, AudioError> {
        let mut device = KeepaliveDevice {
            client: &s.shared.client,
            render: &s.render,
            event: self.event,
        };
        check_consumption(&s.shared.client, self.event, &mut device, s.params, || {
            prefill_silence(&s.render, s.buffer_frames)
        })
    }
}

/// Opens the keepalive on endpoint `id` (friendly name `name`, for the
/// error) on the calling thread, which must have COM initialized and
/// becomes the keepalive thread (MMCSS is registered on it first, so the
/// consumption check wakes as the loop will).
fn open_keepalive(id: &str, name: &str) -> Result<(KeepaliveStream, KeepaliveInfo), AudioError> {
    let (mmcss, mmcss_result) = Mmcss::pro_audio();
    let en = device_enumerator()?;
    let device = endpoint_by_id(&en, id)?;
    // Declared before every stream, so it outlives them (see
    // `KeepaliveOpener::finish`).
    let event = Event::new()?;
    let mut opener = KeepaliveOpener {
        device: &device,
        event: &event,
    };
    let (s, refused) = open_checked(&mut opener, name)?;
    let KeepaliveInit {
        render,
        shared,
        buffer_frames,
        rate: _,
        params,
    } = s;
    let info = KeepaliveInfo {
        period_frames: shared.period_frames,
        buffer_frames,
        init: shared.path.to_string(),
        mmcss: mmcss_result.map_err(|e| AudioError::from(e).to_string()),
        refused_period: refused.map(|r| RefusedPeriod {
            period_frames: r.period_frames,
            minimum: r.minimum,
            consumed_fps: r.consumed_fps,
        }),
    };
    Ok((
        KeepaliveStream {
            render,
            shared,
            event,
            _mmcss: mmcss,
            params,
        },
        info,
    ))
}

/// Open, start, report, keep the buffer full of silence until `stop`.
/// Returns with every COM object released.
fn keepalive_serve(
    id: &str,
    name: &str,
    ready: &SyncSender<Result<KeepaliveInfo, AudioError>>,
    stop: &AtomicBool,
    fault: &AtomicBool,
) -> Result<(), OsError> {
    let (stream, info) = match open_keepalive(id, name) {
        Ok(x) => x,
        Err(e) => {
            let _ = ready.send(Err(e));
            return Ok(());
        }
    };
    // SAFETY: live, initialized, prefilled client; Start has no pointer
    // arguments.
    if let Err(e) = unsafe { stream.shared.client.Start() }.ctx("IAudioClient::Start(keepalive)") {
        let _ = ready.send(Err(e.into()));
        return Ok(());
    }
    let result = if ready.send(Ok(info)).is_ok() {
        let mut device = KeepaliveDevice {
            client: &stream.shared.client,
            render: &stream.render,
            event: &stream.event,
        };
        let mut nothing = |_: &mut [f32], _: &BlockInfo| {};
        run_render_loop(
            &mut device,
            stream.params,
            stop,
            fault,
            monotonic_ns,
            &mut nothing,
        )
    } else {
        // The capture thread gave up waiting and is gone.
        Ok(())
    };
    // SAFETY: live client; Stop has no pointer arguments and is valid on a
    // running or stopped stream.
    let stopped = unsafe { stream.shared.client.Stop() }.ctx("IAudioClient::Stop(keepalive)");
    drop(stream);
    result.and(stopped.map(|_| ()))
}

/// The keepalive side of the render loop: every free frame is released as
/// silence (`AUDCLNT_BUFFERFLAGS_SILENT`); the fill closure is never called
/// and no sample is written.
struct KeepaliveDevice<'a> {
    client: &'a IAudioClient,
    render: &'a IAudioRenderClient,
    event: &'a Event,
}

impl RenderDevice for KeepaliveDevice<'_> {
    type Error = OsError;

    #[inline]
    fn wait(&mut self, timeout_ms: u32) -> Result<bool, OsError> {
        self.event.wait(timeout_ms)
    }

    #[inline]
    fn padding(&mut self) -> Result<u32, OsError> {
        // SAFETY: live, started client; no pointer arguments.
        unsafe { self.client.GetCurrentPadding() }.ctx("IAudioClient::GetCurrentPadding(keepalive)")
    }

    fn write(&mut self, frames: u32, _fill: &mut dyn FnMut(&mut [f32])) -> Result<(), OsError> {
        let render = self.render;
        // SAFETY: live, started render client; `frames` is at most the free
        // space (buffer − padding) the loop just read. The returned pointer
        // is not used.
        unsafe { render.GetBuffer(frames) }.ctx("IAudioRenderClient::GetBuffer(keepalive)")?;
        // SAFETY: releases exactly the frames obtained above, as silence
        // (the engine ignores their contents).
        unsafe { render.ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) }
            .ctx("IAudioRenderClient::ReleaseBuffer(keepalive)")
    }
}

// ---------------------------------------------------------------------------
// Loopback capture
// ---------------------------------------------------------------------------

/// An open (initialized, not started) loopback stream. Every field lives
/// and dies on the capture thread. Field order is drop order: the capture
/// client and the audio client are released before the event they signal
/// is closed, and MMCSS is reverted last.
struct LoopbackStream {
    capture: IAudioCaptureClient,
    client: IAudioClient,
    _format: MixFormat,
    event: Event,
    _mmcss: Mmcss,
    /// Device channels per frame (the mix format's).
    in_channels: usize,
    conv: Converter,
    timeout_ms: u32,
}

/// An open loopback with its running keepalive. Field order is drop order:
/// the loopback is released before the keepalive stops.
struct Opened {
    stream: LoopbackStream,
    keepalive: Keepalive,
}

/// Opens the loopback for `request` on the calling thread, which must have
/// COM initialized and becomes the capture thread (MMCSS is registered on
/// it). Starts the keepalive first.
fn open_stream(request: &str, fault: &Arc<AtomicBool>) -> Result<(Opened, OpenInfo), AudioError> {
    let en = device_enumerator()?;
    let endpoint = select_endpoint(&en, eRender, request)?;
    // Check the mix format before anything starts.
    let probe: IAudioClient = activate(&endpoint.device, "IMMDevice::Activate(IAudioClient)")?;
    let raw = MixFormat::of(&probe)?.raw();
    drop(probe);
    let (format, downmix) =
        classify_capture_format(&raw).map_err(|e| AudioError::UnsupportedFormat(e.to_string()))?;
    // The keepalive runs before the loopback is initialized, so the engine
    // period read below is the one the loopback will see. Declared before
    // the loopback client: the error paths below release the client first.
    let (keepalive, keepalive_info) = Keepalive::start(&endpoint.id, &endpoint.name, fault)?;
    let event = Event::new()?;
    let client: IAudioClient = activate(&endpoint.device, "IMMDevice::Activate(IAudioClient)")?;
    let mix = MixFormat::of(&client)?;
    if mix.raw() != raw {
        return Err(AudioError::UnsupportedFormat(format!(
            "the loopback mix format changed while opening (was {raw}, now {})",
            mix.raw()
        )));
    }
    // SAFETY: live, uninitialized client; shared mode (periodicity must be
    // 0); `mix` is a valid WAVEFORMATEX that outlives the call; no session
    // GUID.
    unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            LOOPBACK_BUFFER_HNS,
            0,
            mix.as_ptr(),
            None,
        )
    }
    .ctx("IAudioClient::Initialize(AUDCLNT_STREAMFLAGS_LOOPBACK | EVENTCALLBACK)")?;
    // SAFETY: live, initialized event-driven client; the handle stays
    // valid until the client is released: `event` is declared before
    // `client` (error paths drop `client` first) and LoopbackStream drops
    // `client` before `event`.
    unsafe { client.SetEventHandle(event.handle()) }
        .ctx("IAudioClient::SetEventHandle(loopback)")?;
    // SAFETY: live, initialized client; GetService returns a new
    // reference-counted interface.
    let capture: IAudioCaptureClient =
        unsafe { client.GetService() }.ctx("IAudioClient::GetService(IAudioCaptureClient)")?;
    // SAFETY: live, initialized client.
    let buffer_frames =
        unsafe { client.GetBufferSize() }.ctx("IAudioClient::GetBufferSize(loopback)")?;
    let period_frames = engine_period(&client, raw.rate)?;
    let (mmcss, mmcss_result) = Mmcss::pro_audio();
    let in_channels = usize::from(raw.channels);
    let info = OpenInfo {
        name: endpoint.name,
        id: endpoint.id,
        is_default: endpoint.is_default,
        format,
        mix_format: raw.to_string(),
        downmix: raw.channels > 2,
        period_frames,
        buffer_frames,
        mmcss: mmcss_result.map_err(|e| AudioError::from(e).to_string()),
        keepalive: keepalive_info,
    };
    let stream = LoopbackStream {
        capture,
        client,
        _format: mix,
        event,
        _mmcss: mmcss,
        in_channels,
        conv: Converter::new(downmix, buffer_frames),
        timeout_ms: wait_timeout_ms(period_frames, raw.rate),
    };
    Ok((Opened { stream, keepalive }, info))
}

/// The engine's current shared-mode period (`IAudioClient3`), or the
/// default device period where `IAudioClient3` is unavailable.
fn engine_period(client: &IAudioClient, rate: u32) -> Result<u32, OsError> {
    if let Ok(c3) = client.cast::<IAudioClient3>() {
        return current_engine_period(&c3);
    }
    let mut default_hns = 0i64;
    // SAFETY: live client; the out pointer is a live, writable local.
    unsafe { client.GetDevicePeriod(Some(&raw mut default_hns), None) }
        .ctx("IAudioClient::GetDevicePeriod(loopback)")?;
    Ok(hns_to_frames(default_hns, rate))
}

/// The capture thread's body. See the module docs.
fn capture_thread(
    request: &str,
    opened: &SyncSender<Result<OpenInfo, AudioError>>,
    commands: &Receiver<Command>,
    shared: &Shared,
) -> Exit {
    let _abort = AbortOnPanic;
    let com = match ComApartment::init_mta() {
        Ok(c) => c,
        Err(e) => {
            let _ = opened.send(Err(e.into()));
            return Exit::idle(Ok(()));
        }
    };
    let exit = serve(request, opened, commands, shared);
    // Every interface was released inside `serve`.
    drop(com);
    exit
}

/// Open, wait for start, capture, stop the loopback, stop the keepalive.
/// Returns with every COM object released and the keepalive joined.
fn serve(
    request: &str,
    opened: &SyncSender<Result<OpenInfo, AudioError>>,
    commands: &Receiver<Command>,
    shared: &Shared,
) -> Exit {
    let (
        Opened {
            mut stream,
            mut keepalive,
        },
        info,
    ) = match open_stream(request, &shared.fault) {
        Ok(x) => x,
        Err(e) => {
            let _ = opened.send(Err(e));
            return Exit::idle(Ok(()));
        }
    };
    if opened.send(Ok(info)).is_err() {
        // `open` timed out and is gone.
        drop(stream);
        return Exit::idle(keepalive.finish());
    }
    let Ok(Command::Start {
        mut callback,
        reply,
    }) = commands.recv()
    else {
        // Closed without a start.
        drop(stream);
        return Exit::idle(keepalive.finish());
    };
    // SAFETY: live, initialized client; Start has no pointer arguments.
    if let Err(e) = unsafe { stream.client.Start() }.ctx("IAudioClient::Start(loopback)") {
        // `start` is waiting on the reply, so the callback goes back to its
        // thread.
        let _ = reply.send(Err((callback, e.into())));
        drop(stream);
        return Exit::idle(keepalive.finish());
    }
    let _ = reply.send(Ok(()));
    let mut device = LoopbackDevice {
        capture: &stream.capture,
        event: &stream.event,
        in_channels: stream.in_channels,
    };
    let result = run_capture_loop(
        &mut device,
        stream.timeout_ms,
        &shared.stop,
        &shared.fault,
        &shared.discontinuities,
        monotonic_ns,
        &mut stream.conv,
        &mut *callback,
    );
    // SAFETY: live client; Stop has no pointer arguments and is valid on a
    // running or stopped stream.
    let stopped = unsafe { stream.client.Stop() }.ctx("IAudioClient::Stop(loopback)");
    // Capture first, then the keepalive.
    drop(stream);
    let keepalive_result = keepalive.finish();
    Exit {
        callback: Some(callback),
        result: result.and(stopped.map(|_| ())).and(keepalive_result),
    }
}

/// The WASAPI side of the capture loop.
struct LoopbackDevice<'a> {
    capture: &'a IAudioCaptureClient,
    event: &'a Event,
    in_channels: usize,
}

impl CaptureDevice for LoopbackDevice<'_> {
    type Error = OsError;

    #[inline]
    fn wait(&mut self, timeout_ms: u32) -> Result<bool, OsError> {
        self.event.wait(timeout_ms)
    }

    #[inline]
    fn next_packet_frames(&mut self) -> Result<u32, OsError> {
        // SAFETY: live, started capture client; no pointer arguments.
        unsafe { self.capture.GetNextPacketSize() }.ctx("IAudioCaptureClient::GetNextPacketSize")
    }

    fn read(&mut self, f: &mut dyn FnMut(Packet<'_>)) -> Result<(), OsError> {
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        // SAFETY: live, started capture client; the three out pointers are
        // live, writable locals; the device and QPC positions are not
        // requested. The buffer is released below before the next
        // GetBuffer.
        unsafe {
            self.capture
                .GetBuffer(&raw mut data, &raw mut frames, &raw mut flags, None, None)
        }
        .ctx("IAudioCaptureClient::GetBuffer")?;
        if frames == 0 {
            // AUDCLNT_S_BUFFER_EMPTY: nothing to read and nothing to
            // release.
            return Ok(());
        }
        let discontinuity = flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
            // Delivered as zeros; the data pointer is not read.
            f(Packet {
                frames,
                discontinuity,
                data: None,
            });
        } else {
            let samples = (frames as usize).checked_mul(self.in_channels);
            let p = data.cast::<f32>().cast_const();
            let Some(samples) = samples.filter(|_| !p.is_null() && p.is_aligned()) else {
                // SAFETY: releases exactly the frames obtained above (none
                // read), so the stream stays consistent before the error.
                let _ = unsafe { self.capture.ReleaseBuffer(frames) };
                return Err(OsError {
                    call: "IAudioCaptureClient::GetBuffer (null or misaligned buffer)",
                    code: E_POINTER.0,
                });
            };
            // SAFETY: GetBuffer succeeded for `frames` frames, so `p` points
            // to frames × nBlockAlign readable bytes that stay valid and
            // unchanged until ReleaseBuffer. The mix format was checked at
            // open: 32-bit float with nBlockAlign = 4 × channels, so that is
            // exactly `samples` f32 values, every bit pattern of which is a
            // valid f32. `p` is non-null and f32-aligned (checked above).
            // The slice is shared (read-only) and is not used after `f`
            // returns, before ReleaseBuffer.
            let block = unsafe { std::slice::from_raw_parts(p, samples) };
            f(Packet {
                frames,
                discontinuity,
                data: Some(block),
            });
        }
        // SAFETY: releases exactly the frames obtained above, all read.
        unsafe { self.capture.ReleaseBuffer(frames) }.ctx("IAudioCaptureClient::ReleaseBuffer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wasapi_core::capture_wake;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::sync::Mutex;
    use std::time::Instant;

    /// A name no endpoint has.
    const NO_SUCH_DEVICE: &str = "lanmixer-test-no-such-endpoint-6d1f0c";

    /// Story 36d3c4: a `DeviceRate` from the keepalive's consumption check
    /// stays `DeviceRate` through the capture open, with the keepalive
    /// prefix and the original text; any other error becomes the `Io`
    /// error it was before.
    #[test]
    fn keepalive_open_error_keeps_device_rate() {
        let prefix = "the silent keepalive render stream (SPEC §6.2) failed to open: ";
        let original = "render endpoint \"Speakers (X)\" consumes audio more than 10 % faster";
        let e = keepalive_open_error(AudioError::DeviceRate(original.to_owned()));
        let AudioError::DeviceRate(text) = &e else {
            panic!("expected DeviceRate, got {e:?}");
        };
        assert_eq!(text, &format!("{prefix}{original}"));

        let os = AudioError::from(OsError {
            call: "IAudioClient3::InitializeSharedAudioStream",
            code: windows::Win32::Foundation::E_UNEXPECTED.0,
        });
        let os_text = os.to_string();
        let e = keepalive_open_error(os);
        let AudioError::Io(io) = &e else {
            panic!("expected Io, got {e:?}");
        };
        assert_eq!(io.kind(), std::io::ErrorKind::Other);
        assert_eq!(io.to_string(), format!("{prefix}{os_text}"));
    }

    /// Runs in CI (no audio endpoints, maybe no audio service): an unknown
    /// name is an error, promptly, with no hang and no panic. On a machine
    /// with endpoints only the read-only enumeration runs (the keepalive is
    /// never opened).
    #[test]
    fn open_unknown_device_fails_promptly() {
        let t = Instant::now();
        let e = WasapiCapture::open(NO_SUCH_DEVICE).unwrap_err();
        let elapsed = t.elapsed();
        assert!(elapsed < OPEN_TIMEOUT, "took {elapsed:?}");
        let text = e.to_string();
        eprintln!("open({NO_SUCH_DEVICE:?}) after {elapsed:?}: {text}");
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

    // ---- hardware tests (hw:win-a, hw:win-c): run by hand, never in CI ----
    //
    //   cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw_loopback
    //
    // They capture the default render endpoint (or LANMIXER_HW_LOOPBACK, a
    // unique part of an endpoint's friendly name). They do not depend on
    // silence, play nothing (the keepalive renders silence only) and change
    // no device setting.

    /// One hardware test at a time (one device, timing checks).
    static HW: Mutex<()> = Mutex::new(());

    fn loopback_name() -> String {
        std::env::var("LANMIXER_HW_LOOPBACK").unwrap_or_else(|_| "default".to_owned())
    }

    const SECONDS: usize = 20;

    /// What the callback saw, without allocating or locking.
    struct Seen {
        calls: AtomicU64,
        /// Callbacks whose block is exactly one period.
        period_sized: AtomicU64,
        frames: AtomicU64,
        first_ns: AtomicU64,
        last_ns: AtomicU64,
        max_gap_ns: AtomicU64,
        backwards: AtomicBool,
        bad_lengths: AtomicU64,
        /// Callbacks per second since the first.
        per_second: [AtomicU64; SECONDS + 2],
    }

    impl Seen {
        fn new() -> Self {
            Self {
                calls: AtomicU64::new(0),
                period_sized: AtomicU64::new(0),
                frames: AtomicU64::new(0),
                first_ns: AtomicU64::new(0),
                last_ns: AtomicU64::new(0),
                max_gap_ns: AtomicU64::new(0),
                backwards: AtomicBool::new(false),
                bad_lengths: AtomicU64::new(0),
                per_second: std::array::from_fn(|_| AtomicU64::new(0)),
            }
        }
    }

    /// Opens the loopback, captures for 20 s, checks that packets keep
    /// arriving every second (no stall, whether or not anything plays),
    /// that blocks are one period long, stops, and opens it once more.
    #[test]
    #[ignore = "hw:win-a/hw:win-c: needs a render endpoint; captures 20 s"]
    fn wasapi_hw_loopback_keeps_delivering_and_reopens() {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let device = loopback_name();
        let mut s = WasapiCapture::open(&device).expect("open");
        let info = s.open_info().clone();
        eprintln!("opened: {info:#?}");
        assert!(info.period_frames > 0);
        assert!(info.buffer_frames >= info.period_frames);
        assert!(matches!(info.format.channels, 1 | 2));
        let ch = usize::from(info.format.channels);
        let period = u64::from(info.period_frames);
        let seen = Arc::new(Seen::new());
        let sn = Arc::clone(&seen);
        s.start(Box::new(move |block: &[f32], b: &BlockInfo| {
            if block.is_empty() || !block.len().is_multiple_of(ch) {
                sn.bad_lengths.fetch_add(1, Ordering::Relaxed);
            }
            let frames = (block.len() / ch) as u64;
            if frames == period {
                sn.period_sized.fetch_add(1, Ordering::Relaxed);
            }
            let t = b.timestamp_ns;
            if sn.calls.fetch_add(1, Ordering::Relaxed) == 0 {
                sn.first_ns.store(t, Ordering::Relaxed);
            } else {
                let last = sn.last_ns.load(Ordering::Relaxed);
                if t < last {
                    sn.backwards.store(true, Ordering::Relaxed);
                } else {
                    sn.max_gap_ns.fetch_max(t - last, Ordering::Relaxed);
                }
            }
            sn.last_ns.store(t, Ordering::Relaxed);
            let sec = (t - sn.first_ns.load(Ordering::Relaxed)) / 1_000_000_000;
            if let Some(c) = sn.per_second.get(sec as usize) {
                c.fetch_add(1, Ordering::Relaxed);
            }
            sn.frames.fetch_add(frames, Ordering::Relaxed);
        }))
        .expect("start");
        std::thread::sleep(Duration::from_secs(SECONDS as u64));
        assert!(!s.is_faulted(), "faulted while capturing");
        let t = Instant::now();
        s.stop().expect("stop");
        let stop_took = t.elapsed();
        let calls = seen.calls.load(Ordering::Relaxed);
        let frames = seen.frames.load(Ordering::Relaxed);
        let period_sized = seen.period_sized.load(Ordering::Relaxed);
        let per_second: Vec<u64> = seen
            .per_second
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .collect();
        let max_gap_ms = seen.max_gap_ns.load(Ordering::Relaxed) as f64 / 1e6;
        let rate = f64::from(info.format.sample_rate);
        eprintln!(
            "calls {calls}, frames {frames} ({:.3} s), period-sized {period_sized}, \
             max gap {max_gap_ms:.3} ms, discontinuities {}, stop {stop_took:?}, \
             per second {per_second:?}",
            frames as f64 / rate,
            s.discontinuities()
        );
        assert!(
            !seen.backwards.load(Ordering::Relaxed),
            "timestamps went backwards"
        );
        assert_eq!(seen.bad_lengths.load(Ordering::Relaxed), 0);
        // No stall: every whole second of the run delivered packets.
        for (i, c) in per_second.iter().take(SECONDS - 1).enumerate() {
            assert!(*c > 0, "no packet in second {i}: {per_second:?}");
        }
        assert!(max_gap_ms < 500.0, "a {max_gap_ms} ms gap");
        // About real time.
        let expected = SECONDS as f64 * rate;
        assert!(
            (frames as f64 / expected - 1.0).abs() < 0.05,
            "{frames} frames in {SECONDS} s at {rate} Hz"
        );
        // period_frames is the packet size.
        assert!(
            period_sized as f64 >= 0.9 * calls as f64,
            "{period_sized} of {calls} blocks are {period} frames"
        );
        assert!(s.discontinuities() >= 1, "the first packet is flagged");
        assert!(
            stop_took < Duration::from_secs(1),
            "stop took {stop_took:?}"
        );
        s.stop().expect("second stop is a no-op");
        drop(s);
        let again = WasapiCapture::open(&device).expect("second open");
        assert_eq!(again.open_info().id, info.id);
    }

    /// Opens, never starts, drops: the keepalive starts and stops cleanly.
    #[test]
    #[ignore = "hw:win-a/hw:win-c: needs a render endpoint"]
    fn wasapi_hw_loopback_open_and_drop_without_start() {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let t = Instant::now();
        let s = WasapiCapture::open(&loopback_name()).expect("open");
        eprintln!("opened in {:?}", t.elapsed());
        let t = Instant::now();
        drop(s);
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }

    /// The per-wake path on the real device, driven on the test thread, is
    /// allocation-free.
    #[test]
    #[ignore = "hw:win-a/hw:win-c: needs a render endpoint"]
    fn wasapi_hw_loopback_per_wake_path_does_not_allocate() {
        let _one = HW.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let com = ComApartment::init_mta().expect("COM");
        let fault = Arc::new(AtomicBool::new(false));
        let (mut opened, info) = open_stream(&loopback_name(), &fault).expect("open");
        eprintln!("opened: {info:#?}");
        let stream = &mut opened.stream;
        // SAFETY: live, initialized client on this thread.
        unsafe { stream.client.Start() }.expect("Start");
        let mut device = LoopbackDevice {
            capture: &stream.capture,
            event: &stream.event,
            in_channels: stream.in_channels,
        };
        let disc = AtomicU64::new(0);
        let mut last = 0u64;
        let mut backwards = false;
        let mut blocks = 0u64;
        let mut cb = |block: &[f32], b: &BlockInfo| {
            assert!(!block.is_empty());
            backwards |= b.timestamp_ns < last;
            last = b.timestamp_ns;
            blocks += 1;
        };
        let mut now = monotonic_ns;
        let timeout = stream.timeout_ms;
        // Warm-up outside the check (first wakes after Start).
        for _ in 0..20 {
            capture_wake(
                &mut device,
                timeout,
                &mut now,
                &mut stream.conv,
                &disc,
                &mut cb,
            )
            .expect("wake");
        }
        let mut frames = 0u64;
        for _ in 0..300 {
            let w = assert_no_alloc(|| {
                capture_wake(
                    &mut device,
                    timeout,
                    &mut now,
                    &mut stream.conv,
                    &disc,
                    &mut cb,
                )
            })
            .expect("wake");
            frames += w.frames;
        }
        // SAFETY: live client.
        unsafe { stream.client.Stop() }.expect("Stop");
        drop(opened);
        drop(com);
        assert!(!backwards);
        assert!(frames > 0);
        assert!(!fault.load(Ordering::Acquire), "keepalive faulted");
        eprintln!("{frames} frames in {blocks} blocks over 300 wakes");
    }
}
