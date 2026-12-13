//! Client control session: TCP connect, hello, welcome, ping, goodbye and
//! reconnect backoff (SPEC §4.A.5 client side, §4.A.6).
//!
//! [`run_session_thread`] is the body of the session thread (Gate 1
//! decision 2). Each attempt:
//!
//! 1. Connects from `bind_ip:0` with a 2 s connect timeout and sends
//!    `client_hello`.
//! 2. Waits up to 2 s for `server_welcome`, sending **nothing** meanwhile
//!    (a parked admission that receives a frame answers `protocol_error`).
//!    A stop request or the 2 s timeout in this phase closes the socket
//!    without a `goodbye` for the same reason. A `protocol_version` other
//!    than 1 gets `goodbye version_mismatch`.
//! 3. On welcome: opens the UDP socket (`bind_ip:0`), starts the session's
//!    sender thread (which elevates itself and discards stale ring
//!    content), logs `session started` with `sender_priority`,
//!    `capture_priority` (the outcome of the capture started last, not
//!    cleared when the capture is lost: the mock capture's driver thread
//!    elevates itself; `none` for a capture with no outcome, such as the
//!    loopback) and `dscp_ef`, registers the sender as the capture
//!    callback's wake target, and pings every
//!    `heartbeat_interval_ms`, the first ping right away. No `pong` for
//!    3 × the interval since the last one (or since the welcome) ends the
//!    session with `goodbye timeout`. A session without a capture (it was
//!    lost and is not back yet) sends pings only. The summary line
//!    after the session is `session ended` when `session started` was
//!    logged and `session ended before start` when the audio socket or the
//!    first `step` failed first; `sessions` counts the welcome either way.
//! 4. A server `goodbye`, EOF, an I/O error or a protocol error ends the
//!    session; the sender stops without `END_OF_STREAM` (the server has
//!    released the slot or is about to). A stop request instead finishes
//!    the sender with `END_OF_STREAM` and then sends `goodbye shutdown`.
//!
//! # Capture re-init (story fc1f21, SPEC §4.B.5, §6.2)
//!
//! The capture thread ([`super::supervisor`]) sends [`CaptureEvent`]s; the
//! session thread applies them every loop tick (2 ms) in a session, while
//! it waits for a welcome, and before each connect.
//!
//! * [`CaptureEvent::Lost`]: a running sender ends its timeline as §4.B.4
//!   case 3 (the remaining frames with `END_OF_STREAM` on the last
//!   datagram, then the EOS marker, 3 copies; nothing if it never sent a
//!   datagram) and is joined; the old ring is dropped. The control session
//!   stays up: pings continue, no `goodbye`, no reconnect.
//! * [`CaptureEvent::Ready`]: the `client_hello` for later attempts is
//!   rebuilt from the new format (`sample_rate`, `channels`,
//!   `capture_block_frames`). With a live session the thread then sends
//!   `format_update` (`stream_epoch` = previous + 1, wrapping 255 → 0) and
//!   starts a new sender at the new epoch, whose `seq` continues from the
//!   old sender's last datagram + 1 and whose `frame_index` starts at 0. A
//!   re-init always sends `format_update`, even with an unchanged format.
//!   A failed `format_update` send ends the session like a failed ping.
//! * Every capture has a generation. A session knows the generation of
//!   its hello; when a capture of another generation is present and no
//!   sender runs, it announces it first. So a re-init between the hello
//!   and the welcome sends nothing while waiting and `format_update`
//!   (epoch 1) right after the welcome, before the first datagram; a
//!   re-init with no session changes only the next hello (epoch 0).
//!
//! Between attempts the thread waits the [`Backoff`] delay, interruptibly.
//! After sending `goodbye`, the thread flushes, shuts down its write half
//! and drains the read half until EOF or 1 s, so the peer reads the
//! goodbye before the socket closes.
//!
//! The control socket is non-blocking and every wait on it is a 2 ms sleep.
//! It has no `SO_RCVTIMEO`: on Windows a receive whose timeout expires while
//! data arrives can fail with `WSA_IO_PENDING` (997) and lose that data.
//!
//! With `network.dscp_ef = true` both sockets are marked DSCP EF before
//! use (the TCP socket before its connect, so the SYN carries it; see
//! [`crate::dscp`]). `dscp_ef=on|off|failed` on the `session started` line
//! covers both.
//!
//! A sender priority that is not elevated is logged at `warn` once per
//! process, not once per reconnect, and is never fatal.
//!
//! Logging uses `tracing`; this is a control thread, not an audio thread
//! (Gate 1 decision 11).

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use lanmixer_audio::monotonic_ns;
use lanmixer_audio::thread_priority::Priority;
use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FormatUpdate, FrameDecoder, Goodbye, GoodbyeReason, MAX_PAYLOAD,
    Ping, ProtocolError, ServerWelcome, Versioned, encode_frame,
};
use lanmixer_protocol::packet::Packetizer;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use tracing::{error, info, warn};

use super::ClientStats;
use super::capture::WakeRegistrar;
use super::sender::{SenderMode, SenderThread, StreamParams, UdpSink, spawn_sender};
use super::supervisor::{CaptureEvent, CaptureLink, LinkFormat};
use crate::dscp::{self, Dscp};

/// Connect timeout (SPEC §4.A.5 client step 1, §4.A.6).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Welcome timeout (SPEC §4.A.5 client step 2, §4.A.6).
pub const WELCOME_TIMEOUT: Duration = Duration::from_secs(2);
/// Send timeout (SPEC §4.A.6): a send that makes no progress for this long
/// fails.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// Reconnect backoff cap in ms (SPEC §4.A.5 step 4, §4.A.6).
pub const BACKOFF_CAP_MS: u32 = 5000;
/// Missed-pong multiple of the heartbeat interval (SPEC §4.A.6).
pub const HEARTBEAT_LOSS_INTERVALS: u32 = 3;
/// Sleep when the non-blocking control socket is not ready: the session
/// loop's tick.
const TICK: Duration = Duration::from_millis(2);
/// How long to drain the read half after sending `goodbye` (§4.A.3).
const CLOSE_LINGER: Duration = Duration::from_secs(1);

/// How a connection attempt ended. Drives the [`Backoff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptEnd {
    /// Connect, hello or welcome failed (no `server_welcome`).
    Failed,
    /// `version_mismatch` either way: wait at the cap.
    VersionMismatch,
    /// A session was welcomed and has since ended.
    SessionEnded,
    /// Stop was requested.
    Stopped,
    /// The runtime cannot continue (a thread could not be spawned).
    Fatal,
}

/// Reconnect backoff (SPEC §4.A.5 step 4): the delay starts at
/// `reconnect_backoff_ms`, doubles after each failed attempt up to
/// [`BACKOFF_CAP_MS`], and resets after a `server_welcome`. After
/// `version_mismatch` every wait is at the cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    initial_ms: u32,
    current_ms: u32,
}

impl Backoff {
    /// Starts at `initial_ms` (clamped to the cap).
    pub fn new(initial_ms: u32) -> Self {
        let initial_ms = initial_ms.min(BACKOFF_CAP_MS);
        Self {
            initial_ms,
            current_ms: initial_ms,
        }
    }

    /// Returns the delay to wait after an attempt that ended with `end`,
    /// and updates the state for the next one.
    ///
    /// * `SessionEnded`: reset, then wait the initial delay. The next
    ///   failure waits the initial delay too, and doubling resumes from
    ///   there ("doubles after each failed attempt").
    /// * `Failed`: wait the current delay, then double it (capped).
    /// * `VersionMismatch`: wait the cap, and stay there.
    pub fn after(&mut self, end: AttemptEnd) -> Duration {
        let wait = match end {
            AttemptEnd::SessionEnded => {
                self.current_ms = self.initial_ms;
                self.current_ms
            }
            AttemptEnd::VersionMismatch => {
                self.current_ms = BACKOFF_CAP_MS;
                BACKOFF_CAP_MS
            }
            AttemptEnd::Failed | AttemptEnd::Stopped | AttemptEnd::Fatal => {
                let w = self.current_ms;
                self.current_ms = self.current_ms.saturating_mul(2).min(BACKOFF_CAP_MS);
                w
            }
        };
        Duration::from_millis(u64::from(wait))
    }
}

/// Everything the session thread needs that does not change between
/// attempts.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Local address for the TCP and UDP sockets (`network.bind_ip`).
    pub bind_ip: Ipv4Addr,
    /// Server control endpoint (`network.server_addr`).
    pub server: SocketAddrV4,
    /// The first hello (same `client_uuid` on every attempt). Its format
    /// fields follow the capture: a capture re-init rebuilds them.
    pub hello: ClientHello,
    /// `client.reconnect_backoff_ms`.
    pub reconnect_backoff_ms: u32,
    /// `network.dscp_ef`.
    pub dscp_ef: bool,
    /// The sender's safety-net park timeout ([`SAFETY_PARK`](super::sender::SAFETY_PARK) in the
    /// runtime). Tests raise it to prove the capture wake drives the sender.
    pub sender_safety_park: Duration,
}

/// The session thread's view of the capture: the current link (absent
/// while the capture is away or lent to a sender), the hello built from
/// the latest capture, and the capture generation (incremented by every
/// [`CaptureEvent::Ready`]).
struct CaptureSide {
    events: Receiver<CaptureEvent>,
    link: Option<CaptureLink>,
    hello: ClientHello,
    generation: u64,
}

impl CaptureSide {
    /// Applies one event while no sender runs.
    fn apply(&mut self, ev: CaptureEvent) {
        match ev {
            CaptureEvent::Lost => {
                // The consumer of a stopped capture's ring is dropped here,
                // on the session thread.
                self.link = None;
            }
            CaptureEvent::Ready(link) => {
                self.hello.sample_rate = link.format.sample_rate;
                self.hello.channels = link.format.channels;
                self.hello.capture_block_frames = link.format.period_frames;
                self.generation = self.generation.wrapping_add(1);
                self.link = Some(link);
            }
        }
    }

    /// Applies every queued event (no sender runs).
    fn drain(&mut self) {
        while let Ok(ev) = self.events.try_recv() {
            self.apply(ev);
        }
    }
}

/// Body of the session thread: attempts, sessions and backoff until `stop`
/// is set. The thread is unparked by whoever sets `stop`. `link` is the
/// running capture; `events` brings capture faults and re-inits from the
/// capture thread ([`super::supervisor`]).
pub fn run_session_thread(
    cfg: &SessionConfig,
    link: CaptureLink,
    events: Receiver<CaptureEvent>,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
) {
    let mut backoff = Backoff::new(cfg.reconnect_backoff_ms);
    let mut side = CaptureSide {
        events,
        link: Some(link),
        hello: cfg.hello.clone(),
        generation: 0,
    };
    while !stop.load(Ordering::Acquire) {
        stats.connect_attempts.fetch_add(1, Ordering::Relaxed);
        let end = attempt(cfg, &mut side, stats, stop);
        if end == AttemptEnd::Fatal {
            error!("client session thread stopped after a fatal error");
            stats.session_fatal.store(true, Ordering::Release);
            break;
        }
        if end == AttemptEnd::Stopped {
            break;
        }
        let delay = backoff.after(end);
        info!(
            delay_ms = delay.as_millis() as u64,
            "reconnecting after backoff"
        );
        wait_or_stop(delay, stop);
    }
}

/// Parks until `delay` has passed or `stop` is set.
fn wait_or_stop(delay: Duration, stop: &AtomicBool) {
    let deadline = Instant::now() + delay;
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::park_timeout(deadline - now);
    }
}

fn attempt(
    cfg: &SessionConfig,
    side: &mut CaptureSide,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
) -> AttemptEnd {
    // A re-init during the backoff changes this hello (epoch 0).
    side.drain();
    let (mut conn, dscp_tcp) = match Conn::connect(cfg.bind_ip, cfg.server, cfg.dscp_ef) {
        Ok(c) => c,
        Err(e) => {
            warn!(server = %cfg.server, error = %e, "control connect failed");
            return AttemptEnd::Failed;
        }
    };
    side.drain();
    let hello_generation = side.generation;
    if let Err(e) = conn.send(&ControlMessage::ClientHello(side.hello.clone())) {
        warn!(error = %e, "sending client_hello failed");
        return AttemptEnd::Failed;
    }
    let (conn, welcome) = match await_welcome(conn, side, stop) {
        Ok(cw) => cw,
        Err(end) => return end,
    };
    stats.sessions.fetch_add(1, Ordering::Relaxed);
    let mut started = false;
    let end = run_session(
        conn,
        &welcome,
        dscp_tcp,
        hello_generation,
        cfg,
        side,
        stats,
        stop,
        &mut started,
    );
    let s = stats.snapshot();
    // Same fields either way; only the message differs, so a summary
    // never reads as the end of a session whose start was not logged.
    macro_rules! summary {
        ($msg:literal) => {
            info!(
                session_id = welcome.session_id,
                datagrams_sent = s.datagrams_sent,
                send_errors = s.send_errors,
                dropped_frames = s.dropped_frames,
                capture_faults = s.capture_faults,
                capture_reopens = s.capture_reopens,
                capture_default_follows = s.capture_default_follows,
                capture_open_failures = s.capture_open_failures,
                format_updates = s.format_updates,
                $msg
            )
        };
    }
    if started {
        summary!("session ended");
    } else {
        summary!("session ended before start");
    }
    end
}

fn await_welcome(
    mut conn: Conn,
    side: &mut CaptureSide,
    stop: &AtomicBool,
) -> Result<(Conn, ServerWelcome), AttemptEnd> {
    let deadline = Instant::now() + WELCOME_TIMEOUT;
    loop {
        // Before the welcome the client sends nothing, not even a goodbye:
        // a parked admission (§4.A.5) treats any frame as protocol_error.
        // A capture re-init meanwhile is announced after the welcome.
        side.drain();
        if stop.load(Ordering::Acquire) {
            conn.close_now();
            return Err(AttemptEnd::Stopped);
        }
        if Instant::now() >= deadline {
            warn!("no server_welcome within 2 s");
            conn.close_now();
            return Err(AttemptEnd::Failed);
        }
        match conn.poll() {
            Recv::Idle => {}
            Recv::Msg(ControlMessage::ServerWelcome(w)) => {
                if w.udp_port == 0 {
                    warn!("server_welcome with udp_port 0");
                    conn.close_with(
                        GoodbyeReason::ProtocolError,
                        None,
                        Some("udp_port 0 is invalid"),
                    );
                    return Err(AttemptEnd::Failed);
                }
                return Ok((conn, w));
            }
            Recv::Msg(ControlMessage::Goodbye(g)) => {
                log_server_goodbye(&g);
                conn.close_now();
                return Err(if g.reason == GoodbyeReason::VersionMismatch {
                    AttemptEnd::VersionMismatch
                } else {
                    AttemptEnd::Failed
                });
            }
            Recv::Msg(other) => {
                warn!(message = ?other, "unexpected message before server_welcome");
                conn.close_with(
                    GoodbyeReason::ProtocolError,
                    None,
                    Some("expected server_welcome"),
                );
                return Err(AttemptEnd::Failed);
            }
            // Only a welcome's version is a mismatch (SPEC §4.A.2); a bad
            // version in any other message takes the protocol-error path.
            Recv::Protocol(ProtocolError::VersionMismatch {
                message: Versioned::ServerWelcome,
                version,
            }) => {
                error!(
                    protocol_version = version,
                    "server speaks an unsupported protocol_version"
                );
                conn.close_with(
                    GoodbyeReason::VersionMismatch,
                    None,
                    Some("client supports protocol_version 1"),
                );
                return Err(AttemptEnd::VersionMismatch);
            }
            Recv::Protocol(e) => {
                warn!(error = %e, "control protocol violation by the server");
                conn.close_with(GoodbyeReason::ProtocolError, None, None);
                return Err(AttemptEnd::Failed);
            }
            Recv::Eof => {
                warn!("server closed the control connection before server_welcome");
                return Err(AttemptEnd::Failed);
            }
            Recv::Io(e) => {
                warn!(error = %e, "control read failed");
                return Err(AttemptEnd::Failed);
            }
        }
    }
}

/// Latch of the sender-priority warning: once per process.
static SENDER_PRIORITY_WARNED: AtomicBool = AtomicBool::new(false);

/// A sender running on the capture link it borrowed.
struct Running {
    sender: SenderThread,
    wake: WakeRegistrar,
    format: LinkFormat,
}

/// The stream state of one session: the current epoch, the `seq` the
/// next sender starts at, and the capture generation the server knows
/// (from the hello or the last `format_update`).
struct Stream {
    client_id: u16,
    session_id: u32,
    /// The session's audio socket; each sender gets a clone of it.
    socket: UdpSocket,
    dest: SocketAddr,
    epoch: u8,
    next_seq: u32,
    announced: u64,
    running: Option<Running>,
}

impl Stream {
    /// Finishes the running sender in `mode` and returns its link to
    /// `side` (unless the capture was lost: then its ring is dropped).
    fn finish(&mut self, mode: SenderMode, side: &mut CaptureSide) {
        if let Some(r) = self.running.take() {
            let (ring, next_seq) = r.sender.finish(mode);
            self.next_seq = next_seq;
            if mode != SenderMode::CaptureLost {
                side.link = Some(CaptureLink {
                    ring,
                    wake: r.wake,
                    format: r.format,
                });
            }
        }
    }

    /// Ends the session after a failed [`step`](Self::step): the sender
    /// stops without `END_OF_STREAM`; a fatal error says `goodbye
    /// shutdown`, a failed `format_update` send (a broken connection)
    /// closes like a failed ping.
    fn fail(
        &mut self,
        end: AttemptEnd,
        conn: Conn,
        sid: Option<u32>,
        side: &mut CaptureSide,
    ) -> AttemptEnd {
        self.finish(SenderMode::Abort, side);
        if end == AttemptEnd::Fatal {
            conn.close_with(GoodbyeReason::Shutdown, sid, None);
        }
        end
    }

    /// Applies queued capture events: a lost capture ends the running
    /// sender's timeline (§4.B.4 case 3). Then, with a capture and no
    /// sender, announces a new capture with `format_update` (§4.B.5) and
    /// starts a sender at the current epoch.
    fn step(
        &mut self,
        conn: &mut Conn,
        cfg: &SessionConfig,
        side: &mut CaptureSide,
        stats: &Arc<ClientStats>,
    ) -> Result<(), AttemptEnd> {
        while let Ok(ev) = side.events.try_recv() {
            // A Ready without a Lost first cannot happen; end the old
            // timeline anyway.
            self.finish(SenderMode::CaptureLost, side);
            side.apply(ev);
        }
        if self.running.is_some() || side.link.is_none() {
            return Ok(());
        }
        if side.generation != self.announced {
            let Some(format) = side.link.as_ref().map(|l| l.format) else {
                return Ok(());
            };
            let epoch = self.epoch.wrapping_add(1);
            let update = FormatUpdate {
                session_id: self.session_id,
                stream_epoch: epoch,
                sample_rate: format.sample_rate,
                channels: format.channels,
            };
            if let Err(e) = conn.send(&ControlMessage::FormatUpdate(update)) {
                warn!(error = %e, "sending format_update failed");
                return Err(AttemptEnd::SessionEnded);
            }
            stats.format_updates.fetch_add(1, Ordering::Relaxed);
            info!(
                session_id = self.session_id,
                stream_epoch = epoch,
                fs_in = format.sample_rate,
                channels = format.channels,
                first_seq = self.next_seq,
                "format_update sent"
            );
            self.epoch = epoch;
            self.announced = side.generation;
        }
        self.start_sender(cfg, side, stats)
    }

    fn start_sender(
        &mut self,
        cfg: &SessionConfig,
        side: &mut CaptureSide,
        stats: &Arc<ClientStats>,
    ) -> Result<(), AttemptEnd> {
        let Some(link) = side.link.take() else {
            return Ok(());
        };
        let f = link.format;
        let packetizer =
            match Packetizer::new(f.sample_rate, f.channels, side.hello.packet_duration_ms) {
                Ok(p) => p,
                Err(e) => {
                    // Checked when the capture was opened; unreachable.
                    error!(error = %e, "stream format cannot be packetized");
                    return Err(AttemptEnd::Fatal);
                }
            };
        let params = StreamParams {
            client_id: self.client_id,
            session_id: self.session_id,
            sample_rate: f.sample_rate,
            channels: f.channels,
            packetizer,
            stream_epoch: self.epoch,
            first_seq: self.next_seq,
        };
        let socket = match self.socket.try_clone() {
            Ok(s) => s,
            Err(e) => {
                error!(error = %e, "cannot clone the audio socket");
                side.link = Some(link);
                return Err(AttemptEnd::SessionEnded);
            }
        };
        let sink = UdpSink {
            socket,
            dest: self.dest,
        };
        let CaptureLink { ring, wake, format } = link;
        let sender = match spawn_sender(
            params,
            ring,
            Box::new(sink),
            Arc::clone(stats),
            cfg.sender_safety_park,
        ) {
            Ok(s) => s,
            Err(e) => {
                error!(error = %e, "cannot spawn the sender thread");
                return Err(AttemptEnd::Fatal);
            }
        };
        let priority = sender.priority();
        stats
            .sender_priority
            .store(priority.map_or(0, Priority::to_bits), Ordering::Relaxed);
        match priority {
            Some(Priority::Elevated | Priority::Unsupported) => {}
            _ if !dscp::first_time(&SENDER_PRIORITY_WARNED) => {}
            Some(Priority::Failed(e)) => {
                warn!(error = %e, "sender thread priority not elevated; continuing (logged once)");
            }
            None => {
                warn!("the sender thread did not report its priority; continuing (logged once)");
            }
        }
        let mut wake = wake;
        if !wake.register(sender.thread().clone()) {
            warn!("capture wake mailbox full; the sender relies on its safety timeout");
        }
        self.running = Some(Running {
            sender,
            wake,
            format,
        });
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn run_session(
    mut conn: Conn,
    w: &ServerWelcome,
    dscp_tcp: Dscp,
    hello_generation: u64,
    cfg: &SessionConfig,
    side: &mut CaptureSide,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
    started: &mut bool,
) -> AttemptEnd {
    let sid = Some(w.session_id);
    let (socket, dscp_udp) = match open_udp(cfg.bind_ip, cfg.dscp_ef) {
        Ok(s) => s,
        Err(e) => {
            error!(bind_ip = %cfg.bind_ip, error = %e, "network.bind_ip: cannot open the audio socket");
            conn.close_with(GoodbyeReason::Shutdown, sid, Some("audio socket failed"));
            return AttemptEnd::SessionEnded;
        }
    };
    let mut stream = Stream {
        client_id: w.client_id,
        session_id: w.session_id,
        socket,
        dest: SocketAddr::V4(SocketAddrV4::new(*cfg.server.ip(), w.udp_port)),
        epoch: 0,
        next_seq: 0,
        announced: hello_generation,
        running: None,
    };
    // A capture re-init between the hello and the welcome is announced
    // here, before the first datagram.
    if let Err(end) = stream.step(&mut conn, cfg, side, stats) {
        return stream.fail(end, conn, sid, side);
    }
    let priority = stream.running.as_ref().map(|r| r.sender.priority());
    info!(
        client_id = w.client_id,
        session_id = w.session_id,
        udp_port = w.udp_port,
        server_sample_rate = w.server_sample_rate,
        heartbeat_interval_ms = w.heartbeat_interval_ms,
        sender_priority = %match priority {
            Some(p) => p.map_or("failed", Priority::label),
            None => "none (no capture)",
        },
        capture_priority = %stats
            .snapshot()
            .capture_priority
            .map_or("none", Priority::label),
        dscp_ef = %dscp_tcp.and(dscp_udp).label(),
        "session started"
    );
    *started = true;

    let interval = Duration::from_millis(u64::from(w.heartbeat_interval_ms));
    let loss = interval * HEARTBEAT_LOSS_INTERVALS;
    let welcomed_at = Instant::now();
    let mut next_ping = welcomed_at;
    let mut last_pong = welcomed_at;
    let mut ping_seq = 0u32;
    let mut last_rtt_us: Option<u64> = None;
    loop {
        if stop.load(Ordering::Acquire) {
            stream.finish(SenderMode::FinishEos, side);
            conn.close_with(GoodbyeReason::Shutdown, sid, None);
            return AttemptEnd::Stopped;
        }
        if let Err(end) = stream.step(&mut conn, cfg, side, stats) {
            return stream.fail(end, conn, sid, side);
        }
        let now = Instant::now();
        if now.duration_since(last_pong) >= loss {
            warn!(
                session_id = w.session_id,
                "no pong for 3 heartbeat intervals; disconnecting"
            );
            stream.finish(SenderMode::Abort, side);
            conn.close_with(GoodbyeReason::Timeout, sid, Some("no pong"));
            return AttemptEnd::SessionEnded;
        }
        if now >= next_ping {
            let ping = Ping {
                seq: ping_seq,
                client_monotonic_us: monotonic_ns() / 1000,
                last_rtt_us,
            };
            if let Err(e) = conn.send(&ControlMessage::Ping(ping)) {
                warn!(error = %e, "sending ping failed");
                stream.finish(SenderMode::Abort, side);
                return AttemptEnd::SessionEnded;
            }
            ping_seq = ping_seq.wrapping_add(1);
            next_ping += interval;
            if next_ping <= now {
                next_ping = now + interval;
            }
        }
        match conn.poll() {
            Recv::Idle => {}
            Recv::Msg(ControlMessage::Pong(p)) => {
                last_pong = Instant::now();
                last_rtt_us = Some((monotonic_ns() / 1000).saturating_sub(p.client_monotonic_us));
                stats.pongs.fetch_add(1, Ordering::Relaxed);
            }
            Recv::Msg(ControlMessage::Goodbye(g)) => {
                log_server_goodbye(&g);
                stream.finish(SenderMode::Abort, side);
                conn.close_now();
                return if g.reason == GoodbyeReason::VersionMismatch {
                    AttemptEnd::VersionMismatch
                } else {
                    AttemptEnd::SessionEnded
                };
            }
            Recv::Msg(other) => {
                warn!(message = ?other, "unexpected message in session");
                stream.finish(SenderMode::Abort, side);
                conn.close_with(
                    GoodbyeReason::ProtocolError,
                    sid,
                    Some("unexpected message"),
                );
                return AttemptEnd::SessionEnded;
            }
            Recv::Protocol(e) => {
                warn!(error = %e, "control protocol violation by the server");
                stream.finish(SenderMode::Abort, side);
                // No message is awaited in a session, so a bad version is
                // a protocol_error too (SPEC §4.A.2), as on the server.
                conn.close_with(GoodbyeReason::ProtocolError, sid, None);
                return AttemptEnd::SessionEnded;
            }
            Recv::Eof => {
                warn!("server closed the control connection");
                stream.finish(SenderMode::Abort, side);
                return AttemptEnd::SessionEnded;
            }
            Recv::Io(e) => {
                warn!(error = %e, "control read failed");
                stream.finish(SenderMode::Abort, side);
                return AttemptEnd::SessionEnded;
            }
        }
    }
}

fn log_server_goodbye(g: &Goodbye) {
    let msg = g.message.as_deref().unwrap_or("");
    match g.reason {
        GoodbyeReason::VersionMismatch => {
            error!(message = msg, "server refused: version_mismatch");
        }
        GoodbyeReason::Unknown => {
            warn!(
                message = msg,
                "server goodbye with an unknown reason (protocol_error)"
            );
        }
        reason => warn!(?reason, message = msg, "server goodbye"),
    }
}

/// Opens the audio socket on `bind_ip:0` (socket2 for creation, then std;
/// Gate 1 decision 3), marked DSCP EF when `dscp_ef`.
pub(crate) fn open_udp(bind_ip: Ipv4Addr, dscp_ef: bool) -> io::Result<(UdpSocket, Dscp)> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    let dscp = dscp::mark(&s, "client UDP", dscp_ef);
    s.bind(&SockAddr::from(SocketAddrV4::new(bind_ip, 0)))?;
    Ok((s.into(), dscp))
}

/// Result of one [`Conn::poll`].
enum Recv {
    /// No complete frame within one tick.
    Idle,
    Msg(ControlMessage),
    Protocol(ProtocolError),
    Eof,
    Io(io::Error),
}

/// A control connection: non-blocking socket and the incremental frame
/// decoder.
pub(crate) struct Conn {
    pub(crate) stream: TcpStream,
    decoder: FrameDecoder,
    buf: Box<[u8]>,
    start: usize,
    end: usize,
}

impl Conn {
    /// Connects from `bind_ip:0`, marked DSCP EF before the connect (so
    /// the SYN carries it) when `dscp_ef`.
    pub(crate) fn connect(
        bind_ip: Ipv4Addr,
        server: SocketAddrV4,
        dscp_ef: bool,
    ) -> io::Result<(Self, Dscp)> {
        let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        s.bind(&SockAddr::from(SocketAddrV4::new(bind_ip, 0)))?;
        let dscp = dscp::mark(&s, "client TCP", dscp_ef);
        s.connect_timeout(&SockAddr::from(server), CONNECT_TIMEOUT)?;
        let stream: TcpStream = s.into();
        stream.set_nodelay(true)?;
        Ok((Self::new(stream)?, dscp))
    }

    fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(),
            buf: vec![0u8; MAX_PAYLOAD + 4].into_boxed_slice(),
            start: 0,
            end: 0,
        })
    }

    /// Sends one frame, waiting for buffer space up to [`SEND_TIMEOUT`]
    /// without progress.
    fn send(&mut self, msg: &ControlMessage) -> io::Result<()> {
        let frame = encode_frame(msg).map_err(|e| io::Error::other(e.to_string()))?;
        let mut rest = frame.as_slice();
        let mut progress = Instant::now();
        while !rest.is_empty() {
            match self.stream.write(rest) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    rest = rest.get(n..).unwrap_or(&[]);
                    progress = Instant::now();
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if progress.elapsed() >= SEND_TIMEOUT {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    thread::sleep(TICK);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Returns the next complete message, or `Idle` after one [`TICK`]
    /// without data.
    fn poll(&mut self) -> Recv {
        loop {
            if self.start < self.end {
                let Some(pending) = self.buf.get(self.start..self.end) else {
                    return Recv::Io(io::Error::other("read cursor out of range"));
                };
                let mut input = pending;
                let before = input.len();
                let r = self.decoder.decode(&mut input);
                self.start += before - input.len();
                match r {
                    Ok(Some(m)) => return Recv::Msg(m),
                    Ok(None) => {}
                    Err(e) => return Recv::Protocol(e),
                }
            }
            self.start = 0;
            self.end = 0;
            match self.stream.read(&mut self.buf) {
                Ok(0) => return Recv::Eof,
                Ok(n) => self.end = n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(TICK);
                    return Recv::Idle;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Recv::Io(e),
            }
        }
    }

    /// Sends `goodbye`, flushes, shuts the write half down and drains the
    /// read half until EOF or [`CLOSE_LINGER`] (SPEC §4.A.3).
    fn close_with(mut self, reason: GoodbyeReason, session_id: Option<u32>, message: Option<&str>) {
        let bye = ControlMessage::Goodbye(Goodbye {
            reason,
            session_id,
            message: message.map(str::to_owned),
        });
        if self.send(&bye).is_err() {
            return;
        }
        let _ = self.stream.flush();
        let _ = self.stream.shutdown(Shutdown::Write);
        let deadline = Instant::now() + CLOSE_LINGER;
        let mut sink = [0u8; 512];
        while Instant::now() < deadline {
            match self.stream.read(&mut sink) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(TICK),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    }

    /// Closes without sending anything (after the server's `goodbye`).
    fn close_now(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A [`Conn`] and its peer (blocking).
    fn pair() -> (Conn, TcpStream) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let a = TcpStream::connect(l.local_addr().expect("addr")).expect("connect");
        let (b, _) = l.accept().expect("accept");
        (Conn::new(a).expect("conn"), b)
    }

    fn ping(seq: u32) -> ControlMessage {
        ControlMessage::Ping(Ping {
            seq,
            client_monotonic_us: u64::from(seq),
            last_rtt_us: None,
        })
    }

    /// Polls until something other than `Idle` arrives (5 s at most).
    fn next(conn: &mut Conn) -> Recv {
        let t = Instant::now();
        loop {
            match conn.poll() {
                Recv::Idle => assert!(t.elapsed() < Duration::from_secs(5), "nothing arrived"),
                other => return other,
            }
        }
    }

    /// More than the socket buffers hold, to a peer that starts reading
    /// late: partial and blocked writes resume where they stopped.
    #[test]
    fn a_blocked_send_resumes_without_losing_bytes() {
        const N: u32 = 200_000;
        let (mut conn, mut peer) = pair();
        let reader = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            let mut dec = FrameDecoder::new();
            let mut buf = vec![0u8; 64 * 1024];
            let mut pending: Vec<u8> = Vec::new();
            let mut expect = 0u32;
            loop {
                let n = peer.read(&mut buf).expect("read");
                if n == 0 {
                    return expect;
                }
                pending.extend_from_slice(buf.get(..n).expect("read length"));
                let mut input = pending.as_slice();
                while let Some(m) = dec.decode(&mut input).expect("valid frames") {
                    assert_eq!(m, ping(expect));
                    expect += 1;
                }
                let used = pending.len() - input.len();
                pending.drain(..used);
            }
        });
        let (mut slowest, t) = (Duration::ZERO, Instant::now());
        let mut last = t;
        for seq in 0..N {
            conn.send(&ping(seq)).expect("send");
            slowest = slowest.max(last.elapsed());
            last = Instant::now();
        }
        conn.close_now();
        assert_eq!(reader.join().expect("reader"), N);
        // The writer did wait for the late reader.
        assert!(slowest >= Duration::from_millis(50), "never blocked");
    }

    /// A peer that never reads: the send fails after the 2 s timeout.
    #[test]
    fn a_send_without_progress_times_out() {
        let (mut conn, _peer) = pair();
        let (e, took) = loop {
            let t = Instant::now();
            if let Err(e) = conn.send(&ping(0)) {
                break (e, t.elapsed());
            }
        };
        assert_eq!(e.kind(), io::ErrorKind::TimedOut);
        assert!(
            took >= SEND_TIMEOUT && took < SEND_TIMEOUT * 2,
            "after {took:?}"
        );
    }

    /// Poll returns after one tick without data, reassembles a split frame
    /// and reports EOF.
    #[test]
    fn poll_is_non_blocking() {
        let (mut conn, mut peer) = pair();
        let t = Instant::now();
        assert!(matches!(conn.poll(), Recv::Idle));
        assert!(t.elapsed() < Duration::from_millis(500));
        let frame = encode_frame(&ping(7)).expect("encode");
        let (head, tail) = frame.split_at(5);
        peer.write_all(head).expect("write");
        thread::sleep(Duration::from_millis(20));
        assert!(matches!(conn.poll(), Recv::Idle));
        peer.write_all(tail).expect("write");
        assert!(matches!(next(&mut conn), Recv::Msg(m) if m == ping(7)));
        drop(peer);
        assert!(matches!(next(&mut conn), Recv::Eof));
    }

    /// The linger loop leaves at the peer's close, or after 1 s.
    #[test]
    fn close_with_lingers_until_eof_or_1_s() {
        let (conn, mut peer) = pair();
        let closer = thread::spawn(move || {
            let mut all = Vec::new();
            peer.read_to_end(&mut all).expect("read");
            thread::sleep(Duration::from_millis(100));
            all
        });
        let t = Instant::now();
        conn.close_with(GoodbyeReason::Shutdown, None, None);
        let took = t.elapsed();
        let bytes = closer.join().expect("closer");
        let mut input = bytes.as_slice();
        assert!(matches!(
            FrameDecoder::new().decode(&mut input),
            Ok(Some(ControlMessage::Goodbye(_)))
        ));
        assert!(
            took >= Duration::from_millis(80) && took < Duration::from_millis(900),
            "left at EOF after {took:?}"
        );

        let (conn, _peer) = pair();
        let t = Instant::now();
        conn.close_with(GoodbyeReason::Shutdown, None, None);
        let took = t.elapsed();
        assert!(
            took >= CLOSE_LINGER && took < CLOSE_LINGER * 2,
            "gave up after {took:?}"
        );
    }

    /// R2: a `format_update` that cannot be sent (a broken connection)
    /// ends the session: no counter moves, no sender starts, and `fail`
    /// closes the connection without a `goodbye`. (End to end this cannot
    /// be forced: a closed peer is seen as EOF before the send is tried.)
    #[test]
    fn a_failed_format_update_send_ends_the_session() {
        use lanmixer_protocol::control::Os;
        let (mut conn, mut peer) = pair();
        conn.stream.shutdown(Shutdown::Write).expect("shutdown");
        let stats = Arc::new(ClientStats::default());
        let (_producer, consumer, wake) =
            super::super::capture::capture_ring(48_000, 2, Arc::clone(&stats));
        let hello = ClientHello {
            protocol_version: 1,
            client_uuid: "u".to_owned(),
            client_name: "t".to_owned(),
            os: Os::Linux,
            sample_rate: 48_000,
            channels: 2,
            sample_format: "f32le".to_owned(),
            packet_duration_ms: 1,
            capture_block_frames: 480,
        };
        let (_events_tx, events) = std::sync::mpsc::channel();
        let mut side = CaptureSide {
            events,
            link: Some(CaptureLink {
                ring: consumer,
                wake,
                format: LinkFormat {
                    sample_rate: 48_000,
                    channels: 2,
                    period_frames: 480,
                },
            }),
            hello: hello.clone(),
            generation: 1,
        };
        let cfg = SessionConfig {
            bind_ip: Ipv4Addr::LOCALHOST,
            server: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1),
            hello,
            reconnect_backoff_ms: 100,
            dscp_ef: false,
            sender_safety_park: Duration::from_secs(60),
        };
        let (socket, _) = open_udp(Ipv4Addr::LOCALHOST, false).expect("udp");
        let mut stream = Stream {
            client_id: 3,
            session_id: 0x1234,
            socket,
            dest: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9)),
            epoch: 5,
            next_seq: 77,
            announced: 0,
            running: None,
        };
        let r = stream.step(&mut conn, &cfg, &mut side, &stats);
        assert_eq!(r, Err(AttemptEnd::SessionEnded));
        assert_eq!(stats.format_updates.load(Ordering::Relaxed), 0);
        assert_eq!(
            (stream.epoch, stream.announced, stream.next_seq),
            (5, 0, 77)
        );
        assert!(stream.running.is_none(), "no sender runs");
        assert!(side.link.is_some(), "the link was not taken");
        let end = stream.fail(AttemptEnd::SessionEnded, conn, Some(0x1234), &mut side);
        assert_eq!(end, AttemptEnd::SessionEnded);
        let mut bytes = Vec::new();
        peer.read_to_end(&mut bytes).expect("peer reads EOF");
        assert!(bytes.is_empty(), "no format_update, no goodbye: {bytes:?}");
    }
}
