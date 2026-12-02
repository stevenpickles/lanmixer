//! The control thread (`lanmixer-control`): all TCP I/O around the
//! sans-I/O [`SessionManager`], the slot polls and the 1 Hz telemetry
//! summary (Gate 1 decisions 1, 3, 7, 8 and 9).
//!
//! Every 5 ms tick it accepts pending connections, reads each connection
//! (at most [`READ_CAP_PER_TICK`] bytes per connection, so one flooding
//! peer cannot starve the stall poll), runs [`SessionManager::poll`],
//! executes the queued actions and writes the out-buffers. All sockets are
//! non-blocking.
//!
//! * Out-buffer: at most [`OUT_BUFFER_CAP`] bytes per connection. A frame
//!   that does not fit closes the connection without a `goodbye`
//!   (`on_closed`), as does a write that makes no progress for
//!   [`SEND_DEADLINE`] (the §4.A.6 send timeout).
//! * [`Action::Close`]: the queued frames are flushed, the write half is
//!   shut down, and the connection is read (and the bytes discarded) until
//!   EOF, so unread input does not turn the close into a reset that could
//!   destroy the `goodbye`. After [`CLOSE_DEADLINE`] it is dropped anyway.
//! * Every second the thread reads one [`TelemetrySample`], logs its
//!   summary line and copies it into the cell the [`ServerHandle`]
//!   reads. It is the only telemetry reader.
//! * Stop: [`SessionManager::shutdown`] (`goodbye shutdown` to every
//!   connection, release of every slot), then poll and flush until no
//!   release is pending and every connection is closed, for at most
//!   [`SHUTDOWN_WAIT`]; the render thread is still running, so the acks
//!   arrive.
//!
//! [`ServerHandle`]: super::ServerHandle

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::ingest::tag_ms;
use tracing::{debug, info, warn};

use crate::server::session::{Action, CaptureHints, ConnId, SessionEnv, SessionManager};
use crate::server::telemetry::{TelemetrySample, read_sample};

/// Control tick.
pub const TICK: Duration = Duration::from_millis(5);
/// Telemetry summary period.
pub const SUMMARY_PERIOD: Duration = Duration::from_secs(1);
/// Bytes read from one connection per tick (four maximum frames).
pub const READ_CAP_PER_TICK: usize = 4 * (4 + 4096);
/// Bytes queued for one connection before it is closed.
pub const OUT_BUFFER_CAP: usize = 64 * 1024;
/// A write that makes no progress for this long closes the connection.
pub const SEND_DEADLINE: Duration = Duration::from_secs(2);
/// A closing connection is dropped after this long.
pub const CLOSE_DEADLINE: Duration = Duration::from_secs(1);
/// How long the stop sequence waits for releases and closes.
pub const SHUTDOWN_WAIT: Duration = Duration::from_millis(200);
/// Connections accepted per tick.
const ACCEPT_PER_TICK: usize = 16;

/// The runtime's [`SessionEnv`]: `monotonic_ns()` in wrapping ms (the
/// `stalled_since` clock), the OS CSPRNG and the output rate the host
/// thread publishes.
#[derive(Debug)]
pub struct RuntimeEnv {
    fs_out: Arc<AtomicU32>,
}

impl RuntimeEnv {
    /// Reads `server_sample_rate` from `fs_out` (0 while no device is
    /// open).
    #[must_use]
    pub fn new(fs_out: Arc<AtomicU32>) -> Self {
        Self { fs_out }
    }
}

impl SessionEnv for RuntimeEnv {
    fn now_ms(&mut self) -> u32 {
        tag_ms(monotonic_ns())
    }

    fn random_u32(&mut self) -> u32 {
        // 0 is rejected by the manager, which draws again.
        getrandom::u32().unwrap_or(0)
    }

    fn server_sample_rate(&mut self) -> u32 {
        self.fs_out.load(Ordering::Acquire)
    }
}

/// One connection's socket and out-buffer.
#[derive(Debug)]
struct Io {
    stream: TcpStream,
    out: Vec<u8>,
    /// When a write last made no progress with bytes pending.
    blocked_since: Option<Instant>,
    /// When the manager asked for the close.
    closing: Option<Instant>,
    write_shut: bool,
}

/// What became of a connection in a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Keep,
    /// The socket is gone (EOF, error, deadline, overflow).
    Drop,
}

/// The control thread's state.
pub struct Control {
    listener: TcpListener,
    mgr: SessionManager<RuntimeEnv, Arc<CaptureHints>>,
    conns: BTreeMap<ConnId, Io>,
    telemetry: Arc<Mutex<Option<TelemetrySample>>>,
    buf: Box<[u8]>,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("connections", &self.conns.len())
            .finish_non_exhaustive()
    }
}

impl Control {
    /// The thread state over a non-blocking `listener`.
    #[must_use]
    pub fn new(
        listener: TcpListener,
        mgr: SessionManager<RuntimeEnv, Arc<CaptureHints>>,
        telemetry: Arc<Mutex<Option<TelemetrySample>>>,
    ) -> Self {
        Self {
            listener,
            mgr,
            conns: BTreeMap::new(),
            telemetry,
            buf: vec![0u8; READ_CAP_PER_TICK].into_boxed_slice(),
        }
    }

    /// Runs until `stop` is set, then the stop sequence.
    pub fn run(mut self, stop: &AtomicBool) {
        let mut next_summary = Instant::now() + SUMMARY_PERIOD;
        while !stop.load(Ordering::Acquire) {
            let start = Instant::now();
            self.tick(true);
            let now = Instant::now();
            if now >= next_summary {
                self.summary();
                next_summary += SUMMARY_PERIOD;
                if next_summary <= now {
                    next_summary = now + SUMMARY_PERIOD;
                }
            }
            std::thread::sleep(TICK.saturating_sub(start.elapsed()));
        }
        self.stop_sequence();
    }

    /// One pass: accept, read, poll, act, write.
    fn tick(&mut self, accepting: bool) {
        if accepting {
            self.accept();
        }
        self.read_all();
        self.mgr.poll();
        self.apply_actions();
        self.write_all();
    }

    fn summary(&mut self) {
        let sample = read_sample(self.mgr.mixer_mut(), monotonic_ns());
        info!(target: "lanmixer::telemetry", "{}", sample.summary_line());
        if let Ok(mut cell) = self.telemetry.lock() {
            *cell = Some(sample);
        }
    }

    fn stop_sequence(&mut self) {
        info!("control: shutting down");
        self.mgr.shutdown();
        self.apply_actions();
        let start = Instant::now();
        loop {
            self.tick(false);
            let done = !self.mgr.releases_pending() && self.conns.is_empty();
            if done || start.elapsed() >= SHUTDOWN_WAIT {
                break;
            }
            std::thread::sleep(TICK);
        }
        if self.mgr.releases_pending() {
            warn!("control: slot releases still pending at shutdown");
        }
        for (_, io) in std::mem::take(&mut self.conns) {
            let _ = io.stream.shutdown(Shutdown::Both);
        }
    }

    fn accept(&mut self) {
        for _ in 0..ACCEPT_PER_TICK {
            let (stream, peer) = match self.listener.accept() {
                Ok(x) => x,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(e) => {
                    debug!(error = %e, "control: accept failed");
                    return;
                }
            };
            let SocketAddr::V4(peer) = peer else {
                continue;
            };
            let Some(id) = self.mgr.accept(*peer.ip()) else {
                // AwaitHello cap: closed at once, no goodbye (§4.A.6).
                continue;
            };
            if stream.set_nonblocking(true).is_err() {
                self.mgr.on_closed(id);
                continue;
            }
            let _ = stream.set_nodelay(true);
            self.conns.insert(
                id,
                Io {
                    stream,
                    out: Vec::new(),
                    blocked_since: None,
                    closing: None,
                    write_shut: false,
                },
            );
        }
    }

    fn read_all(&mut self) {
        let ids: Vec<ConnId> = self.conns.keys().copied().collect();
        for id in ids {
            let mut budget = READ_CAP_PER_TICK;
            while budget > 0 {
                let Some(io) = self.conns.get_mut(&id) else {
                    break;
                };
                let closing = io.closing.is_some();
                let buf = self.buf.get_mut(..budget).unwrap_or_default();
                match io.stream.read(buf) {
                    Ok(0) => {
                        self.gone(id, "eof");
                        break;
                    }
                    Ok(n) => {
                        budget = budget.saturating_sub(n);
                        if !closing {
                            let bytes = self.buf.get(..n).unwrap_or_default();
                            self.mgr.on_bytes(id, bytes);
                            self.apply_actions();
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => {
                        self.gone(id, "read error");
                        break;
                    }
                }
            }
        }
    }

    /// The socket of `id` is unusable: tell the manager (a no-op for a
    /// connection it already closed) and drop it.
    fn gone(&mut self, id: ConnId, why: &str) {
        if let Some(io) = self.conns.remove(&id)
            && io.closing.is_none()
        {
            debug!(conn = id.get(), why, "control connection gone");
        }
        self.mgr.on_closed(id);
    }

    fn apply_actions(&mut self) {
        let actions: Vec<Action> = self.mgr.drain_actions().collect();
        let now = Instant::now();
        for action in actions {
            match action {
                Action::Send { conn, frame } => {
                    let Some(io) = self.conns.get_mut(&conn) else {
                        continue;
                    };
                    if !queue(&mut io.out, &frame) {
                        info!(conn = conn.get(), "control out-buffer full: closing");
                        self.gone(conn, "out-buffer overflow");
                    }
                }
                Action::Close { conn } => {
                    if let Some(io) = self.conns.get_mut(&conn) {
                        io.closing.get_or_insert(now);
                    }
                }
            }
        }
    }

    fn write_all(&mut self) {
        let now = Instant::now();
        let ids: Vec<ConnId> = self.conns.keys().copied().collect();
        for id in ids {
            let fate = match self.conns.get_mut(&id) {
                Some(io) => write_one(io, now),
                None => continue,
            };
            if fate == Fate::Drop {
                self.gone(id, "write failed or timed out");
            }
        }
    }
}

/// Appends `frame` to `out`, or returns false (nothing appended) when it
/// would pass [`OUT_BUFFER_CAP`].
fn queue(out: &mut Vec<u8>, frame: &[u8]) -> bool {
    let fits = out.len() + frame.len() <= OUT_BUFFER_CAP;
    if fits {
        out.extend_from_slice(frame);
    }
    fits
}

/// Writes what `io` has queued; on a close, shuts the write half once the
/// buffer is empty and enforces the deadlines.
fn write_one(io: &mut Io, now: Instant) -> Fate {
    while !io.out.is_empty() {
        match io.stream.write(&io.out) {
            Ok(0) => return Fate::Drop,
            Ok(n) => {
                io.out.drain(..n);
                io.blocked_since = None;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let since = *io.blocked_since.get_or_insert(now);
                if now.duration_since(since) >= SEND_DEADLINE {
                    return Fate::Drop;
                }
                break;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return Fate::Drop,
        }
    }
    if let Some(closing) = io.closing {
        if io.out.is_empty() && !io.write_shut {
            let _ = io.stream.shutdown(Shutdown::Write);
            io.write_shut = true;
        }
        if now.duration_since(closing) >= CLOSE_DEADLINE {
            return Fate::Drop;
        }
    }
    Fate::Keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_out_buffer_is_capped() {
        let mut out = vec![0u8; OUT_BUFFER_CAP - 10];
        assert!(!queue(&mut out, &[0; 11]));
        assert_eq!(out.len(), OUT_BUFFER_CAP - 10);
        assert!(queue(&mut out, &[0; 10]));
        assert!(!queue(&mut out, &[0; 1]));
    }
}
