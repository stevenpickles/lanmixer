//! Client role: captures local audio and streams it to the server.
//!
//! # Threads (Gate 1 decision 2; story fc1f21)
//!
//! * **Capture driver**: the [`AudioCapture`] stream's own thread (for
//!   `capture_mode = "mock"`, the wall-clock mock driver, elevated like a
//!   real capture thread (story 36c322); for `"loopback"`,
//!   and `"auto"` on Windows, the WASAPI loopback event loop, which also
//!   runs a silent keepalive render thread). Its callback is
//!   [`CaptureProducer::push_block`](capture::CaptureProducer::push_block):
//!   copy into the SPSC capture ring, count drops, unpark the sender.
//! * **Capture thread** (`lanmixer-capture`, supervised clients only):
//!   opens, starts, stops and drops every capture stream through the
//!   [`CaptureOpener`], allocates each capture ring, polls for a fault
//!   every 50 ms and re-inits the capture ([`supervisor`]). With a
//!   [`CaptureWatch`] it also leaves a capture whose endpoint is no longer
//!   the default (`capture_device = "default"`) and ends a re-open wait on
//!   a device notification. It hands each ring to the session thread as a
//!   [`CaptureEvent`].
//! * **Device watch** (`lanmixer-device-watch`, inside a `DeviceWatch`;
//!   the CLI's loopback client on Windows only): writes the
//!   `DeviceSignal` the capture thread reads (story 95f520).
//! * **Session thread** (`lanmixer-client-session`): TCP control session,
//!   ping, backoff, `format_update` ([`session`]). Starts one sender per
//!   session and per capture (epoch), and gets the ring consumer back when
//!   it joins it.
//! * **Sender thread** (`lanmixer-sender`, one per session and epoch):
//!   drains the ring, packetizes, sends UDP ([`sender`]); elevated priority
//!   (Windows: MMCSS "Pro Audio"), reported to the session thread.
//!
//! # API
//!
//! [`Client::start_supervised`] takes [`ClientParams`] and a
//! [`CaptureOpener`] (a closure returning `Result<Box<dyn AudioCapture>,
//! AudioError>`; it runs on the capture thread only). It opens and starts
//! the first capture, starts the session thread and returns at once; the
//! client then connects and reconnects on its own. A capture fault keeps
//! the session: the sender's timeline ends with `END_OF_STREAM` and the EOS
//! marker, the capture is re-opened (at once, after 1 s, then every 5 s),
//! and a live session announces it with `format_update` before
//! new-epoch datagrams (SPEC §4.B.5, §6.2).
//!
//! [`Client::start_supervised_watched`] adds a [`CaptureWatch`] (story
//! 95f520): with `follow_default` a change of the default render endpoint
//! re-inits the capture like a fault (one `format_update`, same session),
//! and any device notification ends a re-open wait early. The caller runs
//! the `DeviceWatch` that writes its signal until the client has stopped.
//!
//! [`Client::start`] takes an opened (not started) [`AudioCapture`]
//! instead and does not supervise it: the stream must not fault (the
//! mock), or the owner polls [`Client::capture_faulted`].
//!
//! [`Client::stop`] stops the capture, ends the session cleanly
//! (`END_OF_STREAM` on the last datagram, then `goodbye shutdown`) and
//! joins. [`Client::stats`] reads the counters in [`ClientStats`].
//!
//! [`run_role`] is the CLI's client role: it builds a supervised client
//! from the validated config and runs until [`request_stop`] is called. At
//! startup an unsupported capture format is retried every 5 s without
//! connecting; another open error, or a capture that fails to start, exits
//! 1 naming `client.capture_device`. A capture fault while running never
//! exits. For the loopback backend it starts a `DeviceWatch` before the
//! first capture open and passes a [`CaptureWatch`] to every start
//! (`follow_default` when `client.capture_device = "default"`); if the
//! watch cannot start it warns once and runs without one. An INFO line
//! says `device_watch=ok|failed|unsupported|off` (`off`: the mock).

pub mod capture;
pub mod sender;
pub mod session;
pub mod supervisor;
pub mod uuid;

#[cfg(test)]
mod tests;

use std::fmt;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lanmixer_audio::device_watch::{DeviceSignal, DeviceWatch};
use lanmixer_audio::mock::{MockCapture, MockCaptureParams, Pacing};
use lanmixer_audio::thread_priority::Priority;
use lanmixer_audio::{AudioCapture, AudioError, DEFAULT_DEVICE, monotonic_ns};
use lanmixer_protocol::control::{ClientHello, Os, PROTOCOL_VERSION};

use crate::config::{CaptureMode, ClientConfig, Config, Network, ServerAddr};
use crate::reopen_log::{ReopenLog, ReopenTrigger};

use session::{SessionConfig, run_session_thread};
use supervisor::{
    CaptureEvent, CaptureLink, CaptureOpener, CaptureWatch, OpenError, RetryTiming, Supervisor,
    spawn_supervisor, start_capture,
};

/// Client counters. All are monotonic totals since [`Client::start`]; the
/// capture callback and the sender update them with `Relaxed` atomics.
#[derive(Debug, Default)]
pub struct ClientStats {
    /// Frames delivered by the capture callback.
    pub captured_frames: AtomicU64,
    /// Frames the callback dropped because the ring was full (§6.5).
    pub dropped_frames: AtomicU64,
    /// Datagrams handed to the OS successfully.
    pub datagrams_sent: AtomicU64,
    /// Datagrams whose send failed (counted, never fatal).
    pub send_errors: AtomicU64,
    /// Ring gaps skipped over with a `frame_index` jump (≤ 50 ms).
    pub gaps_skipped: AtomicU64,
    /// Ring gaps that forced `RESET_STREAM` (> 50 ms).
    pub stream_resets: AtomicU64,
    /// TCP connection attempts.
    pub connect_attempts: AtomicU64,
    /// `server_welcome`s received (also when the session then fails before
    /// `session started`).
    pub sessions: AtomicU64,
    /// `pong`s received.
    pub pongs: AtomicU64,
    /// The session thread hit a fatal error (a thread could not be
    /// spawned) and exited: the client no longer connects or streams.
    pub session_fatal: AtomicBool,
    /// The latest sender thread's priority outcome,
    /// [`Priority::to_bits`] (0: no session yet, or no report). Written by
    /// the session thread.
    pub sender_priority: AtomicU64,
    /// The outcome of the capture started last, from
    /// [`AudioCapture::driver_priority`],
    /// [`Priority::to_bits`] (0: no outcome, the usual case for a real
    /// capture). Written by the capture thread after each successful start;
    /// not cleared when the capture is lost, so a session with no capture
    /// still shows the previous capture's outcome.
    pub capture_priority: AtomicU64,
    /// Capture faults seen by the capture thread (story fc1f21).
    pub capture_faults: AtomicU64,
    /// Successful capture re-inits, after a fault or a default change.
    pub capture_reopens: AtomicU64,
    /// Captures left because the default render endpoint moved away
    /// (`capture_device = "default"`; story 95f520). Not faults.
    pub capture_default_follows: AtomicU64,
    /// What began the last successful re-init: a non-zero
    /// [`ReopenTrigger`] code (0 before the first). The `trigger` field of
    /// the `capture reopened` line.
    pub capture_reopen_trigger: AtomicU8,
    /// Failed capture re-init attempts (open, format or start).
    pub capture_open_failures: AtomicU64,
    /// `format_update`s sent.
    pub format_updates: AtomicU64,
}

/// A copy of [`ClientStats`] at one instant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientStatsSnapshot {
    /// See [`ClientStats::captured_frames`].
    pub captured_frames: u64,
    /// See [`ClientStats::dropped_frames`].
    pub dropped_frames: u64,
    /// See [`ClientStats::datagrams_sent`].
    pub datagrams_sent: u64,
    /// See [`ClientStats::send_errors`].
    pub send_errors: u64,
    /// See [`ClientStats::gaps_skipped`].
    pub gaps_skipped: u64,
    /// See [`ClientStats::stream_resets`].
    pub stream_resets: u64,
    /// See [`ClientStats::connect_attempts`].
    pub connect_attempts: u64,
    /// See [`ClientStats::sessions`].
    pub sessions: u64,
    /// See [`ClientStats::pongs`].
    pub pongs: u64,
    /// See [`ClientStats::session_fatal`].
    pub session_fatal: bool,
    /// See [`ClientStats::sender_priority`]: the latest outcome.
    pub sender_priority: Option<Priority>,
    /// See [`ClientStats::capture_priority`].
    pub capture_priority: Option<Priority>,
    /// See [`ClientStats::capture_faults`].
    pub capture_faults: u64,
    /// See [`ClientStats::capture_reopens`].
    pub capture_reopens: u64,
    /// See [`ClientStats::capture_default_follows`].
    pub capture_default_follows: u64,
    /// See [`ClientStats::capture_reopen_trigger`]: `None` before the
    /// first re-init.
    pub last_capture_reopen_trigger: Option<ReopenTrigger>,
    /// See [`ClientStats::capture_open_failures`].
    pub capture_open_failures: u64,
    /// See [`ClientStats::format_updates`].
    pub format_updates: u64,
}

impl ClientStats {
    /// Reads every counter.
    pub fn snapshot(&self) -> ClientStatsSnapshot {
        let r = |a: &AtomicU64| a.load(Ordering::Relaxed);
        ClientStatsSnapshot {
            captured_frames: r(&self.captured_frames),
            dropped_frames: r(&self.dropped_frames),
            datagrams_sent: r(&self.datagrams_sent),
            send_errors: r(&self.send_errors),
            gaps_skipped: r(&self.gaps_skipped),
            stream_resets: r(&self.stream_resets),
            connect_attempts: r(&self.connect_attempts),
            sessions: r(&self.sessions),
            pongs: r(&self.pongs),
            session_fatal: self.session_fatal.load(Ordering::Acquire),
            sender_priority: Priority::from_bits(self.sender_priority.load(Ordering::Relaxed)),
            capture_priority: Priority::from_bits(self.capture_priority.load(Ordering::Relaxed)),
            capture_faults: r(&self.capture_faults),
            capture_reopens: r(&self.capture_reopens),
            capture_default_follows: r(&self.capture_default_follows),
            last_capture_reopen_trigger: ReopenTrigger::from_code(
                self.capture_reopen_trigger.load(Ordering::Relaxed),
            ),
            capture_open_failures: r(&self.capture_open_failures),
            format_updates: r(&self.format_updates),
        }
    }
}

/// Client runtime parameters, normally from [`ClientParams::from_config`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientParams {
    /// `network.bind_ip`.
    pub bind_ip: Ipv4Addr,
    /// `network.server_addr` (explicit endpoint).
    pub server: SocketAddrV4,
    /// `client.name`.
    pub name: String,
    /// `client.packet_duration_ms`: 1 or 2.
    pub packet_duration_ms: u8,
    /// `client.reconnect_backoff_ms`.
    pub reconnect_backoff_ms: u32,
    /// `network.dscp_ef`: mark the control and audio sockets
    /// ([`crate::dscp`]).
    pub dscp_ef: bool,
    /// `client_uuid` override. `None` (the CLI) draws a random v4 UUID at
    /// [`Client::start`]; tests running several clients in one process
    /// can pass distinct values or reuse one to exercise `replaced`.
    pub client_uuid: Option<String>,
}

impl ClientParams {
    /// Builds the parameters from a validated config.
    ///
    /// # Errors
    ///
    /// A runtime-only failure message naming the key path:
    /// `network.server_addr = "auto"` (mDNS discovery is planned for 1.0).
    pub fn from_config(network: &Network, client: &ClientConfig) -> Result<Self, String> {
        let server = match client.server_addr {
            ServerAddr::Addr(a) => a,
            ServerAddr::Auto => {
                return Err(
                    "network.server_addr: \"auto\" (mDNS discovery) is not available yet \
                     (planned for 1.0); set an explicit \"IPv4:port\""
                        .to_owned(),
                );
            }
        };
        Ok(Self {
            bind_ip: network.bind_ip,
            server,
            name: client.name.clone(),
            packet_duration_ms: if client.packet_duration_ms >= 1.5 {
                2
            } else {
                1
            },
            reconnect_backoff_ms: client.reconnect_backoff_ms,
            dscp_ef: network.dscp_ef,
            client_uuid: None,
        })
    }
}

/// Why [`Client::start`] failed.
#[derive(Debug)]
pub enum ClientError {
    /// The capture format is outside SPEC §4.C or the packet duration is
    /// not 1 or 2 ms.
    Format(String),
    /// The OS random source failed (client UUID).
    Random(getrandom::Error),
    /// The capture opener failed (the first open of
    /// [`Client::start_supervised`]).
    Open(AudioError),
    /// The capture stream failed to start.
    Audio(AudioError),
    /// A thread could not be spawned.
    Spawn(std::io::Error),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(m) => write!(f, "unsupported capture format: {m}"),
            Self::Random(e) => write!(f, "OS random source failed: {e}"),
            Self::Open(e) => write!(f, "{e}"),
            Self::Audio(e) => write!(f, "capture failed to start: {e}"),
            Self::Spawn(e) => write!(f, "cannot spawn a client thread: {e}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// Who owns the capture stream of a [`Client`].
enum CaptureOwner {
    /// [`Client::start`]: the client holds the stream; nothing re-inits it.
    Owned(Box<dyn AudioCapture>),
    /// [`Client::start_supervised`]: the capture thread owns it.
    Supervised(Supervisor),
}

/// A running client. Dropping it stops it like [`Client::stop`].
///
/// `Client` is **not `Send`**: with [`Client::start`] it owns the
/// `Box<dyn AudioCapture>`, and capture streams need not be `Send` (COM
/// objects are apartment-bound). Start, stop and drop it on one thread; run
/// anything that must proceed while [`stop`](Self::stop) blocks (a test's
/// fake server) on another.
pub struct Client {
    capture: Option<CaptureOwner>,
    stop: Arc<AtomicBool>,
    session: Option<JoinHandle<()>>,
    stats: Arc<ClientStats>,
    client_uuid: String,
}

impl Client {
    /// Starts `capture` into a fresh capture ring and the session thread,
    /// which connects to the server and reconnects with backoff until
    /// [`stop`](Self::stop). Nothing supervises the capture: a fault stops
    /// the audio ([`capture_faulted`](Self::capture_faulted)); use
    /// [`start_supervised`](Self::start_supervised) to re-init it.
    ///
    /// `client_hello.capture_block_frames` is `capture.period_frames()`
    /// (the mock's `block_frames`).
    ///
    /// # Errors
    ///
    /// [`ClientError`]; nothing is left running.
    pub fn start(
        params: ClientParams,
        capture: Box<dyn AudioCapture>,
    ) -> Result<Self, ClientError> {
        Self::start_with_park(params, capture, sender::SAFETY_PARK)
    }

    /// [`start`](Self::start) with the sender's safety-net park timeout
    /// set to `safety_park`. Tests use a long park to prove the sender is
    /// woken by the capture callback rather than by the timeout.
    pub(crate) fn start_with_park(
        params: ClientParams,
        mut capture: Box<dyn AudioCapture>,
        safety_park: Duration,
    ) -> Result<Self, ClientError> {
        // Prime the process time base before any thread starts (decision 5).
        let _ = monotonic_ns();
        let client_uuid = client_uuid(&params)?;
        let stats = Arc::new(ClientStats::default());
        let link = start_capture(capture.as_mut(), params.packet_duration_ms, &stats)
            .map_err(open_error)?;
        // No capture thread: the event channel stays empty.
        let (_, events) = mpsc::channel();
        match Self::spawn_session(params, &client_uuid, link, events, &stats, safety_park) {
            Ok((stop, session)) => Ok(Self {
                capture: Some(CaptureOwner::Owned(capture)),
                stop,
                session: Some(session),
                stats,
                client_uuid,
            }),
            Err(e) => {
                let _ = capture.stop();
                Err(e)
            }
        }
    }

    /// Starts a supervised client (story fc1f21): the capture thread opens
    /// the capture with `opener` and starts it, then this starts the
    /// session thread and returns. A capture fault no longer ends the
    /// audio: the capture thread re-inits it ([`supervisor`] module docs)
    /// and the session announces the new format with `format_update`
    /// (§4.B.5). The opener runs on the capture thread only.
    ///
    /// # Errors
    ///
    /// [`ClientError::Open`] (the opener failed), [`ClientError::Format`],
    /// [`ClientError::Audio`] (the capture failed to start), or a spawn or
    /// random-source error; nothing is left running.
    pub fn start_supervised(
        params: ClientParams,
        opener: CaptureOpener,
    ) -> Result<Self, ClientError> {
        Self::start_supervised_with(params, opener, RetryTiming::default(), sender::SAFETY_PARK)
    }

    /// [`start_supervised`](Self::start_supervised) with a device watch
    /// (story 95f520): with [`CaptureWatch::follow_default`] the capture
    /// thread leaves a capture whose endpoint is no longer the default and
    /// re-opens it, as after a fault; and a device notification ends a
    /// re-open wait early ([`supervisor`] module docs). The caller keeps
    /// the `DeviceWatch` that writes `watch.signal` running until
    /// [`stop`](Self::stop) returns.
    ///
    /// # Errors
    ///
    /// As [`start_supervised`](Self::start_supervised).
    pub fn start_supervised_watched(
        params: ClientParams,
        opener: CaptureOpener,
        watch: CaptureWatch,
    ) -> Result<Self, ClientError> {
        Self::start_supervised_full(
            params,
            opener,
            Some(watch),
            RetryTiming::default(),
            sender::SAFETY_PARK,
        )
    }

    /// [`start_supervised`](Self::start_supervised) with a re-init schedule
    /// and the sender's safety park (tests shorten the schedule).
    pub(crate) fn start_supervised_with(
        params: ClientParams,
        opener: CaptureOpener,
        timing: RetryTiming,
        safety_park: Duration,
    ) -> Result<Self, ClientError> {
        Self::start_supervised_full(params, opener, None, timing, safety_park)
    }

    /// The supervised start with every option.
    pub(crate) fn start_supervised_full(
        params: ClientParams,
        opener: CaptureOpener,
        watch: Option<CaptureWatch>,
        timing: RetryTiming,
        safety_park: Duration,
    ) -> Result<Self, ClientError> {
        let _ = monotonic_ns();
        let client_uuid = client_uuid(&params)?;
        let stats = Arc::new(ClientStats::default());
        let (events_tx, events) = mpsc::channel();
        let (supervisor, link) = spawn_supervisor(
            opener,
            params.packet_duration_ms,
            Arc::clone(&stats),
            events_tx,
            timing,
            watch,
        )
        .map_err(open_error)?;
        match Self::spawn_session(params, &client_uuid, link, events, &stats, safety_park) {
            Ok((stop, session)) => Ok(Self {
                capture: Some(CaptureOwner::Supervised(supervisor)),
                stop,
                session: Some(session),
                stats,
                client_uuid,
            }),
            Err(e) => {
                supervisor.stop();
                Err(e)
            }
        }
    }

    /// Builds the first hello from `link` and spawns the session thread.
    fn spawn_session(
        params: ClientParams,
        client_uuid: &str,
        link: CaptureLink,
        events: mpsc::Receiver<CaptureEvent>,
        stats: &Arc<ClientStats>,
        safety_park: Duration,
    ) -> Result<(Arc<AtomicBool>, JoinHandle<()>), ClientError> {
        let hello = ClientHello {
            protocol_version: PROTOCOL_VERSION,
            client_uuid: client_uuid.to_owned(),
            client_name: params.name,
            os: current_os(),
            sample_rate: link.format.sample_rate,
            channels: link.format.channels,
            sample_format: "f32le".to_owned(),
            packet_duration_ms: params.packet_duration_ms,
            capture_block_frames: link.format.period_frames,
        };
        let cfg = SessionConfig {
            bind_ip: params.bind_ip,
            server: params.server,
            hello,
            reconnect_backoff_ms: params.reconnect_backoff_ms,
            dscp_ef: params.dscp_ef,
            sender_safety_park: safety_park,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_stats = Arc::clone(stats);
        let session = thread::Builder::new()
            .name("lanmixer-client-session".to_owned())
            .spawn(move || run_session_thread(&cfg, link, events, &thread_stats, &thread_stop))
            .map_err(ClientError::Spawn)?;
        Ok((stop, session))
    }

    /// The `client_uuid` this process sends on every attempt.
    pub fn client_uuid(&self) -> &str {
        &self.client_uuid
    }

    /// The live counters.
    pub fn stats(&self) -> ClientStatsSnapshot {
        self.stats.snapshot()
    }

    /// True once a capture stream started with [`start`](Self::start) has
    /// failed by itself (a device error, [`AudioCapture::is_faulted`]). The
    /// client keeps its session but sends nothing more; the owner should
    /// [`stop`](Self::stop) it, which returns the error. Always false for a
    /// [`start_supervised`](Self::start_supervised) client, whose capture
    /// thread re-inits a faulted capture.
    pub fn capture_faulted(&self) -> bool {
        match &self.capture {
            Some(CaptureOwner::Owned(c)) => c.is_faulted(),
            _ => false,
        }
    }

    /// Stops cleanly: stops the capture (so no frame arrives after the
    /// final drain; for a supervised client, the capture thread stops it
    /// and exits), then the session thread sends the remaining frames with
    /// `END_OF_STREAM`, sends `goodbye shutdown` and exits. Blocks for at
    /// most about 3 s (a connect in progress, plus the 1 s goodbye linger),
    /// or longer while a capture open in progress hangs (about 20 s at
    /// most on Windows).
    ///
    /// # Errors
    ///
    /// The capture backend's stop error of a client started with
    /// [`Client::start`]; the client is stopped anyway. A supervised client
    /// always returns `Ok(())`: the capture thread only logs a capture
    /// error at the stop.
    pub fn stop(mut self) -> Result<(), AudioError> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<(), AudioError> {
        let captured = match self.capture.take() {
            Some(CaptureOwner::Owned(mut c)) => c.stop(),
            Some(CaptureOwner::Supervised(s)) => {
                s.stop();
                Ok(())
            }
            None => Ok(()),
        };
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.session.take() {
            h.thread().unpark();
            if let Err(p) = h.join() {
                std::panic::resume_unwind(p);
            }
        }
        captured
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.session.is_some() {
            let _ = self.shutdown();
        }
    }
}

/// The `client_uuid` of `params`, or a new random v4 UUID.
fn client_uuid(params: &ClientParams) -> Result<String, ClientError> {
    match &params.client_uuid {
        Some(u) => Ok(u.clone()),
        None => uuid::new_v4().map_err(ClientError::Random),
    }
}

fn open_error(e: OpenError) -> ClientError {
    match e {
        OpenError::Open(e) => ClientError::Open(e),
        OpenError::Format(m) => ClientError::Format(m),
        OpenError::Start(e) => ClientError::Audio(e),
    }
}

fn current_os() -> Os {
    if cfg!(target_os = "windows") {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Macos
    } else {
        Os::Linux
    }
}

/// Set by [`request_stop`]; polled by [`run_role`].
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Asks a running [`run_role`] to stop cleanly (its Ctrl-C handler).
pub fn request_stop() {
    STOP_REQUESTED.store(true, Ordering::Release);
}

/// The CLI client role. Returns the process exit code: 0 after a clean
/// stop, 1 for a runtime failure (SPEC §3.1), with the key path in the
/// message, including a fatal error on the session thread.
///
/// The capture backend follows `client.capture_mode`: `"mock"` everywhere;
/// `"loopback"`, and `"auto"`, on Windows open WASAPI loopback on
/// `client.capture_device`; every other mode exits 1 as not implemented
/// yet. The client is a supervised one ([`Client::start_supervised`]): a
/// capture fault while running re-inits the capture and keeps the session
/// (story fc1f21). At startup (`run_client`) an unsupported capture
/// format is retried every 5 s without connecting; any other open error,
/// or a capture that fails to start, exits 1 naming
/// `client.capture_device` (`client.mock` for the mock).
///
/// Ctrl-C (or SIGTERM) calls [`request_stop`]. A stop left over from an
/// earlier run in the same process (tests) is cleared first, *before* the
/// handler is installed, so no Ctrl-C the handler sees can be lost. The
/// handler goes in before the client starts, so a Ctrl-C during startup
/// still stops it cleanly.
pub fn run_role(cfg: &Config, err: &mut dyn Write) -> u8 {
    let Some(client) = &cfg.client else {
        let _ = writeln!(err, "error: client: required table is missing");
        return 1;
    };
    let params = match ClientParams::from_config(&cfg.network, client) {
        Ok(p) => p,
        Err(m) => {
            let _ = writeln!(err, "error: {m}");
            return 1;
        }
    };
    let (opener, key): (CaptureOpener, &'static str) = match capture_backend(client.capture_mode) {
        Backend::Mock => {
            // Config validation fills `client.mock` (defaults included)
            // whenever capture_mode is "mock".
            let Some(mock) = &client.mock else {
                let _ = writeln!(err, "error: client.mock: missing for capture_mode \"mock\"");
                return 1;
            };
            let mock_params = MockCaptureParams {
                sample_rate: mock.sample_rate,
                channels: u16::from(mock.channels),
                frequency_hz: mock.frequency_hz,
                level_dbfs: mock.level_dbfs,
                drift_ppm: mock.drift_ppm,
                block_frames: mock.block_frames,
                // Story 36c322: on a busy host a normal-priority driver is
                // the late thread; a mock client stands in for a real one.
                elevate: true,
                ..MockCaptureParams::default()
            };
            let opener: CaptureOpener = Arc::new(move || {
                MockCapture::new(&mock_params, &Pacing::WallClock)
                    .map(|c| Box::new(c) as Box<dyn AudioCapture>)
            });
            (opener, "client.mock")
        }
        Backend::Loopback => {
            let device = client.capture_device.clone();
            let opener: CaptureOpener = Arc::new(move || open_loopback(&device));
            (opener, supervisor::CAPTURE_KEY)
        }
        Backend::Missing(mode) => {
            let _ = writeln!(
                err,
                "error: client.capture_mode: \"{mode}\" capture is not implemented yet on this \
                 OS; use \"mock\""
            );
            return 1;
        }
    };
    STOP_REQUESTED.store(false, Ordering::Release);
    if let Err(e) = ctrlc::set_handler(request_stop) {
        tracing::warn!(error = %e, "Ctrl-C handler not installed");
    }
    // Before the first capture open; kept until the client has stopped
    // (`run_client` returns after `Client::stop`).
    let (_device_watch, watch) = if capture_backend(client.capture_mode) == Backend::Loopback {
        start_capture_watch(client.capture_device == DEFAULT_DEVICE)
    } else {
        tracing::info!(device_watch = "off", "client device watch");
        (None, None)
    };
    run_client(
        params,
        &opener,
        key,
        &STOP_REQUESTED,
        err,
        RetryTiming::default(),
        watch.as_ref(),
    )
}

/// The client's device watch (story 95f520, loopback only): starts a
/// `DeviceWatch` on a new signal and logs `device_watch=ok|failed|
/// unsupported` at INFO. A watch that does not start is one WARN and never
/// fatal: the client then runs without one.
fn start_capture_watch(follow_default: bool) -> (Option<DeviceWatch>, Option<CaptureWatch>) {
    let signal = Arc::new(DeviceSignal::new());
    match DeviceWatch::start(Arc::clone(&signal)) {
        Ok(w) => {
            tracing::info!(device_watch = "ok", follow_default, "client device watch");
            (
                Some(w),
                Some(CaptureWatch {
                    signal,
                    follow_default,
                }),
            )
        }
        Err(e) => {
            let state = if matches!(e, AudioError::Unsupported(_)) {
                "unsupported"
            } else {
                "failed"
            };
            tracing::warn!(
                key = supervisor::CAPTURE_KEY,
                error = %e,
                "device notifications not watched; a default endpoint change is followed only after a capture fault, and capture re-opens wait for the timer only"
            );
            tracing::info!(device_watch = state, follow_default, "client device watch");
            (None, None)
        }
    }
}

/// Starts a supervised client on `opener` and runs it until
/// `stop_requested` or a fatal session error; returns the exit code. The
/// body of [`run_role`]. `key` names the capture in messages.
///
/// Startup (SPEC §4.C, story fc1f21 R3): an unsupported format (the
/// opener's [`AudioError::UnsupportedFormat`], or a format that cannot be
/// streamed) is logged at ERROR and retried every `timing.retry` (5 s)
/// without connecting, until an open succeeds or a stop is requested
/// (exit 0). Any other open error, or a capture whose `start` fails,
/// exits 1 with `error: <key>: ...`. A capture fault while running is
/// handled by the capture thread and never exits. Every start gets
/// `watch` (story 95f520).
fn run_client(
    params: ClientParams,
    opener: &CaptureOpener,
    key: &str,
    stop_requested: &AtomicBool,
    err: &mut dyn Write,
    timing: RetryTiming,
    watch: Option<&CaptureWatch>,
) -> u8 {
    let mut log: Option<ReopenLog> = None;
    let client = loop {
        if stop_requested.load(Ordering::Acquire) {
            return 0;
        }
        let failed = match Client::start_supervised_full(
            params.clone(),
            Arc::clone(opener),
            watch.cloned(),
            timing,
            sender::SAFETY_PARK,
        ) {
            Ok(c) => break c,
            Err(ClientError::Open(AudioError::UnsupportedFormat(m)) | ClientError::Format(m)) => m,
            Err(e @ (ClientError::Open(_) | ClientError::Audio(_))) => {
                let _ = writeln!(err, "error: {key}: {e}");
                return 1;
            }
            Err(e) => {
                let _ = writeln!(err, "error: {e}");
                return 1;
            }
        };
        let now = Instant::now();
        let log = log.get_or_insert_with(|| ReopenLog::new(now));
        if let Some(attempts) = log.failed(&failed, now) {
            tracing::error!(
                key,
                format = %failed,
                attempts,
                retry_s = timing.retry.as_secs_f64(),
                "unsupported capture format; retrying without connecting (a repeat is logged \
                 at most once per 60 s)"
            );
        }
        let deadline = now + timing.retry;
        while Instant::now() < deadline {
            if stop_requested.load(Ordering::Acquire) {
                return 0;
            }
            thread::sleep(Duration::from_millis(10));
        }
    };
    let mut fatal = false;
    while !stop_requested.load(Ordering::Acquire) {
        if client.stats().session_fatal {
            fatal = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    match client.stop() {
        Ok(()) if fatal => {
            let _ = writeln!(err, "error: client session thread failed (see log)");
            1
        }
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "error: capture stop: {e}");
            1
        }
    }
}

/// The capture backend a `client.capture_mode` selects on this OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// The SPEC §3.6 test source.
    Mock,
    /// WASAPI loopback (Windows: `"loopback"` and `"auto"`).
    Loopback,
    /// Not implemented yet on this OS (exit 1 naming the mode).
    Missing(&'static str),
}

fn capture_backend(mode: CaptureMode) -> Backend {
    let windows = cfg!(windows);
    match mode {
        CaptureMode::Mock => Backend::Mock,
        CaptureMode::Loopback | CaptureMode::Auto if windows => Backend::Loopback,
        CaptureMode::Loopback => Backend::Missing("loopback"),
        CaptureMode::Auto => Backend::Missing("auto"),
        CaptureMode::ProcessTap => Backend::Missing("process_tap"),
        CaptureMode::PipewireSink => Backend::Missing("pipewire_sink"),
    }
}

/// Opens WASAPI loopback capture on `device` (story 534d97) and logs what
/// it opened.
#[cfg(windows)]
fn open_loopback(device: &str) -> Result<Box<dyn AudioCapture>, AudioError> {
    use lanmixer_audio::win_capture::WasapiCapture;
    let capture = WasapiCapture::open(device)?;
    let i = capture.open_info();
    let mmcss = |r: &Result<(), String>| match r {
        Ok(()) => "ok".to_owned(),
        Err(e) => format!("failed: {e}"),
    };
    tracing::info!(
        device = %i.name,
        default = i.is_default,
        fs_in = i.format.sample_rate,
        channels = i.format.channels,
        mix_format = %i.mix_format,
        downmix = i.downmix,
        capture_block_frames = i.period_frames,
        buffer_frames = i.buffer_frames,
        mmcss = %mmcss(&i.mmcss),
        keepalive_period_frames = i.keepalive.period_frames,
        keepalive_buffer_frames = i.keepalive.buffer_frames,
        keepalive_init = %i.keepalive.init,
        keepalive_mmcss = %mmcss(&i.keepalive.mmcss),
        "capture opened (WASAPI loopback with silent keepalive)"
    );
    if let Some(r) = &i.keepalive.refused_period {
        tracing::warn!(
            device = %i.name,
            refused_period_frames = r.period_frames,
            refused_minimum = r.minimum,
            consumed_fps = r.consumed_fps,
            fs_in = i.format.sample_rate,
            keepalive_period_frames = i.keepalive.period_frames,
            "loopback keepalive: the endpoint consumed audio too fast at its smaller period; \
             using its default period"
        );
    }
    Ok(Box::new(capture))
}

/// [`capture_backend`] never selects loopback off Windows; the backstop.
#[cfg(not(windows))]
fn open_loopback(_device: &str) -> Result<Box<dyn AudioCapture>, AudioError> {
    Err(AudioError::InvalidParameter {
        name: "capture_mode",
        message: "\"loopback\" is only supported on Windows".to_owned(),
    })
}
