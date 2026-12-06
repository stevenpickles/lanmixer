//! Client role: captures local audio and streams it to the server.
//!
//! # Threads (Gate 1 decision 2)
//!
//! * **Capture driver**: the [`AudioCapture`] stream's own thread (for
//!   `capture_mode = "mock"`, the wall-clock mock driver; for `"loopback"`,
//!   and `"auto"` on Windows, the WASAPI loopback event loop, which also
//!   runs a silent keepalive render thread). Its callback is
//!   [`CaptureProducer::push_block`](capture::CaptureProducer::push_block):
//!   copy into the SPSC capture ring, count drops, unpark the sender.
//! * **Session thread** (`lanmixer-client-session`): TCP control session,
//!   ping, backoff ([`session`]). Starts one sender per session and gets the
//!   ring consumer back when it joins it.
//! * **Sender thread** (`lanmixer-sender`, one per session): drains the
//!   ring, packetizes, sends UDP ([`sender`]); elevated priority (Windows:
//!   MMCSS "Pro Audio"), reported to the session thread.
//!
//! # API
//!
//! [`Client::start`] takes [`ClientParams`] and an opened (not started)
//! [`AudioCapture`], starts the capture and the session thread, and
//! returns at once; the client then connects and reconnects on its own.
//! [`Client::stop`] stops the capture, ends the session cleanly
//! (`END_OF_STREAM` on the last datagram, then `goodbye shutdown`) and
//! joins. [`Client::stats`] reads the counters in [`ClientStats`].
//!
//! [`run_role`] is the CLI's client role: it builds the client from the
//! validated config and runs until [`request_stop`] is called, or until the
//! capture stream faults (exit 1 naming `client.capture_device`).

pub mod capture;
pub mod sender;
pub mod session;
pub mod uuid;

#[cfg(test)]
mod tests;

use std::fmt;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lanmixer_audio::mock::{MockCapture, MockCaptureParams, Pacing};
use lanmixer_audio::thread_priority::Priority;
use lanmixer_audio::{AudioCapture, AudioError, monotonic_ns};
use lanmixer_protocol::control::{ClientHello, Os, PROTOCOL_VERSION};
use lanmixer_protocol::packet::Packetizer;

use crate::config::{CaptureMode, ClientConfig, Config, Network, ServerAddr};

use capture::capture_ring;
use session::{SessionConfig, run_session_thread};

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
    /// `server_welcome`s received.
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
            Self::Audio(e) => write!(f, "capture failed to start: {e}"),
            Self::Spawn(e) => write!(f, "cannot spawn a client thread: {e}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// A running client. Dropping it stops it like [`Client::stop`].
///
/// `Client` is **not `Send`**: it owns the `Box<dyn AudioCapture>`, and
/// capture streams need not be `Send` (COM objects are apartment-bound).
/// Start, stop and drop it on one thread; run anything that must proceed
/// while [`stop`](Self::stop) blocks (a test's fake server) on another.
pub struct Client {
    capture: Box<dyn AudioCapture>,
    stop: Arc<AtomicBool>,
    session: Option<JoinHandle<()>>,
    stats: Arc<ClientStats>,
    client_uuid: String,
}

impl Client {
    /// Starts `capture` into a fresh capture ring and the session thread,
    /// which connects to the server and reconnects with backoff until
    /// [`stop`](Self::stop).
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
        let format = capture.format();
        let channels = u8::try_from(format.channels)
            .map_err(|_| ClientError::Format(format!("{} channels", format.channels)))?;
        Packetizer::new(format.sample_rate, channels, params.packet_duration_ms).map_err(|e| {
            ClientError::Format(format!(
                "{} Hz, {} channels, {} ms packets: {e}",
                format.sample_rate, channels, params.packet_duration_ms
            ))
        })?;
        let client_uuid = match params.client_uuid {
            Some(u) => u,
            None => uuid::new_v4().map_err(ClientError::Random)?,
        };
        let hello = ClientHello {
            protocol_version: PROTOCOL_VERSION,
            client_uuid: client_uuid.clone(),
            client_name: params.name,
            os: current_os(),
            sample_rate: format.sample_rate,
            channels,
            sample_format: "f32le".to_owned(),
            packet_duration_ms: params.packet_duration_ms,
            capture_block_frames: capture.period_frames(),
        };
        let cfg = SessionConfig {
            bind_ip: params.bind_ip,
            server: params.server,
            hello,
            reconnect_backoff_ms: params.reconnect_backoff_ms,
            dscp_ef: params.dscp_ef,
            sender_safety_park: safety_park,
        };
        let stats = Arc::new(ClientStats::default());
        let (mut producer, consumer, wake) =
            capture_ring(format.sample_rate, format.channels, Arc::clone(&stats));
        capture
            .start(Box::new(move |samples, _info| producer.push_block(samples)))
            .map_err(ClientError::Audio)?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread_stats = Arc::clone(&stats);
        let spawned = thread::Builder::new()
            .name("lanmixer-client-session".to_owned())
            .spawn(move || run_session_thread(&cfg, consumer, wake, &thread_stats, &thread_stop));
        let session = match spawned {
            Ok(h) => h,
            Err(e) => {
                let _ = capture.stop();
                return Err(ClientError::Spawn(e));
            }
        };
        Ok(Self {
            capture,
            stop,
            session: Some(session),
            stats,
            client_uuid,
        })
    }

    /// The `client_uuid` this process sends on every attempt.
    pub fn client_uuid(&self) -> &str {
        &self.client_uuid
    }

    /// The live counters.
    pub fn stats(&self) -> ClientStatsSnapshot {
        self.stats.snapshot()
    }

    /// True once the capture stream has failed by itself (a device error,
    /// [`AudioCapture::is_faulted`]). The client keeps its session but sends
    /// nothing more; the owner should [`stop`](Self::stop) it, which
    /// returns the error.
    pub fn capture_faulted(&self) -> bool {
        self.capture.is_faulted()
    }

    /// Stops cleanly: stops the capture (so no frame arrives after the
    /// final drain), then the session thread sends the remaining frames
    /// with `END_OF_STREAM`, sends `goodbye shutdown` and exits. Blocks
    /// for at most about 3 s (a connect in progress, plus the 1 s
    /// goodbye linger).
    ///
    /// # Errors
    ///
    /// The capture backend's stop error; the client is stopped anyway.
    pub fn stop(mut self) -> Result<(), AudioError> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<(), AudioError> {
        let captured = self.capture.stop();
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
/// `client.capture_device` (an open error, or a capture fault while
/// running, exits 1 naming `client.capture_device`); every other mode
/// exits 1 as not implemented yet.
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
    let capture: Box<dyn AudioCapture> = match capture_backend(client.capture_mode) {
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
                ..MockCaptureParams::default()
            };
            match MockCapture::new(&mock_params, &Pacing::WallClock) {
                Ok(c) => Box::new(c),
                Err(e) => {
                    let _ = writeln!(err, "error: client.mock: {e}");
                    return 1;
                }
            }
        }
        Backend::Loopback => match open_loopback(&client.capture_device) {
            Ok(c) => c,
            Err(e) => {
                let _ = writeln!(err, "error: client.capture_device: {e}");
                return 1;
            }
        },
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
    run_client(params, capture, &STOP_REQUESTED, err)
}

/// Starts the client on `capture` and runs it until `stop_requested`, a
/// fatal session error or a capture fault; returns the exit code. The
/// body of [`run_role`] after the capture is open.
fn run_client(
    params: ClientParams,
    capture: Box<dyn AudioCapture>,
    stop_requested: &AtomicBool,
    err: &mut dyn Write,
) -> u8 {
    let client = match Client::start(params, capture) {
        Ok(c) => c,
        Err(e) => {
            let _ = writeln!(err, "error: {e}");
            return 1;
        }
    };
    let mut fatal = false;
    let mut capture_fault = false;
    while !stop_requested.load(Ordering::Acquire) {
        if client.stats().session_fatal {
            fatal = true;
            break;
        }
        if client.capture_faulted() {
            capture_fault = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    match client.stop() {
        Err(e) if capture_fault => {
            let _ = writeln!(err, "error: client.capture_device: capture failed: {e}");
            1
        }
        Ok(()) if capture_fault => {
            let _ = writeln!(err, "error: client.capture_device: capture failed");
            1
        }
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
