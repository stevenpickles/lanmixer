//! The server runtime (story 0a9415): sockets, threads and timers around
//! the session manager, ingest and the render host.
//!
//! # Threads (Gate 1 decision 1)
//!
//! | Thread | Owns | Period |
//! | :--- | :--- | :--- |
//! | host (the caller of [`Server::run`]; `main` in the CLI) | [`RenderHost`]: open, 10 ms service passes and the 1 s reopen attempts (begun and polled, never waited for) while no device is open, device loss, shutdown | 10 ms |
//! | `lanmixer-control` | the TCP listener and connections, [`SessionManager`] over [`MixerState`], the slot polls, the 1 Hz telemetry summary | 5 ms tick |
//! | `lanmixer-net` | the UDP socket, every slot's ingest, arrival clock and ingest telemetry publisher, the global drop counters; elevated priority (`lanmixer_audio::thread_priority`, Windows: MMCSS "Pro Audio") | blocking receive; poll pass at most every 5 ms |
//! | `lanmixer-wake` | the socket that wakes the network thread's receive ([`net::Waker`]) | 5 ms |
//! | WAV driver (inside `WavSink`) | the render callback (`Mixer::process`) | `block_frames` |
//! | `lanmixer-wasapi-render` (inside `WasapiPlayback`, Windows) | all COM work and the render callback (`Mixer::process`), MMCSS "Pro Audio" | the device period |
//!
//! Only `lanmixer-net` is elevated besides the WASAPI render thread; the
//! wake, control and host threads run at normal priority (Gate 1 decision
//! D6 of story 1655a2). The network thread elevates itself before its loop
//! and hands the outcome to the host, which [`Server::bind`] waits for (at
//! most [`PRIORITY_REPORT_WAIT`]) and logs on the `server listening` line
//! as `net_priority=ok|unsupported|failed` (a failure also as one `warn`,
//! never fatal); [`RuntimeStats::net_priority`] keeps it.
//!
//! Logging (`tracing`) happens on the host and control threads only, never
//! on the network thread or in the render callback. A panic on a runtime
//! thread aborts the process (decision 10).
//!
//! # Output device
//!
//! `output_backend = "wav"` opens the WAV sink (`server.wav.path`);
//! `"wasapi"` (Windows only) opens `server.output_device` with
//! `lanmixer_audio::win_playback::WasapiPlayback` and
//! logs what it opened (device, format, period, buffer, MMCSS). A device
//! error ends that stream's render loop and sets its fault flag
//! ([`AudioPlayback::is_faulted`]); the host loop polls it every tick
//! like a [`ServerHandle::report_device_lost`] request: the device is
//! closed (the stream's error is logged), the no-device service loop
//! runs, and the device is reopened (SPEC §6.1, stories 9e27ae and
//! 06af49).
//!
//! A reopen does not pause the service loop (06af49): the device factory
//! only begins an open (for WASAPI, `WasapiPlayback::begin_open` spawns
//! the backend thread), and the host polls it once per tick without
//! blocking. At most one attempt is pending; the next one begins when none
//! is pending and [`REOPEN_PERIOD`] (1 s) has passed since the previous one
//! began; the first begins 1 s after the loss. A WASAPI attempt resolves
//! within its 10 s open timeout. At stop, a pending attempt is dropped
//! without waiting (its thread releases what it opened). Only the startup
//! open waits for the result.
//!
//! A failed reopen is logged when its message differs from the previous
//! attempt's, else at most once per [`REOPEN_LOG_INTERVAL`] (60 s), with the
//! number of attempts since the last line; "output device reopened" gives
//! the failed attempts and how long the device was away.
//!
//! # Startup ([`Server::bind`])
//!
//! `monotonic_ns()` is primed first (decision 5). Then the slot table is
//! built and split, the TCP listener and the UDP socket are bound to
//! `network.bind_ip` only (`socket2`; `SO_RCVBUF` 1 MiB requested on the
//! UDP socket; both marked DSCP EF before `bind` when `network.dscp_ef`,
//! see [`crate::dscp`], and so is every accepted stream), the output
//! device is opened, the burst memory's state file is loaded (when one is
//! used, see [`Server::bind`]; a missing or bad file is never an error,
//! [`burst_state`]), and the control and network
//! threads start. Any failure is a [`StartError`] naming the config key
//! (exit code 1 in the CLI).
//!
//! # Wake check
//!
//! Once, at the first host tick at least [`WAKE_CHECK_AFTER`] (100 ms)
//! after [`Server::run`] began, the host checks that the network thread's
//! receive has returned at least once ([`NetStats::passes`] at least 2: the
//! first pass is entered before its first receive). If not, wakes are not
//! arriving ([`net::Waker`]), so the thread runs only on traffic: stall
//! checks and slot commands wait for datagrams. The host then warns once,
//! with the wake send failures as a field, and latches
//! [`RuntimeStats::wake_check_failed`]. Wake send failures alone do not
//! warn (they are logged at shutdown). Nothing of this runs on the network
//! thread.
//!
//! # Shutdown (decision 9)
//!
//! [`StopSignal::stop`] (Ctrl-C in the CLI, or [`ServerHandle::shutdown`])
//! sets the stop flag. The control thread sends `goodbye shutdown` to every
//! connection, releases every slot and polls the releases for up to 200 ms
//! while the render thread still runs; the host joins it, then stops and
//! joins the network thread and its wake thread, then calls
//! [`RenderHost::device_lost`] (whose error is the WAV finalize error,
//! logged and returned) and [`RenderHost::shutdown`]. Render stops last.
//!
//! The host thread times each phase with `Instant` (story 495628): the
//! control join, the network stop ([`net::NetStop`]: the wait for the
//! network thread, whether it was joined or left behind, whether
//! [`net::run`] had returned when the wait ended, the loop passes at the
//! stop request and at the end of the wait, and the wakes sent and the wake
//! send failures in that time), the wake thread join, the device stop
//! ([`RenderHost::device_lost`]), the render host shutdown, and the total
//! from the moment the host loop saw the stop. For the `wav` output backend,
//! when this shutdown stopped an open device (not one already away), the
//! device stop's own record follows (story 11a734,
//! [`ShutdownTimings::device_stop_detail`]): the WAV sink's
//! [`StopDelays`], read by the configured path with
//! [`wav_sink_stop_delays`] right after the device stop: the driver
//! thread's join, its exit and last block, the device lock, and the
//! finalize's flush, `sync_all` and close. The network thread's only
//! part is one atomic store right after [`net::run`] returns
//! ([`NetStats::run_returned`]); it allocates, locks and logs nothing for
//! it. The record ([`ShutdownTimings`]) is kept for
//! [`ServerHandle::shutdown_with_timings`], and its times are fields of
//! the `server stopped` line (`info`). It changes no wait: the bounds are
//! still [`net::JOIN_LIMIT`] and the control thread's
//! [`control::SHUTDOWN_WAIT`].

pub mod control;
pub mod net;

use std::fmt;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lanmixer_audio::mock::{Pacing, StopDelays, WavSink, WavSinkParams, wav_sink_stop_delays};
use lanmixer_audio::thread_priority::{self, Priority};
use lanmixer_audio::{AudioError, AudioPlayback, monotonic_ns};
use lanmixer_dsp::slot::SlotTable;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use tracing::{error, info, warn};

use self::control::{Control, RuntimeEnv};
use self::net::{NetIngest, NetStats, NetStop, Waker};
use super::burst_memory::BurstMemory;
use super::burst_state::{self, LoadOutcome, Saver};
use super::mixer_state::MixerState;
use super::render_host::RenderHost;
use super::session::{CaptureHints, SessionConfig, SessionManager};
use super::telemetry::TelemetrySample;
use crate::config::{Config, LookupEnv, OutputBackend, ServerConfig, StateDir, default_state_dir};
use crate::dscp::{self, Dscp};
use crate::reopen_log::ReopenLog;

/// Host tick: a service pass while no device is open.
pub const HOST_TICK: Duration = Duration::from_millis(10);
/// Reopen period while no device is open (SPEC §6.1): the least time
/// between the begin of two attempts.
pub const REOPEN_PERIOD: Duration = Duration::from_secs(1);
pub use crate::reopen_log::REOPEN_LOG_INTERVAL;
/// When the start-up wake check runs: at the first host tick at least this
/// long after [`Server::run`] began (module docs, "Wake check").
pub const WAKE_CHECK_AFTER: Duration = Duration::from_millis(100);
/// Requested UDP receive buffer (SPEC §4.D).
pub const UDP_RCVBUF: usize = 1 << 20;
/// How long [`Server::bind`] waits for the network thread's priority
/// outcome. The thread reports before its loop, so this bound only matters
/// if it never starts.
pub const PRIORITY_REPORT_WAIT: Duration = Duration::from_secs(2);
/// TCP listen backlog.
const LISTEN_BACKLOG: i32 = 16;

/// Why the server did not start. Each message names the config key.
#[derive(Debug)]
#[non_exhaustive]
pub enum StartError {
    /// The config has no `[server]` table (not the server role).
    NotServer,
    /// A socket could not be created or bound.
    Bind {
        /// Config key (`network.control_port`, `network.audio_port`, or
        /// `network.bind_ip` for the wake socket).
        key: &'static str,
        /// The address.
        addr: SocketAddrV4,
        /// The OS error.
        source: std::io::Error,
    },
    /// The output device could not be opened.
    Device {
        /// Config key (`server.wav.path`, `server.output_device` or
        /// `server.output_backend`).
        key: &'static str,
        /// What failed.
        message: String,
    },
    /// A runtime thread could not be spawned.
    Spawn(std::io::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotServer => f.write_str("role: the config is not a server config"),
            Self::Bind { key, addr, source } => {
                write!(f, "{key}: cannot bind {addr}: {source}")
            }
            Self::Device { key, message } => write!(f, "{key}: {message}"),
            Self::Spawn(e) => write!(f, "cannot start a runtime thread: {e}"),
        }
    }
}

impl std::error::Error for StartError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Bind { source, .. } => Some(source),
            Self::Spawn(e) => Some(e),
            _ => None,
        }
    }
}

/// An error at shutdown: the output device's stop (for the WAV sink, the
/// finalize of the file) failed.
#[derive(Debug)]
pub struct RunError {
    /// Config key of the device (`server.wav.path` or
    /// `server.output_device`).
    pub key: &'static str,
    /// The device error.
    pub source: AudioError,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: output device stop failed: {}",
            self.key, self.source
        )
    }
}

impl std::error::Error for RunError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Requests a stop; cheap to clone and safe to call from a signal handler
/// thread.
#[derive(Debug, Clone, Default)]
pub struct StopSignal(Arc<AtomicBool>);

impl StopSignal {
    /// A signal not yet raised.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the server to stop (idempotent).
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// The stop was requested.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Runtime counters, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuntimeStats {
    /// Network loop passes (one receive each).
    pub network_passes: u64,
    /// Network stall poll passes.
    pub network_polls: u64,
    /// Receives that failed with Windows error 997 and may have lost a
    /// datagram ([`NetStats::io_pending`]); logged at shutdown if not 0.
    pub recv_io_pending: u64,
    /// Wakes of the network thread that could not be sent
    /// ([`Waker::send_failures`]); logged at shutdown if not 0.
    pub wake_send_failures: u64,
    /// Host service passes run while no device was open.
    pub service_passes: u64,
    /// Successful device opens (the first one included).
    pub device_opens: u64,
    /// The start-up wake check failed: no receive of the network thread
    /// had returned [`WAKE_CHECK_AFTER`] after [`Server::run`] began
    /// (module docs, "Wake check"). Latched.
    pub wake_check_failed: bool,
    /// The network thread's priority outcome (SPEC §4.D), reported to the
    /// host before its loop starts. `None` if it did not report within
    /// [`PRIORITY_REPORT_WAIT`].
    pub net_priority: Option<Priority>,
}

/// State shared by the runtime threads and the handles.
#[derive(Debug)]
struct Shared {
    stop: StopSignal,
    /// Set by the host after the control thread has finished.
    net_stop: AtomicBool,
    /// Set by the host after the network thread has finished.
    wake_done: AtomicBool,
    /// The open device's rate, 0 while none is open.
    fs_out: Arc<AtomicU32>,
    /// The device-loss request ([`ServerHandle::report_device_lost`]).
    lost: AtomicBool,
    net: NetStats,
    waker: Waker,
    service_passes: AtomicU64,
    device_opens: AtomicU64,
    wake_check_failed: AtomicBool,
    /// The network thread's priority outcome, set once by the host.
    net_priority: OnceLock<Priority>,
    telemetry: Arc<Mutex<Option<TelemetrySample>>>,
    control_addr: SocketAddrV4,
    audio_addr: SocketAddrV4,
    /// What loading the burst memory's state file found.
    burst_load: LoadOutcome,
    /// The shutdown phase record, set once by the host at the end of
    /// [`Server::run`].
    shutdown: OnceLock<ShutdownTimings>,
}

impl Shared {
    fn stats(&self) -> RuntimeStats {
        RuntimeStats {
            network_passes: self.net.passes.load(Ordering::Relaxed),
            network_polls: self.net.polls.load(Ordering::Relaxed),
            recv_io_pending: self.net.io_pending.load(Ordering::Relaxed),
            wake_send_failures: self.waker.send_failures(),
            service_passes: self.service_passes.load(Ordering::Relaxed),
            device_opens: self.device_opens.load(Ordering::Relaxed),
            wake_check_failed: self.wake_check_failed.load(Ordering::Relaxed),
            net_priority: self.net_priority.get().copied(),
        }
    }
}

/// The phase record of one shutdown (module docs, "Shutdown"), measured on
/// the host thread. The phases run one after the other, so their sum is at
/// most [`ShutdownTimings::total`]; the rest is the bookkeeping between
/// them (the abandoned reopen, the counters' warnings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShutdownTimings {
    /// The join of the control thread (its stop sequence: `goodbye`, the
    /// slot releases polled for up to [`control::SHUTDOWN_WAIT`], the burst
    /// memory's save).
    pub control_join: Duration,
    /// The network stop and the wake thread join ([`net::stop_threads`]).
    pub net: NetStop,
    /// [`RenderHost::device_lost`]: the stream's stop (for the WAV sink,
    /// the driver thread's join and the file's finalize).
    pub device_stop: Duration,
    /// The WAV sink's record of that stop, split into the driver join and
    /// the finalize's steps (story 11a734); `Some` for the `wav` output
    /// backend when this shutdown stopped an open device, `None` otherwise
    /// (another backend, or the device was away). Read after [`Self::device_stop`] ended.
    pub device_stop_detail: Option<StopDelays>,
    /// [`RenderHost::shutdown`] and the drop of the `Mixer`.
    pub render_shutdown: Duration,
    /// From the host loop seeing the stop to the end of the render host
    /// shutdown.
    pub total: Duration,
}

impl ShutdownTimings {
    /// The sum of the timed phases (at most [`Self::total`]).
    #[must_use]
    pub fn phases_sum(&self) -> Duration {
        self.control_join
            + self.net.waited
            + self.net.wake_join
            + self.device_stop
            + self.render_shutdown
    }
}

impl fmt::Display for ShutdownTimings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = &self.net;
        write!(
            f,
            "control join {:?}; network stop {:?} ({}, net::run {}, passes {} -> {}, \
             wakes sent {}, wake send failures {}); wake join {:?}; device stop {:?}{}; \
             render shutdown {:?}; total {:?}",
            self.control_join,
            n.waited,
            if n.joined { "joined" } else { "left behind" },
            if n.returned {
                "returned"
            } else {
                "not returned"
            },
            n.passes_before,
            n.passes_after,
            n.wakes_sent,
            n.send_failures,
            n.wake_join,
            self.device_stop,
            DetailText(self.device_stop_detail.as_ref()),
            self.render_shutdown,
            self.total
        )
    }
}

/// The device stop's detail as printed after `device stop {..}`: nothing
/// for `None`.
struct DetailText<'a>(Option<&'a StopDelays>);

impl fmt::Display for DetailText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(d) => write!(f, " ({d})"),
            None => Ok(()),
        }
    }
}

/// The device stop's detail as a log field: `none` for `None`.
struct DetailOrNone<'a>(Option<&'a StopDelays>);

impl fmt::Display for DetailOrNone<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(d) => d.fmt(f),
            None => f.write_str("none"),
        }
    }
}

/// Whether the network thread has been woken: `network_passes` counts loop
/// passes, each entered before its blocking receive, so a second pass means
/// a receive returned.
fn wakes_arrived(network_passes: u64) -> bool {
    network_passes >= 2
}

/// An output device open in progress: each call polls it without
/// blocking and returns `None` while it is pending, else the stopped
/// stream or the error (once; it is not polled again). Dropping it
/// abandons the open without waiting.
type PendingDevice = Box<dyn FnMut() -> Option<Result<Box<dyn AudioPlayback>, String>>>;

/// Begins opening a stopped output stream (module docs, "Output device").
type DeviceFactory = Box<dyn FnMut() -> PendingDevice + Send>;

/// An open that has already finished: it resolves at its first poll.
fn ready(result: Result<Box<dyn AudioPlayback>, String>) -> PendingDevice {
    let mut result = Some(result);
    Box::new(move || result.take())
}

/// Waits for `pending` (the startup open). A WASAPI open resolves within
/// its 10 s timeout, the WAV sink at once.
fn wait_open(mut pending: PendingDevice) -> Result<Box<dyn AudioPlayback>, String> {
    loop {
        if let Some(r) = pending() {
            return r;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A bound server whose host loop has not started yet. [`Server::run`]
/// runs it on the calling thread (the CLI's `main`); [`Server::start`]
/// runs it on a spawned host thread and returns a [`ServerHandle`].
pub struct Server {
    shared: Arc<Shared>,
    /// `None` only after [`Server::run`] shut it down.
    host: Option<RenderHost>,
    factory: DeviceFactory,
    device_key: &'static str,
    /// The WAV sink's path for the `wav` output backend, for the device
    /// stop's record.
    wav_path: Option<PathBuf>,
    control: Option<JoinHandle<()>>,
    net: Option<JoinHandle<()>>,
    wake_timer: Option<JoinHandle<()>>,
}

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Server")
            .field("control_addr", &self.shared.control_addr)
            .field("audio_addr", &self.shared.audio_addr)
            .finish_non_exhaustive()
    }
}

/// A running server (from [`Server::start`]).
#[derive(Debug)]
pub struct ServerHandle {
    shared: Arc<Shared>,
    host: Option<JoinHandle<Result<(), RunError>>>,
}

/// Aborts the process if the thread unwinds (Gate 1 decision 10).
struct AbortOnPanic;

impl Drop for AbortOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("lanmixer: a runtime thread panicked; aborting");
            std::process::abort();
        }
    }
}

fn spawn<T: Send + 'static>(
    name: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, StartError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let _guard = AbortOnPanic;
            f()
        })
        .map_err(StartError::Spawn)
}

/// Binds the control listener; marks it DSCP EF first when `dscp_ef`.
pub(crate) fn bind_tcp(
    addr: SocketAddrV4,
    dscp_ef: bool,
) -> Result<(TcpListener, Dscp), StartError> {
    let err = |source| StartError::Bind {
        key: "network.control_port",
        addr,
        source,
    };
    let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).map_err(err)?;
    // Lets a restarted server rebind while old connections sit in
    // TIME_WAIT. Not on Windows, where it would allow port stealing.
    #[cfg(not(windows))]
    socket.set_reuse_address(true).map_err(err)?;
    let dscp = dscp::mark(&socket, "server TCP listener", dscp_ef);
    socket.bind(&SockAddr::from(addr)).map_err(err)?;
    socket.listen(LISTEN_BACKLOG).map_err(err)?;
    socket.set_nonblocking(true).map_err(err)?;
    Ok((socket.into(), dscp))
}

/// Binds the audio socket; marks it DSCP EF first when `dscp_ef`.
pub(crate) fn bind_udp(addr: SocketAddrV4, dscp_ef: bool) -> Result<(UdpSocket, Dscp), StartError> {
    let err = |source| StartError::Bind {
        key: "network.audio_port",
        addr,
        source,
    };
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(err)?;
    if let Err(e) = socket.set_recv_buffer_size(UDP_RCVBUF) {
        warn!(error = %e, "network.audio_port: SO_RCVBUF of 1 MiB not set");
    }
    match socket.recv_buffer_size() {
        Ok(n) if n < UDP_RCVBUF => warn!(
            granted = n,
            "network.audio_port: SO_RCVBUF is below the requested 1 MiB"
        ),
        Ok(_) => {}
        Err(e) => warn!(error = %e, "network.audio_port: SO_RCVBUF not readable"),
    }
    let dscp = dscp::mark(&socket, "server UDP", dscp_ef);
    socket.bind(&SockAddr::from(addr)).map_err(err)?;
    // No receive timeout (module docs of `net`).
    Ok((socket.into(), dscp))
}

fn local_v4(addr: std::io::Result<SocketAddr>, fallback: SocketAddrV4) -> SocketAddrV4 {
    match addr {
        Ok(SocketAddr::V4(a)) => a,
        _ => fallback,
    }
}

/// The device factory and its config key for `cfg`.
fn device_factory(cfg: &ServerConfig) -> Result<(DeviceFactory, &'static str), StartError> {
    match (cfg.output_backend, &cfg.wav) {
        (OutputBackend::Wav, Some(wav)) => {
            let params = WavSinkParams {
                path: PathBuf::from(&wav.path),
                sample_rate: wav.sample_rate,
                block_frames: wav.block_frames,
            };
            let factory: DeviceFactory = Box::new(move || {
                ready(
                    WavSink::open(params.clone(), &Pacing::WallClock)
                        .map(|s| Box::new(s) as Box<dyn AudioPlayback>)
                        .map_err(|e| format!("cannot open {}: {e}", params.path.display())),
                )
            });
            Ok((factory, "server.wav.path"))
        }
        (OutputBackend::Wav, None) => Err(StartError::Device {
            key: "server.wav",
            message: "missing for output_backend = \"wav\"".to_owned(),
        }),
        (OutputBackend::Wasapi, _) => wasapi_factory(&cfg.output_device),
    }
}

/// The WASAPI device factory (stories 9e27ae, 06af49): begins opening
/// `server.output_device` and logs what it opened.
#[cfg(windows)]
fn wasapi_factory(device: &str) -> Result<(DeviceFactory, &'static str), StartError> {
    use lanmixer_audio::win_playback::WasapiPlayback;
    let device = device.to_owned();
    let factory: DeviceFactory = Box::new(move || {
        let mut pending = match WasapiPlayback::begin_open(&device) {
            Ok(p) => p,
            Err(e) => return ready(Err(e.to_string())),
        };
        Box::new(move || {
            pending
                .poll()
                .map(|r| r.map(log_opened).map_err(|e| e.to_string()))
        })
    });
    Ok((factory, "server.output_device"))
}

/// Logs what a WASAPI open opened.
#[cfg(windows)]
fn log_opened(stream: lanmixer_audio::win_playback::WasapiPlayback) -> Box<dyn AudioPlayback> {
    {
        let i = stream.open_info();
        let mmcss = match &i.mmcss {
            Ok(()) => "ok".to_owned(),
            Err(e) => format!("failed: {e}"),
        };
        info!(
            device = %i.name,
            default = i.is_default,
            fs_out = i.format.sample_rate,
            channels = i.format.channels,
            period_frames = i.period_frames,
            buffer_frames = i.buffer_frames,
            mix_format = %i.mix_format,
            init = %i.init,
            %mmcss,
            "output device opened (WASAPI shared mode)"
        );
    }
    Box::new(stream)
}

/// Config validation refuses `"wasapi"` off Windows; this is the backstop.
#[cfg(not(windows))]
fn wasapi_factory(_device: &str) -> Result<(DeviceFactory, &'static str), StartError> {
    Err(StartError::Device {
        key: "server.output_backend",
        message: "\"wasapi\" is only supported on Windows".to_owned(),
    })
}

impl Server {
    /// Builds the slot table, binds the sockets to `network.bind_ip`, opens
    /// the output device and starts the control and network threads. The
    /// host loop does not run until [`Server::run`].
    ///
    /// The burst memory's state file (SPEC §5.6.5) is read and written only
    /// when `server.state_dir` is an explicit directory: with `"default"`
    /// or `"none"` no file is touched (the per-user default is resolved
    /// only by the CLI, [`run_cli`], which uses
    /// [`Server::bind_with_state_file`]). The same holds for
    /// [`Server::bind_with_stop`] and [`Server::start`].
    ///
    /// # Errors
    ///
    /// [`StartError`], naming the config key.
    pub fn bind(config: &Config) -> Result<Self, StartError> {
        Self::bind_with_stop(config, StopSignal::new())
    }

    /// [`Server::bind`] with a stop signal created by the caller, so a
    /// handler installed before binding (Ctrl-C during startup) still
    /// stops the server: [`Server::run`] then shuts down at once.
    ///
    /// # Errors
    ///
    /// [`StartError`], naming the config key.
    pub fn bind_with_stop(config: &Config, stop: StopSignal) -> Result<Self, StartError> {
        Self::bind_inner(config, stop, None, None)
    }

    /// [`Server::bind_with_stop`] with the burst memory's state file given
    /// resolved: `None` uses no file, whatever `server.state_dir` says. The
    /// file is loaded here, before the control thread starts, and saved by
    /// the control thread (SPEC §5.6.5).
    ///
    /// # Errors
    ///
    /// [`StartError`], naming the config key. A missing or bad state file
    /// is not one.
    pub fn bind_with_state_file(
        config: &Config,
        stop: StopSignal,
        state_file: Option<PathBuf>,
    ) -> Result<Self, StartError> {
        Self::bind_impl(config, stop, None, None, state_file)
    }

    /// [`Server::bind_impl`] with the state file of an explicit
    /// `server.state_dir` only; `factory` replaces the config's device and
    /// `waker` the network thread's waker (test seams).
    fn bind_inner(
        config: &Config,
        stop: StopSignal,
        factory: Option<DeviceFactory>,
        waker: Option<Waker>,
    ) -> Result<Self, StartError> {
        let state_file = config
            .server
            .as_ref()
            .and_then(|s| s.state_dir.explicit_file());
        Self::bind_impl(config, stop, factory, waker, state_file)
    }

    /// The common body.
    fn bind_impl(
        config: &Config,
        stop: StopSignal,
        factory: Option<DeviceFactory>,
        waker: Option<Waker>,
        state_file: Option<PathBuf>,
    ) -> Result<Self, StartError> {
        // Decision 5: the time base starts before any runtime thread.
        let _ = monotonic_ns();
        let cfg = config.server.as_ref().ok_or(StartError::NotServer)?;
        let ip: Ipv4Addr = config.network.bind_ip;

        let (mut control_slots, net_slots, render_slots) =
            SlotTable::new(usize::from(cfg.max_clients))
                .map_err(|e| StartError::Device {
                    key: "server.max_clients",
                    message: e.to_string(),
                })?
                .split();
        let (mut host, readers) = RenderHost::new(render_slots, cfg);
        for (i, r) in readers.into_iter().enumerate() {
            let _ = control_slots.set_meter_reader(i, r);
        }

        let dscp_ef = config.network.dscp_ef;
        let (listener, dscp_tcp) = bind_tcp(SocketAddrV4::new(ip, cfg.control_port), dscp_ef)?;
        let (udp, dscp_udp) = bind_udp(SocketAddrV4::new(ip, cfg.audio_port), dscp_ef)?;
        let control_addr = local_v4(
            listener.local_addr(),
            SocketAddrV4::new(ip, cfg.control_port),
        );
        let audio_addr = local_v4(udp.local_addr(), SocketAddrV4::new(ip, cfg.audio_port));
        let waker = match waker {
            Some(w) => w,
            None => Waker::new(audio_addr).map_err(|source| StartError::Bind {
                key: "network.bind_ip",
                addr: SocketAddrV4::new(ip, 0),
                source,
            })?,
        };

        let (mut factory, device_key) = match factory {
            Some(f) => (f, "server.wav.path"),
            None => device_factory(cfg)?,
        };
        let fs_out = Arc::new(AtomicU32::new(0));
        let stream = wait_open(factory()).map_err(|message| StartError::Device {
            key: device_key,
            message,
        })?;
        let fs = stream.format().sample_rate;
        host.open(stream).map_err(|e| StartError::Device {
            key: device_key,
            message: e.to_string(),
        })?;
        fs_out.store(fs, Ordering::Release);

        // The burst memory's state file: read once, on this thread, before
        // the control thread starts (SPEC §5.6.5). Never a start error.
        let (bursts, burst_load, saver) = match state_file {
            Some(path) => {
                let (memory, outcome) = burst_state::load(&path);
                let saver = Saver::new(path, &memory, &outcome);
                (memory, outcome, Some(saver))
            }
            None => (BurstMemory::new(), LoadOutcome::Disabled, None),
        };

        let shared = Arc::new(Shared {
            stop,
            net_stop: AtomicBool::new(false),
            wake_done: AtomicBool::new(false),
            fs_out: Arc::clone(&fs_out),
            lost: AtomicBool::new(false),
            net: NetStats::default(),
            waker,
            service_passes: AtomicU64::new(0),
            device_opens: AtomicU64::new(1),
            wake_check_failed: AtomicBool::new(false),
            net_priority: OnceLock::new(),
            telemetry: Arc::new(Mutex::new(None)),
            control_addr,
            audio_addr,
            burst_load,
            shutdown: OnceLock::new(),
        });

        let hints = Arc::new(CaptureHints::new());
        let mut session_cfg = SessionConfig::from_server(cfg);
        session_cfg.udp_port = audio_addr.port();
        let mgr = SessionManager::new(
            MixerState::new(control_slots),
            session_cfg,
            RuntimeEnv::new(fs_out),
            Arc::clone(&hints),
        )
        .with_burst_memory(bursts);
        let mut ingest = NetIngest::new(net_slots, hints);

        let mut server = Self {
            shared: Arc::clone(&shared),
            host: Some(host),
            factory,
            device_key,
            wav_path: match (cfg.output_backend, &cfg.wav) {
                (OutputBackend::Wav, Some(wav)) => Some(PathBuf::from(&wav.path)),
                _ => None,
            },
            control: None,
            net: None,
            wake_timer: None,
        };
        let s = Arc::clone(&shared);
        let wake_source = shared.waker.source();
        // On a spawn failure, `server` drops: its threads and the device
        // stop with it.
        let (priority_tx, priority_rx) = std::sync::mpsc::sync_channel(1);
        server.net = Some(spawn("lanmixer-net", move || {
            // Before the loop: elevate, hand the outcome to the host (this
            // thread never logs), hold the guard until `run` returns.
            let (_priority, outcome) = thread_priority::elevate_current_thread();
            let _ = priority_tx.send(outcome);
            drop(priority_tx);
            net::run(&udp, &mut ingest, wake_source, &s.net_stop, &s.net);
            // The shutdown record's "returned" (module docs, "Shutdown").
            s.net.run_returned.store(true, Ordering::Release);
        })?);
        let net_priority = match priority_rx.recv_timeout(PRIORITY_REPORT_WAIT) {
            Ok(p) => {
                let _ = shared.net_priority.set(p);
                if let Priority::Failed(e) = p {
                    warn!(error = %e, "network thread priority not elevated; continuing");
                }
                p.label()
            }
            Err(_) => {
                warn!("the network thread did not report its priority; continuing");
                "failed"
            }
        };
        let s = Arc::clone(&shared);
        server.wake_timer = Some(spawn("lanmixer-wake", move || {
            net::run_wake_timer(&s.waker, &s.wake_done);
        })?);
        let s = Arc::clone(&shared);
        let control = Control::new(listener, mgr, Arc::clone(&shared.telemetry), dscp_ef, saver);
        match spawn("lanmixer-control", move || control.run(&s.stop.0)) {
            Ok(h) => server.control = Some(h),
            Err(e) => {
                let _ = server.join_workers();
                return Err(e);
            }
        }
        info!(
            control = %control_addr,
            audio = %audio_addr,
            fs_out = fs,
            net_priority = %net_priority,
            dscp_ef = %dscp_tcp.and(dscp_udp).label(),
            "server listening"
        );
        if cfg.mdns_enabled {
            // SPEC §3.3: accepted, no effect before M5, one warning.
            warn!("network.mdns_enabled: mDNS is not implemented yet; ignored");
        }
        Ok(server)
    }

    /// [`Server::bind`] and the host loop, both on a spawned
    /// `lanmixer-host` thread (an output stream is not `Send`, so it is
    /// opened on the thread that drives it). Returns once the server is
    /// bound.
    ///
    /// # Errors
    ///
    /// [`StartError`], naming the config key.
    pub fn start(config: &Config) -> Result<ServerHandle, StartError> {
        let config = config.clone();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let host = std::thread::Builder::new()
            .name("lanmixer-host".to_owned())
            .spawn(move || {
                let _guard = AbortOnPanic;
                match Self::bind(&config) {
                    Ok(server) => {
                        let _ = tx.send(Ok(Arc::clone(&server.shared)));
                        server.run()
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        Ok(())
                    }
                }
            })
            .map_err(StartError::Spawn)?;
        match rx.recv() {
            Ok(Ok(shared)) => Ok(ServerHandle {
                shared,
                host: Some(host),
            }),
            Ok(Err(e)) => {
                let _ = host.join();
                Err(e)
            }
            Err(_) => Err(StartError::Spawn(std::io::Error::other(
                "the host thread ended during startup",
            ))),
        }
    }

    /// The stop signal (for a Ctrl-C handler).
    #[must_use]
    pub fn stop_signal(&self) -> StopSignal {
        self.shared.stop.clone()
    }

    /// The bound control (TCP) address.
    #[must_use]
    pub fn control_addr(&self) -> SocketAddrV4 {
        self.shared.control_addr
    }

    /// The bound audio (UDP) address.
    #[must_use]
    pub fn audio_addr(&self) -> SocketAddrV4 {
        self.shared.audio_addr
    }

    /// Runs the host loop on this thread until the stop signal, then the
    /// shutdown sequence (module docs).
    ///
    /// # Errors
    ///
    /// [`RunError`] when the device's stop (the WAV finalize) failed; it is
    /// also logged.
    pub fn run(mut self) -> Result<(), RunError> {
        let Some(mut host) = self.host.take() else {
            return Ok(());
        };
        let started = Instant::now();
        let mut wake_checked = false;
        let mut next_reopen = started + REOPEN_PERIOD;
        // At most one reopen attempt, polled once per tick.
        let mut pending: Option<PendingDevice> = None;
        let mut away = ReopenLog::new(started);
        while !self.shared.stop.is_stopped() {
            if !wake_checked && started.elapsed() >= WAKE_CHECK_AFTER {
                wake_checked = true;
                self.check_wakes();
            }
            // A loss request (tests) or a stream fault (a device
            // error ended the render loop; the stream's stop returns it).
            let requested = self.shared.lost.swap(false, Ordering::AcqRel);
            if (requested || host.is_faulted()) && host.is_open() {
                self.shared.fs_out.store(0, Ordering::Release);
                if let Err(e) = host.device_lost() {
                    error!(key = self.device_key, error = %e, "output device failed");
                }
                warn!(
                    key = self.device_key,
                    "output device lost; reopening every 1 s"
                );
                let now = Instant::now();
                next_reopen = now + REOPEN_PERIOD;
                away = ReopenLog::new(now);
            }
            if !host.is_open() {
                if host.service() {
                    self.shared.service_passes.fetch_add(1, Ordering::Relaxed);
                }
                let now = Instant::now();
                if pending.is_none() && now >= next_reopen {
                    next_reopen = now + REOPEN_PERIOD;
                    pending = Some((self.factory)());
                }
                if let Some(result) = pending.as_mut().and_then(|p| p()) {
                    pending = None;
                    self.reopened(&mut host, result, &mut away);
                }
            }
            std::thread::sleep(HOST_TICK);
        }
        let stopping = Instant::now();
        // Abandoned without waiting (module docs, "Output device").
        drop(pending);
        let (control_join, net) = self.join_workers();
        let stats = self.shared.stats();
        if stats.recv_io_pending > 0 {
            warn!(
                count = stats.recv_io_pending,
                "audio receives failed with error 997; each may have lost a datagram"
            );
        }
        if stats.wake_send_failures > 0 {
            warn!(
                count = stats.wake_send_failures,
                "wakes of the network thread could not be sent"
            );
        }
        self.shared.fs_out.store(0, Ordering::Release);
        // The record exists only if this stop closed an open device; while
        // the device is away `device_lost` is a no-op and the registry holds
        // an earlier stop's record (story 2c1a06).
        let was_open = host.is_open();
        let t = Instant::now();
        let result = host.device_lost().map_err(|source| RunError {
            key: self.device_key,
            source,
        });
        let device_stop = t.elapsed();
        let device_stop_detail = if was_open {
            self.wav_path.as_deref().and_then(wav_sink_stop_delays)
        } else {
            None
        };
        if let Err(e) = &result {
            error!("{e}");
        }
        let t = Instant::now();
        drop(host.shutdown());
        let render_shutdown = t.elapsed();
        let timings = ShutdownTimings {
            control_join,
            net,
            device_stop,
            device_stop_detail,
            render_shutdown,
            total: stopping.elapsed(),
        };
        let _ = self.shared.shutdown.set(timings);
        info!(
            control_join = ?timings.control_join,
            net_stop = ?net.waited,
            net_joined = net.joined,
            net_run_returned = net.returned,
            net_passes_before = net.passes_before,
            net_passes_after = net.passes_after,
            net_wakes_sent = net.wakes_sent,
            net_wake_send_failures = net.send_failures,
            wake_join = ?net.wake_join,
            device_stop = ?timings.device_stop,
            device_stop_detail = %DetailOrNone(timings.device_stop_detail.as_ref()),
            render_shutdown = ?timings.render_shutdown,
            total = ?timings.total,
            "server stopped"
        );
        result
    }

    /// The start-up wake check (module docs): warns once, and latches
    /// [`RuntimeStats::wake_check_failed`], if no receive of the network
    /// thread has returned. Send failures alone do not warn.
    fn check_wakes(&self) {
        if wakes_arrived(self.shared.net.passes.load(Ordering::Relaxed)) {
            return;
        }
        self.shared.wake_check_failed.store(true, Ordering::Relaxed);
        warn!(
            wake_send_failures = self.shared.waker.send_failures(),
            "the network thread is not being woken; stall checks and slot commands wait for traffic"
        );
    }

    /// A reopen attempt resolved: starts the stream, or logs the failure
    /// by the [`ReopenLog`] rule.
    fn reopened(
        &mut self,
        host: &mut RenderHost,
        result: Result<Box<dyn AudioPlayback>, String>,
        away: &mut ReopenLog,
    ) {
        let message = match result {
            Ok(stream) => {
                let fs = stream.format().sample_rate;
                match host.open(stream) {
                    Ok(()) => {
                        self.shared.fs_out.store(fs, Ordering::Release);
                        self.shared.device_opens.fetch_add(1, Ordering::Relaxed);
                        let (failed, gone) = away.reopened(Instant::now());
                        info!(
                            key = self.device_key,
                            fs_out = fs,
                            failed_attempts = failed,
                            away_ms = u64::try_from(gone.as_millis()).unwrap_or(u64::MAX),
                            "output device reopened"
                        );
                        return;
                    }
                    Err(e) => e.to_string(),
                }
            }
            Err(message) => message,
        };
        if let Some(attempts) = away.failed(&message, Instant::now()) {
            warn!(
                key = self.device_key,
                %message,
                attempts,
                "output device reopen failed (a repeat is logged at most once per 60 s)"
            );
        }
    }

    /// Stops and joins the control thread (its stop sequence runs while the
    /// render thread still renders), then the network thread, then its wake
    /// thread. A network thread that no wake reaches is left behind after
    /// [`net::JOIN_LIMIT`], so the device is still stopped. Returns the
    /// control join's time and the network stop's record.
    fn join_workers(&mut self) -> (Duration, NetStop) {
        self.shared.stop.stop();
        let t = Instant::now();
        if let Some(h) = self.control.take() {
            let _ = h.join();
        }
        let control_join = t.elapsed();
        let net = net::stop_threads(
            self.net.take(),
            self.wake_timer.take(),
            &self.shared.net_stop,
            &self.shared.wake_done,
            &self.shared.waker,
            &self.shared.net,
        );
        if !net.joined {
            warn!(
                net_run_returned = net.returned,
                limit = ?net::JOIN_LIMIT,
                "the network thread did not stop within the join limit; left behind"
            );
        }
        (control_join, net)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.join_workers();
    }
}

impl ServerHandle {
    /// The bound control (TCP) address (`bind_ip`, and the real port when
    /// the config asked for port 0).
    #[must_use]
    pub fn control_addr(&self) -> SocketAddrV4 {
        self.shared.control_addr
    }

    /// The bound audio (UDP) address.
    #[must_use]
    pub fn audio_addr(&self) -> SocketAddrV4 {
        self.shared.audio_addr
    }

    /// The latest 1 Hz telemetry sample (`None` during the first second).
    #[must_use]
    pub fn telemetry(&self) -> Option<TelemetrySample> {
        self.shared.telemetry.lock().ok().and_then(|c| c.clone())
    }

    /// The output device's rate, or `None` while no device is open.
    #[must_use]
    pub fn device_rate(&self) -> Option<u32> {
        match self.shared.fs_out.load(Ordering::Acquire) {
            0 => None,
            fs => Some(fs),
        }
    }

    /// Runtime counters.
    #[must_use]
    pub fn stats(&self) -> RuntimeStats {
        self.shared.stats()
    }

    /// What loading the burst memory's state file found at startup
    /// ([`LoadOutcome::Disabled`] when no file is used).
    #[must_use]
    pub fn burst_load(&self) -> &LoadOutcome {
        &self.shared.burst_load
    }

    /// Reports output device loss to the host thread, which closes the
    /// device, runs service passes and reopens it (an attempt every 1 s,
    /// none of them blocking the host loop). For tests. For the WAV sink
    /// the reopen truncates the file.
    pub fn report_device_lost(&self) {
        self.shared.lost.store(true, Ordering::Release);
    }

    /// The stop signal.
    #[must_use]
    pub fn stop_signal(&self) -> StopSignal {
        self.shared.stop.clone()
    }

    /// Stops the server and waits for every runtime thread (within about
    /// 300 ms: the 200 ms release wait plus a few ticks). If no wake reaches
    /// the network thread, it is left behind after a further 1 s
    /// ([`net::JOIN_LIMIT`]), and shutdown takes about 1.3 s.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the device's stop (the WAV finalize) failed.
    pub fn shutdown(mut self) -> Result<(), RunError> {
        self.stop_and_join()
    }

    /// [`ServerHandle::shutdown`], and the shutdown's phase record (module
    /// docs, "Shutdown"). The record is `None` only if the host loop never
    /// reached its shutdown sequence.
    pub fn shutdown_with_timings(mut self) -> (Result<(), RunError>, Option<ShutdownTimings>) {
        let result = self.stop_and_join();
        (result, self.shared.shutdown.get().copied())
    }

    fn stop_and_join(&mut self) -> Result<(), RunError> {
        self.shared.stop.stop();
        match self.host.take() {
            Some(h) => h.join().unwrap_or(Ok(())),
            None => Ok(()),
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        let _ = self.stop_and_join();
    }
}

/// The CLI server role: [`Server::bind_with_state_file`], a Ctrl-C handler
/// that stops it, then [`Server::run`] on this (the main) thread. Returns
/// the exit code (0, or 1 for a start or shutdown error, which is written
/// to `err`).
///
/// `server.state_dir = "default"` is resolved here, from `env`, to the
/// per-user state directory ([`default_state_dir`]); when that cannot be
/// resolved the server warns once and runs without a state file.
pub fn run_cli(config: &Config, env: &LookupEnv, err: &mut dyn std::io::Write) -> u8 {
    let state_file = config
        .server
        .as_ref()
        .and_then(|s| cli_state_file(&s.state_dir, env));
    run_cli_with(config, state_file, err, ctrlc::set_handler)
}

/// The state file the CLI uses for `state_dir` (see [`run_cli`]).
fn cli_state_file(state_dir: &StateDir, env: &LookupEnv) -> Option<PathBuf> {
    match state_dir {
        StateDir::Default => {
            let file = default_state_dir(env).map(|d| d.join(burst_state::BURST_STATE_FILE_NAME));
            if file.is_none() {
                warn!(
                    "server.state_dir = \"default\": no per-user state directory (environment variable missing); the burst memory is not saved"
                );
            }
            file
        }
        other => other.explicit_file(),
    }
}

/// [`run_cli`] with the installation of the signal handler passed in: a
/// process has one Ctrl-C handler, and tests cannot raise the signal on
/// Windows.
fn run_cli_with<E: fmt::Display>(
    config: &Config,
    state_file: Option<PathBuf>,
    err: &mut dyn std::io::Write,
    install: impl FnOnce(Box<dyn FnMut() + Send>) -> Result<(), E>,
) -> u8 {
    // The handler goes in first, so a Ctrl-C (or SIGTERM) during startup
    // still stops the server cleanly and finalizes the WAV.
    let stop = StopSignal::new();
    let on_signal = stop.clone();
    if let Err(e) = install(Box::new(move || on_signal.stop())) {
        warn!(error = %e, "Ctrl-C handler not installed");
    }
    exit_code(Server::bind_with_state_file(config, stop, state_file), err)
}

/// Runs a bound server to its exit code: 1 (with the error on `err`) for
/// a start or shutdown error, else 0.
fn exit_code(bound: Result<Server, StartError>, err: &mut dyn std::io::Write) -> u8 {
    let server = match bound {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            return 1;
        }
    };
    match server.run() {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Network, Role, WavConfig};
    use lanmixer_audio::{DeviceInfo, PlaybackCallback, StreamFormat};
    use std::collections::BTreeMap;

    /// Story 11a734: without a device stop detail the record prints as
    /// before the detail existed; with one, the detail follows the device
    /// stop.
    #[test]
    fn shutdown_timings_display_with_and_without_detail() {
        let ms = Duration::from_millis;
        let mut t = ShutdownTimings {
            control_join: ms(1),
            net: NetStop {
                waited: ms(2),
                joined: true,
                returned: true,
                passes_before: 3,
                passes_after: 4,
                wakes_sent: 1,
                send_failures: 0,
                wake_join: ms(5),
            },
            device_stop: ms(6),
            device_stop_detail: None,
            render_shutdown: ms(7),
            total: ms(30),
        };
        assert_eq!(
            t.to_string(),
            "control join 1ms; network stop 2ms (joined, net::run returned, passes 3 -> 4, \
             wakes sent 1, wake send failures 0); wake join 5ms; device stop 6ms; \
             render shutdown 7ms; total 30ms"
        );
        let detail = StopDelays {
            requested_ns: 1_000_000,
            join: ms(4),
            driver_exit: ms(3),
            last_block: None,
            lock: Duration::ZERO,
            flush: ms(1),
            sync: ms(1),
            close: Duration::ZERO,
            driver: Default::default(),
        };
        t.device_stop_detail = Some(detail);
        let text = t.to_string();
        assert!(
            text.contains(&format!("device stop 6ms ({detail}); render shutdown")),
            "{text}"
        );
        for part in [
            "driver join",
            "last block",
            "lock",
            "flush",
            "sync",
            "close",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    /// A started-and-idle playback stream whose `stop` can fail, like a
    /// WAV sink whose finalize fails.
    struct Stub {
        callback: Option<PlaybackCallback>,
        fail_stop: bool,
    }

    impl DeviceInfo for Stub {
        fn name(&self) -> &str {
            "stub"
        }
        fn id(&self) -> &str {
            "stub"
        }
        fn is_default(&self) -> bool {
            false
        }
    }

    impl AudioPlayback for Stub {
        fn format(&self) -> lanmixer_audio::StreamFormat {
            StreamFormat {
                sample_rate: 48_000,
                channels: 2,
            }
        }
        fn period_frames(&self) -> u32 {
            480
        }
        fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
            self.callback = Some(callback);
            Ok(())
        }
        fn stop(&mut self) -> Result<(), AudioError> {
            // The callback is dropped here (the trait contract), so the
            // Mixer goes home before the error is reported.
            self.callback = None;
            if self.fail_stop {
                Err(AudioError::Io(std::io::Error::other("finalize failed")))
            } else {
                Ok(())
            }
        }
    }

    /// A factory whose opens finish at once.
    fn sync_factory(
        mut open: impl FnMut() -> Result<Box<dyn AudioPlayback>, String> + Send + 'static,
    ) -> DeviceFactory {
        Box::new(move || ready(open()))
    }

    fn stub_factory(fail_stop: bool) -> DeviceFactory {
        sync_factory(move || {
            Ok(Box::new(Stub {
                callback: None,
                fail_stop,
            }) as Box<dyn AudioPlayback>)
        })
    }

    fn config() -> Config {
        Config {
            role: Role::Server,
            network: Network {
                bind_ip: Ipv4Addr::LOCALHOST,
                dscp_ef: false,
            },
            server: Some(ServerConfig {
                control_port: 0,
                audio_port: 0,
                mdns_enabled: false,
                output_device: "default".to_owned(),
                output_backend: OutputBackend::Wav,
                target_latency_ms: None,
                max_target_ms: None,
                max_clients: 1,
                master_gain_db: 0.0,
                limiter_ceiling_db: -0.3,
                api_bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 55_102),
                clients: BTreeMap::new(),
                state_dir: StateDir::None,
                wav: Some(WavConfig {
                    path: "unused.wav".to_owned(),
                    sample_rate: 48_000,
                    block_frames: 480,
                }),
            }),
            client: None,
        }
    }

    /// Runs a server whose stop was requested before `run` (as a Ctrl-C
    /// during startup would) and returns the exit code and stderr.
    fn run_to_exit(fail_stop: bool) -> (u8, String) {
        let stop = StopSignal::new();
        stop.stop();
        let bound = Server::bind_inner(&config(), stop, Some(stub_factory(fail_stop)), None);
        let mut err = Vec::new();
        let code = exit_code(bound, &mut err);
        (code, String::from_utf8(err).unwrap_or_default())
    }

    #[test]
    fn a_failing_device_stop_is_a_run_error_and_exit_1() {
        let (code, err) = run_to_exit(true);
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("server.wav.path: output device stop failed") && err.contains("finalize"),
            "{err}"
        );
        assert_eq!(run_to_exit(false), (0, String::new()));
    }

    /// A stream that faults when the test sets its flag, like a WASAPI
    /// stream whose render loop hit `AUDCLNT_E_DEVICE_INVALIDATED`.
    struct Faulting {
        callback: Option<PlaybackCallback>,
        fault: Arc<AtomicBool>,
        stop_errors: Arc<AtomicU64>,
    }

    impl DeviceInfo for Faulting {
        fn name(&self) -> &str {
            "faulting"
        }
        fn id(&self) -> &str {
            "faulting"
        }
        fn is_default(&self) -> bool {
            false
        }
    }

    impl AudioPlayback for Faulting {
        fn format(&self) -> StreamFormat {
            StreamFormat {
                sample_rate: 48_000,
                channels: 2,
            }
        }
        fn period_frames(&self) -> u32 {
            480
        }
        fn start(&mut self, callback: PlaybackCallback) -> Result<(), AudioError> {
            self.callback = Some(callback);
            Ok(())
        }
        fn stop(&mut self) -> Result<(), AudioError> {
            self.callback = None;
            if self.fault.load(Ordering::Acquire) {
                self.stop_errors.fetch_add(1, Ordering::Relaxed);
                Err(AudioError::Io(std::io::Error::other("device invalidated")))
            } else {
                Ok(())
            }
        }
        fn is_faulted(&self) -> bool {
            self.fault.load(Ordering::Acquire)
        }
    }

    /// A stream fault reaches the host loop: the device is closed (its
    /// stop error taken), the no-device service loop runs and the device
    /// is reopened about 1 s later; the new stream is healthy.
    #[test]
    fn a_stream_fault_closes_and_reopens_the_device() {
        let first_fault = Arc::new(AtomicBool::new(false));
        let stop_errors = Arc::new(AtomicU64::new(0));
        let opens = Arc::new(AtomicU64::new(0));
        let (ff, se, op) = (
            Arc::clone(&first_fault),
            Arc::clone(&stop_errors),
            Arc::clone(&opens),
        );
        let factory = sync_factory(move || {
            let n = op.fetch_add(1, Ordering::Relaxed);
            let fault = if n == 0 {
                Arc::clone(&ff)
            } else {
                Arc::new(AtomicBool::new(false))
            };
            Ok(Box::new(Faulting {
                callback: None,
                fault,
                stop_errors: Arc::clone(&se),
            }) as Box<dyn AudioPlayback>)
        });
        let stop = StopSignal::new();
        let s = stop.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // The stream is not Send: bind and run on the host thread.
        let host = std::thread::spawn(move || {
            let server = Server::bind_inner(&config(), s, Some(factory), None).expect("bind");
            let _ = tx.send(Arc::clone(&server.shared));
            server.run()
        });
        let shared = rx.recv_timeout(Duration::from_secs(10)).expect("bound");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(shared.stats().device_opens, 1);
        first_fault.store(true, Ordering::Release);
        let t = Instant::now();
        while shared.stats().device_opens < 2 && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let took = t.elapsed();
        let stats = shared.stats();
        stop.stop();
        assert!(
            host.join().expect("host").is_ok(),
            "the new stream stops cleanly"
        );
        assert_eq!(stats.device_opens, 2, "reopened after {took:?}");
        assert!(
            took >= Duration::from_millis(900) && took < Duration::from_secs(3),
            "reopen took {took:?}"
        );
        assert!(stats.service_passes > 0, "the no-device loop ran");
        assert_eq!(stop_errors.load(Ordering::Relaxed), 1);
        assert_eq!(opens.load(Ordering::Relaxed), 2);
    }

    /// A factory whose first open (startup) finishes at once and whose
    /// later opens stay pending for `delay` (`None`: forever); `begun`
    /// counts the attempts begun.
    fn slow_factory(delay: Option<Duration>, begun: Arc<AtomicU64>) -> DeviceFactory {
        Box::new(move || {
            let n = begun.fetch_add(1, Ordering::Relaxed);
            let at = Instant::now();
            Box::new(move || {
                let due = n == 0 || delay.is_some_and(|d| at.elapsed() >= d);
                due.then(|| {
                    Ok(Box::new(Stub {
                        callback: None,
                        fail_stop: false,
                    }) as Box<dyn AudioPlayback>)
                })
            })
        })
    }

    /// A server running `factory` on its own host thread (the stream is
    /// not `Send`), its shared state, and a channel that reports when
    /// `run` returned.
    fn run_with(
        factory: DeviceFactory,
    ) -> (
        Arc<Shared>,
        StopSignal,
        std::sync::mpsc::Receiver<(bool, Instant)>,
    ) {
        let stop = StopSignal::new();
        let s = stop.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let server = Server::bind_inner(&config(), s, Some(factory), None).expect("bind");
            let _ = tx.send(Arc::clone(&server.shared));
            let ok = server.run().is_ok();
            let _ = done_tx.send((ok, Instant::now()));
        });
        let shared = rx.recv_timeout(Duration::from_secs(10)).expect("bound");
        (shared, stop, done_rx)
    }

    /// Waits until `f` holds, at most `limit`; returns whether it did.
    fn until(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < limit {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        f()
    }

    /// R1: while a reopen is pending, service passes run at the host tick.
    #[test]
    fn a_pending_reopen_does_not_pause_the_service_loop() {
        let begun = Arc::new(AtomicU64::new(0));
        let factory = slow_factory(Some(Duration::from_millis(500)), Arc::clone(&begun));
        let (shared, stop, done) = run_with(factory);
        shared.lost.store(true, Ordering::Release);
        assert!(until(Duration::from_secs(3), || begun
            .load(Ordering::Relaxed)
            == 2));
        let t = Instant::now();
        let before = shared.stats().service_passes;
        // Inside the 500 ms the attempt stays pending.
        std::thread::sleep(Duration::from_millis(450));
        let during = shared.stats();
        let window = t.elapsed();
        assert_eq!(during.device_opens, 1, "still pending after {window:?}");
        let passes = during.service_passes - before;
        eprintln!("{passes} service passes in {window:?} of a pending reopen");
        assert!(passes >= 15, "{passes} service passes in {window:?}");
        assert!(until(Duration::from_secs(2), || shared
            .stats()
            .device_opens
            == 2));
        stop.stop();
        let (ok, _) = done
            .recv_timeout(Duration::from_secs(5))
            .expect("run returns");
        assert!(ok);
    }

    /// R1: at most one attempt is pending; none begins while one is.
    #[test]
    fn reopen_attempts_do_not_overlap() {
        let begun = Arc::new(AtomicU64::new(0));
        let factory = slow_factory(Some(Duration::from_millis(2500)), Arc::clone(&begun));
        let (shared, stop, done) = run_with(factory);
        shared.lost.store(true, Ordering::Release);
        assert!(until(Duration::from_secs(3), || begun
            .load(Ordering::Relaxed)
            == 2));
        let t = Instant::now();
        // Begun attempts: the startup open and this reopen.
        while shared.stats().device_opens < 2 {
            assert_eq!(
                begun.load(Ordering::Relaxed),
                2,
                "a second reopen began {:?} into the pending one",
                t.elapsed()
            );
            assert!(t.elapsed() < Duration::from_secs(4), "never completed");
            std::thread::sleep(Duration::from_millis(5));
        }
        let took = t.elapsed();
        assert!(
            took >= Duration::from_millis(2300),
            "completed after {took:?}"
        );
        assert_eq!(begun.load(Ordering::Relaxed), 2);
        stop.stop();
        let (ok, _) = done
            .recv_timeout(Duration::from_secs(5))
            .expect("run returns");
        assert!(ok);
    }

    /// R1: a stop does not wait for a pending reopen.
    #[test]
    fn a_stop_during_a_pending_reopen_shuts_down_promptly() {
        let begun = Arc::new(AtomicU64::new(0));
        let (shared, stop, done) = run_with(slow_factory(None, Arc::clone(&begun)));
        shared.lost.store(true, Ordering::Release);
        assert!(until(Duration::from_secs(3), || begun
            .load(Ordering::Relaxed)
            == 2));
        std::thread::sleep(Duration::from_millis(50));
        let t = Instant::now();
        stop.stop();
        let (ok, at) = done
            .recv_timeout(Duration::from_secs(5))
            .expect("run returns");
        let took = at.saturating_duration_since(t);
        eprintln!("stopped {took:?} after the signal");
        assert!(ok);
        assert!(took < Duration::from_secs(1), "stop took {took:?}");
        assert_eq!(shared.stats().device_opens, 1);
    }

    #[test]
    fn a_stop_before_run_still_shuts_down_cleanly() {
        let stop = StopSignal::new();
        let server = Server::bind_inner(&config(), stop.clone(), Some(stub_factory(false)), None)
            .expect("bind");
        stop.stop();
        let t = Instant::now();
        assert!(server.run().is_ok());
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    /// A server config whose WAV goes to a temporary file, and that file.
    fn wav_config(name: &str) -> (Config, PathBuf) {
        let path = std::env::temp_dir().join(format!("lanmixer-{name}-{}.wav", std::process::id()));
        let mut cfg = config();
        if let Some(w) = cfg.server.as_mut().and_then(|s| s.wav.as_mut()) {
            w.path = path.to_string_lossy().into_owned();
        }
        (cfg, path)
    }

    /// The caller's signal is the server's, raised before the bind (as by a
    /// Ctrl-C during startup) or after it.
    #[test]
    fn bind_with_stop_uses_the_callers_signal() {
        for (name, early) in [("stop-early", true), ("stop-late", false)] {
            let (cfg, path) = wav_config(name);
            let stop = StopSignal::new();
            if early {
                stop.stop();
            }
            let server = Server::bind_with_stop(&cfg, stop.clone()).expect("bind");
            stop.stop();
            // Checked before `run`, which would not return without it.
            assert!(server.stop_signal().is_stopped(), "{name}: ignored");
            assert!(server.run().is_ok());
            let _ = std::fs::remove_file(path);
        }
    }

    /// The handler `run_cli` installs stops the server, whether the signal
    /// comes before the bind or while the server runs; the exit code is 0.
    #[test]
    fn the_cli_signal_handler_stops_the_server() {
        for (name, early) in [("cli-early", true), ("cli-late", false)] {
            let (cfg, path) = wav_config(name);
            let (tx, rx) = std::sync::mpsc::channel();
            // On its own thread, so a hang fails the test instead of
            // stalling it.
            std::thread::spawn(move || {
                let mut err = Vec::new();
                let code = run_cli_with(&cfg, None, &mut err, |mut handler| {
                    if early {
                        handler();
                    } else {
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(300));
                            handler();
                        });
                    }
                    Ok::<(), String>(())
                });
                let _ = tx.send((code, String::from_utf8(err).unwrap_or_default()));
            });
            let got = rx.recv_timeout(Duration::from_secs(10));
            assert_eq!(got, Ok((0, String::new())), "{name}");
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn the_wake_check_needs_a_returned_receive() {
        // Pass 1 is blocked in its first receive; a second pass means a
        // receive returned.
        assert!(!wakes_arrived(0));
        assert!(!wakes_arrived(1));
        assert!(wakes_arrived(2));
        assert!(wakes_arrived(u64::MAX));
    }

    /// No wake can be sent (as when the bound address goes away): shutdown
    /// still returns, gives up on the network thread, and finalizes the WAV.
    #[test]
    fn shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives() {
        let (mut cfg, path) = wav_config("no-wake");
        // With a state directory (9c2f1b): loaded at bind, saved at stop.
        let state =
            std::env::temp_dir().join(format!("lanmixer-no-wake-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        if let Some(s) = cfg.server.as_mut() {
            s.state_dir = StateDir::Path(state.clone());
        }
        // On its own thread, so a hang fails the test instead of stalling it.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let stop = StopSignal::new();
            let waker = Some(Waker::undeliverable());
            let server = Server::bind_inner(&cfg, stop.clone(), None, waker).expect("bind");
            let shared = Arc::clone(&server.shared);
            let stopper = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                stop.stop();
                Instant::now()
            });
            let result = server.run();
            let took = stopper.join().expect("stopper").elapsed();
            let record = shared.shutdown.get().copied();
            let _ = tx.send((result.is_ok(), took, shared.stats(), record));
        });
        let (ok, took, stats, record) = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("shutdown hangs");
        eprintln!("shutdown without wakes took {took:?}");
        assert!(ok);
        // The phase record (story 495628) names the wait that took the time.
        let record = record.expect("a shutdown record");
        eprintln!("record: {record}");
        let net = record.net;
        assert!(net.waited >= net::JOIN_LIMIT, "{record}");
        assert!(!net.joined, "left behind: {record}");
        assert!(!net.returned, "net::run did not return: {record}");
        assert_eq!(
            (net.passes_before, net.passes_after),
            (1, 1),
            "no receive returned: {record}"
        );
        assert_eq!(net.wakes_sent, 0, "{record}");
        assert!(net.send_failures > 0, "{record}");
        assert!(record.phases_sum() <= record.total, "{record}");
        assert!(record.total <= took, "{record}");
        assert!(
            took >= net::JOIN_LIMIT && took < Duration::from_secs(3),
            "shutdown took {took:?}"
        );
        assert!(stats.wake_send_failures > 0);
        assert_eq!(stats.network_passes, 1, "no wake was delivered");
        assert!(stats.wake_check_failed, "the start-up wake check warned");
        assert!(!state.exists(), "no file for an empty table");
        let wav = std::fs::read(&path).expect("wav");
        let _ = std::fs::remove_file(&path);
        let u32_at = |o: usize| {
            let b = wav.get(o..o + 4).and_then(|b| b.try_into().ok());
            u32::from_le_bytes(b.expect("header")) as usize
        };
        assert_eq!(u32_at(4), wav.len() - 8, "RIFF size finalized");
        assert_eq!(u32_at(54), wav.len() - 58, "data size finalized");
        assert!(u32_at(54) > 0);
    }
}
