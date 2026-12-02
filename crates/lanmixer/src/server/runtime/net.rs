//! The network receive thread (`lanmixer-net`, SPEC §4.D, §5.4, §5.12).
//!
//! One thread serves every slot. It owns the per-slot [`SlotIngest`],
//! [`ArrivalClock`] and ingest telemetry publisher, and the global
//! [`DropCounters`]. Each loop pass makes one blocking `recv_from` with the
//! 5 ms read timeout (the only blocking call), then runs the stall poll
//! pass if 5 ms have passed since the last one.
//!
//! The per-datagram path ([`NetIngest::on_datagram`]) and the poll pass
//! ([`NetIngest::poll`]) do not allocate, lock or log; a test runs both
//! under the no-alloc harness. Errors from `recv_from` are never logged:
//! the timeout and a Windows `WSAECONNRESET` are ignored, an oversized
//! datagram (Windows `WSAEMSGSIZE`) counts `malformed`.
//!
//! Telemetry: the slot's ingest counters are published after every
//! [`SlotIngest::on_datagram`], whatever its outcome, and after every
//! [`SlotIngest::poll`] (the §5.12 publish contract), so a count made just
//! before a rebind stays with the old session.
//!
//! Hint plumbing (Gate 1 decision 4): when a slot's snapshot shows a
//! generation the thread has not seen yet, it loads the slot's
//! `capture_block_frames` word from [`CaptureHints`] (stored by the control
//! thread before `admit`) and hands it to
//! [`ArrivalClock::set_capture_block_frames`], before `on_datagram` or
//! `poll` runs.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use lanmixer_audio::monotonic_ns;
use lanmixer_dsp::clock::ArrivalClock;
use lanmixer_dsp::ingest::{IngestOutcome, SlotIngest, SlotSnapshot, SlotState};
use lanmixer_dsp::slot::{NetSlots, SlotShared};
use lanmixer_dsp::telemetry::{DropCounters, IngestTelemetryPublisher};
use lanmixer_protocol::packet::{RECV_BUF_LEN, decode};

use crate::server::session::CaptureHints;

/// UDP receive timeout (Gate 1 decision 7, SPEC §4.D).
pub const RECV_TIMEOUT: Duration = Duration::from_millis(5);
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
    /// The 5 ms timeout, or an ICMP-triggered reset (Windows
    /// `WSAECONNRESET`): nothing to do.
    Timeout,
    /// A datagram larger than the buffer (Windows `WSAEMSGSIZE`, 10040;
    /// other OSes truncate it and decode rejects it). §4.B.3: `malformed`.
    Oversized,
    /// Anything else.
    Other,
}

/// Windows `WSAEMSGSIZE`.
const WSAEMSGSIZE: i32 = 10040;

fn recv_error(e: &std::io::Error) -> RecvError {
    use std::io::ErrorKind;
    if cfg!(windows) && e.raw_os_error() == Some(WSAEMSGSIZE) {
        return RecvError::Oversized;
    }
    match e.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset => {
            RecvError::Timeout
        }
        _ => RecvError::Other,
    }
}

/// Runs the network loop until `stop` is set. `passes` counts loop passes
/// (one receive each).
pub fn run(socket: &UdpSocket, mut ingest: NetIngest, stop: &AtomicBool, passes: &AtomicU64) {
    let mut buf = [0u8; RECV_BUF_LEN];
    let mut last_poll = 0u64;
    while !stop.load(Ordering::Acquire) {
        passes.fetch_add(1, Ordering::Relaxed);
        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                let now = monotonic_ns();
                let datagram = buf.get(..n).unwrap_or(&[]);
                match src {
                    SocketAddr::V4(a) => {
                        ingest.on_datagram(datagram, *a.ip(), now);
                    }
                    // The socket is IPv4; count it like any foreign sender.
                    SocketAddr::V6(_) => ingest.drops.count_unknown_session(),
                }
            }
            Err(e) => match recv_error(&e) {
                RecvError::Timeout => {}
                RecvError::Oversized => ingest.drops.count_malformed(),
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
        hints.store_hint(0, 480);
        let g1 = admit(&mut control, 7);
        ingest.poll(0);
        assert_eq!(ingest.slots[0].hint_gen, g1);
        // 480 frames at 48 kHz = 10 ms. The hint is set before the first
        // datagram binds the rate, so the clock reports it once bound.
        ingest.on_datagram(&datagram(0, 7, 0, 0), PEER, MS);
        assert_eq!(ingest.slots[0].arrival.hint_ns(), 10_000_000);

        control.release(0, g1, 1).expect("release");
        let _ = control.poll_releases(200);
        hints.store_hint(0, 96);
        let g2 = admit(&mut control, 8);
        // The datagram path applies it too (no poll in between).
        ingest.on_datagram(&datagram(0, 8, 0, 0), PEER, 300 * MS);
        assert_eq!(ingest.slots[0].hint_gen, g2);
        assert_eq!(ingest.slots[0].arrival.hint_ns(), 2_000_000);
    }
}
