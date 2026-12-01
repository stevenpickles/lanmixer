//! Stream ingest, network side: session and epoch checks, `seq` and
//! `frame_index` tracking, exact gap zero-fill, late/duplicate drop, numeric
//! sanitising, timeline resets and the data-plane stall rules (SPEC §5.3.3,
//! §5.3.4, §5.4).
//!
//! One [`SlotIngest`] per slot runs on the network receive thread. It owns
//! the producing halves of the slot's frame ring and event queue and keeps
//! the §5.4 tracking record. It never allocates, locks or panics, and it
//! makes no clock or system calls: the caller passes the monotonic time
//! (`now_ns`, ns since server start) and a plain [`SlotSnapshot`] of the
//! control-plane words on every call.
//!
//! # Per datagram ([`SlotIngest::on_datagram`])
//!
//! The caller decodes the datagram (`lanmixer_protocol::packet::decode`),
//! looks the slot up by `client_id` (an out-of-range id is its own
//! `unknown_session` drop) and hands over the header and payload. Steps 1-8
//! of §5.4 then run in order:
//!
//! 1. state Active, `session_id` and source IP, else
//!    [`DropReason::UnknownSession`];
//! 2. rebind the tracking record if the slot generation changed;
//! 3. epoch ([`DropReason::WrongEpoch`], counted) and channels
//!    ([`DropReason::Malformed`]); an epoch change sets `new_timeline`;
//! 4. sequence: late or duplicate (from the 64-entry receive bitmap) drops,
//!    `late_run >= 64` resync, then `restart_request.swap(0)`;
//! 5. timeline classification (the step-5 table) with
//!    `G = `[`gap_limit_frames`]`(fs_in)`;
//! 6. write: sanitize, mono up-mix, push;
//! 7. `END_OF_STREAM`;
//! 8. arrival bookkeeping and `W` publication.
//!
//! **Clock hook** ([`ArrivalSink`], a24577). For every accepted datagram,
//! `pre` runs after the classification and the space checks, before
//! `idle` is cleared and before any push or `W` store, with an
//! [`ArrivalPre`] (flags, `fd`, `frame_count`); `post` runs with the
//! [`Arrival`] just before `W` is published. Clock recovery uses `pre` to
//! shift, re-phase or re-initialise the arrival DLL and publish it before
//! the `Reset` is pushed, and `post` to update the DLL and the burst
//! estimator and publish the burst word before `W` (SPEC §5.6.2, §5.6.4).
//!
//! Every datagram that passes step 4 is *accepted*: it counts as an arrival
//! (`idle = false`, `stalled_since = 0`, `last_accept_time`) and returns an
//! [`Arrival`], even if it is then dropped for overrun or event overflow.
//!
//! **Atomicity.** The action is classified first, then the event-queue free
//! slots (one for `Reset`/`Gap`, one for `EndOfStream`) and the ring space
//! are checked, and only then is anything pushed. Both can only grow
//! concurrently (the render thread is the only consumer), so the pushes that
//! follow cannot fail. An overrun or event overflow therefore writes
//! nothing and leaves the sequence and timeline state (`seq_synced`,
//! `expected_seq`, `next_frame`, bitmap, `W`, `lost`) unchanged, so the next
//! datagram shows a gap. If the event queue and the ring are both short,
//! the datagram counts as `event_overflow`.
//!
//! **Rulings where the SPEC is silent** (recorded for the SPEC follow-up):
//!
//! * An overrun or event overflow on a datagram that would start a timeline
//!   pushes no `Reset`. If the start came from a pending `new_timeline` or
//!   from `RESET_STREAM`, `new_timeline = true` is kept, so the next
//!   accepted datagram starts the timeline. A start forced by the step-5
//!   table leaves tracking unchanged and the next datagram is classified
//!   again. `timeline_reset` and
//!   `lost` are only counted when the action is carried out.
//! * `event_overflow` counts as an arrival, exactly like an overrun.
//! * A `restart_request` taken by a datagram that is then dropped for
//!   overrun or event overflow is not lost: its `new_timeline = true` stays.
//! * `late_run` is reset by every datagram that passes step 4, including
//!   one that re-baselines after a resync.
//! * Counters are cumulative per slot and are not cleared on rebind; `W` is
//!   never reset (it counts frames ever pushed into this ring).
//!
//! # Stall poll ([`SlotIngest::poll`])
//!
//! Called on every network loop pass (after each datagram and on the 5 ms
//! receive timeout). It skips a slot that is not Active, rebinds first if
//! the generation changed (so a reused slot is never judged by the previous
//! session's record), and then, if the stream is not idle and
//! `now - last_accept_time >= 50 ms`, sets `new_timeline` and stores the
//! generation-tagged `stalled_since` word ([`pack_stalled_since`]). The
//! control thread evaluates the word with [`stall_release_due`].
//!
//! # Events and the write index
//!
//! [`IngestEvent`]s carry `at = W` at the moment they are pushed: a `Reset`
//! or `Gap` before the frames it describes, an `EndOfStream` after them.
//! `W` is published to [`StreamShared::write_index`] with `Release` at the
//! end of every accepted datagram. The event queue has no peek, so a
//! consumer snapshots its available frames first and then drains events.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use lanmixer_protocol::packet::{
    FLAG_END_OF_STREAM, FLAG_RESET_STREAM, HEADER_LEN, Header, delta, payload_samples,
};

use crate::ringbuf::{EventProducer, FrameProducer};

/// Largest sample magnitude after sanitising (SPEC §5.2).
pub const SAMPLE_LIMIT: f32 = 4.0;

/// Inter-arrival time after which the network thread declares a stall
/// (SPEC §5.3.4): 50 ms, in ns.
pub const STALL_DETECT_NS: u64 = 50_000_000;

/// Age of the `stalled_since` tag at which the control thread releases the
/// slot (SPEC §5.3.4): 3 s, in ms.
pub const STALL_RELEASE_MS: u32 = 3_000;

/// Consecutive late or duplicate drops that force a `seq` resync (SPEC §5.4
/// step 4).
pub const LATE_RUN_RESYNC: u32 = 64;

/// Event pushed from the network thread to the render thread (SPEC §5.3.3).
/// `at` is the cumulative write index `W` when the event was pushed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestEvent {
    /// A new timeline starts at `at`, with this slot generation and format.
    Reset {
        /// Write index of the first frame of the timeline.
        at: u64,
        /// Slot generation the timeline belongs to.
        generation: u32,
        /// Stream sample rate, Hz.
        fs_in: u32,
        /// Stream channel count (1 or 2; the ring is always stereo).
        channels: u8,
        /// Stream epoch.
        epoch: u8,
    },
    /// Frames `[at, at + len)` are zero fill for lost datagrams.
    Gap {
        /// Write index of the first zero frame.
        at: u64,
        /// Number of zero frames, `1..=G`.
        len: u32,
    },
    /// The current timeline ends at `at`.
    EndOfStream {
        /// Write index just past the last frame of the timeline.
        at: u64,
    },
}

/// The per-slot atomic words that ingest shares with the render and
/// control threads (SPEC §5.3.2). `state_gen`, `session`, `format` and
/// `render_ack` belong to the slot table and reach ingest as a
/// [`SlotSnapshot`].
///
/// Writers store with `Release`, readers load with `Acquire`.
#[derive(Debug, Default)]
pub struct StreamShared {
    /// Cumulative write index `W` (frames ever pushed). Written by the
    /// network thread after each accepted datagram.
    pub write_index: AtomicU64,
    /// `0`, or [`pack_stalled_since`]`(generation, tag_ms)`. Written by the
    /// network thread; zeroed by the control thread on Free -> Active;
    /// read by the control thread.
    pub stalled_since: AtomicU64,
    /// `0`, or the generation for which the render thread entered Stalled.
    /// Set by the render thread, taken by the network thread with
    /// `swap(0)`.
    pub restart_request: AtomicU32,
}

impl StreamShared {
    /// All words zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            write_index: AtomicU64::new(0),
            stalled_since: AtomicU64::new(0),
            restart_request: AtomicU32::new(0),
        }
    }

    /// Loads `W` (`Acquire`).
    #[must_use]
    pub fn load_write_index(&self) -> u64 {
        self.write_index.load(Ordering::Acquire)
    }

    /// Loads the `stalled_since` word (`Acquire`). The control thread loads
    /// it *before* sampling `now_ms` (SPEC §5.3.4).
    #[must_use]
    pub fn load_stalled_since(&self) -> u64 {
        self.stalled_since.load(Ordering::Acquire)
    }

    /// Render side: asks the network thread to start a new timeline for
    /// `generation` (SPEC §5.5.2). Stores with `Release`.
    pub fn request_restart(&self, generation: u32) {
        self.restart_request.store(generation, Ordering::Release);
    }
}

/// Packs a `stalled_since` word: generation in bits 63-32, `tag_ms` in bits
/// 31-0. Nonzero for every Active generation (>= 1).
#[must_use]
pub const fn pack_stalled_since(generation: u32, tag_ms: u32) -> u64 {
    ((generation as u64) << 32) | tag_ms as u64
}

/// Unpacks a `stalled_since` word into `(generation, tag_ms)`. `None` for
/// `0` (not stalled).
#[must_use]
pub const fn unpack_stalled_since(word: u64) -> Option<(u32, u32)> {
    if word == 0 {
        None
    } else {
        Some(((word >> 32) as u32, word as u32))
    }
}

/// Converts monotonic ns since server start to the wrapping ms tag used in
/// `stalled_since`: `(ns / 1e6) as u32`.
#[must_use]
pub const fn tag_ms(ns: u64) -> u32 {
    (ns / 1_000_000) as u32
}

/// The control thread's 3 s release predicate (SPEC §5.3.4): `word` is
/// nonzero, its generation tag equals `generation` (the slot's current
/// one), and `(now_ms - tag_ms) as i32 >= 3000` in wrapping u32
/// arithmetic. Load `word` first, then sample `now_ms`.
#[must_use]
pub const fn stall_release_due(word: u64, generation: u32, now_ms: u32) -> bool {
    match unpack_stalled_since(word) {
        Some((tag_gen, tag)) => {
            tag_gen == generation && now_ms.wrapping_sub(tag) as i32 >= STALL_RELEASE_MS as i32
        }
        None => false,
    }
}

/// Gap limit `G = round(fs_in * 0.050)` frames (SPEC §5.4): 2205, 2400,
/// 4410, 4800, 8820 and 9600 for the six supported rates.
#[must_use]
pub const fn gap_limit_frames(fs_in: u32) -> u32 {
    ((fs_in as u64 * 50 + 500) / 1000) as u32
}

/// Control-plane slot state (SPEC §5.3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    /// Unused.
    Free,
    /// Bound to a session; datagrams are ingested.
    Active,
    /// Being released; all datagrams are dropped.
    Releasing,
}

/// Plain snapshot of the slot's control words (`state_gen`, `session`,
/// `format`), loaded by the caller with `Acquire` before each call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotSnapshot {
    /// Slot state.
    pub state: SlotState,
    /// Slot generation (>= 1 while Active).
    pub generation: u32,
    /// The session's `session_id`.
    pub session_id: u32,
    /// The session peer's IPv4 address.
    pub peer_ip: Ipv4Addr,
    /// Current stream rate, Hz.
    pub fs_in: u32,
    /// Current channel count.
    pub channels: u8,
    /// Current stream epoch.
    pub epoch: u8,
}

/// Per-slot counters kept by ingest (SPEC §5.12). Cumulative for the
/// lifetime of the [`SlotIngest`]; they wrap rather than overflow.
/// `malformed` and `unknown_session` are global and are returned as
/// [`DropReason`]s for the caller to count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IngestCounters {
    /// Datagrams dropped because `stream_epoch` differs from the slot's.
    pub wrong_epoch: u64,
    /// Datagrams inferred lost from `seq` (the sum of `ds`).
    pub lost: u64,
    /// Datagrams dropped as late (`ds < 0`, not in the bitmap).
    pub late: u64,
    /// Datagrams dropped as duplicates (`ds < 0`, in the bitmap).
    pub duplicate: u64,
    /// Timelines started because of an over-limit, unfitting,
    /// inconsistent or overlapping `frame_index`.
    pub timeline_reset: u64,
    /// Accepted datagrams dropped because the ring lacked space.
    pub overrun: u64,
    /// Accepted datagrams dropped because the event queue was full.
    pub event_overflow: u64,
}

/// Arrival record for clock recovery (SPEC §5.6.2, §5.6.4), one per
/// accepted datagram. The arrival DLL uses it only when
/// `frames_written > 0`; the burst estimator uses the interval to the
/// previous arrival only when `interval_valid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// Arrival time, monotonic ns (the `now_ns` passed in).
    pub t_ns: u64,
    /// Write index `W` after this datagram.
    pub w_after: u64,
    /// Frames pushed for this datagram, gap fill included (0 on overrun or
    /// event overflow).
    pub frames_written: u64,
    /// `false` for the first arrival of a binding, when this datagram
    /// starts a timeline (`Reset`) or fills a `Gap`, and when the interval
    /// is 50 ms or more (a stall).
    pub interval_valid: bool,
}

/// Classification of one accepted datagram, handed to
/// [`ArrivalSink::pre`] (a24577 Gate 1 decision 3). `pre` runs after the
/// step-5 classification and the step-6 space checks, and before any event
/// push, frame write, `idle` change or `W` store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArrivalPre {
    /// Arrival time, monotonic ns (the `now_ns` passed in).
    pub t_ns: u64,
    /// Slot generation of the tracking record.
    pub generation: u32,
    /// Stream epoch of the slot format.
    pub epoch: u8,
    /// Stream sample rate of the slot format, Hz.
    pub fs_in: u32,
    /// The datagram carries `RESET_STREAM`.
    pub reset_stream: bool,
    /// The tracking record had `idle = true` when the datagram arrived.
    pub idle: bool,
    /// The sequence check was skipped (`seq_synced = false`): the first
    /// datagram of a binding, or a baseline after a `late_run` resync.
    pub resync_baseline: bool,
    /// This datagram pushes a `Reset` (a timeline start that is carried
    /// out, not dropped for overrun or event overflow).
    pub timeline_start: bool,
    /// Frames are written for this datagram (`false` on an overrun or
    /// event-overflow drop).
    pub writes: bool,
    /// `delta(frame_index, next_frame)` against the tracking record,
    /// computed for every accepted datagram, also when a timeline start is
    /// already pending. Meaningless for the first datagram of a binding.
    pub fd: i32,
    /// Header `frame_count`.
    pub frame_count: u32,
    /// Same as [`Arrival::interval_valid`].
    pub interval_valid: bool,
}

/// Clock-recovery hook called by [`SlotIngest::on_datagram`] for every
/// accepted datagram (a24577 Gate 1 decision 3). Both calls run on the
/// network thread and must not allocate, lock or block.
///
/// * [`pre`](Self::pre) runs before any `Reset` push or `W` store, so state
///   it publishes (Release) is visible to a render thread that sees the
///   `Reset`.
/// * [`post`](Self::post) runs after the frames are written and before `W`
///   is published (Release), so a word it stores (Release) is visible to a
///   render thread that sees the new `W`.
///
/// `()` is the no-op sink.
pub trait ArrivalSink {
    /// Classification of the accepted datagram; see [`ArrivalPre`].
    fn pre(&mut self, pre: &ArrivalPre);
    /// The arrival record; called once per accepted datagram, after `pre`.
    fn post(&mut self, arrival: &Arrival);
}

impl ArrivalSink for () {
    fn pre(&mut self, _pre: &ArrivalPre) {}
    fn post(&mut self, _arrival: &Arrival) {}
}

/// Why a datagram was dropped before it was accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// Header inconsistent with the payload, or `channels` differs from
    /// the slot format. Global counter, kept by the caller.
    Malformed,
    /// Slot not Active, wrong `session_id`, or wrong source IP. Global
    /// counter, kept by the caller.
    UnknownSession,
    /// `stream_epoch` differs from the slot epoch (counted per slot).
    WrongEpoch,
    /// `seq` before `expected_seq` and not received (counted per slot).
    Late,
    /// `seq` before `expected_seq` and already received (counted per slot).
    Duplicate,
}

/// Result of [`SlotIngest::on_datagram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestOutcome {
    /// Accepted and written.
    Written(Arrival),
    /// Accepted (an arrival) but dropped: not enough ring space.
    Overrun(Arrival),
    /// Accepted (an arrival) but dropped: not enough event-queue space.
    EventOverflow(Arrival),
    /// Not accepted.
    Dropped(DropReason),
}

impl IngestOutcome {
    /// The arrival record, for every accepted datagram.
    #[must_use]
    pub const fn arrival(&self) -> Option<Arrival> {
        match *self {
            Self::Written(a) | Self::Overrun(a) | Self::EventOverflow(a) => Some(a),
            Self::Dropped(_) => None,
        }
    }
}

/// The §5.4 tracking record.
#[derive(Debug, Clone, Copy)]
struct Tracking {
    generation: u32,
    epoch: u8,
    seq_synced: bool,
    new_timeline: bool,
    idle: bool,
    expected_seq: u32,
    next_frame: u32,
    late_run: u32,
    /// Bit `i` set: `expected_seq - 1 - i` was received.
    bitmap: u64,
    last_accept_ns: u64,
    /// An arrival has been recorded since the last rebind.
    has_arrival: bool,
}

impl Tracking {
    const fn fresh(generation: u32) -> Self {
        Self {
            generation,
            epoch: 0,
            seq_synced: false,
            new_timeline: true,
            idle: true,
            expected_seq: 0,
            next_frame: 0,
            late_run: 0,
            bitmap: 0,
            last_accept_ns: 0,
            has_arrival: false,
        }
    }
}

/// Step-5 classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// `ds = 0`, `fd = 0`.
    Contiguous,
    /// Zero-fill `fd` frames, then write.
    Gap(u32),
    /// Start a timeline; `forced` counts `timeline_reset`.
    Start { forced: bool },
}

/// Per-slot ingest on the network thread. See the module docs.
#[derive(Debug)]
pub struct SlotIngest {
    frames: FrameProducer,
    events: EventProducer<IngestEvent>,
    t: Tracking,
    counters: IngestCounters,
    w: u64,
}

impl SlotIngest {
    /// Creates the ingest state for one slot from the producing halves of
    /// its frame ring and event queue. The record starts unbound
    /// (generation 0), idle, with a timeline pending.
    #[must_use]
    pub fn new(frames: FrameProducer, events: EventProducer<IngestEvent>) -> Self {
        Self {
            frames,
            events,
            t: Tracking::fresh(0),
            counters: IngestCounters::default(),
            w: 0,
        }
    }

    /// Counters so far.
    #[must_use]
    pub fn counters(&self) -> IngestCounters {
        self.counters
    }

    /// The cumulative write index `W`.
    #[must_use]
    pub fn write_index(&self) -> u64 {
        self.w
    }

    /// The generation the tracking record is bound to.
    #[must_use]
    pub fn bound_generation(&self) -> u32 {
        self.t.generation
    }

    /// `true` while the stall timers are disarmed (new binding, or after
    /// `END_OF_STREAM`).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.t.idle
    }

    /// `true` if the next accepted datagram starts a timeline.
    #[must_use]
    pub fn timeline_pending(&self) -> bool {
        self.t.new_timeline
    }

    /// Ingests one datagram that passed `packet::decode` (SPEC §5.4 steps
    /// 1-8). `src_ip` is the datagram's source address and `now_ns` its
    /// arrival time (monotonic ns since server start). `sink` receives
    /// [`ArrivalSink::pre`] and [`ArrivalSink::post`] for every accepted
    /// datagram; pass `&mut ()` for none.
    #[allow(clippy::too_many_arguments)]
    pub fn on_datagram(
        &mut self,
        shared: &StreamShared,
        slot: &SlotSnapshot,
        src_ip: Ipv4Addr,
        header: &Header,
        payload: &[u8],
        now_ns: u64,
        sink: &mut impl ArrivalSink,
    ) -> IngestOutcome {
        // The header is handed in directly, so re-check the decode
        // invariants the rest of this function relies on.
        if !header_consistent(header, payload) {
            return IngestOutcome::Dropped(DropReason::Malformed);
        }

        // Step 1: slot and session.
        if slot.state != SlotState::Active
            || header.session_id != slot.session_id
            || src_ip != slot.peer_ip
        {
            return IngestOutcome::Dropped(DropReason::UnknownSession);
        }

        // Step 2: generation.
        if slot.generation != self.t.generation {
            self.rebind(slot.generation);
        }

        // Step 3: epoch and channels.
        if header.stream_epoch != slot.epoch {
            self.counters.wrong_epoch = self.counters.wrong_epoch.wrapping_add(1);
            return IngestOutcome::Dropped(DropReason::WrongEpoch);
        }
        if header.channels != slot.channels {
            return IngestOutcome::Dropped(DropReason::Malformed);
        }
        if self.t.epoch != slot.epoch {
            self.t.epoch = slot.epoch;
            self.t.new_timeline = true;
        }

        // Step 4: sequence. `ds` is non-negative from here on.
        let was_synced = self.t.seq_synced;
        let ds: u32 = if was_synced {
            let d = delta(header.seq, self.t.expected_seq);
            if d < 0 {
                return IngestOutcome::Dropped(self.drop_old(header.seq));
            }
            d.unsigned_abs()
        } else {
            0
        };
        self.t.late_run = 0;

        // Render restart request: always swapped; honoured only for the
        // bound generation. If a timeline starts anyway, it serves it.
        let req = shared.restart_request.swap(0, Ordering::AcqRel);
        if req != 0 && req == self.t.generation {
            self.t.new_timeline = true;
        }

        // Step 5: classify (no mutation of ring, queue or timeline yet).
        // `fd` is computed even when a start is pending (clock recovery
        // needs it for the timeline-start rules, §5.6.2).
        let fc = u64::from(header.frame_count);
        let free = self.frames.free_frames() as u64;
        let fd = delta(header.frame_index, self.t.next_frame);
        let reset_stream = header.flags & FLAG_RESET_STREAM != 0;
        let action = if self.t.new_timeline || reset_stream {
            Action::Start { forced: false }
        } else if fd > 0 {
            let len = fd.unsigned_abs();
            if len > gap_limit_frames(slot.fs_in) || u64::from(len) + fc > free {
                Action::Start { forced: true }
            } else {
                Action::Gap(len)
            }
        } else if fd == 0 && ds == 0 {
            Action::Contiguous
        } else {
            // ds > 0 with fd <= 0 (inconsistent), or ds = 0 with fd < 0
            // (overlap).
            Action::Start { forced: true }
        };
        let eos = header.flags & FLAG_END_OF_STREAM != 0;
        let interval_valid = self.t.has_arrival
            && action == Action::Contiguous
            && now_ns.saturating_sub(self.t.last_accept_ns) < STALL_DETECT_NS;

        // Space checks before any write (step 6, §5.3.3).
        let events_needed = usize::from(action != Action::Contiguous) + usize::from(eos);
        let frames_needed = match action {
            Action::Gap(len) => u64::from(len) + fc,
            _ => fc,
        };
        let overflow = self.events.free() < events_needed;
        let dropped = overflow || free < frames_needed;

        // Clock-recovery hook: before `idle` is cleared and before any push
        // or `W` store (a24577 decision 3).
        sink.pre(&ArrivalPre {
            t_ns: now_ns,
            generation: self.t.generation,
            epoch: slot.epoch,
            fs_in: slot.fs_in,
            reset_stream,
            idle: self.t.idle,
            resync_baseline: !was_synced,
            timeline_start: !dropped && matches!(action, Action::Start { .. }),
            writes: !dropped,
            fd,
            frame_count: u32::from(header.frame_count),
            interval_valid,
        });

        // Accepted: arrival bookkeeping (steps 5 and 8) happens even if the
        // datagram is then dropped for space.
        self.t.idle = false;
        shared.stalled_since.store(0, Ordering::Release);
        self.t.last_accept_ns = now_ns;
        self.t.has_arrival = true;

        if dropped {
            // A timeline start requested by RESET_STREAM stays pending, as
            // one from `new_timeline` does, so the next accepted datagram
            // is never spliced onto the old timeline.
            if reset_stream {
                self.t.new_timeline = true;
            }
            let arrival = self.publish(shared, now_ns, 0, interval_valid, sink);
            return if overflow {
                self.counters.event_overflow = self.counters.event_overflow.wrapping_add(1);
                IngestOutcome::EventOverflow(arrival)
            } else {
                self.counters.overrun = self.counters.overrun.wrapping_add(1);
                IngestOutcome::Overrun(arrival)
            };
        }

        // Commit. The checks above guarantee every push succeeds; `W` only
        // advances by what was actually pushed regardless.
        let w_before = self.w;
        match action {
            Action::Contiguous => {}
            Action::Gap(len) => {
                let _ = self.events.push(IngestEvent::Gap { at: self.w, len });
                if self.frames.push_zeros(len as usize) {
                    self.w = self.w.wrapping_add(u64::from(len));
                }
            }
            Action::Start { forced } => {
                let _ = self.events.push(IngestEvent::Reset {
                    at: self.w,
                    generation: self.t.generation,
                    fs_in: slot.fs_in,
                    channels: slot.channels,
                    epoch: slot.epoch,
                });
                self.t.new_timeline = false;
                if forced {
                    self.counters.timeline_reset = self.counters.timeline_reset.wrapping_add(1);
                }
            }
        }
        if write_payload(
            &mut self.frames,
            header.channels,
            usize::from(header.frame_count),
            payload,
        ) {
            self.w = self.w.wrapping_add(fc);
        }
        self.counters.lost = self.counters.lost.wrapping_add(u64::from(ds));

        self.t.bitmap = if was_synced {
            self.t.bitmap.checked_shl(ds.saturating_add(1)).unwrap_or(0) | 1
        } else {
            1
        };
        self.t.seq_synced = true;
        self.t.expected_seq = header.seq.wrapping_add(1);
        self.t.next_frame = header
            .frame_index
            .wrapping_add(u32::from(header.frame_count));

        // Step 7: END_OF_STREAM.
        if eos {
            let _ = self.events.push(IngestEvent::EndOfStream { at: self.w });
            self.t.new_timeline = true;
            self.t.idle = true;
            shared.stalled_since.store(0, Ordering::Release);
        }

        // Step 8.
        let written = self.w.wrapping_sub(w_before);
        IngestOutcome::Written(self.publish(shared, now_ns, written, interval_valid, sink))
    }

    /// The network thread's per-pass stall check for this slot (SPEC
    /// §5.3.4). Returns `true` if the slot is stalled (the 50 ms rule
    /// fired on this pass).
    pub fn poll(&mut self, shared: &StreamShared, slot: &SlotSnapshot, now_ns: u64) -> bool {
        if slot.state != SlotState::Active {
            return false;
        }
        if slot.generation != self.t.generation {
            self.rebind(slot.generation);
        }
        if self.t.idle || now_ns.saturating_sub(self.t.last_accept_ns) < STALL_DETECT_NS {
            return false;
        }
        self.t.new_timeline = true;
        shared.stalled_since.store(
            pack_stalled_since(self.t.generation, tag_ms(self.t.last_accept_ns)),
            Ordering::Release,
        );
        true
    }

    /// Step 2 / poll rebind: a fresh record for `generation`.
    fn rebind(&mut self, generation: u32) {
        self.t = Tracking::fresh(generation);
    }

    /// Step 4, `ds < 0`: classify via the bitmap, count, track `late_run`.
    fn drop_old(&mut self, seq: u32) -> DropReason {
        // seq = expected_seq - 1 - back. `ds = i32::MIN` gives a large
        // `back`, so it is never read from the bitmap.
        let back = self.t.expected_seq.wrapping_sub(seq).wrapping_sub(1);
        let duplicate = back < u64::BITS && (self.t.bitmap >> back) & 1 == 1;
        let reason = if duplicate {
            self.counters.duplicate = self.counters.duplicate.wrapping_add(1);
            DropReason::Duplicate
        } else {
            self.counters.late = self.counters.late.wrapping_add(1);
            DropReason::Late
        };
        self.t.late_run = self.t.late_run.saturating_add(1);
        if self.t.late_run >= LATE_RUN_RESYNC {
            self.t.seq_synced = false;
            self.t.new_timeline = true;
        }
        reason
    }

    /// Step 8 tail: build the arrival record, run the clock hook's `post`,
    /// then publish `W` (so whatever `post` stores is visible before `W`).
    fn publish(
        &self,
        shared: &StreamShared,
        now_ns: u64,
        frames_written: u64,
        interval_valid: bool,
        sink: &mut impl ArrivalSink,
    ) -> Arrival {
        let arrival = Arrival {
            t_ns: now_ns,
            w_after: self.w,
            frames_written,
            interval_valid,
        };
        sink.post(&arrival);
        shared.write_index.store(self.w, Ordering::Release);
        arrival
    }
}

/// Sanitize one sample (SPEC §5.2): non-finite -> 0, else clamp to ±4.
fn sanitize(s: f32) -> f32 {
    if s.is_finite() {
        s.clamp(-SAMPLE_LIMIT, SAMPLE_LIMIT)
    } else {
        0.0
    }
}

/// Writes `n` frames from the interleaved f32 LE `payload`, sanitised,
/// mono up-mixed to `[s, s]`. All or nothing.
fn write_payload(frames: &mut FrameProducer, channels: u8, n: usize, payload: &[u8]) -> bool {
    let mut samples = payload_samples(payload);
    if channels == 1 {
        frames.push_with(n, |_| {
            let s = sanitize(samples.next().unwrap_or(0.0));
            [s, s]
        })
    } else {
        frames.push_with(n, |_| {
            let l = sanitize(samples.next().unwrap_or(0.0));
            let r = sanitize(samples.next().unwrap_or(0.0));
            [l, r]
        })
    }
}

/// The §4.B.3 invariants that ingest relies on.
fn header_consistent(h: &Header, payload: &[u8]) -> bool {
    matches!(h.channels, 1 | 2)
        && h.frame_count != 0
        && h.session_id != 0
        && h.flags & !(FLAG_RESET_STREAM | FLAG_END_OF_STREAM) == 0
        && HEADER_LEN.checked_add(payload.len()) == Some(h.datagram_len())
}

#[cfg(test)]
mod tests {
    //! Direct-feed tests: real `frame_ring`/`event_queue` pairs, headers and
    //! payloads built with the real codec, every `on_datagram` and `poll`
    //! call wrapped in `assert_no_alloc`.

    use std::collections::VecDeque;

    use lanmixer_protocol::packet::{decode, encode};
    use lanmixer_testkit::no_alloc::assert_no_alloc;

    use super::*;
    use crate::ringbuf::{
        EventConsumer, Frame, FrameConsumer, SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue,
        frame_ring,
    };

    const PEER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
    const SESSION: u32 = 0x1A2B_3C4D;
    const MS: u64 = 1_000_000;
    const RESET: u8 = FLAG_RESET_STREAM;
    const EOS: u8 = FLAG_END_OF_STREAM;
    const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

    /// Exact f32 marker of a frame index: its low 22 bits / 2^20 (< 4.0, so
    /// sanitising leaves it unchanged).
    fn marker(fi: u32) -> f32 {
        (fi & 0x3F_FFFF) as f32 / 1_048_576.0
    }

    fn unmarker(x: f32) -> u32 {
        (x * 1_048_576.0) as u32
    }

    #[derive(Debug, Clone)]
    struct Dg {
        header: Header,
        payload: Vec<u8>,
    }

    /// Encodes and decodes a datagram; `sample(frame_index, channel)`.
    fn build(header: Header, mut sample: impl FnMut(u32, u8) -> f32) -> Dg {
        let mut samples = Vec::new();
        for k in 0..u32::from(header.frame_count) {
            for c in 0..header.channels {
                samples.push(sample(header.frame_index.wrapping_add(k), c));
            }
        }
        let mut buf = vec![0u8; 1500];
        let n = encode(&header, &samples, &mut buf).expect("encode");
        let (h, p) = decode(&buf[..n]).expect("decode");
        Dg {
            header: h,
            payload: p.to_vec(),
        }
    }

    fn hdr(seq: u32, fi: u32, fc: u16, flags: u8) -> Header {
        Header {
            flags,
            client_id: 0,
            channels: 2,
            session_id: SESSION,
            seq,
            frame_index: fi,
            frame_count: fc,
            stream_epoch: 0,
        }
    }

    fn marked(header: Header) -> Dg {
        build(header, |f, c| if c == 0 { marker(f) } else { -marker(f) })
    }

    /// Stereo epoch-0 datagram with `L = marker(frame)`, `R = -L`.
    fn dg(seq: u32, fi: u32, fc: u16, flags: u8) -> Dg {
        marked(hdr(seq, fi, fc, flags))
    }

    fn mframe(fi: u32) -> Frame {
        [marker(fi), -marker(fi)]
    }

    fn slot(fs_in: u32, channels: u8) -> SlotSnapshot {
        SlotSnapshot {
            state: SlotState::Active,
            generation: 1,
            session_id: SESSION,
            peer_ip: PEER,
            fs_in,
            channels,
            epoch: 0,
        }
    }

    /// What the [`Probe`] sink saw on the last accepted datagram.
    #[derive(Debug, Clone, Copy, Default)]
    struct Rec {
        pre: Option<ArrivalPre>,
        post: Option<Arrival>,
        /// Queued events and published `W` when `pre` ran.
        events_at_pre: usize,
        w_at_pre: u64,
        /// Queued events and published `W` when `post` ran.
        events_at_post: usize,
        w_at_post: u64,
        calls: u32,
    }

    /// Records the hook calls together with what the render side could see
    /// at that moment.
    struct Probe<'a> {
        ec: &'a EventConsumer<IngestEvent>,
        shared: &'a StreamShared,
        rec: &'a mut Rec,
    }

    impl ArrivalSink for Probe<'_> {
        fn pre(&mut self, pre: &ArrivalPre) {
            assert!(self.rec.calls.is_multiple_of(2), "pre after pre");
            self.rec.calls += 1;
            self.rec.pre = Some(*pre);
            self.rec.events_at_pre = self.ec.len();
            self.rec.w_at_pre = self.shared.load_write_index();
        }
        fn post(&mut self, arrival: &Arrival) {
            assert!(!self.rec.calls.is_multiple_of(2), "post without pre");
            self.rec.calls += 1;
            self.rec.post = Some(*arrival);
            self.rec.events_at_post = self.ec.len();
            self.rec.w_at_post = self.shared.load_write_index();
        }
    }

    struct Rig {
        ing: SlotIngest,
        fc: FrameConsumer,
        ec: EventConsumer<IngestEvent>,
        shared: StreamShared,
        slot: SlotSnapshot,
        now: u64,
        rec: Rec,
    }

    impl Rig {
        fn new() -> Self {
            Self::with(slot(48_000, 2), SLOT_RING_FRAMES, SLOT_EVENT_CAPACITY)
        }

        fn with(slot: SlotSnapshot, ring: usize, events: usize) -> Self {
            let (fp, fc) = frame_ring(ring);
            let (ep, ec) = event_queue(events);
            Self {
                ing: SlotIngest::new(fp, ep),
                fc,
                ec,
                shared: StreamShared::new(),
                slot,
                now: 0,
                rec: Rec::default(),
            }
        }

        fn feed_from(&mut self, d: &Dg, ip: Ipv4Addr) -> IngestOutcome {
            let Self {
                ing,
                ec,
                shared,
                slot,
                now,
                rec,
                ..
            } = self;
            *rec = Rec::default();
            let mut probe = Probe { ec, shared, rec };
            let o = assert_no_alloc(|| {
                ing.on_datagram(shared, slot, ip, &d.header, &d.payload, *now, &mut probe)
            });
            let accepted = o.arrival().is_some();
            assert_eq!(self.rec.calls, if accepted { 2 } else { 0 });
            if let Some(a) = o.arrival() {
                assert_eq!(self.rec.post, Some(a));
            }
            o
        }

        fn feed(&mut self, d: &Dg) -> IngestOutcome {
            self.feed_from(d, PEER)
        }

        fn poll(&mut self) -> bool {
            let Self {
                ing,
                shared,
                slot,
                now,
                ..
            } = self;
            assert_no_alloc(|| ing.poll(shared, slot, *now))
        }

        fn events(&mut self) -> Vec<IngestEvent> {
            std::iter::from_fn(|| self.ec.pop()).collect()
        }

        fn frames(&mut self) -> Vec<Frame> {
            let mut out = vec![[f32::NAN; 2]; self.fc.available_frames()];
            let n = self.fc.pop_frames(&mut out);
            out.truncate(n);
            out
        }

        fn stalled(&self) -> u64 {
            self.shared.load_stalled_since()
        }

        /// Feeds `n` contiguous 48-frame datagrams, seq `seq0..`, from `fi0`.
        fn prime(&mut self, seq0: u32, fi0: u32, n: u32) {
            for i in 0..n {
                written(self.feed(&dg(seq0.wrapping_add(i), fi0.wrapping_add(i * 48), 48, 0)));
            }
        }
    }

    #[track_caller]
    fn written(o: IngestOutcome) -> Arrival {
        match o {
            IngestOutcome::Written(a) => a,
            other => panic!("expected Written, got {other:?}"),
        }
    }

    fn reset_at(at: u64) -> IngestEvent {
        IngestEvent::Reset {
            at,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }
    }

    // ---- Step-5 table -------------------------------------------------

    #[test]
    fn row_contiguous_writes_payload() {
        let mut r = Rig::new();
        let a = written(r.feed(&dg(0, 1000, 48, 0)));
        assert_eq!(
            a,
            Arrival {
                t_ns: 0,
                w_after: 48,
                frames_written: 48,
                interval_valid: false,
            }
        );
        r.now = MS;
        let a = written(r.feed(&dg(1, 1048, 48, 0)));
        assert_eq!(
            a,
            Arrival {
                t_ns: MS,
                w_after: 96,
                frames_written: 48,
                interval_valid: true,
            }
        );
        assert_eq!(r.events(), [reset_at(0)]);
        let f = r.frames();
        assert_eq!(f.len(), 96);
        for (k, fr) in f.iter().enumerate() {
            assert_eq!(*fr, mframe(1000 + k as u32));
        }
        assert_eq!(r.shared.load_write_index(), 96);
        assert_eq!(r.ing.write_index(), 96);
        assert_eq!(r.ing.counters(), IngestCounters::default());
        assert!(!r.ing.is_idle());
        assert!(!r.ing.timeline_pending());
    }

    #[test]
    fn row_gap_worked_example() {
        // SPEC §5.4: 48 kHz stereo, m = 1; seq 10, 11, 12 lost;
        // next_frame = 624; next datagram seq 13, frame_index 624 + 144.
        let mut r = Rig::new();
        r.prime(0, 144, 10); // seq 9 covers 576..624
        assert_eq!(r.ing.write_index(), 480);
        r.frames();
        r.events();
        let a = written(r.feed(&dg(13, 624 + 48 * 3, 48, 0)));
        assert_eq!(a.w_after, 480 + 144 + 48);
        assert_eq!(a.frames_written, 192);
        assert!(!a.interval_valid);
        assert_eq!(r.events(), [IngestEvent::Gap { at: 480, len: 144 }]);
        let f = r.frames();
        assert_eq!(f.len(), 192);
        assert!(f[..144].iter().all(|x| *x == [0.0, 0.0]));
        for (k, fr) in f[144..].iter().enumerate() {
            assert_eq!(*fr, mframe(768 + k as u32));
        }
        let c = r.ing.counters();
        assert_eq!(c.lost, 3);
        assert_eq!(c.timeline_reset, 0);
        // The timeline continues: the next datagram is contiguous.
        assert!(written(r.feed(&dg(14, 816, 48, 0))).interval_valid);
        assert!(r.events().is_empty());
    }

    #[test]
    fn row_gap_with_ds_zero_is_a_sender_skip() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        let a = written(r.feed(&dg(2, 96 + 10, 48, 0)));
        assert_eq!(a.frames_written, 58);
        assert_eq!(r.events(), [IngestEvent::Gap { at: 96, len: 10 }]);
        assert_eq!(r.ing.counters().lost, 0);
    }

    #[test]
    fn row_inconsistent_starts_timeline() {
        for fi in [96u32, 50] {
            // ds = 3 > 0 with fd = 0, then with fd < 0.
            let mut r = Rig::new();
            r.prime(0, 0, 2);
            r.events();
            let a = written(r.feed(&dg(5, fi, 48, 0)));
            assert!(!a.interval_valid);
            assert_eq!(r.events(), [reset_at(96)]);
            let c = r.ing.counters();
            assert_eq!(c.timeline_reset, 1);
            assert_eq!(c.lost, 3);
            assert_eq!(r.ing.write_index(), 144);
            // New timeline continues from the new frame_index.
            written(r.feed(&dg(6, fi + 48, 48, 0)));
            assert!(r.events().is_empty());
        }
    }

    #[test]
    fn row_overlap_starts_timeline() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        written(r.feed(&dg(2, 90, 48, 0)));
        assert_eq!(r.events(), [reset_at(96)]);
        let c = r.ing.counters();
        assert_eq!(c.timeline_reset, 1);
        assert_eq!(c.lost, 0);
    }

    // ---- Gap limit --------------------------------------------------------

    #[test]
    fn gap_limit_worked_values() {
        let g: Vec<u32> = RATES.iter().map(|&fs| gap_limit_frames(fs)).collect();
        assert_eq!(g, [2205, 2400, 4410, 4800, 8820, 9600]);
        assert_eq!(gap_limit_frames(0), 0);
        assert_eq!(gap_limit_frames(u32::MAX), 214_748_365);
    }

    #[test]
    fn gap_at_limit_fills_and_over_limit_resets() {
        for fs in RATES {
            let g = gap_limit_frames(fs);
            let mut r = Rig::with(slot(fs, 2), SLOT_RING_FRAMES, SLOT_EVENT_CAPACITY);
            written(r.feed(&dg(0, 0, 48, 0)));
            let a = written(r.feed(&dg(1, 48 + g, 48, 0)));
            assert_eq!(a.frames_written, u64::from(g) + 48);
            written(r.feed(&dg(2, 48 + g + 48 + g + 1, 48, 0)));
            let w2 = 48 + u64::from(g) + 48;
            assert_eq!(
                r.events(),
                [
                    IngestEvent::Reset {
                        at: 0,
                        generation: 1,
                        fs_in: fs,
                        channels: 2,
                        epoch: 0
                    },
                    IngestEvent::Gap { at: 48, len: g },
                    IngestEvent::Reset {
                        at: w2,
                        generation: 1,
                        fs_in: fs,
                        channels: 2,
                        epoch: 0
                    },
                ],
                "fs {fs}"
            );
            assert_eq!(r.ing.counters().timeline_reset, 1);
            assert_eq!(r.ing.write_index(), w2 + 48);
        }
    }

    #[test]
    fn gap_that_exactly_fits_is_filled() {
        let mut r = Rig::with(slot(48_000, 2), 200, 16);
        written(r.feed(&dg(0, 0, 48, 0)));
        // free = 152 = gap 104 + 48 payload frames.
        written(r.feed(&dg(1, 48 + 104, 48, 0)));
        assert_eq!(
            r.events(),
            [reset_at(0), IngestEvent::Gap { at: 48, len: 104 }]
        );
        assert_eq!(r.ing.write_index(), 200);
        assert_eq!(r.ing.counters().timeline_reset, 0);
    }

    #[test]
    fn gap_that_does_not_fit_resets() {
        let mut r = Rig::with(slot(48_000, 2), 200, 16);
        written(r.feed(&dg(0, 0, 48, 0)));
        // free = 152; gap 150 + 48 frames does not fit, the payload does.
        written(r.feed(&dg(1, 48 + 150, 48, 0)));
        assert_eq!(r.events(), [reset_at(0), reset_at(48)]);
        assert_eq!(r.ing.counters().timeline_reset, 1);
        assert_eq!(r.ing.write_index(), 96);
        let f = r.frames();
        assert_eq!(f[48], mframe(198));
    }

    // ---- Late, duplicate, resync --------------------------------------------

    #[test]
    fn late_and_duplicate_are_told_apart_by_the_bitmap() {
        let mut r = Rig::new();
        r.prime(0, 0, 6); // seq 0..=5
        written(r.feed(&dg(7, 7 * 48, 48, 0))); // seq 6 missing
        r.events();
        let w = r.ing.write_index();
        let d = DropReason::Duplicate;
        let l = DropReason::Late;
        assert_eq!(r.feed(&dg(3, 3 * 48, 48, 0)), IngestOutcome::Dropped(d));
        assert_eq!(r.feed(&dg(6, 6 * 48, 48, 0)), IngestOutcome::Dropped(l));
        assert_eq!(r.feed(&dg(7, 7 * 48, 48, 0)), IngestOutcome::Dropped(d));
        // A RESET_STREAM datagram that is late is dropped like any other.
        assert_eq!(r.feed(&dg(4, 0, 48, RESET)), IngestOutcome::Dropped(d));
        let c = r.ing.counters();
        assert_eq!((c.duplicate, c.late, c.lost), (3, 1, 1));
        assert_eq!(r.ing.write_index(), w);
        assert!(r.events().is_empty());

        // ds >= 64: the bitmap shift clears every older entry.
        written(r.feed(&dg(78, 78 * 48, 48, 0))); // ds = 70, fd > G: Reset
        assert!(matches!(r.events()[..], [IngestEvent::Reset { .. }]));
        assert_eq!(r.feed(&dg(77, 0, 48, 0)), IngestOutcome::Dropped(l));
        assert_eq!(r.feed(&dg(78, 0, 48, 0)), IngestOutcome::Dropped(d));
        // 64 back from expected_seq (79) is outside the bitmap.
        assert_eq!(r.feed(&dg(79 - 65, 0, 48, 0)), IngestOutcome::Dropped(l));
        // ds = -2^31 counts as before.
        let far = 79u32.wrapping_add(0x8000_0000);
        assert_eq!(r.feed(&dg(far, 0, 48, 0)), IngestOutcome::Dropped(l));
        assert_eq!(r.ing.counters().lost, 1 + 70);
    }

    #[test]
    fn bitmap_jump_of_64_or_more_clears_history() {
        for jump in [64u32, 200] {
            let mut r = Rig::new();
            r.prime(0, 0, 64); // seq 0..=63 received: bitmap full
            let seq = 64 + jump; // ds = jump
            written(r.feed(&dg(seq, seq * 48, 48, 0)));
            let expected = seq + 1;
            // Every seq in the bitmap window except `seq` itself was never
            // received, so each replay is late, not a duplicate. (Sampled:
            // 64 consecutive drops would trigger the late_run resync.)
            for back in [1u32, 8, 9, 10, 32, 62, 63] {
                assert_eq!(
                    r.feed(&dg(expected - 1 - back, 0, 48, 0)),
                    IngestOutcome::Dropped(DropReason::Late),
                    "jump {jump}, back {back}"
                );
            }
            // A seq that was received before the jump is late too.
            assert_eq!(
                r.feed(&dg(63, 0, 48, 0)),
                IngestOutcome::Dropped(DropReason::Late)
            );
            assert_eq!(
                r.feed(&dg(seq, 0, 48, 0)),
                IngestOutcome::Dropped(DropReason::Duplicate)
            );
        }
    }

    #[test]
    fn bitmap_tracks_out_of_order_window() {
        let mut r = Rig::new();
        written(r.feed(&dg(0, 0, 48, 0)));
        // seq 1..=62 lost, 63 arrives (zero-fill would exceed G, so Reset).
        written(r.feed(&dg(63, 63 * 48, 48, 0)));
        // seq 0 is the oldest of the 64 seqs before expected_seq (64).
        assert_eq!(
            r.feed(&dg(0, 0, 48, 0)),
            IngestOutcome::Dropped(DropReason::Duplicate)
        );
        assert_eq!(
            r.feed(&dg(1, 48, 48, 0)),
            IngestOutcome::Dropped(DropReason::Late)
        );
    }

    #[test]
    fn late_run_of_64_resyncs() {
        let mut r = Rig::new();
        r.prime(1000, 0, 2); // expected_seq 1002
        r.events();
        // 63 late drops, an accepted datagram resets the run.
        for i in 0..63 {
            assert!(matches!(
                r.feed(&dg(i, 0, 48, 0)),
                IngestOutcome::Dropped(_)
            ));
        }
        written(r.feed(&dg(1002, 96, 48, 0)));
        for i in 0..63 {
            assert!(matches!(
                r.feed(&dg(i, 0, 48, 0)),
                IngestOutcome::Dropped(_)
            ));
        }
        assert!(!r.ing.timeline_pending());
        // The 64th consecutive drop resyncs.
        assert_eq!(
            r.feed(&dg(63, 0, 48, 0)),
            IngestOutcome::Dropped(DropReason::Late)
        );
        assert!(r.ing.timeline_pending());
        assert!(r.events().is_empty());
        // A sender whose seq went backwards is accepted again, with a Reset,
        // and its seq becomes the new baseline (nothing counted lost).
        let lost = r.ing.counters().lost;
        written(r.feed(&dg(5, 7000, 48, 0)));
        assert_eq!(r.events(), [reset_at(144)]);
        assert_eq!(r.ing.counters().lost, lost);
        written(r.feed(&dg(6, 7048, 48, 0)));
        assert!(r.events().is_empty());
        // The run was reset: one late drop does not resync again.
        assert_eq!(
            r.feed(&dg(1, 0, 48, 0)),
            IngestOutcome::Dropped(DropReason::Late)
        );
        assert!(!r.ing.timeline_pending());
    }

    // ---- Wrap ------------------------------------------------------------------

    #[test]
    fn seq_and_frame_index_wrap() {
        let mut r = Rig::new();
        let s0 = u32::MAX - 2;
        let f0 = u32::MAX - 100; // 48-frame datagrams cross 2^32 at the third
        r.prime(s0, f0, 6); // seq MAX-2 ..= 2
        assert_eq!(r.events(), [reset_at(0)]);
        let f = r.frames();
        assert_eq!(f.len(), 288);
        for (k, fr) in f.iter().enumerate() {
            assert_eq!(*fr, mframe(f0.wrapping_add(k as u32)));
        }
        // Duplicate from before the wrap.
        assert_eq!(
            r.feed(&dg(u32::MAX, f0.wrapping_add(96), 48, 0)),
            IngestOutcome::Dropped(DropReason::Duplicate)
        );
        // Lose seq 3, then gap-fill across the wrapped indices.
        let next = f0.wrapping_add(288);
        written(r.feed(&dg(4, next.wrapping_add(48), 48, 0)));
        assert_eq!(r.events(), [IngestEvent::Gap { at: 288, len: 48 }]);
        assert_eq!(r.ing.counters().lost, 1);

        // Wrap straddling a single datagram, with seq wrapping on a gap.
        let mut r = Rig::new();
        written(r.feed(&dg(u32::MAX, u32::MAX - 10, 48, 0)));
        written(r.feed(&dg(1, 37 + 48, 48, 0))); // seq 0 lost
        assert_eq!(
            r.events(),
            [reset_at(0), IngestEvent::Gap { at: 48, len: 48 }]
        );
        assert_eq!(r.ing.counters().lost, 1);
    }

    // ---- Sanitising -------------------------------------------------------------

    #[test]
    fn sanitize_and_clamp() {
        let vals = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e30,
            -7.5,
            0.5,
            -1e-3,
            f32::MAX,
            4.0,
            -4.000_001,
        ];
        let mut i = 0;
        let mut r = Rig::new();
        let d = build(hdr(0, 0, 5, 0), |_, _| {
            let v = vals[i];
            i += 1;
            v
        });
        written(r.feed(&d));
        assert_eq!(
            r.frames(),
            [
                [0.0, 0.0],
                [0.0, 4.0],
                [-4.0, 0.5],
                [-1e-3, 4.0],
                [4.0, -4.0]
            ]
        );
    }

    #[test]
    fn mono_is_written_as_both_channels() {
        let vals = [0.25f32, f32::NAN, -9.0, -0.75];
        let mut i = 0;
        let mut r = Rig::with(slot(44_100, 1), 64, 4);
        let d = build(
            Header {
                channels: 1,
                ..hdr(0, 0, 4, 0)
            },
            |_, _| {
                let v = vals[i];
                i += 1;
                v
            },
        );
        written(r.feed(&d));
        assert_eq!(
            r.frames(),
            [[0.25, 0.25], [0.0, 0.0], [-4.0, -4.0], [-0.75, -0.75]]
        );
        assert!(matches!(
            r.events()[..],
            [IngestEvent::Reset {
                at: 0,
                channels: 1,
                fs_in: 44_100,
                ..
            }]
        ));
    }

    // ---- END_OF_STREAM ------------------------------------------------------------

    #[test]
    fn eos_follows_frames_and_marker_after_eos_is_one_frame_timeline() {
        let mut r = Rig::new();
        r.now = 5 * MS;
        written(r.feed(&dg(0, 0, 48, 0)));
        r.now = 60 * MS;
        assert!(r.poll()); // stalled_since stored
        assert_ne!(r.stalled(), 0);
        r.now = 61 * MS;
        written(r.feed(&dg(1, 48, 48, EOS)));
        assert_eq!(
            r.events(),
            [
                reset_at(0),
                reset_at(48),
                IngestEvent::EndOfStream { at: 96 }
            ]
        );
        assert!(r.ing.is_idle());
        assert!(r.ing.timeline_pending());
        assert_eq!(r.stalled(), 0);
        // Idle: no stall, however long.
        r.now = 10_000 * MS;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);
        // EOS marker, three identical copies.
        let m = dg(2, 96, 1, EOS);
        written(r.feed(&m));
        assert_eq!(r.feed(&m), IngestOutcome::Dropped(DropReason::Duplicate));
        assert_eq!(r.feed(&m), IngestOutcome::Dropped(DropReason::Duplicate));
        assert_eq!(
            r.events(),
            [reset_at(96), IngestEvent::EndOfStream { at: 97 }]
        );
        assert_eq!(r.frames().len(), 97);
        assert_eq!(r.ing.counters().duplicate, 2);
        assert!(r.ing.is_idle());
    }

    #[test]
    fn eos_marker_after_lost_eos_datagram_continues_timeline() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        // seq 2 (frames 96..144, END_OF_STREAM) is lost.
        let m = dg(3, 144, 1, EOS);
        for _ in 0..3 {
            let _ = r.feed(&m);
        }
        assert_eq!(
            r.events(),
            [
                IngestEvent::Gap { at: 96, len: 48 },
                IngestEvent::EndOfStream { at: 145 }
            ]
        );
        let c = r.ing.counters();
        assert_eq!((c.duplicate, c.lost), (2, 1));
        assert!(r.ing.is_idle());
    }

    #[test]
    fn reset_and_eos_on_one_datagram() {
        let mut r = Rig::new();
        r.prime(0, 0, 1);
        written(r.feed(&dg(1, 5000, 10, RESET | EOS)));
        assert_eq!(
            r.events(),
            [
                reset_at(0),
                reset_at(48),
                IngestEvent::EndOfStream { at: 58 }
            ]
        );
        assert_eq!(r.ing.counters().timeline_reset, 0);
    }

    // ---- Typed drops and epochs ----------------------------------------------------

    #[test]
    fn typed_drop_reasons() {
        let mut r = Rig::new();
        let good = dg(0, 0, 48, 0);
        let other_session = marked(Header {
            session_id: SESSION + 1,
            ..hdr(0, 0, 48, 0)
        });
        assert_eq!(
            r.feed(&other_session),
            IngestOutcome::Dropped(DropReason::UnknownSession)
        );
        assert_eq!(
            r.feed_from(&good, Ipv4Addr::new(10, 0, 0, 3)),
            IngestOutcome::Dropped(DropReason::UnknownSession)
        );
        for state in [SlotState::Free, SlotState::Releasing] {
            r.slot.state = state;
            assert_eq!(
                r.feed(&good),
                IngestOutcome::Dropped(DropReason::UnknownSession)
            );
        }
        r.slot.state = SlotState::Active;
        let epoch1 = marked(Header {
            stream_epoch: 1,
            ..hdr(0, 0, 48, 0)
        });
        assert_eq!(
            r.feed(&epoch1),
            IngestOutcome::Dropped(DropReason::WrongEpoch)
        );
        let mono = marked(Header {
            channels: 1,
            ..hdr(0, 0, 48, 0)
        });
        assert_eq!(r.feed(&mono), IngestOutcome::Dropped(DropReason::Malformed));
        // Hostile direct feeds that decode would have rejected.
        let mut short = good.clone();
        short.payload.pop();
        let mut zero_fc = good.clone();
        zero_fc.header.frame_count = 0;
        zero_fc.payload.clear();
        let mut bad_flags = good.clone();
        bad_flags.header.flags = 0x04;
        let mut bad_ch = good.clone();
        bad_ch.header.channels = 3;
        let mut zero_session = good.clone();
        zero_session.header.session_id = 0;
        for d in [&short, &zero_fc, &bad_flags, &bad_ch, &zero_session] {
            assert_eq!(r.feed(d), IngestOutcome::Dropped(DropReason::Malformed));
        }
        assert_eq!(r.ing.counters().wrong_epoch, 1);
        assert_eq!(
            r.ing.counters(),
            IngestCounters {
                wrong_epoch: 1,
                ..IngestCounters::default()
            }
        );
        assert_eq!(r.ing.write_index(), 0);
        assert!(r.events().is_empty());
        assert!(r.ing.is_idle());
        // The good datagram still starts the session.
        written(r.feed(&good));
        assert_eq!(r.events(), [reset_at(0)]);
    }

    #[test]
    fn epoch_change_starts_timeline_without_skipping_seq_check() {
        let mut r = Rig::new();
        r.prime(0, 0, 3);
        written(r.feed(&dg(3, 144, 48, EOS)));
        r.events();
        // format_update applied: epoch 1, 96 kHz.
        r.slot.epoch = 1;
        r.slot.fs_in = 96_000;
        let e1 = |seq, fi| {
            marked(Header {
                stream_epoch: 1,
                ..hdr(seq, fi, 48, 0)
            })
        };
        assert_eq!(
            r.feed(&dg(4, 192, 48, 0)),
            IngestOutcome::Dropped(DropReason::WrongEpoch)
        );
        // A new-epoch datagram with an old seq is still dropped by step 4.
        assert_eq!(
            r.feed(&e1(2, 0)),
            IngestOutcome::Dropped(DropReason::Duplicate)
        );
        assert!(r.events().is_empty());
        written(r.feed(&e1(5, 0)));
        assert_eq!(
            r.events(),
            [IngestEvent::Reset {
                at: 192,
                generation: 1,
                fs_in: 96_000,
                channels: 2,
                epoch: 1
            }]
        );
        let c = r.ing.counters();
        assert_eq!((c.wrong_epoch, c.duplicate, c.lost), (1, 1, 1));
    }

    #[test]
    fn epoch_change_without_eos_starts_timeline() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        r.slot.epoch = 9;
        written(r.feed(&marked(Header {
            stream_epoch: 9,
            ..hdr(2, 96, 48, 0)
        })));
        assert!(matches!(
            r.events()[..],
            [IngestEvent::Reset {
                at: 96,
                epoch: 9,
                ..
            }]
        ));
        assert_eq!(r.ing.counters().timeline_reset, 0);
    }

    // ---- restart_request -----------------------------------------------------------

    #[test]
    fn restart_request_for_bound_generation_gives_reset() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        r.shared.request_restart(1);
        // A dropped datagram does not take the request.
        assert!(matches!(
            r.feed(&dg(1, 48, 48, 0)),
            IngestOutcome::Dropped(_)
        ));
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 1);
        let a = written(r.feed(&dg(2, 96, 48, 0)));
        assert!(!a.interval_valid);
        assert_eq!(r.events(), [reset_at(96)]);
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 0);
        assert_eq!(r.ing.counters().timeline_reset, 0);
        written(r.feed(&dg(3, 144, 48, 0)));
        assert!(r.events().is_empty());
    }

    #[test]
    fn restart_request_for_other_generation_is_discarded() {
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.events();
        r.shared.request_restart(7);
        written(r.feed(&dg(2, 96, 48, 0)));
        assert!(r.events().is_empty());
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 0);
    }

    #[test]
    fn restart_request_is_swapped_when_timeline_starts_anyway() {
        let mut r = Rig::new();
        r.shared.request_restart(1);
        written(r.feed(&dg(0, 0, 48, 0))); // first datagram: new_timeline
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 0);
        r.shared.request_restart(1);
        written(r.feed(&dg(1, 900, 48, RESET)));
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 0);
        written(r.feed(&dg(2, 948, 48, 0)));
        assert_eq!(r.events(), [reset_at(0), reset_at(48)]);
    }

    // ---- Stall rules -----------------------------------------------------------------

    #[test]
    fn stall_after_50_ms_sets_new_timeline_and_tag() {
        let mut r = Rig::new();
        // A fresh session is never armed.
        r.now = 10_000 * MS;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);

        r.now = 10_000 * MS + 7 * MS + 999_999; // tag_ms truncates
        written(r.feed(&dg(0, 0, 48, 0)));
        let t0 = r.now;
        r.now = t0 + STALL_DETECT_NS - 1;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);
        assert!(!r.ing.timeline_pending());
        r.now = t0 + STALL_DETECT_NS;
        assert!(r.poll());
        assert_eq!(r.stalled(), pack_stalled_since(1, 10_007));
        assert!(r.ing.timeline_pending());
        // Polls keep the same tag.
        r.now += 500 * MS;
        assert!(r.poll());
        assert_eq!(r.stalled(), pack_stalled_since(1, 10_007));
        // Accept zeroes it and starts a timeline (seq still checked).
        let a = written(r.feed(&dg(1, 48, 48, 0)));
        assert!(!a.interval_valid);
        assert_eq!(r.stalled(), 0);
        assert_eq!(r.events(), [reset_at(0), reset_at(48)]);
        // Non-Active slots are skipped.
        r.now += 500 * MS;
        r.slot.state = SlotState::Releasing;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);
    }

    #[test]
    fn overrun_counts_as_arrival_and_zeroes_stall() {
        let mut r = Rig::with(slot(48_000, 2), 60, 8);
        written(r.feed(&dg(0, 0, 48, 0)));
        r.now = 80 * MS;
        assert!(r.poll());
        assert_ne!(r.stalled(), 0);
        let o = r.feed(&dg(1, 48, 48, 0));
        assert!(matches!(o, IngestOutcome::Overrun(_)));
        assert_eq!(r.stalled(), 0);
        r.now += 49 * MS;
        assert!(!r.poll());
    }

    #[test]
    fn slot_reuse_rebinds_before_judging() {
        let mut r = Rig::new();
        written(r.feed(&dg(0, 0, 48, 0))); // gen 1 record, armed, t = 0
        // Released and reactivated as generation 2 (control zeroes the
        // words first, then publishes the new state_gen).
        r.slot.state = SlotState::Releasing;
        r.now = 70 * MS;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);
        r.shared.stalled_since.store(0, Ordering::Release);
        r.slot = SlotSnapshot {
            generation: 2,
            session_id: SESSION + 1,
            ..slot(48_000, 2)
        };
        r.now = 100 * MS;
        assert!(!r.poll());
        assert_eq!(r.stalled(), 0);
        assert_eq!(r.ing.bound_generation(), 2);
        assert!(r.ing.is_idle());
        // Old-session datagrams are unknown.
        assert_eq!(
            r.feed(&dg(1, 48, 48, 0)),
            IngestOutcome::Dropped(DropReason::UnknownSession)
        );
        // The new session starts with seq 0 and a Reset tagged gen 2.
        let d = marked(Header {
            session_id: SESSION + 1,
            ..hdr(0, 77, 48, 0)
        });
        let a = written(r.feed(&d));
        assert!(!a.interval_valid);
        assert_eq!(
            r.events(),
            [
                reset_at(0),
                IngestEvent::Reset {
                    at: 48,
                    generation: 2,
                    fs_in: 48_000,
                    channels: 2,
                    epoch: 0
                }
            ]
        );
        r.now += 60 * MS;
        assert!(r.poll());
        assert_eq!(r.stalled(), pack_stalled_since(2, 100));
    }

    #[test]
    fn rebind_on_datagram_resets_tracking() {
        let mut r = Rig::new();
        r.prime(500, 0, 3);
        r.slot.generation = 2;
        // seq far behind the old expected_seq: not late for the new binding.
        written(r.feed(&dg(0, 0, 48, 0)));
        assert!(matches!(
            r.events()[..],
            [
                _,
                IngestEvent::Reset {
                    at: 144,
                    generation: 2,
                    ..
                }
            ]
        ));
    }

    #[test]
    fn stalled_since_helpers() {
        assert_eq!(pack_stalled_since(2, 7), (2u64 << 32) | 7);
        assert_eq!(
            unpack_stalled_since(pack_stalled_since(9, 123)),
            Some((9, 123))
        );
        assert_eq!(unpack_stalled_since(0), None);
        assert_eq!(tag_ms(0), 0);
        assert_eq!(tag_ms(1_999_999), 1);
        assert_eq!(tag_ms((1u64 << 32) * 1_000_000 + 5_000_000), 5);
        let w = pack_stalled_since(2, 1000);
        assert!(!stall_release_due(0, 2, 999_999));
        assert!(!stall_release_due(w, 2, 3999));
        assert!(stall_release_due(w, 2, 4000));
        assert!(!stall_release_due(w, 1, 4000)); // old-generation tag
        assert!(!stall_release_due(w, 3, 4000));
        assert!(!stall_release_due(w, 2, 900)); // now before tag
        let wrap = pack_stalled_since(2, u32::MAX - 1000);
        assert!(stall_release_due(wrap, 2, 1999));
        assert!(!stall_release_due(wrap, 2, 1998));
    }

    // ---- Overrun and event overflow ----------------------------------------------------

    #[test]
    fn overrun_drops_whole_datagram_and_next_shows_gap() {
        let mut r = Rig::with(slot(48_000, 2), 100, 16);
        r.prime(0, 0, 2);
        r.events();
        r.now = MS;
        let o = r.feed(&dg(2, 96, 48, 0));
        assert_eq!(
            o,
            IngestOutcome::Overrun(Arrival {
                t_ns: MS,
                w_after: 96,
                frames_written: 0,
                interval_valid: true
            })
        );
        assert_eq!(r.ing.counters().overrun, 1);
        assert_eq!(r.fc.available_frames(), 96);
        assert_eq!(r.shared.load_write_index(), 96);
        assert!(r.events().is_empty());
        // A retransmitted copy of the dropped datagram is not a duplicate.
        assert!(matches!(
            r.feed(&dg(2, 96, 48, 0)),
            IngestOutcome::Overrun(_)
        ));
        r.frames();
        written(r.feed(&dg(3, 144, 48, 0)));
        assert_eq!(r.events(), [IngestEvent::Gap { at: 96, len: 48 }]);
        assert_eq!(r.ing.counters().lost, 1);
        let f = r.frames();
        assert!(f[..48].iter().all(|x| *x == [0.0, 0.0]));
        assert_eq!(f[48], mframe(144));
    }

    #[test]
    fn overrun_on_timeline_start_keeps_it_pending() {
        let mut r = Rig::with(slot(48_000, 2), 100, 16);
        let o = r.feed(&dg(0, 0, 172, 0));
        assert!(matches!(
            o,
            IngestOutcome::Overrun(Arrival {
                frames_written: 0,
                interval_valid: false,
                ..
            })
        ));
        assert!(r.events().is_empty());
        assert!(r.ing.timeline_pending());
        assert!(!r.ing.is_idle());
        // seq was not baselined: any next seq is accepted, with the Reset.
        written(r.feed(&dg(40, 9000, 48, 0)));
        assert_eq!(r.events(), [reset_at(0)]);
        let c = r.ing.counters();
        assert_eq!((c.overrun, c.lost, c.timeline_reset), (1, 0, 0));
    }

    #[test]
    fn overrun_on_reset_stream_keeps_it_pending() {
        let mut r = Rig::with(slot(48_000, 2), 30, 16);
        written(r.feed(&dg(0, 0, 20, 0)));
        assert!(matches!(
            r.feed(&dg(1, 0, 48, RESET)),
            IngestOutcome::Overrun(_)
        ));
        assert!(r.ing.timeline_pending());
        r.frames();
        written(r.feed(&dg(2, 48, 2, 0)));
        assert_eq!(r.events(), [reset_at(0), reset_at(20)]);
        assert_eq!(r.ing.write_index(), 22);
    }

    #[test]
    fn event_overflow_on_reset_stream_keeps_it_pending() {
        let mut r = Rig::with(slot(48_000, 2), SLOT_RING_FRAMES, 1);
        written(r.feed(&dg(0, 0, 20, 0))); // Reset fills the queue
        assert!(matches!(
            r.feed(&dg(1, 0, 48, RESET)),
            IngestOutcome::EventOverflow(_)
        ));
        assert!(r.ing.timeline_pending());
        assert_eq!(r.events(), [reset_at(0)]);
        written(r.feed(&dg(2, 48, 2, 0)));
        assert_eq!(r.events(), [reset_at(20)]);
        assert_eq!(r.ing.write_index(), 22);
    }

    #[test]
    fn overrun_keeps_restart_request() {
        let mut r = Rig::with(slot(48_000, 2), 100, 16);
        r.prime(0, 0, 2);
        r.events();
        r.shared.request_restart(1);
        assert!(matches!(
            r.feed(&dg(2, 96, 48, 0)),
            IngestOutcome::Overrun(_)
        ));
        assert_eq!(r.shared.restart_request.load(Ordering::Acquire), 0);
        assert!(r.ing.timeline_pending());
        r.frames();
        written(r.feed(&dg(3, 144, 48, 0)));
        assert_eq!(r.events(), [reset_at(96)]);
    }

    #[test]
    fn event_overflow_drops_whole_datagram_and_next_shows_gap() {
        let mut r = Rig::with(slot(48_000, 2), SLOT_RING_FRAMES, 1);
        written(r.feed(&dg(0, 0, 48, 0))); // Reset fills the queue
        r.now = MS;
        let o = r.feed(&dg(1, 48, 48, EOS));
        assert_eq!(
            o,
            IngestOutcome::EventOverflow(Arrival {
                t_ns: MS,
                w_after: 48,
                frames_written: 0,
                interval_valid: true
            })
        );
        assert_eq!(r.ing.counters().event_overflow, 1);
        assert_eq!(r.fc.available_frames(), 48);
        assert!(!r.ing.is_idle());
        // Still full: the gap needs an event too.
        assert!(matches!(
            r.feed(&dg(2, 96, 48, 0)),
            IngestOutcome::EventOverflow(_)
        ));
        assert_eq!(r.events(), [reset_at(0)]);
        written(r.feed(&dg(2, 96, 48, 0)));
        assert_eq!(r.events(), [IngestEvent::Gap { at: 48, len: 48 }]);
        assert_eq!(r.ing.write_index(), 144);
        let c = r.ing.counters();
        assert_eq!((c.event_overflow, c.lost), (2, 1));
        // Contiguous datagrams need no event and pass with a full queue.
        written(r.feed(&dg(3, 5000, 48, RESET)));
        written(r.feed(&dg(4, 5048, 48, 0)));
        assert_eq!(r.events(), [reset_at(144)]);
    }

    #[test]
    fn outcome_arrival_accessor() {
        let a = Arrival {
            t_ns: 1,
            w_after: 2,
            frames_written: 3,
            interval_valid: true,
        };
        assert_eq!(IngestOutcome::Written(a).arrival(), Some(a));
        assert_eq!(IngestOutcome::Overrun(a).arrival(), Some(a));
        assert_eq!(IngestOutcome::EventOverflow(a).arrival(), Some(a));
        assert_eq!(IngestOutcome::Dropped(DropReason::Late).arrival(), None);
    }

    // ---- Clock-recovery hook (a24577 decision 3) ---------------------------

    fn pre(r: &Rig) -> ArrivalPre {
        r.rec.pre.expect("pre ran")
    }

    #[test]
    fn hook_pre_runs_before_reset_push_and_idle_clear() {
        let mut r = Rig::new();
        r.now = 7 * MS;
        written(r.feed(&dg(0, 0, 48, 0)));
        let p = pre(&r);
        assert!(p.idle && p.resync_baseline && p.timeline_start && p.writes);
        assert!(!p.reset_stream && !p.interval_valid);
        assert_eq!(
            (p.t_ns, p.generation, p.epoch, p.fs_in),
            (7 * MS, 1, 0, 48_000)
        );
        assert_eq!(p.frame_count, 48);
        // `pre` saw no Reset and the old W; `post` saw the Reset but not
        // the new W (it is published after `post`).
        assert_eq!((r.rec.events_at_pre, r.rec.w_at_pre), (0, 0));
        assert_eq!((r.rec.events_at_post, r.rec.w_at_post), (1, 0));
        assert_eq!(r.rec.post.map(|a| a.w_after), Some(48));
        assert_eq!(r.shared.load_write_index(), 48);
        assert!(!r.ing.is_idle());

        r.now = 8 * MS;
        written(r.feed(&dg(1, 48, 48, 0)));
        let p = pre(&r);
        assert!(!p.idle && !p.resync_baseline && !p.timeline_start && p.writes);
        assert!(p.interval_valid);
        assert_eq!(p.fd, 0);
        assert_eq!((r.rec.w_at_pre, r.rec.w_at_post), (48, 48));
        assert_eq!(r.shared.load_write_index(), 96);
    }

    #[test]
    fn hook_fd_is_computed_when_a_start_is_pending() {
        // After END_OF_STREAM (start pending, idle).
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        written(r.feed(&dg(2, 96, 48, EOS)));
        assert!(r.ing.is_idle() && r.ing.timeline_pending());
        r.now = 500 * MS;
        written(r.feed(&dg(3, 144 + 4800, 48, 0)));
        let p = pre(&r);
        assert!(p.idle && p.timeline_start && !p.resync_baseline);
        assert_eq!(p.fd, 4800);

        // After a stall (start pending, not idle).
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        r.now = 60 * MS;
        assert!(r.poll());
        written(r.feed(&dg(2, 96 + 480, 48, 0)));
        let p = pre(&r);
        assert!(!p.idle && p.timeline_start && !p.interval_valid);
        assert_eq!(p.fd, 480);

        // RESET_STREAM with a backwards frame index.
        let mut r = Rig::new();
        r.prime(0, 0, 2);
        written(r.feed(&dg(2, 0, 48, RESET)));
        let p = pre(&r);
        assert!(p.reset_stream && p.timeline_start && !p.idle);
        assert_eq!(p.fd, -96);
    }

    #[test]
    fn hook_sees_dropped_starts_as_not_started() {
        let mut r = Rig::with(slot(48_000, 2), 30, 16);
        written(r.feed(&dg(0, 0, 20, 0)));
        assert!(matches!(
            r.feed(&dg(1, 20, 48, RESET)),
            IngestOutcome::Overrun(_)
        ));
        let p = pre(&r);
        assert!(p.reset_stream && !p.timeline_start && !p.writes);
        assert_eq!(r.rec.post.map(|a| a.frames_written), Some(0));
        // Overrun on a forced start (resync baseline after a new binding):
        // nothing started, and the next one is still a baseline.
        let mut r = Rig::with(slot(48_000, 2), 30, 16);
        assert!(matches!(
            r.feed(&dg(0, 0, 48, 0)),
            IngestOutcome::Overrun(_)
        ));
        let p = pre(&r);
        assert!(p.idle && p.resync_baseline && !p.timeline_start && !p.writes);
        written(r.feed(&dg(5, 0, 20, 0)));
        let p = pre(&r);
        assert!(!p.idle && p.resync_baseline && p.timeline_start);
    }

    #[test]
    fn hook_unit_sink_is_a_no_op() {
        let (fp, _fc) = frame_ring(64);
        let (ep, _ec) = event_queue(4);
        let mut ing = SlotIngest::new(fp, ep);
        let shared = StreamShared::new();
        let d = dg(0, 0, 8, 0);
        let o = ing.on_datagram(
            &shared,
            &slot(48_000, 2),
            PEER,
            &d.header,
            &d.payload,
            0,
            &mut (),
        );
        assert_eq!(written(o).w_after, 8);
    }

    // ---- Seeded randomized test -----------------------------------------------------------

    /// SplitMix64.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn permille(&mut self, p: u64) -> bool {
            self.below(1000) < p
        }
    }

    #[derive(Debug, Default, Clone, Copy)]
    struct Coverage {
        written: u64,
        overrun: u64,
        event_overflow: u64,
        late: u64,
        duplicate: u64,
        wrong_epoch: u64,
        unknown_session: u64,
        resets: u64,
        gaps: u64,
        eos: u64,
        timeline_reset: u64,
        stalls: u64,
        generations: u64,
    }

    impl Coverage {
        fn record(&mut self, o: IngestOutcome) {
            match o {
                IngestOutcome::Written(_) => self.written += 1,
                IngestOutcome::Overrun(_) => self.overrun += 1,
                IngestOutcome::EventOverflow(_) => self.event_overflow += 1,
                IngestOutcome::Dropped(DropReason::Late) => self.late += 1,
                IngestOutcome::Dropped(DropReason::Duplicate) => self.duplicate += 1,
                IngestOutcome::Dropped(DropReason::WrongEpoch) => self.wrong_epoch += 1,
                IngestOutcome::Dropped(DropReason::UnknownSession) => self.unknown_session += 1,
                IngestOutcome::Dropped(DropReason::Malformed) => panic!("malformed"),
            }
        }

        fn add(&mut self, o: &Self) {
            self.written += o.written;
            self.overrun += o.overrun;
            self.event_overflow += o.event_overflow;
            self.late += o.late;
            self.duplicate += o.duplicate;
            self.wrong_epoch += o.wrong_epoch;
            self.unknown_session += o.unknown_session;
            self.resets += o.resets;
            self.gaps += o.gaps;
            self.eos += o.eos;
            self.timeline_reset += o.timeline_reset;
            self.stalls += o.stalls;
            self.generations += o.generations;
        }
    }

    const HOSTILE: [f32; 8] = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1e30,
        -7.5,
        -1e30,
        f32::MAX,
        4.5,
    ];

    /// Marker on L; R is `-marker`, or a hostile value 10% of the time.
    fn random_dg(rng: &mut Rng, h: Header) -> Dg {
        build(h, |f, c| {
            if c == 0 {
                marker(f)
            } else if rng.permille(100) {
                HOSTILE[rng.below(HOSTILE.len() as u64) as usize]
            } else {
                -marker(f)
            }
        })
    }

    /// 3% loss, 2% duplication.
    fn send(rng: &mut Rng, inflight: &mut VecDeque<Dg>, d: Dg) {
        if rng.permille(30) {
            return;
        }
        if rng.permille(20) {
            inflight.push_back(d.clone());
        }
        inflight.push_back(d);
    }

    /// Checks the ring contents against the event stream: samples finite and
    /// within ±4; timelines tile the ring; in every timeline, the frame at
    /// ring position `p` carries the marker of `start_frame_index + (p -
    /// Reset.at)`, except zero frames inside a `Gap`.
    fn verify(frames: &[Frame], events: &[IngestEvent], w: u64, g: u32) {
        assert_eq!(frames.len() as u64, w);
        for f in frames {
            for &x in f {
                assert!(x.is_finite() && x.abs() <= SAMPLE_LIMIT, "sample {x}");
            }
        }
        let len = frames.len();
        let mut in_gap = vec![false; len];
        let mut segs: Vec<(usize, usize)> = Vec::new();
        let mut open: Option<usize> = None;
        let mut prev_at = 0u64;
        for e in events {
            let at = match *e {
                IngestEvent::Reset { at, .. }
                | IngestEvent::Gap { at, .. }
                | IngestEvent::EndOfStream { at } => at,
            };
            assert!(at >= prev_at && at <= w, "event order {e:?}");
            prev_at = at;
            let at = at as usize;
            match *e {
                IngestEvent::Reset { .. } => {
                    if let Some(a) = open.take() {
                        segs.push((a, at));
                    }
                    open = Some(at);
                }
                IngestEvent::Gap { len: n, .. } => {
                    assert!(open.is_some(), "gap outside a timeline");
                    assert!((1..=g).contains(&n), "gap len {n}");
                    in_gap[at..at + n as usize].fill(true);
                }
                IngestEvent::EndOfStream { .. } => {
                    let a = open.take().expect("EndOfStream outside a timeline");
                    segs.push((a, at));
                }
            }
        }
        if let Some(a) = open {
            segs.push((a, len));
        }
        let mut pos = 0;
        for &(a, b) in &segs {
            assert_eq!(a, pos, "frames outside any timeline");
            assert!(b > a, "empty timeline at {a}");
            pos = b;
        }
        assert_eq!(pos, len);
        for &(a, b) in &segs {
            assert!(!in_gap[a]);
            let start = unmarker(frames[a][0]);
            for p in a..b {
                if in_gap[p] {
                    assert_eq!(frames[p], [0.0, 0.0], "gap at {p}");
                } else {
                    let want = marker(start.wrapping_add((p - a) as u32));
                    assert_eq!(frames[p][0], want, "timeline at {a}, ring position {p}");
                }
            }
        }
    }

    fn run_random(seed: u64, steps: usize) -> Coverage {
        let mut rng = Rng(seed);
        let fs = [44_100, 48_000, 96_000][rng.below(3) as usize];
        let g = gap_limit_frames(fs);
        let mut rig = Rig::with(slot(fs, 2), 4096, 8);
        let mut cur_gen = 1u32;
        let mut session = SESSION;
        let mut epoch = 0u8;
        let mut seq = 0u32;
        let mut fi = rng.next() as u32;
        let mut inflight: VecDeque<Dg> = VecDeque::new();
        let mut frames: Vec<Frame> = Vec::new();
        let mut events: Vec<IngestEvent> = Vec::new();
        let mut cov = Coverage {
            generations: 1,
            ..Coverage::default()
        };
        // Consumer pauses (steps left) force overruns and event overflows.
        let mut frame_pause = 0u32;
        let mut event_pause = 0u32;
        for _ in 0..steps {
            rig.now += 500_000 + rng.below(1_000_000);
            if rng.permille(5) {
                rig.now += 60 * MS;
            }

            // Sender.
            let mut flags = 0;
            let r = rng.below(1000);
            if r < 15 {
                flags |= RESET;
                fi = rng.next() as u32;
            } else if r < 25 {
                fi = fi.wrapping_add(1 + rng.below(u64::from(g)) as u32);
            } else if r < 30 {
                fi = fi.wrapping_add(g + 1 + rng.below(4 * u64::from(g)) as u32);
            }
            let fc = 1 + rng.below(172) as u16;
            let eos = rng.permille(10);
            if eos {
                flags |= EOS;
            }
            let h = Header {
                flags,
                client_id: 0,
                channels: 2,
                session_id: session,
                seq,
                frame_index: fi,
                frame_count: fc,
                stream_epoch: epoch,
            };
            let d = random_dg(&mut rng, h);
            send(&mut rng, &mut inflight, d);
            seq = seq.wrapping_add(1);
            fi = fi.wrapping_add(u32::from(fc));
            if eos {
                // EOS marker, three copies with the same seq.
                let m = random_dg(
                    &mut rng,
                    Header {
                        flags: EOS,
                        seq,
                        frame_index: fi,
                        frame_count: 1,
                        ..h
                    },
                );
                for _ in 0..3 {
                    send(&mut rng, &mut inflight, m.clone());
                }
                seq = seq.wrapping_add(1);
                fi = fi.wrapping_add(1);
                if rng.permille(300) {
                    epoch = epoch.wrapping_add(1);
                    rig.slot.epoch = epoch;
                } else if rng.permille(150) {
                    // Session ends; the slot is reused by a new session.
                    cur_gen += 1;
                    session += 1;
                    epoch = 0;
                    rig.shared.stalled_since.store(0, Ordering::Release);
                    rig.shared.restart_request.store(0, Ordering::Release);
                    rig.slot = SlotSnapshot {
                        generation: cur_gen,
                        session_id: session,
                        epoch: 0,
                        ..rig.slot
                    };
                    seq = 0;
                    fi = rng.next() as u32;
                    cov.generations += 1;
                }
            }
            if rng.permille(20) {
                let g = if rng.permille(500) {
                    cur_gen
                } else {
                    cur_gen + 7
                };
                rig.shared.request_restart(g);
            }

            // Network: deliver, sometimes out of order.
            let keep = rng.below(4) as usize;
            while inflight.len() > keep {
                let idx = if rng.permille(150) {
                    rng.below(inflight.len().min(4) as u64) as usize
                } else {
                    0
                };
                let d = inflight.remove(idx).expect("in flight");
                let o = rig.feed(&d);
                cov.record(o);
                if rig.poll() {
                    cov.stalls += 1;
                }
            }
            if rig.poll() {
                cov.stalls += 1;
            }

            // Consumer.
            if frame_pause > 0 {
                frame_pause -= 1;
            } else if rng.permille(4) {
                frame_pause = 50;
            } else if rng.permille(900) {
                let mut buf = vec![[0.0f32; 2]; rng.below(300) as usize];
                let n = rig.fc.pop_frames(&mut buf);
                frames.extend_from_slice(&buf[..n]);
            }
            if event_pause > 0 {
                event_pause -= 1;
            } else if rng.permille(4) {
                event_pause = 60;
            } else if rng.permille(700) {
                events.extend(rig.events());
            }
        }
        while let Some(d) = inflight.pop_front() {
            let o = rig.feed(&d);
            cov.record(o);
        }
        frames.extend(rig.frames());
        events.extend(rig.events());

        for e in &events {
            match e {
                IngestEvent::Reset { .. } => cov.resets += 1,
                IngestEvent::Gap { .. } => cov.gaps += 1,
                IngestEvent::EndOfStream { .. } => cov.eos += 1,
            }
        }
        let c = rig.ing.counters();
        cov.timeline_reset = c.timeline_reset;
        assert_eq!(c.late, cov.late, "seed {seed}");
        assert_eq!(c.duplicate, cov.duplicate, "seed {seed}");
        assert_eq!(c.wrong_epoch, cov.wrong_epoch, "seed {seed}");
        assert_eq!(c.overrun, cov.overrun, "seed {seed}");
        assert_eq!(c.event_overflow, cov.event_overflow, "seed {seed}");
        assert_eq!(rig.shared.load_write_index(), rig.ing.write_index());
        verify(&frames, &events, rig.ing.write_index(), g);
        cov
    }

    #[test]
    fn seeded_random_streams_keep_timelines_exact() {
        let mut total = Coverage::default();
        for seed in [1, 2, 3, 42, 1234, 0xDEAD_BEEF, 0x5EED_0001, u64::MAX] {
            let c = run_random(seed, 3000);
            total.add(&c);
        }
        // Every branch was exercised (under assert_no_alloc).
        let t = total;
        for (name, n) in [
            ("written", t.written),
            ("overrun", t.overrun),
            ("event_overflow", t.event_overflow),
            ("late", t.late),
            ("duplicate", t.duplicate),
            ("wrong_epoch", t.wrong_epoch),
            ("unknown_session", t.unknown_session),
            ("resets", t.resets),
            ("gaps", t.gaps),
            ("eos", t.eos),
            ("timeline_reset", t.timeline_reset),
            ("stalls", t.stalls),
        ] {
            assert!(n > 0, "{name} never happened: {t:?}");
        }
        assert!(t.generations > 8, "{t:?}");
        // Optional extra seed: LANMIXER_INGEST_SEED=<u64>.
        if let Ok(s) = std::env::var("LANMIXER_INGEST_SEED") {
            let seed: u64 = s
                .parse()
                .unwrap_or_else(|e| panic!("LANMIXER_INGEST_SEED={s:?} is not a u64: {e}"));
            run_random(seed, 20_000);
        }
    }
}
