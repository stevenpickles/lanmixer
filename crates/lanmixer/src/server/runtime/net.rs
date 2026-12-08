//! The network receive thread (`lanmixer-net`, SPEC §4.D, §5.4, §5.12).
//!
//! One thread serves every slot. It owns the per-slot [`SlotIngest`],
//! [`ArrivalClock`] and ingest telemetry publisher, and the global
//! [`DropCounters`]. Each loop pass makes one blocking `recv_from` (the only
//! blocking call), then runs the stall poll pass if 5 ms have passed since
//! the last one.
//!
//! # Wake datagrams
//!
//! The receive has no timeout: on Windows a receive whose `SO_RCVTIMEO`
//! expires while data arrives can lose that data, with `WSA_IO_PENDING`
//! (997) or as an ordinary timeout. Instead the `lanmixer-wake` thread ([`run_wake_timer`]) sends
//! a 2-byte datagram to the audio socket every 5 ms from its own socket
//! ([`Waker`]), so an idle loop still passes. A datagram is a wake only if
//! its source is exactly the waker's address and port **and** its payload is
//! the wake payload; an audio datagram is at least 24 bytes, so no client
//! can be mistaken for the waker, and anything else is handled as before. A
//! wake touches no counter, slot or arrival clock and does not bypass the
//! poll gate, so a forged one only makes the loop pass once more, and a lost
//! one only delays an idle pass to the next. Stopping ([`stop_threads`]) is
//! the flag plus one wake. If wakes cannot be delivered at all (the bound
//! address went away, say), the loop runs on traffic only and the stop gives
//! up on the thread after [`JOIN_LIMIT`]. The host thread's start-up wake
//! check (see the parent module) warns once when no receive has returned
//! about 100 ms after the host loop began ([`NetStats::passes`] below 2).
//!
//! # Real-time rules
//!
//! The per-datagram path ([`NetIngest::on_datagram`]) and the poll pass
//! ([`NetIngest::poll`]) do not allocate, lock or log; a test runs both
//! under the no-alloc harness, and others run the whole loop under it.
//! Errors from `recv_from` are never logged: a Windows `WSAECONNRESET` is
//! ignored, an oversized datagram (Windows `WSAEMSGSIZE`) counts
//! `malformed`, and error 997 counts [`NetStats::io_pending`].
//!
//! Telemetry: the slot's ingest counters are published after every
//! [`SlotIngest::on_datagram`], whatever its outcome, and after every
//! [`SlotIngest::poll`] (the §5.12 publish contract), so a count made just
//! before a rebind stays with the old session.
//!
//! Hint plumbing (Gate 1 decision 4; c11f29 D9): when a slot's snapshot
//! shows a generation the thread has not seen yet, it loads the slot's
//! `capture_block_frames` word and burst seed from [`CaptureHints`] (stored
//! by the control thread before `admit`) and hands them to
//! [`ArrivalClock::set_capture_block_frames`] and
//! [`ArrivalClock::set_burst_seed`], before `on_datagram` or `poll` runs.
//! The first datagram of the generation records the seed in the cleared
//! burst window.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::clock::ArrivalClock;
use lanmixer_dsp::ingest::{IngestOutcome, SlotIngest, SlotSnapshot, SlotState};
use lanmixer_dsp::slot::{NetSlots, SlotShared};
use lanmixer_dsp::telemetry::{DropCounters, IngestTelemetryPublisher};
use lanmixer_protocol::packet::{RECV_BUF_LEN, decode};

use crate::server::session::CaptureHints;

/// Pause between two wake datagrams.
pub const WAKE_INTERVAL: Duration = Duration::from_millis(5);
/// How long a stop waits for the network thread ([`stop_threads`]).
pub const JOIN_LIMIT: Duration = Duration::from_secs(1);
/// Payload of a wake datagram: shorter than any audio datagram (24 bytes).
const WAKE: [u8; 2] = *b"wk";
/// Minimum interval between two stall poll passes, ns.
pub const POLL_INTERVAL_NS: u64 = 5_000_000;

/// One slot's network-thread state.
#[derive(Debug)]
struct SlotNet {
    ingest: SlotIngest,
    arrival: ArrivalClock,
    shared: Arc<SlotShared>,
    telemetry: IngestTelemetryPublisher,
    /// The generation whose hint was applied (0: none yet).
    hint_gen: u32,
}

impl SlotNet {
    /// Applies the hint word when `snap` shows a new Active generation.
    #[inline]
    fn apply_hint(&mut self, snap: &SlotSnapshot, hints: &CaptureHints, index: usize) {
        if snap.state == SlotState::Active && snap.generation != self.hint_gen {
            self.arrival.set_capture_block_frames(hints.load(index));
            self.arrival.set_burst_seed(hints.load_seed(index));
            self.hint_gen = snap.generation;
        }
    }

    #[inline]
    fn publish(&mut self) {
        self.telemetry
            .publish(self.ingest.bound_generation(), &self.ingest.counters());
    }
}

/// The network thread's ingest state: every slot plus the global drop
/// counters. Built once at startup (the only allocation).
#[derive(Debug)]
pub struct NetIngest {
    slots: Box<[SlotNet]>,
    drops: DropCounters,
    hints: Arc<CaptureHints>,
}

impl NetIngest {
    /// Takes the network bundle apart ([`NetSlots::into_parts`], which keeps
    /// the [`DropCounters`]).
    #[must_use]
    pub fn new(net: NetSlots, hints: Arc<CaptureHints>) -> Self {
        let (slots, drops) = net.into_parts();
        let slots = slots
            .into_vec()
            .into_iter()
            .map(|s| {
                let (frames, events, shared, telemetry) = s.into_parts();
                SlotNet {
                    ingest: SlotIngest::new(frames, events),
                    arrival: ArrivalClock::new(),
                    shared,
                    telemetry,
                    hint_gen: 0,
                }
            })
            .collect();
        Self {
            slots,
            drops,
            hints,
        }
    }

    /// One received datagram from `src` at `now_ns` (SPEC §4.B.3, §5.4).
    /// A decode failure counts `malformed`; a `client_id` out of range
    /// counts `unknown_session`; otherwise the slot's ingest runs, its
    /// `malformed` or `unknown_session` drop is counted, and the slot's
    /// counters are published whatever the outcome. Returns the slot's
    /// outcome (`None` when no slot was reached). No allocation, lock or
    /// log.
    pub fn on_datagram(
        &mut self,
        datagram: &[u8],
        src: Ipv4Addr,
        now_ns: u64,
    ) -> Option<IngestOutcome> {
        let Ok((header, payload)) = decode(datagram) else {
            self.drops.count_malformed();
            return None;
        };
        let index = usize::from(header.client_id);
        let Some(slot) = self.slots.get_mut(index) else {
            self.drops.count_unknown_session();
            return None;
        };
        let snap = slot.shared.snapshot();
        slot.apply_hint(&snap, &self.hints, index);
        let outcome = {
            let mut hook = slot.arrival.hook(slot.shared.clock());
            slot.ingest.on_datagram(
                slot.shared.stream(),
                &snap,
                src,
                &header,
                payload,
                now_ns,
                &mut hook,
            )
        };
        if let IngestOutcome::Dropped(reason) = outcome {
            self.drops.count(reason);
        }
        slot.publish();
        Some(outcome)
    }

    /// The stall poll pass over every slot (SPEC §5.3.4), publishing each
    /// slot's counters after its poll. No allocation, lock or log.
    pub fn poll(&mut self, now_ns: u64) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let snap = slot.shared.snapshot();
            slot.apply_hint(&snap, &self.hints, index);
            slot.ingest.poll(slot.shared.stream(), &snap, now_ns);
            slot.publish();
        }
    }
}

/// How the loop treats a `recv_from` error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecvError {
    /// A signal, or an ICMP-triggered reset (Windows `WSAECONNRESET`):
    /// nothing to do.
    Ignored,
    /// A datagram larger than the buffer (Windows `WSAEMSGSIZE`, 10040;
    /// other OSes truncate it and decode rejects it). §4.B.3: `malformed`.
    Oversized,
    /// Windows `WSA_IO_PENDING` (997): the receive may have lost a datagram.
    /// Not expected without a receive timeout; counted.
    IoPending,
    /// Anything else (a timeout included: the socket has none).
    Other,
}

/// Windows `WSAEMSGSIZE`.
const WSAEMSGSIZE: i32 = 10040;
/// Windows `WSA_IO_PENDING`.
const WSA_IO_PENDING: i32 = 997;

fn recv_error(e: &std::io::Error) -> RecvError {
    use std::io::ErrorKind;
    match e.raw_os_error() {
        Some(WSAEMSGSIZE) if cfg!(windows) => return RecvError::Oversized,
        Some(WSA_IO_PENDING) if cfg!(windows) => return RecvError::IoPending,
        _ => {}
    }
    match e.kind() {
        ErrorKind::Interrupted | ErrorKind::ConnectionReset => RecvError::Ignored,
        _ => RecvError::Other,
    }
}

/// Network loop counters, for tests and diagnostics.
#[derive(Debug, Default)]
pub struct NetStats {
    /// Loop passes (one receive each).
    pub passes: AtomicU64,
    /// Stall poll passes.
    pub polls: AtomicU64,
    /// Receives that failed with Windows error 997 (module docs): each may
    /// have lost a datagram. 0 in normal operation.
    pub io_pending: AtomicU64,
    /// Set by the network thread right after [`run`] returned, before its
    /// priority guard and its state (socket, ingest) are dropped: one store,
    /// its only work outside the loop. "The loop returned" and "the thread
    /// finished" are different moments ([`NetStop::returned`]).
    pub run_returned: AtomicBool,
}

/// Wakes the network thread's blocking receive with a datagram from a
/// socket of its own. Holding the socket reserves its port, so no other
/// socket on this host sends from [`Waker::source`].
#[derive(Debug)]
pub struct Waker {
    socket: UdpSocket,
    to: SocketAddrV4,
    source: SocketAddrV4,
    sent: AtomicU64,
    send_failures: AtomicU64,
}

/// Where wakes for a socket bound to `audio` go: loopback if it is bound to
/// every interface, else its own address.
fn wake_target(audio: SocketAddrV4) -> SocketAddrV4 {
    if audio.ip().is_unspecified() {
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, audio.port())
    } else {
        audio
    }
}

impl Waker {
    /// A waker for the audio socket bound to `audio`.
    ///
    /// # Errors
    ///
    /// The socket could not be created.
    pub fn new(audio: SocketAddrV4) -> io::Result<Self> {
        let to = wake_target(audio);
        let socket = UdpSocket::bind((*to.ip(), 0))?;
        // A wake is dropped rather than waited for.
        socket.set_nonblocking(true)?;
        let SocketAddr::V4(source) = socket.local_addr()? else {
            return Err(io::Error::other("the wake socket is not IPv4"));
        };
        Ok(Self {
            socket,
            to,
            source,
            sent: AtomicU64::new(0),
            send_failures: AtomicU64::new(0),
        })
    }

    /// The source address of the wakes (the argument of [`run`]).
    #[must_use]
    pub fn source(&self) -> SocketAddrV4 {
        self.source
    }

    /// Wakes whose send failed. 0 in normal operation.
    #[must_use]
    pub fn send_failures(&self) -> u64 {
        self.send_failures.load(Ordering::Relaxed)
    }

    /// Wakes sent (the send returned success), by the wake thread and by
    /// [`request_stop`]; with [`Waker::send_failures`], every [`Waker::wake`]
    /// is counted once. One counter for the shutdown record
    /// ([`NetStop::wakes_sent`]) and the wake-thread instrument (story
    /// 498115).
    #[must_use]
    pub fn wakes_sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Sends one wake. A failure is only counted: the next one replaces it,
    /// and a full receive buffer means data is already waking the loop.
    pub fn wake(&self) {
        let counter = match self.socket.send_to(&WAKE, self.to) {
            Ok(_) => &self.sent,
            Err(_) => &self.send_failures,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// A waker whose every send fails in the OS: a broadcast address needs
    /// `SO_BROADCAST`, which is not set. Nothing reaches the network.
    #[cfg(test)]
    pub(super) fn undeliverable() -> Self {
        let mut w = Self::new(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 9)).expect("wake socket");
        w.to = SocketAddrV4::new(Ipv4Addr::BROADCAST, 9);
        w
    }
}

/// Body of the `lanmixer-wake` thread: a wake every [`WAKE_INTERVAL`] until
/// `done`, which is set only after the network thread has exited (so a lost
/// stop wake is made up for).
pub fn run_wake_timer(waker: &Waker, done: &AtomicBool) {
    while !done.load(Ordering::Acquire) {
        std::thread::sleep(WAKE_INTERVAL);
        waker.wake();
    }
}

/// Asks [`run`] to return: sets its stop flag and wakes its receive.
pub fn request_stop(stop: &AtomicBool, waker: &Waker) {
    stop.store(true, Ordering::Release);
    waker.wake();
}

/// What [`stop_threads`] saw: the network-stop and wake-join phases of the
/// shutdown record (the parent module's `ShutdownTimings`). Measured on
/// the stopping thread; the network thread's only part is
/// [`NetStats::run_returned`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetStop {
    /// From the stop request to the join of the network thread, or to
    /// giving up on it after [`JOIN_LIMIT`].
    pub waited: Duration,
    /// The network thread was joined; `false`: left behind.
    pub joined: bool,
    /// [`run`] had returned when the wait ended
    /// ([`NetStats::run_returned`]). `true` with `joined` `false` means the
    /// loop ended but the thread's exit (priority revert, socket close,
    /// drop of its state) did not finish in time.
    pub returned: bool,
    /// [`NetStats::passes`] at the stop request. A pass is counted when it
    /// enters its receive, so the receive that the stop wake ends shows in
    /// `returned`, not here; a rise means other receives returned.
    pub passes_before: u64,
    /// [`NetStats::passes`] when the wait ended.
    pub passes_after: u64,
    /// Wakes sent during the wait, the stop wake included
    /// ([`Waker::wakes_sent`]).
    pub wakes_sent: u64,
    /// Wake sends that failed during the wait ([`Waker::send_failures`]).
    pub send_failures: u64,
    /// The join of the wake thread, after the wait.
    pub wake_join: Duration,
}

impl NetStop {
    /// No network thread to stop (it was never started).
    const NONE: Self = Self {
        waited: Duration::ZERO,
        joined: true,
        returned: true,
        passes_before: 0,
        passes_after: 0,
        wakes_sent: 0,
        send_failures: 0,
        wake_join: Duration::ZERO,
    };
}

/// Stops and joins the network thread, then its wake thread, in that order:
/// the timer keeps waking until the network thread has exited, so a lost
/// stop wake does not matter. Waits at most [`JOIN_LIMIT`] for the network
/// thread; [`NetStop::joined`] `false` means it was left behind (no wake
/// reached its receive, or its exit was slow: [`NetStop::returned`]). It
/// ends at the next datagram, and keeps its socket until then. `stats` is
/// the thread's [`NetStats`], read for the record only.
#[must_use]
pub fn stop_threads(
    net: Option<JoinHandle<()>>,
    timer: Option<JoinHandle<()>>,
    stop: &AtomicBool,
    done: &AtomicBool,
    waker: &Waker,
    stats: &NetStats,
) -> NetStop {
    let mut record = NetStop::NONE;
    if let Some(h) = net {
        let passes_before = stats.passes.load(Ordering::Relaxed);
        let (sent, failed) = (waker.wakes_sent(), waker.send_failures());
        let t = Instant::now();
        request_stop(stop, waker);
        while !h.is_finished() && t.elapsed() < JOIN_LIMIT {
            std::thread::sleep(Duration::from_millis(1));
        }
        let joined = h.is_finished();
        if joined {
            let _ = h.join();
        }
        record = NetStop {
            waited: t.elapsed(),
            joined,
            returned: stats.run_returned.load(Ordering::Acquire),
            passes_before,
            passes_after: stats.passes.load(Ordering::Relaxed),
            wakes_sent: waker.wakes_sent().wrapping_sub(sent),
            send_failures: waker.send_failures().wrapping_sub(failed),
            wake_join: Duration::ZERO,
        };
    }
    done.store(true, Ordering::Release);
    if let Some(h) = timer {
        let t = Instant::now();
        let _ = h.join();
        record.wake_join = t.elapsed();
    }
    record
}

/// `datagram` from `src` is a wake from the [`Waker`] at `wake_source`.
#[inline]
fn is_wake(datagram: &[u8], src: SocketAddrV4, wake_source: SocketAddrV4) -> bool {
    datagram == WAKE && src == wake_source
}

/// Runs the network loop until `stop` is set ([`request_stop`]). `socket`
/// blocks without a timeout; `wake_source` is [`Waker::source`].
pub fn run(
    socket: &UdpSocket,
    ingest: &mut NetIngest,
    wake_source: SocketAddrV4,
    stop: &AtomicBool,
    stats: &NetStats,
) {
    let mut buf = [0u8; RECV_BUF_LEN];
    let mut last_poll = 0u64;
    while !stop.load(Ordering::Acquire) {
        stats.passes.fetch_add(1, Ordering::Relaxed);
        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                let now = monotonic_ns();
                let datagram = buf.get(..n).unwrap_or(&[]);
                match src {
                    // Only a tick: the gated poll below is all it is for.
                    SocketAddr::V4(a) if is_wake(datagram, a, wake_source) => {}
                    SocketAddr::V4(a) => {
                        ingest.on_datagram(datagram, *a.ip(), now);
                    }
                    // The socket is IPv4; count it like any foreign sender.
                    SocketAddr::V6(_) => ingest.drops.count_unknown_session(),
                }
            }
            Err(e) => match recv_error(&e) {
                RecvError::Ignored => {}
                RecvError::Oversized => ingest.drops.count_malformed(),
                RecvError::IoPending => {
                    stats.io_pending.fetch_add(1, Ordering::Relaxed);
                }
                RecvError::Other => {
                    // Unexpected and possibly persistent: do not spin.
                    std::thread::sleep(Duration::from_millis(1));
                }
            },
        }
        let now = monotonic_ns();
        if now.wrapping_sub(last_poll) >= POLL_INTERVAL_NS {
            ingest.poll(now);
            last_poll = now;
            stats.polls.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::session::HintSink;
    use lanmixer_dsp::channel::StripParams;
    use lanmixer_dsp::ingest::DropReason;
    use lanmixer_dsp::slot::{ControlSlots, SlotTable};
    use lanmixer_protocol::packet::{Header, encode};
    use lanmixer_testkit::no_alloc::assert_no_alloc;

    const PEER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
    const MS: u64 = 1_000_000;

    fn rig(n: usize) -> (ControlSlots, NetIngest, Arc<CaptureHints>) {
        let (control, net, _render) = SlotTable::new(n).expect("table").split();
        let hints = Arc::new(CaptureHints::new());
        let ingest = NetIngest::new(net, Arc::clone(&hints));
        (control, ingest, hints)
    }

    fn datagram(client_id: u16, session_id: u32, seq: u32, epoch: u8) -> Vec<u8> {
        let header = Header {
            flags: 0,
            client_id,
            channels: 2,
            session_id,
            seq,
            frame_index: seq * 48,
            frame_count: 48,
            stream_epoch: epoch,
        };
        let samples = vec![0.1f32; 96];
        let mut buf = vec![0u8; RECV_BUF_LEN];
        let n = encode(&header, &samples, &mut buf).expect("encode");
        buf.truncate(n);
        buf
    }

    fn admit(control: &mut ControlSlots, session: u32) -> u32 {
        control
            .admit(session, PEER, 48_000, 2, StripParams::default())
            .expect("admit")
            .generation
    }

    #[test]
    fn handler_and_poll_do_not_allocate() {
        let (mut control, mut ingest, _hints) = rig(2);
        admit(&mut control, 7);
        let good: Vec<Vec<u8>> = (0..20).map(|s| datagram(0, 7, s, 0)).collect();
        let wrong_epoch = datagram(0, 7, 20, 1);
        let unknown = datagram(1, 9, 0, 0);
        let out_of_range = datagram(5, 7, 0, 0);
        let garbage = [0u8; 30];
        assert_no_alloc(|| {
            for (k, d) in good.iter().enumerate() {
                let o = ingest.on_datagram(d, PEER, k as u64 * MS);
                assert!(matches!(o, Some(IngestOutcome::Written(_))));
            }
            assert_eq!(
                ingest.on_datagram(&wrong_epoch, PEER, 21 * MS),
                Some(IngestOutcome::Dropped(DropReason::WrongEpoch))
            );
            assert_eq!(
                ingest.on_datagram(&unknown, PEER, 22 * MS),
                Some(IngestOutcome::Dropped(DropReason::UnknownSession))
            );
            assert_eq!(ingest.on_datagram(&out_of_range, PEER, 23 * MS), None);
            assert_eq!(ingest.on_datagram(&garbage, PEER, 24 * MS), None);
            ingest.poll(25 * MS);
            // 50 ms without data: the stall rule fires inside the poll.
            ingest.poll(200 * MS);
        });
        let g = control.global_telemetry();
        assert_eq!((g.malformed, g.unknown_session), (1, 2));
        let t = control.telemetry(0).expect("slot");
        assert_eq!(t.ingest.map(|i| i.wrong_epoch), Some(1));
    }

    /// A `Dropped` outcome just before a rebind is published for the old
    /// session, so the next session's counters start at zero.
    #[test]
    fn dropped_before_rebind_stays_with_the_old_session() {
        let (mut control, mut ingest, _hints) = rig(1);
        let g1 = admit(&mut control, 7);
        for s in 0..3 {
            ingest.on_datagram(&datagram(0, 7, s, 0), PEER, u64::from(s) * MS);
        }
        // Late (seq 0 again: a duplicate) and wrong-epoch drops, then the
        // session ends at once.
        assert_eq!(
            ingest.on_datagram(&datagram(0, 7, 0, 0), PEER, 4 * MS),
            Some(IngestOutcome::Dropped(DropReason::Duplicate))
        );
        assert_eq!(
            ingest.on_datagram(&datagram(0, 7, 3, 1), PEER, 5 * MS),
            Some(IngestOutcome::Dropped(DropReason::WrongEpoch))
        );
        let old = control.telemetry(0).expect("slot").ingest.expect("ingest");
        assert_eq!((old.duplicate, old.wrong_epoch), (1, 1));

        control.release(0, g1, 5).expect("release");
        // No render thread: the valve frees the slot after 100 ms.
        let _ = control.poll_releases(200);
        let g2 = admit(&mut control, 8);
        assert_ne!(g1, g2);
        ingest.on_datagram(&datagram(0, 8, 100, 0), PEER, 300 * MS);
        let t = control.telemetry(0).expect("slot");
        assert_eq!(t.generation, g2);
        let new = t.ingest.expect("ingest for the new generation");
        assert_eq!(new, lanmixer_dsp::ingest::IngestCounters::default());
    }

    /// The poll pass publishes too: a new session with no datagram yet
    /// reads zero counters, not "no data".
    #[test]
    fn poll_publishes_the_new_generation() {
        let (mut control, mut ingest, _hints) = rig(1);
        let g = admit(&mut control, 7);
        assert_eq!(control.telemetry(0).expect("slot").ingest, None);
        ingest.poll(0);
        let t = control.telemetry(0).expect("slot");
        assert_eq!(t.generation, g);
        assert_eq!(
            t.ingest,
            Some(lanmixer_dsp::ingest::IngestCounters::default())
        );
    }

    #[test]
    fn hint_is_applied_when_a_new_generation_appears() {
        let (mut control, mut ingest, hints) = rig(1);
        hints.store_hint(0, 480, 0);
        let g1 = admit(&mut control, 7);
        ingest.poll(0);
        assert_eq!(ingest.slots[0].hint_gen, g1);
        // 480 frames at 48 kHz = 10 ms. The hint is set before the first
        // datagram binds the rate, so the clock reports it once bound.
        ingest.on_datagram(&datagram(0, 7, 0, 0), PEER, MS);
        assert_eq!(ingest.slots[0].arrival.hint_ns(), 10_000_000);

        control.release(0, g1, 1).expect("release");
        let _ = control.poll_releases(200);
        hints.store_hint(0, 96, 0);
        let g2 = admit(&mut control, 8);
        // The datagram path applies it too (no poll in between).
        ingest.on_datagram(&datagram(0, 8, 0, 0), PEER, 300 * MS);
        assert_eq!(ingest.slots[0].hint_gen, g2);
        assert_eq!(ingest.slots[0].arrival.hint_ns(), 2_000_000);
    }

    // ------------------------------------------------ the loop and its wake

    /// [`run`] on its own thread, under the no-alloc harness, on a socket
    /// made by the runtime's `bind_udp`. No timer thread: tests send wakes.
    struct Loop {
        audio: SocketAddrV4,
        waker: Waker,
        stop: Arc<AtomicBool>,
        stats: Arc<NetStats>,
        thread: std::thread::JoinHandle<()>,
    }

    fn v4(a: SocketAddr) -> SocketAddrV4 {
        match a {
            SocketAddr::V4(a) => a,
            SocketAddr::V6(_) => unreachable!("IPv4 sockets only"),
        }
    }

    impl Loop {
        fn start(mut ingest: NetIngest) -> Self {
            let socket =
                crate::server::runtime::bind_udp(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0), false)
                    .expect("bind")
                    .0;
            let audio = v4(socket.local_addr().expect("addr"));
            let waker = Waker::new(audio).expect("waker");
            let stop = Arc::new(AtomicBool::new(false));
            let stats = Arc::new(NetStats::default());
            let (source, st, counts) = (waker.source(), Arc::clone(&stop), Arc::clone(&stats));
            let thread = std::thread::spawn(move || {
                let _ = monotonic_ns();
                assert_no_alloc(|| run(&socket, &mut ingest, source, &st, &counts));
            });
            Self {
                audio,
                waker,
                stop,
                stats,
                thread,
            }
        }

        fn passes(&self) -> u64 {
            self.stats.passes.load(Ordering::Relaxed)
        }

        fn polls(&self) -> u64 {
            self.stats.polls.load(Ordering::Relaxed)
        }

        /// Stops the loop with [`request_stop`]; `false` if it does not end
        /// within 2 s (it is then left behind).
        fn stop(self) -> bool {
            request_stop(&self.stop, &self.waker);
            let ended = wait(|| self.thread.is_finished());
            if ended {
                self.thread.join().expect("no allocation in the loop");
            }
            ended
        }
    }

    fn wait(mut f: impl FnMut() -> bool) -> bool {
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_secs(2) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        f()
    }

    fn local_socket() -> UdpSocket {
        UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind")
    }

    #[test]
    fn wakes_go_to_the_socket_or_to_loopback() {
        let lan = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 5), 55_101);
        assert_eq!(wake_target(lan), lan);
        assert_eq!(
            wake_target(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 55_101)),
            SocketAddrV4::new(Ipv4Addr::LOCALHOST, 55_101)
        );
    }

    #[test]
    fn recv_errors_are_classified() {
        if cfg!(windows) {
            let raw = |n| recv_error(&io::Error::from_raw_os_error(n));
            assert_eq!(raw(997), RecvError::IoPending);
            assert_eq!(raw(10040), RecvError::Oversized);
            assert_eq!(raw(10054), RecvError::Ignored);
        }
        // No receive has a timeout, so one is unexpected (and must not spin).
        for k in [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut] {
            assert_eq!(recv_error(&k.into()), RecvError::Other);
        }
    }

    /// The receive has no timeout, so an idle loop stays in it, and a stop
    /// request alone (no timer, no traffic) gets it out.
    #[test]
    fn an_idle_receive_blocks_until_the_stop_wake() {
        let (_control, ingest, _hints) = rig(1);
        let l = Loop::start(ingest);
        assert!(wait(|| l.passes() == 1));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(l.passes(), 1, "the receive returned without data");
        assert!(l.stop(), "the stop wake did not end the loop");
    }

    /// A wake runs the time-gated poll and nothing else, however many come
    /// (a forged source address can do no more than the real waker here).
    #[test]
    fn wakes_run_the_gated_poll_and_count_nothing() {
        let (mut control, ingest, _hints) = rig(1);
        let l = Loop::start(ingest);
        let t = std::time::Instant::now();
        // The first 5 ms of the process clock are inside the gate.
        let polled = wait(|| {
            l.waker.wake();
            std::thread::sleep(WAKE_INTERVAL);
            l.polls() >= 1
        });
        assert!(polled, "a wake runs the poll");
        // Only a poll can publish the generation, and only wakes drive it.
        admit(&mut control, 7);
        assert_eq!(control.telemetry(0).expect("slot").ingest, None);
        let published = wait(|| {
            l.waker.wake();
            std::thread::sleep(WAKE_INTERVAL);
            control.telemetry(0).expect("slot").ingest.is_some()
        });
        assert!(published, "wakes keep the poll running");

        // A flood: many passes, but still at most one poll per interval.
        let before = l.passes();
        for _ in 0..20_000 {
            l.waker.wake();
        }
        assert!(wait(|| l.passes() > before + 100), "the flood arrived");
        let polls = l.polls();
        let gate = u64::try_from(t.elapsed().as_nanos()).expect("ns") / POLL_INTERVAL_NS + 2;
        assert!(polls <= gate, "{polls} polls, the gate allows {gate}");
        let g = control.global_telemetry();
        assert_eq!((g.malformed, g.unknown_session), (0, 0));
        assert!(l.stop());
    }

    /// The wake timer runs until the network thread has exited. This
    /// "network thread" needs several wakes after the stop, as if the stop
    /// wake had been lost: only the timer can send them.
    #[test]
    fn the_wake_timer_runs_until_the_network_thread_exits() {
        let socket = local_socket();
        let audio = v4(socket.local_addr().expect("addr"));
        let waker = Arc::new(Waker::new(audio).expect("waker"));
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let st = Arc::clone(&stop);
        let net = std::thread::spawn(move || {
            let mut left = 10;
            while left > 0 {
                socket.recv(&mut [0u8; 8]).expect("recv");
                if st.load(Ordering::Acquire) {
                    left -= 1;
                }
            }
        });
        // The timer starts only once the stop flag is set, which
        // `request_stop` does after `stop_threads` has read the counter:
        // every wake it sends is sent inside the wait, and none is queued
        // before it, so each of the ten receives is of a wake sent then.
        let (w, d, st) = (Arc::clone(&waker), Arc::clone(&done), Arc::clone(&stop));
        let timer = std::thread::spawn(move || {
            while !st.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            run_wake_timer(&w, &d)
        });
        let stats = NetStats::default();
        let record = stop_threads(Some(net), Some(timer), &stop, &done, &waker, &stats);
        assert!(record.joined, "the timer stopped first");
        // The record is read when the network thread has exited, before the
        // timer is joined, and `Waker::wake` counts after its send: the
        // last wake's count may land after the read, so the record holds at
        // least nine. Both threads are joined now, so the waker's own
        // count is exact: ten receives after the stop are ten wakes sent
        // inside the wait (the stop wake and at least nine of the timer).
        assert!(record.wakes_sent >= 9, "{record:?}");
        assert!(waker.wakes_sent() >= 10, "{record:?}");
        assert_eq!(record.send_failures, 0);
        // This thread is not `run`.
        assert!(!record.returned);
    }

    /// Only the waker's exact source with the exact payload is a wake:
    /// every other datagram is counted as before.
    #[test]
    fn only_the_wakers_own_datagram_is_a_wake() {
        let (mut control, ingest, _hints) = rig(1);
        let l = Loop::start(ingest);
        // A client on the same host sending the wake bytes.
        local_socket().send_to(&WAKE, l.audio).expect("send");
        // The wake source (forged, say) with other sizes and bytes.
        for bad in [&b""[..], b"w", b"kw", b"wkw", &[0u8; 40]] {
            l.waker.socket.send_to(bad, l.audio).expect("send");
        }
        // An audio datagram from the wake source is still decoded.
        let audio = datagram(0, 9, 0, 0);
        l.waker.socket.send_to(&audio, l.audio).expect("send");
        let mut counts = (0, 0);
        wait(|| {
            let g = control.global_telemetry();
            counts = (g.malformed, g.unknown_session);
            counts.0 >= 6 && counts.1 >= 1
        });
        assert_eq!(counts, (6, 1));
        assert!(l.stop());
    }

    /// Soak for the 997 race (story eaf952): 16 loops with their wake
    /// timers. Each gets datagrams at random 0 to 20 ms gaps with
    /// busy-waited timing, so arrivals keep meeting the moments a timed
    /// receive would expire. Run on Windows with
    /// `cargo test --release -p lanmixer --lib soak -- --ignored --nocapture`.
    #[test]
    #[ignore = "2 minutes on 16 busy threads; run in release"]
    fn soak_receives_lose_nothing() {
        const SECS: u64 = 120;
        let soaks: Vec<_> = (0..16u64)
            .map(|k| {
                std::thread::spawn(move || {
                    let (mut control, ingest, _hints) = rig(1);
                    let l = Loop::start(ingest);
                    let done = AtomicBool::new(false);
                    // No such client_id, so each one counts unknown_session.
                    let d = datagram(5, 7, 0, 0);
                    let s = local_socket();
                    let mut sent = 0u64;
                    std::thread::scope(|sc| {
                        sc.spawn(|| run_wake_timer(&l.waker, &done));
                        let mut rng = 0x9E37_79B9_7F4A_7C15u64 ^ (k * 7919 + 1);
                        let mut next = std::time::Instant::now();
                        let end = next + Duration::from_secs(SECS);
                        while next < end {
                            rng ^= rng << 13;
                            rng ^= rng >> 7;
                            rng ^= rng << 17;
                            next += Duration::from_micros(rng % 20_000);
                            while std::time::Instant::now() < next {
                                std::hint::spin_loop();
                            }
                            s.send_to(&d, l.audio).expect("send");
                            sent += 1;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                        done.store(true, Ordering::Release);
                    });
                    let g = control.global_telemetry();
                    let io_pending = l.stats.io_pending.load(Ordering::Relaxed);
                    let passes = l.passes();
                    assert!(l.stop());
                    [sent, g.unknown_session, g.malformed, io_pending, passes]
                })
            })
            .collect();
        let [sent, got, malformed, io_pending, passes] = soaks
            .into_iter()
            .map(|h| h.join().expect("soak thread"))
            .fold([0; 5], |a, b| std::array::from_fn(|i| a[i] + b[i]));
        eprintln!(
            "soak: {sent} sent, {got} received, {} lost, {io_pending} x error 997, \
             {malformed} malformed, {passes} passes",
            sent.saturating_sub(got)
        );
        assert_eq!((got, malformed, io_pending), (sent, 0, 0));
    }
}
