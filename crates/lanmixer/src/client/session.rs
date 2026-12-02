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
//!    sender thread (which discards stale ring content), registers it as
//!    the capture callback's wake target, and pings every
//!    `heartbeat_interval_ms`, the first ping right away. No `pong` for
//!    3 × the interval since the last one (or since the welcome) ends the
//!    session with `goodbye timeout`.
//! 4. A server `goodbye`, EOF, an I/O error or a protocol error ends the
//!    session; the sender stops without `END_OF_STREAM` (the server has
//!    released the slot or is about to). A stop request instead finishes
//!    the sender with `END_OF_STREAM` and then sends `goodbye shutdown`.
//!
//! Between attempts the thread waits the [`Backoff`] delay, interruptibly.
//! After sending `goodbye`, the thread flushes, shuts down its write half
//! and drains the read half until EOF or 1 s, so the peer reads the
//! goodbye before the socket closes.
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
use std::thread;
use std::time::{Duration, Instant};

use lanmixer_audio::monotonic_ns;
use lanmixer_protocol::control::{
    ClientHello, ControlMessage, FrameDecoder, Goodbye, GoodbyeReason, MAX_PAYLOAD, Ping,
    ProtocolError, ServerWelcome, encode_frame,
};
use lanmixer_protocol::packet::Packetizer;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use tracing::{error, info, warn};

use super::ClientStats;
use super::capture::{CaptureConsumer, WakeRegistrar};
use super::sender::{SenderMode, StreamParams, UdpSink, spawn_sender};

/// Connect timeout (SPEC §4.A.5 client step 1, §4.A.6).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Welcome timeout (SPEC §4.A.5 client step 2, §4.A.6).
pub const WELCOME_TIMEOUT: Duration = Duration::from_secs(2);
/// Send timeout, `SO_SNDTIMEO` (SPEC §4.A.6).
pub const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// Reconnect backoff cap in ms (SPEC §4.A.5 step 4, §4.A.6).
pub const BACKOFF_CAP_MS: u32 = 5000;
/// Missed-pong multiple of the heartbeat interval (SPEC §4.A.6).
pub const HEARTBEAT_LOSS_INTERVALS: u32 = 3;
/// Read timeout of the control socket: the session loop's tick.
const TICK: Duration = Duration::from_millis(10);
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
    /// The hello to send on every attempt (same `client_uuid` each time).
    pub hello: ClientHello,
    /// `client.reconnect_backoff_ms`.
    pub reconnect_backoff_ms: u32,
    /// The sender's safety-net park timeout ([`SAFETY_PARK`](super::sender::SAFETY_PARK) in the
    /// runtime). Tests raise it to prove the capture wake drives the sender.
    pub sender_safety_park: Duration,
}

/// Body of the session thread: attempts, sessions and backoff until `stop`
/// is set. The thread is unparked by whoever sets `stop`.
pub fn run_session_thread(
    cfg: &SessionConfig,
    ring: CaptureConsumer,
    mut wake: WakeRegistrar,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
) {
    let mut backoff = Backoff::new(cfg.reconnect_backoff_ms);
    let mut ring = Some(ring);
    while !stop.load(Ordering::Acquire) {
        stats.connect_attempts.fetch_add(1, Ordering::Relaxed);
        let end = attempt(cfg, &mut ring, &mut wake, stats, stop);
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
    ring: &mut Option<CaptureConsumer>,
    wake: &mut WakeRegistrar,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
) -> AttemptEnd {
    let mut conn = match Conn::connect(cfg.bind_ip, cfg.server) {
        Ok(c) => c,
        Err(e) => {
            warn!(server = %cfg.server, error = %e, "control connect failed");
            return AttemptEnd::Failed;
        }
    };
    if let Err(e) = conn.send(&ControlMessage::ClientHello(cfg.hello.clone())) {
        warn!(error = %e, "sending client_hello failed");
        return AttemptEnd::Failed;
    }
    let (conn, welcome) = match await_welcome(conn, stop) {
        Ok(cw) => cw,
        Err(end) => return end,
    };
    stats.sessions.fetch_add(1, Ordering::Relaxed);
    info!(
        client_id = welcome.client_id,
        session_id = welcome.session_id,
        udp_port = welcome.udp_port,
        server_sample_rate = welcome.server_sample_rate,
        heartbeat_interval_ms = welcome.heartbeat_interval_ms,
        "session started"
    );
    let end = run_session(conn, &welcome, cfg, ring, wake, stats, stop);
    info!(
        session_id = welcome.session_id,
        datagrams_sent = stats.datagrams_sent.load(Ordering::Relaxed),
        send_errors = stats.send_errors.load(Ordering::Relaxed),
        dropped_frames = stats.dropped_frames.load(Ordering::Relaxed),
        "session ended"
    );
    end
}

fn await_welcome(mut conn: Conn, stop: &AtomicBool) -> Result<(Conn, ServerWelcome), AttemptEnd> {
    let deadline = Instant::now() + WELCOME_TIMEOUT;
    loop {
        // Before the welcome the client sends nothing, not even a goodbye:
        // a parked admission (§4.A.5) treats any frame as protocol_error.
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
            Recv::Protocol(ProtocolError::VersionMismatch(v)) => {
                error!(
                    protocol_version = v,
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

fn run_session(
    mut conn: Conn,
    w: &ServerWelcome,
    cfg: &SessionConfig,
    ring: &mut Option<CaptureConsumer>,
    wake: &mut WakeRegistrar,
    stats: &Arc<ClientStats>,
    stop: &AtomicBool,
) -> AttemptEnd {
    let sid = Some(w.session_id);
    let params = match Packetizer::new(
        cfg.hello.sample_rate,
        cfg.hello.channels,
        cfg.hello.packet_duration_ms,
    ) {
        Ok(packetizer) => StreamParams {
            client_id: w.client_id,
            session_id: w.session_id,
            sample_rate: cfg.hello.sample_rate,
            channels: cfg.hello.channels,
            packetizer,
        },
        Err(e) => {
            // Checked by `Client::start`; unreachable in practice.
            error!(error = %e, "stream format cannot be packetized");
            conn.close_with(GoodbyeReason::Shutdown, sid, None);
            return AttemptEnd::Fatal;
        }
    };
    let socket = match open_udp(cfg.bind_ip) {
        Ok(s) => s,
        Err(e) => {
            error!(bind_ip = %cfg.bind_ip, error = %e, "network.bind_ip: cannot open the audio socket");
            conn.close_with(GoodbyeReason::Shutdown, sid, Some("audio socket failed"));
            return AttemptEnd::SessionEnded;
        }
    };
    let sink = UdpSink {
        socket,
        dest: SocketAddr::V4(SocketAddrV4::new(*cfg.server.ip(), w.udp_port)),
    };
    let Some(r) = ring.take() else {
        error!("capture ring missing");
        conn.close_with(GoodbyeReason::Shutdown, sid, None);
        return AttemptEnd::Fatal;
    };
    let sender = match spawn_sender(
        params,
        r,
        Box::new(sink),
        Arc::clone(stats),
        cfg.sender_safety_park,
    ) {
        Ok(s) => s,
        Err(e) => {
            error!(error = %e, "cannot spawn the sender thread");
            conn.close_with(GoodbyeReason::Shutdown, sid, None);
            return AttemptEnd::Fatal;
        }
    };
    if !wake.register(sender.thread().clone()) {
        warn!("capture wake mailbox full; the sender relies on its safety timeout");
    }

    let interval = Duration::from_millis(u64::from(w.heartbeat_interval_ms));
    let loss = interval * HEARTBEAT_LOSS_INTERVALS;
    let welcomed_at = Instant::now();
    let mut next_ping = welcomed_at;
    let mut last_pong = welcomed_at;
    let mut ping_seq = 0u32;
    let mut last_rtt_us: Option<u64> = None;
    loop {
        if stop.load(Ordering::Acquire) {
            *ring = Some(sender.finish(SenderMode::FinishEos));
            conn.close_with(GoodbyeReason::Shutdown, sid, None);
            return AttemptEnd::Stopped;
        }
        let now = Instant::now();
        if now.duration_since(last_pong) >= loss {
            warn!(
                session_id = w.session_id,
                "no pong for 3 heartbeat intervals; disconnecting"
            );
            *ring = Some(sender.finish(SenderMode::Abort));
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
                *ring = Some(sender.finish(SenderMode::Abort));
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
                *ring = Some(sender.finish(SenderMode::Abort));
                conn.close_now();
                return if g.reason == GoodbyeReason::VersionMismatch {
                    AttemptEnd::VersionMismatch
                } else {
                    AttemptEnd::SessionEnded
                };
            }
            Recv::Msg(other) => {
                warn!(message = ?other, "unexpected message in session");
                *ring = Some(sender.finish(SenderMode::Abort));
                conn.close_with(
                    GoodbyeReason::ProtocolError,
                    sid,
                    Some("unexpected message"),
                );
                return AttemptEnd::SessionEnded;
            }
            Recv::Protocol(e) => {
                warn!(error = %e, "control protocol violation by the server");
                *ring = Some(sender.finish(SenderMode::Abort));
                conn.close_with(e.goodbye_reason(), sid, None);
                return AttemptEnd::SessionEnded;
            }
            Recv::Eof => {
                warn!("server closed the control connection");
                *ring = Some(sender.finish(SenderMode::Abort));
                return AttemptEnd::SessionEnded;
            }
            Recv::Io(e) => {
                warn!(error = %e, "control read failed");
                *ring = Some(sender.finish(SenderMode::Abort));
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
/// Gate 1 decision 3).
fn open_udp(bind_ip: Ipv4Addr) -> io::Result<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.bind(&SockAddr::from(SocketAddrV4::new(bind_ip, 0)))?;
    Ok(s.into())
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

/// A control connection: blocking socket with a [`TICK`] read timeout and
/// the incremental frame decoder.
struct Conn {
    stream: TcpStream,
    decoder: FrameDecoder,
    buf: Box<[u8]>,
    start: usize,
    end: usize,
}

impl Conn {
    fn connect(bind_ip: Ipv4Addr, server: SocketAddrV4) -> io::Result<Self> {
        let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        s.bind(&SockAddr::from(SocketAddrV4::new(bind_ip, 0)))?;
        s.connect_timeout(&SockAddr::from(server), CONNECT_TIMEOUT)?;
        let stream: TcpStream = s.into();
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(TICK))?;
        stream.set_write_timeout(Some(SEND_TIMEOUT))?;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(),
            buf: vec![0u8; MAX_PAYLOAD + 4].into_boxed_slice(),
            start: 0,
            end: 0,
        })
    }

    fn send(&mut self, msg: &ControlMessage) -> io::Result<()> {
        let frame = encode_frame(msg).map_err(|e| io::Error::other(e.to_string()))?;
        self.stream.write_all(&frame)
    }

    /// Returns the next complete message, or `Idle` after one read tick.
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
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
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
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => break,
            }
        }
    }

    /// Closes without sending anything (after the server's `goodbye`).
    fn close_now(self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
