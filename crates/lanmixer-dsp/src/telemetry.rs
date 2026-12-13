//! Lock-free telemetry words (SPEC §5.12): per-slot seqlock cells written
//! by the network and render threads, table-global drop counters and the
//! bus limiter gain reduction, and the plain snapshot types the control
//! thread reads them into.
//!
//! # Cells
//!
//! Each slot's [`SlotShared`] holds two cells,
//! each `#[repr(align(128))]` so that neither shares a cache line (or an
//! adjacent-line prefetch pair) with the other or with the control words:
//!
//! | Cell | Writer | Words |
//! | :--- | :--- | :--- |
//! | [`IngestTelemetryCell`] | network ([`IngestTelemetryPublisher`]) | head (generation, bits 31-0), then the 7 [`IngestCounters`] in field order |
//! | [`RenderTelemetryCell`] | render ([`RenderTelemetryPublisher`]) | head (generation 31-0, stream state 39-32, flags 47-40), 6 counters (`underrun`, `rebuffers`, `reacquires`, `pending_overflow`, `render_faults`, `restarts`), 5 `f64::to_bits` gauges (`fill_ms`, `target_ms`, `delta_ppm`, `setpoint_ms`, `burst_ms`) |
//!
//! The render head's state byte is 0 for none, else 1 + the [`StreamState`]
//! variant index (Priming, Streaming, Concealing, Stalled, Idle). Flag bit 0
//! (`fill_valid`) says the `fill_ms` gauge holds a value; bit 1 (`gate_off`)
//! says the slot's gate was Off for the block, and the reader reports no
//! stream state; bit 2 is the `target_capped` gauge.
//!
//! Each cell is a seqlock built from atomics only, the
//! [`ClockShared`](crate::clock::ClockShared) pattern: the writer bumps the
//! sequence to odd (`Relaxed`), fences (`Release`), stores the words
//! (`Relaxed`) and stores the next even sequence (`Release`). The writer
//! never loops or retries. The reader loads the sequence (`Acquire`), the
//! words (`Relaxed`), fences (`Acquire`) and re-loads the sequence; it gives
//! up after [`TELEMETRY_READ_RETRIES`] retries and reports the part as
//! `None`.
//!
//! The reader is the control thread, never a real-time thread, so its bound
//! is its own and much larger than the render thread's clock reader bound
//! ([`SEQLOCK_RETRIES`](crate::clock::SEQLOCK_RETRIES), SPEC §5.6.2). The
//! network thread publishes after every datagram, in bursts, and a 1 Hz
//! read that lands in a burst overlapped a write on all of one plus four
//! attempts often enough to fail tests (story 8fb7d1). The reader still
//! only spins (no sleep, lock or allocation) and stays bounded: against a
//! writer stuck mid-write it returns `None` after `1 +
//! TELEMETRY_READ_RETRIES` attempts, typically about 0.3 ms on the machine
//! measured (more where `spin_loop` is slower). Only two threads write
//! cells, one cell at a time, so a sample of every slot typically spins
//! the full bound for at most two parts. That is not a hard bound: a
//! writer that is preempted mid-write again and again can be caught in a
//! different cell at each read, up to 2 x `max_clients` parts times the
//! spin. An absent part remains legal (SPEC §5.12): a writer preempted
//! mid-write can outlast any spin.
//!
//! The table-global words ([`GlobalTelemetryWords`]) are `malformed` and
//! `unknown_session` (network thread, single writer, `load` + `store`) and
//! `limiter_gr` (an `AtomicU32` of non-negative `f32` bits, which order like
//! the `u32`s they are): the render thread `fetch_max`es it once per block
//! and the reader takes it with `swap(0)`, so it reads as the largest
//! reduction since the previous read. `fetch_max` is lock-free but may be a
//! compare-and-swap (or LL/SC) loop in hardware; it is the one accepted
//! exception to "no loop on the publisher" (a34ce8 decision 7).
//!
//! # Generations and per-session counters
//!
//! Every cell is tagged with the generation the writer is bound to
//! ([`SlotIngest::bound_generation`](crate::ingest::SlotIngest::bound_generation)
//! on the network side, [`RenderGate::bound`](crate::slot::RenderGate::bound)
//! on the render side). The reader returns `None` for a part whose tag
//! differs from the slot's current generation.
//!
//! The sources keep cumulative counters (never cleared on rebind). A
//! publisher remembers the raw values of its previous publish; when the
//! generation it is given changes, those become the new baseline, and every
//! counter is published as `raw.wrapping_sub(baseline)`. As long as the
//! publisher runs after every source update (every datagram, every block),
//! the counts of a session are exactly what happened while it was bound: a
//! publish of a new generation that counted nothing reads zero, and a count
//! made by the very call that rebound the source belongs to the new session.
//! Gauges are not baselined.
//!
//! # Meters
//!
//! Meters are not telemetry words: the render side owns a
//! [`ChannelStrip`](crate::channel::ChannelStrip) created with `new_metered`
//! and hands the [`MeterReader`](crate::channel::MeterReader) to the control
//! side ([`ControlSlots::set_meter_reader`](crate::slot::ControlSlots::set_meter_reader)).
//! Meter windows are not generation-tagged: a reading is reported only with
//! a render part of the current generation, and the first two readings
//! after the slot's generation changes are discarded, because a reading
//! lags its request by one read and both can hold the previous session's
//! audio (SPEC §5.12).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

use crate::channel::MeterReading;
use crate::ingest::{DropReason, IngestCounters, SlotState};
use crate::plc::StreamState;
use crate::slot::SlotShared;

/// Number of ingest counters in an [`IngestTelemetryCell`].
const INGEST_COUNTERS: usize = 7;
/// Number of render counters in a [`RenderTelemetryCell`].
const RENDER_COUNTERS: usize = 6;
/// Number of `f64` gauges in a [`RenderTelemetryCell`].
const RENDER_GAUGES: usize = 5;

/// Telemetry cell reader retries after the first attempt (story 8fb7d1).
///
/// Chosen with `tests/telemetry_stress.rs` (Windows, one writer in the
/// network thread's pattern, one reader reading without pause, debug
/// build): with one plus four attempts, 332 reads per million found no
/// part; with 4096 retries none idle, but up to 0.7 per million with every
/// core busy; with 16384 retries none in 1.3 x 10^8 reads idle and 0 to
/// 0.06 per million with every core busy (a writer preempted mid-write).
/// Against a writer stuck mid-write the read gives up after about
/// 0.3 ms on the machine measured (each failed attempt is one load and a
/// spin-loop hint, about 20 ns; the per-attempt cost differs between CPUs).
pub const TELEMETRY_READ_RETRIES: usize = 16_384;

const FLAG_FILL_VALID: u64 = 1;
const FLAG_GATE_OFF: u64 = 2;
const FLAG_TARGET_CAPPED: u64 = 4;

// ---------------------------------------------------------------------------
// Seqlock
// ---------------------------------------------------------------------------

/// A seqlock of `N` `u64` words, from atomics only. One writer.
#[derive(Debug)]
struct SeqCell<const N: usize> {
    seq: AtomicU64,
    words: [AtomicU64; N],
}

impl<const N: usize> Default for SeqCell<N> {
    fn default() -> Self {
        Self {
            seq: AtomicU64::new(0),
            words: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

impl<const N: usize> SeqCell<N> {
    /// Writer: odd sequence, fence, words, even sequence. No loop, no retry.
    fn write(&self, words: &[u64; N]) {
        self.write_with(words, |_| {});
    }

    /// [`write`](Self::write) with a hook after each word store, so tests
    /// can observe the cell mid-write.
    #[inline]
    fn write_with(&self, words: &[u64; N], mut after_word: impl FnMut(usize)) {
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        for (i, (a, &w)) in self.words.iter().zip(words).enumerate() {
            a.store(w, Ordering::Relaxed);
            after_word(i);
        }
        self.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// Reader: a consistent set of words, or `None` if every one of the
    /// `1 + TELEMETRY_READ_RETRIES` attempts overlapped a write. Spins only:
    /// no sleep, lock or allocation.
    fn read(&self) -> Option<[u64; N]> {
        self.read_with(|| {}, |_| {})
    }

    /// [`read`](Self::read) with a hook at the start of each attempt, so
    /// tests can count them, and one after each word load, so tests can
    /// write into the cell mid-read.
    #[inline]
    fn read_with(
        &self,
        mut on_attempt: impl FnMut(),
        mut after_word: impl FnMut(usize),
    ) -> Option<[u64; N]> {
        for _ in 0..=TELEMETRY_READ_RETRIES {
            on_attempt();
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let mut out = [0u64; N];
            for (i, (o, a)) in out.iter_mut().zip(&self.words).enumerate() {
                *o = a.load(Ordering::Relaxed);
                after_word(i);
            }
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return Some(out);
            }
            std::hint::spin_loop();
        }
        None
    }
}

// ---------------------------------------------------------------------------
// Cells
// ---------------------------------------------------------------------------

/// The network thread's per-slot telemetry cell: head word (generation)
/// plus the seven [`IngestCounters`], per session. See the module docs.
#[derive(Debug, Default)]
#[repr(align(128))]
pub struct IngestTelemetryCell(SeqCell<{ 1 + INGEST_COUNTERS }>);

/// The render thread's per-slot telemetry cell: head word (generation,
/// stream state, flags), six counters and five gauges. See the module
/// docs.
#[derive(Debug, Default)]
#[repr(align(128))]
pub struct RenderTelemetryCell(SeqCell<{ 1 + RENDER_COUNTERS + RENDER_GAUGES }>);

impl IngestTelemetryCell {
    /// Reader: the counters if the cell is consistent and tagged with
    /// `generation`.
    pub(crate) fn read(&self, generation: u32) -> Option<IngestCounters> {
        decode_ingest(&self.0.read()?, generation)
    }
}

impl RenderTelemetryCell {
    /// Reader: the render part if the cell is consistent and tagged with
    /// `generation`.
    pub(crate) fn read(&self, generation: u32) -> Option<RenderSample> {
        decode_render(&self.0.read()?, generation)
    }
}

fn encode_ingest(generation: u32, c: &[u64; INGEST_COUNTERS]) -> [u64; 1 + INGEST_COUNTERS] {
    let [a, b, d, e, f, g, h] = *c;
    [u64::from(generation), a, b, d, e, f, g, h]
}

fn ingest_raw(c: &IngestCounters) -> [u64; INGEST_COUNTERS] {
    [
        c.wrong_epoch,
        c.lost,
        c.late,
        c.duplicate,
        c.timeline_reset,
        c.overrun,
        c.event_overflow,
    ]
}

fn decode_ingest(w: &[u64; 1 + INGEST_COUNTERS], generation: u32) -> Option<IngestCounters> {
    let [
        head,
        wrong_epoch,
        lost,
        late,
        duplicate,
        timeline_reset,
        overrun,
        event_overflow,
    ] = *w;
    (head as u32 == generation).then_some(IngestCounters {
        wrong_epoch,
        lost,
        late,
        duplicate,
        timeline_reset,
        overrun,
        event_overflow,
    })
}

const fn state_code(s: Option<StreamState>) -> u64 {
    match s {
        None => 0,
        Some(StreamState::Priming) => 1,
        Some(StreamState::Streaming) => 2,
        Some(StreamState::Concealing) => 3,
        Some(StreamState::Stalled) => 4,
        Some(StreamState::Idle) => 5,
    }
}

const fn state_from_code(c: u64) -> Option<StreamState> {
    match c {
        1 => Some(StreamState::Priming),
        2 => Some(StreamState::Streaming),
        3 => Some(StreamState::Concealing),
        4 => Some(StreamState::Stalled),
        5 => Some(StreamState::Idle),
        _ => None,
    }
}

/// Packs the render head word: generation in bits 31-0, the state code in
/// bits 39-32, flags in bits 47-40.
const fn pack_render_head(generation: u32, gate_off: bool, s: &RenderSample) -> u64 {
    let state = if gate_off { 0 } else { state_code(s.state) };
    let mut flags = 0;
    if s.fill_ms.is_some() {
        flags |= FLAG_FILL_VALID;
    }
    if gate_off {
        flags |= FLAG_GATE_OFF;
    }
    if s.target_capped {
        flags |= FLAG_TARGET_CAPPED;
    }
    (flags << 40) | (state << 32) | generation as u64
}

fn encode_render(
    generation: u32,
    gate_off: bool,
    s: &RenderSample,
    c: &[u64; RENDER_COUNTERS],
) -> [u64; 1 + RENDER_COUNTERS + RENDER_GAUGES] {
    let [a, b, d, e, f, g] = *c;
    [
        pack_render_head(generation, gate_off, s),
        a,
        b,
        d,
        e,
        f,
        g,
        s.fill_ms.unwrap_or(0.0).to_bits(),
        s.target_ms.to_bits(),
        s.delta_ppm.to_bits(),
        s.setpoint_ms.to_bits(),
        s.burst_ms.to_bits(),
    ]
}

fn render_raw(s: &RenderSample) -> [u64; RENDER_COUNTERS] {
    [
        s.underrun,
        s.rebuffers,
        s.reacquires,
        s.pending_overflow,
        s.render_faults,
        s.restarts,
    ]
}

fn decode_render(
    w: &[u64; 1 + RENDER_COUNTERS + RENDER_GAUGES],
    generation: u32,
) -> Option<RenderSample> {
    let [
        head,
        underrun,
        rebuffers,
        reacquires,
        pending_overflow,
        render_faults,
        restarts,
        fill,
        target,
        delta,
        setpoint,
        burst,
    ] = *w;
    if head as u32 != generation {
        return None;
    }
    let flags = (head >> 40) & 0xFF;
    let state = if flags & FLAG_GATE_OFF != 0 {
        None
    } else {
        state_from_code((head >> 32) & 0xFF)
    };
    Some(RenderSample {
        underrun,
        rebuffers,
        reacquires,
        pending_overflow,
        render_faults,
        restarts,
        state,
        fill_ms: (flags & FLAG_FILL_VALID != 0).then_some(f64::from_bits(fill)),
        target_ms: f64::from_bits(target),
        delta_ppm: f64::from_bits(delta),
        setpoint_ms: f64::from_bits(setpoint),
        burst_ms: f64::from_bits(burst),
        target_capped: flags & FLAG_TARGET_CAPPED != 0,
    })
}

// ---------------------------------------------------------------------------
// Publishers
// ---------------------------------------------------------------------------

/// Per-session baseline over `N` cumulative counters (see the module docs).
#[derive(Debug, Clone, Copy)]
struct Baseline<const N: usize> {
    generation: u32,
    base: [u64; N],
    last: [u64; N],
}

impl<const N: usize> Baseline<N> {
    const fn new() -> Self {
        Self {
            generation: 0,
            base: [0; N],
            last: [0; N],
        }
    }

    /// Latches the previous raw values as the baseline when `generation`
    /// changes, then returns `raw - baseline` (wrapping) per counter.
    fn delta(&mut self, generation: u32, raw: &[u64; N]) -> [u64; N] {
        if generation != self.generation {
            self.generation = generation;
            self.base = self.last;
        }
        self.last = *raw;
        let mut out = [0u64; N];
        for ((o, r), b) in out.iter_mut().zip(raw).zip(&self.base) {
            *o = r.wrapping_sub(*b);
        }
        out
    }
}

/// The network thread's writer for one slot's [`IngestTelemetryCell`].
/// One per slot, created by [`SlotTable::new`](crate::slot::SlotTable::new)
/// and owned by the slot's [`NetSlot`](crate::slot::NetSlot) (or taken from
/// it with `into_parts`); not `Clone`. It holds the per-session baseline.
#[derive(Debug)]
pub struct IngestTelemetryPublisher {
    shared: Arc<SlotShared>,
    baseline: Baseline<INGEST_COUNTERS>,
}

impl IngestTelemetryPublisher {
    pub(crate) fn new(shared: Arc<SlotShared>) -> Self {
        Self {
            shared,
            baseline: Baseline::new(),
        }
    }

    /// Publishes `counters` (the slot's [`SlotIngest::counters`]) for
    /// `generation` (its [`SlotIngest::bound_generation`]). Call it after
    /// every `on_datagram` for the slot and after every `poll` that may
    /// have rebound it. Wait-free: ten atomic stores and a fence; no
    /// allocation, lock, log or panic.
    ///
    /// [`SlotIngest::counters`]: crate::ingest::SlotIngest::counters
    /// [`SlotIngest::bound_generation`]: crate::ingest::SlotIngest::bound_generation
    pub fn publish(&mut self, generation: u32, counters: &IngestCounters) {
        let d = self.baseline.delta(generation, &ingest_raw(counters));
        self.shared
            .ingest_telemetry()
            .0
            .write(&encode_ingest(generation, &d));
    }
}

/// Plain render-side telemetry for one slot (SPEC §5.12): the input of
/// [`RenderTelemetryPublisher::publish`], with cumulative counters, and the
/// render part of a [`SlotTelemetrySnapshot`], with per-session counters.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RenderSample {
    /// Entries into Concealing.
    pub underrun: u64,
    /// Re-buffers (§5.5.2); not counted as `underrun`.
    pub rebuffers: u64,
    /// Same-generation `Reset`s that took effect in Streaming (§5.5.3): the
    /// timeline ended under an audible stream. Not counted as `underrun` or
    /// `rebuffers`.
    pub restarts: u64,
    /// Returns of the clock loop from tracking to acquisition (§5.6.3); 0
    /// since c11f29 (the clock no longer re-acquires).
    pub reacquires: u64,
    /// Pending-list drops or replacements (§5.5.3).
    pub pending_overflow: u64,
    /// Silent blocks forced by a render fault (missing kernel, ASRC error,
    /// short ring, oversize block).
    pub render_faults: u64,
    /// Stream state; `None` when the slot's gate is Off.
    pub state: Option<StreamState>,
    /// Filtered fill (§5.6.2) at the read position the block rendered
    /// from, ms; `None` while a DLL has no point.
    pub fill_ms: Option<f64>,
    /// Buffer target, ms: the applied `target_frames` (after the
    /// `max_target_ms` cap).
    pub target_ms: f64,
    /// Trim `δ`, ppm.
    pub delta_ppm: f64,
    /// PI setpoint (§5.6.3), ms.
    pub setpoint_ms: f64,
    /// `observed_burst_ms` the render thread loaded (§5.6.4).
    pub burst_ms: f64,
    /// The applied target is below the uncapped one (`max_target_ms`).
    pub target_capped: bool,
}

/// The render thread's writer for one slot's [`RenderTelemetryCell`]. One
/// per slot, created by [`SlotTable::new`](crate::slot::SlotTable::new)
/// and owned by the slot's [`RenderSlot`](crate::slot::RenderSlot) (or
/// taken from it with `into_parts`); not `Clone`. It holds the per-session
/// baseline.
#[derive(Debug)]
pub struct RenderTelemetryPublisher {
    shared: Arc<SlotShared>,
    baseline: Baseline<RENDER_COUNTERS>,
}

impl RenderTelemetryPublisher {
    pub(crate) fn new(shared: Arc<SlotShared>) -> Self {
        Self {
            shared,
            baseline: Baseline::new(),
        }
    }

    /// Publishes `sample` for `generation` (the gate's
    /// [`RenderGate::bound`](crate::slot::RenderGate::bound)). `gate_off`
    /// is true when the gate returned `Off` this block; the reader then
    /// reports no stream state. Call it once per slot per block, after the
    /// gate, rebind and park handling. Wait-free: fourteen atomic stores
    /// and a fence; no allocation, lock, log or panic.
    pub fn publish(&mut self, generation: u32, gate_off: bool, sample: &RenderSample) {
        let d = self.baseline.delta(generation, &render_raw(sample));
        self.shared
            .render_telemetry()
            .0
            .write(&encode_render(generation, gate_off, sample, &d));
    }
}

// ---------------------------------------------------------------------------
// Table-global words
// ---------------------------------------------------------------------------

/// Table-global telemetry words: `malformed` and `unknown_session`
/// (network) and the bus limiter gain reduction (render).
#[derive(Debug, Default)]
pub struct GlobalTelemetryWords {
    malformed: AtomicU64,
    unknown_session: AtomicU64,
    limiter_gr: AtomicU32,
}

impl GlobalTelemetryWords {
    /// Render side: raises the stored gain reduction to `gr_db` (positive
    /// dB) if larger. Zero, negative and non-finite values are ignored.
    pub(crate) fn publish_limiter_gr(&self, gr_db: f32) {
        if gr_db.is_finite() && gr_db > 0.0 {
            self.limiter_gr.fetch_max(gr_db.to_bits(), Ordering::AcqRel);
        }
    }

    /// Reader side: the global counters and the largest gain reduction
    /// since the previous call (which this call clears).
    pub(crate) fn take(&self) -> GlobalTelemetry {
        GlobalTelemetry {
            malformed: self.malformed.load(Ordering::Acquire),
            unknown_session: self.unknown_session.load(Ordering::Acquire),
            limiter_gr_db: f32::from_bits(self.limiter_gr.swap(0, Ordering::AcqRel)),
        }
    }
}

/// The network thread's writer of the global `malformed` and
/// `unknown_session` counters. One per table (from
/// [`NetSlots::into_parts`](crate::slot::NetSlots::into_parts) or
/// [`NetSlots::drop_counters_mut`](crate::slot::NetSlots::drop_counters_mut));
/// not `Clone`. Cumulative since the table was created; they wrap.
#[derive(Debug)]
pub struct DropCounters {
    words: Arc<GlobalTelemetryWords>,
}

impl DropCounters {
    pub(crate) fn new(words: Arc<GlobalTelemetryWords>) -> Self {
        Self { words }
    }

    /// Counts one malformed datagram (a decode failure, or
    /// [`DropReason::Malformed`]). Wait-free: one load and one store.
    pub fn count_malformed(&mut self) {
        bump(&self.words.malformed);
    }

    /// Counts one datagram for no session (an out-of-range `client_id`, or
    /// [`DropReason::UnknownSession`]). Wait-free: one load and one store.
    pub fn count_unknown_session(&mut self) {
        bump(&self.words.unknown_session);
    }

    /// Counts `reason` if it is one of the two global reasons; the
    /// per-slot reasons are kept by ingest and ignored here.
    pub fn count(&mut self, reason: DropReason) {
        match reason {
            DropReason::Malformed => self.count_malformed(),
            DropReason::UnknownSession => self.count_unknown_session(),
            DropReason::WrongEpoch | DropReason::Late | DropReason::Duplicate => {}
        }
    }
}

/// Single-writer increment: no read-modify-write instruction needed.
fn bump(w: &AtomicU64) {
    let v = w.load(Ordering::Relaxed);
    w.store(v.wrapping_add(1), Ordering::Release);
}

// ---------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------

/// Table-global telemetry (SPEC §5.12).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GlobalTelemetry {
    /// Malformed datagrams, cumulative.
    pub malformed: u64,
    /// Datagrams for no session, cumulative.
    pub unknown_session: u64,
    /// Largest bus limiter gain reduction since the previous read, positive
    /// dB (0 = none).
    pub limiter_gr_db: f32,
}

/// One slot's telemetry as read by the control thread
/// ([`ControlSlots::telemetry`](crate::slot::ControlSlots::telemetry)).
/// Counters are per session (since the slot's current generation was
/// bound by that writer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlotTelemetrySnapshot {
    /// Lifecycle state, from the control thread's record.
    pub slot_state: SlotState,
    /// The slot's current generation (0 for a never-used slot).
    pub generation: u32,
    /// Ingest counters (`wrong_epoch`, `lost`, `late`, `duplicate`,
    /// `timeline_reset`, `overrun`, `event_overflow`); `None` for a
    /// never-used slot (generation 0), if the network side has not
    /// published for this generation yet, or if the read overlapped writes
    /// on every retry. An absent part is never zero counts (§5.12).
    pub ingest: Option<IngestCounters>,
    /// Render counters and gauges; `None` as for `ingest`.
    pub render: Option<RenderSample>,
    /// Post-strip meters (§5.8) if a reader was attached, the render part
    /// is present and the render side has answered the previous request.
    /// Meter windows are not generation-tagged, so the first two readings
    /// after the slot's generation changes are discarded (they can hold the
    /// previous session's audio; see
    /// [`METER_DISCARD_AFTER_REBIND`](crate::slot::METER_DISCARD_AFTER_REBIND)).
    pub meters: Option<MeterReading>,
}

impl SlotTelemetrySnapshot {
    /// Reads slot telemetry from the cells, tagged against `generation`.
    /// `reading` is the meter reading the caller took (after its rebind
    /// discard); it is reported only with a render part of this generation.
    pub(crate) fn read(
        shared: &SlotShared,
        slot_state: SlotState,
        generation: u32,
        reading: Option<MeterReading>,
    ) -> Self {
        // Generation 0 is never a session; its all-zero cells would read
        // as zero counts (§5.12: an absent part is never zero counts).
        let used = generation != 0;
        let ingest = shared.ingest_telemetry().read(generation).filter(|_| used);
        let render = shared.render_telemetry().read(generation).filter(|_| used);
        Self {
            slot_state,
            generation,
            ingest,
            render,
            meters: render.and(reading),
        }
    }
}

#[cfg(test)]
mod tests;
