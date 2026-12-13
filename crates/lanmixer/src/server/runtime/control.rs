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
//!   At most [`CLOSING_CAP`] connections may be closing: one more drops the
//!   oldest, so a peer that provokes refusals and keeps its sockets open
//!   cannot pile them up.
//! * Every second the thread reads one [`TelemetrySample`], logs its
//!   summary line, updates the burst memory from it
//!   ([`SessionManager::note_telemetry`]) and copies it into the cell the
//!   [`ServerHandle`] reads. It is the only telemetry reader (the burst
//!   memory also reads a session's render part once at its end). Then
//!   the burst memory's [`Saver`] writes the state file if a save is due
//!   (the table changed, at most every 10 s; SPEC §5.6.5).
//! * Stop: [`SessionManager::shutdown`] (`goodbye shutdown` to every
//!   connection, release of every slot), then poll and flush until no
//!   release is pending and every connection is closed, for at most
//!   [`SHUTDOWN_WAIT`]; the render thread is still running, so the acks
//!   arrive. A connection still open after that wait is dropped. If its
//!   peer sends anything around the drop, the close becomes a reset, and on
//!   Windows a reset can destroy a `goodbye` that the peer has received but
//!   not yet read. That is accepted: the `goodbye` was sent 200 ms earlier,
//!   only a longer wait would help (the shutdown bound excludes it), and a
//!   peer that misses it still sees the connection end. Last, the
//!   [`Saver`] writes the state file once more (ignoring the 10 s period),
//!   so the end-of-session updates are in it.
//!
//! The summary and the stop sequence are the only places where this thread
//! does file I/O; the 5 ms tick does none.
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
use lanmixer_dsp::slot::MAX_CLIENTS;
use tracing::{debug, info, warn};

use crate::dscp::{self, Dscp};
use crate::server::burst_state::Saver;
use crate::server::session::{
    Action, CaptureHints, ConnId, MAX_AWAIT_HELLO, SessionEnv, SessionManager,
};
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
/// Closing connections kept at once; one more drops the oldest.
pub const CLOSING_CAP: usize = 64;
// A shutdown closes every session, with one parked connection per slot, and
// every connection in AwaitHello: none may push another out.
const _: () = assert!(CLOSING_CAP >= 2 * MAX_CLIENTS + MAX_AWAIT_HELLO);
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

/// Sets up an accepted control stream: non-blocking (an error closes it),
/// `TCP_NODELAY`, and DSCP EF when `dscp_ef` (best effort, [`crate::dscp`]).
pub(crate) fn prepare_accepted(stream: &TcpStream, dscp_ef: bool) -> std::io::Result<Dscp> {
    stream.set_nonblocking(true)?;
    let _ = stream.set_nodelay(true);
    Ok(dscp::mark(stream, "server TCP accepted", dscp_ef))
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
    /// `network.dscp_ef`: mark every accepted stream.
    dscp_ef: bool,
    /// The burst memory's state file, when one is used.
    saver: Option<Saver>,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("connections", &self.conns.len())
            .finish_non_exhaustive()
    }
}

impl Control {
    /// The thread state over a non-blocking `listener`. With `dscp_ef`,
    /// every accepted stream is marked DSCP EF explicitly ([`crate::dscp`]).
    /// `saver` writes the burst memory's state file.
    #[must_use]
    pub fn new(
        listener: TcpListener,
        mgr: SessionManager<RuntimeEnv, Arc<CaptureHints>>,
        telemetry: Arc<Mutex<Option<TelemetrySample>>>,
        dscp_ef: bool,
        saver: Option<Saver>,
    ) -> Self {
        Self {
            listener,
            mgr,
            conns: BTreeMap::new(),
            telemetry,
            buf: vec![0u8; READ_CAP_PER_TICK].into_boxed_slice(),
            dscp_ef,
            saver,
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
        // The burst memory (SPEC §5.6.5) from the same reading.
        self.mgr.note_telemetry(&sample);
        if let Ok(mut cell) = self.telemetry.lock() {
            *cell = Some(sample);
        }
        self.save_burst_memory(false);
    }

    /// Writes the burst memory's state file if a save is due (always
    /// considered at `shutdown`).
    fn save_burst_memory(&mut self, shutdown: bool) {
        if let Some(saver) = self.saver.as_mut() {
            saver.tick(self.mgr.burst_memory(), Instant::now(), shutdown);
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
        // After `shutdown` ended every session: their last updates are in
        // the table.
        self.save_burst_memory(true);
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
            if prepare_accepted(&stream, self.dscp_ef).is_err() {
                self.mgr.on_closed(id);
                continue;
            }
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
                    self.cap_closing();
                }
            }
        }
    }

    /// Drops the oldest closing connection beyond [`CLOSING_CAP`].
    fn cap_closing(&mut self) {
        let closing = || {
            self.conns
                .iter()
                .filter_map(|(id, io)| io.closing.map(|since| (since, *id)))
        };
        if closing().count() > CLOSING_CAP
            && let Some((_, oldest)) = closing().min()
        {
            self.gone(oldest, "too many closing connections");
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
    use crate::server::mixer_state::MixerState;
    use crate::server::session::SessionConfig;
    use lanmixer_dsp::slot::{NetSlots, RenderSlots, SlotTable};
    use lanmixer_protocol::control::{ClientHello, ControlMessage, Os, Ping, Pong, encode_frame};
    use std::net::Ipv4Addr;

    /// Control state over a real listener, stepped by the test (no thread),
    /// and the other halves of its slot table.
    struct Rig {
        ctl: Control,
        _slots: (NetSlots, RenderSlots),
    }

    impl Rig {
        fn new() -> Self {
            let (control, net, render) = SlotTable::new(2).expect("table").split();
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
            listener.set_nonblocking(true).expect("non-blocking");
            let cfg = SessionConfig {
                udp_port: 1,
                heartbeat_interval_ms: 1000,
                client_defaults: BTreeMap::new(),
            };
            let env = RuntimeEnv::new(Arc::new(AtomicU32::new(48_000)));
            let mgr = SessionManager::new(MixerState::new(control), cfg, env, Arc::default());
            Self {
                ctl: Control::new(listener, mgr, Arc::default(), false, None),
                _slots: (net, render),
            }
        }

        /// Runs `step` until `done`, for at most 5 s.
        fn until(&mut self, step: impl Fn(&mut Control), done: impl Fn(&Control) -> bool) {
            let t = Instant::now();
            while !done(&self.ctl) {
                assert!(t.elapsed() < Duration::from_secs(5), "timed out");
                step(&mut self.ctl);
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        /// A connected peer and its connection.
        fn connect(&mut self) -> (TcpStream, ConnId) {
            let addr = self.ctl.listener.local_addr().expect("address");
            let peer = TcpStream::connect(addr).expect("connect");
            let last = |c: &Control| c.conns.keys().next_back().copied();
            let before = last(&self.ctl);
            self.until(Control::accept, |c| last(c) != before);
            (peer, last(&self.ctl).expect("accepted"))
        }

        /// A peer with a live session, its welcome still unread.
        fn session(&mut self) -> (TcpStream, ConnId) {
            let (mut peer, id) = self.connect();
            let hello = ControlMessage::ClientHello(ClientHello {
                protocol_version: 1,
                client_uuid: "6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33".to_owned(),
                client_name: "peer".to_owned(),
                os: Os::Linux,
                sample_rate: 48_000,
                channels: 2,
                sample_format: "f32le".to_owned(),
                packet_duration_ms: 1,
                capture_block_frames: 48,
            });
            peer.write_all(&encode_frame(&hello).expect("encode"))
                .expect("send");
            self.until(|c| c.tick(true), |c| c.mgr.session(id).is_some());
            (peer, id)
        }

        fn io(&mut self, id: ConnId) -> &mut Io {
            self.ctl.conns.get_mut(&id).expect("connection")
        }

        /// Writes to `id` until the kernel has taken nothing for 100 ms and
        /// the out-buffer is full; `now` is the time of every write.
        fn fill(&mut self, id: ConnId, now: Instant) {
            let t = Instant::now();
            let mut idle = 0;
            while idle < 10 {
                assert!(t.elapsed() < Duration::from_secs(10), "never blocks");
                let io = self.io(id);
                io.out.resize(OUT_BUFFER_CAP, 0);
                assert_eq!(write_one(io, now), Fate::Keep);
                if io.out.len() == OUT_BUFFER_CAP {
                    idle += 1;
                    std::thread::sleep(Duration::from_millis(10));
                } else {
                    idle = 0;
                }
            }
        }
    }

    fn ping() -> Vec<u8> {
        encode_frame(&ControlMessage::Ping(Ping {
            seq: 1,
            client_monotonic_us: 1,
            last_rtt_us: None,
        }))
        .expect("encode")
    }

    #[test]
    fn the_out_buffer_is_capped() {
        let mut out = vec![0u8; OUT_BUFFER_CAP - 10];
        assert!(!queue(&mut out, &[0; 11]));
        assert_eq!(out.len(), OUT_BUFFER_CAP - 10);
        assert!(queue(&mut out, &[0; 10]));
        assert!(!queue(&mut out, &[0; 1]));
    }

    /// An overflow drops the connection at once and releases its slot: no
    /// flush, no `goodbye`, no closing phase.
    #[test]
    fn an_out_buffer_overflow_drops_the_connection_at_once() {
        let mut rig = Rig::new();
        let (mut peer, id) = rig.session();
        rig.io(id).out = vec![0; OUT_BUFFER_CAP];
        peer.write_all(&ping()).expect("send");
        // Only reads: nothing here drains the out-buffer.
        rig.until(Control::read_all, |c| {
            c.conns.get(&id).is_none_or(|io| io.closing.is_some())
        });
        assert!(!rig.ctl.conns.contains_key(&id), "closed gracefully");
        assert_eq!(rig.ctl.mgr.connection_count(), 0);
        assert!(rig.ctl.mgr.releases_pending(), "the slot is released");
    }

    /// One pass reads at most [`READ_CAP_PER_TICK`] bytes of a connection,
    /// however much is waiting, and the next pass goes on.
    #[test]
    fn one_pass_reads_at_most_the_read_cap() {
        let mut rig = Rig::new();
        let (mut peer, id) = rig.session();
        let ping = ping();
        let n = 3 * READ_CAP_PER_TICK / ping.len();
        // The test reads two passes and answers each ping with a pong; a full
        // out-buffer would close the connection and fail the test for the
        // wrong reason. The pongs of two passes must fit.
        let pong_len = encode_frame(&ControlMessage::Pong(Pong {
            seq: 1,
            client_monotonic_us: 1,
        }))
        .expect("encode")
        .len();
        assert!(
            2 * (READ_CAP_PER_TICK / ping.len() + 1) * pong_len <= OUT_BUFFER_CAP,
            "the pongs of two passes of READ_CAP_PER_TICK bytes of pings must fit in OUT_BUFFER_CAP"
        );
        peer.write_all(&ping.repeat(n)).expect("send");
        let total = n * ping.len();
        let mut big = vec![0; total];
        let t = Instant::now();
        // Everything is in the receive buffer before the first pass.
        while rig.io(id).stream.peek(&mut big).unwrap_or(0) < total {
            assert!(t.elapsed() < Duration::from_secs(5), "bytes not delivered");
            std::thread::sleep(Duration::from_millis(1));
        }
        for pass in 1..=2 {
            rig.ctl.read_all();
            let left = rig.io(id).stream.peek(&mut big).unwrap_or(0);
            assert_eq!(total - left, pass * READ_CAP_PER_TICK, "after pass {pass}");
        }
    }

    /// A write that makes no progress for [`SEND_DEADLINE`] drops the
    /// connection, not earlier; progress restarts the deadline.
    #[test]
    fn a_write_without_progress_is_dropped_at_the_send_deadline() {
        let mut rig = Rig::new();
        let (mut peer, id) = rig.session();
        let t0 = Instant::now();
        rig.fill(id, t0);
        let io = rig.io(id);
        assert_eq!(io.blocked_since, Some(t0));
        let late = t0 + SEND_DEADLINE;
        assert_eq!(write_one(io, late - Duration::from_millis(1)), Fate::Keep);
        assert_eq!(write_one(io, late), Fate::Drop);

        // Progress at the deadline: kept, and the deadline restarts.
        let mut buf = vec![0; 1 << 20];
        let t = Instant::now();
        loop {
            assert!(t.elapsed() < Duration::from_secs(5), "no progress");
            let _ = peer.read(&mut buf).expect("read");
            std::thread::sleep(Duration::from_millis(1));
            let io = rig.io(id);
            let fate = write_one(io, late);
            if io.out.len() < OUT_BUFFER_CAP {
                assert_eq!(fate, Fate::Keep);
                assert_ne!(io.blocked_since, Some(t0));
                break;
            }
        }

        // The write pass applies it: a connection blocked for less is kept;
        // one blocked for 2 s is gone and its slot released.
        for (blocked, kept) in [(SEND_DEADLINE / 4, true), (SEND_DEADLINE, false)] {
            rig.fill(id, Instant::now());
            rig.io(id).blocked_since = Instant::now().checked_sub(blocked);
            rig.ctl.write_all();
            assert_eq!(rig.ctl.conns.contains_key(&id), kept, "blocked {blocked:?}");
        }
        assert!(rig.ctl.mgr.releases_pending(), "the slot is released");
    }

    /// At most [`CLOSING_CAP`] connections linger: one more drops the oldest
    /// of them, and neither the newest nor a live session.
    #[test]
    fn closing_connections_are_capped() {
        let mut rig = Rig::new();
        let (_live, live) = rig.session();
        let mut peers = Vec::new();
        let closing = |c: &Control| c.conns.values().filter(|io| io.closing.is_some()).count();
        for k in 0..CLOSING_CAP + 6 {
            let (mut peer, id) = rig.connect();
            // A zero-length frame: `goodbye protocol_error`, then Close.
            peer.write_all(&[0; 4]).expect("send");
            // No write pass, so no CLOSE_DEADLINE applies.
            rig.until(Control::read_all, |c| {
                c.conns.get(&id).is_none_or(|io| io.closing.is_some())
            });
            assert!(rig.ctl.conns.contains_key(&id), "the newest is kept");
            assert_eq!(closing(&rig.ctl), (k + 1).min(CLOSING_CAP));
            peers.push((peer, id));
        }
        for (i, (_, id)) in peers.iter().enumerate() {
            assert_eq!(rig.ctl.conns.contains_key(id), i >= 6, "connection {i}");
        }
        assert!(rig.io(live).closing.is_none());
        assert!(rig.ctl.mgr.session(live).is_some());
    }
}
