//! The per-slot render path (SPEC §5.5): frame ring, event queue, PLC core,
//! clock recovery and ASRC combined into the audio one slot contributes to
//! a render block, at `fs_out`, before the channel strip.
//!
//! One [`SlotRenderer`] per slot runs on the render thread. It owns the
//! consuming halves of the slot's frame ring and event queue, a
//! [`PlcCore`], a [`SlotClock`], an [`Asrc`], the read position `(R, φ)`,
//! the absolute ring read index and the gap list. The render loop (story
//! c2fa21) owns everything shared: the [`RenderDll`] (it calls
//! [`RenderDll::on_block`] first in every block), the [`KernelSet`] for the
//! current `fs_out` and one [`RenderScratch`].
//!
//! # Per-block order ([`SlotRenderer::render`])
//!
//! 1. **Snapshot** `W` ([`StreamShared::load_write_index`]).
//! 2. **Drain** the event queue (at most [`SLOT_EVENT_CAPACITY`] events, no
//!    peek) through the session filter (below): `Reset` and `EndOfStream`
//!    go to [`PlcCore::push_event`], a `Gap` goes to the gap list. While
//!    the filter is draining, the block ends here: silent, the ring
//!    skipped to the snapshot (see "Sessions").
//! 3. Look up the kernel for the `fs_in` bound at the block start
//!    ([`PlcCore::fs_in`]); `H` is [`lookahead_frames`], so it is valid
//!    even when the kernel is missing.
//! 4. [`SlotClock::pre_block`] (target, fill, re-buffer predicate,
//!    `clocks_ready` and this block's `ρ = ρ_nom·(1 + δ_prev)`).
//! 5. [`PlcCore::block`] with `ρ = pre.rho` and
//!    `target_frames = max(pre.target_frames, W_low)`.
//! 6. Apply `discard_to`, then the start-of-Streaming skip
//!    ([`prime_skip`]) on a [`Cause::Primed`] plan without `zero_from` and
//!    with a defined fill, from
//!    `fill − target − ((R' + φ') − (R₀ + φ₀))`, where `(R₀, φ₀)` is the
//!    block-start position and `(R', φ')` the one after `discard_to`.
//!    Then position the ASRC (below) for the block.
//! 7. [`SlotClock::post_block`] with the position the block renders from
//!    and [`PlcCore::final_segment_pending`] read after the block.
//! 8. **Render** `render_frames` ASRC frames with `plan.rho` and gain
//!    `min(plan level, gap levels, fault ramp) / F`, then the silent
//!    frames; apply `discard_after`; store `restart_request`; count.
//!
//! # ASRC positioning and the ring
//!
//! The ring read index `ring_pos` is absolute (the ring holds frames
//! `ring_pos..`). While the ASRC renders, `ring_pos == Asrc::next_input()`
//! after every `process`, `seek` and `reset` (debug-asserted after
//! `process`; [`SlotRenderer::read_index`] is the test probe).
//!
//! * On a plan with `refill_history` (every entry into Streaming) the ASRC
//!   is moved to the render position with [`Asrc::seek`], which keeps the
//!   history the ring still holds.
//! * It is [`Asrc::reset`] instead when a `Reset` rebind, an
//!   `EndOfStream`, Stalled, a device (re)open or a render fault happened
//!   since the last render, when the bound conversion changed, or when
//!   `next_input() < ring_pos` after the seek. A failed seek
//!   (`SeekBackward`) is a render fault (below), so the next render
//!   resets. A new timeline thus
//!   never gets old-timeline history. Every reset uses
//!   `to' = max(R, ring_pos)` (`φ = 0` if raised) and sets `R = to'`: the
//!   ring cannot go back.
//! * The ring is then skipped up to `next_input()`.
//! * Pops per block: `min(input_needed, W − ring_pos)` without `zero_from`,
//!   `min(input_needed, at − ring_pos)` with `zero_from = Some(at)` (even
//!   above the snapshot: ingest pushes the event after the frames below
//!   `at`). Nothing at or after `zero_from` is ever popped, and nothing
//!   past the snapshot otherwise. `R` may pass `zero_from` (a latched
//!   fade); the ASRC then reads zeros there.
//! * `W_low` carries a margin for the largest trim (SPEC §5.5.1,
//!   `ceil(D·δ_max) + 1` frames), so a fade-out that starts at the low
//!   watermark never needs a frame past the snapshot, at any `δ` the clock
//!   can apply. As a defence only, a block that would need up to `H`
//!   input frames past the snapshot (unreachable in normal operation; it
//!   would take a broken invariant such as a reset that raises `R` past
//!   the watermark sizing) reads zeros from `W` on (`zero_from = Some(W)`
//!   for that block, [`BlockReport::zeros_past_w`]) instead of failing. A
//!   larger shortfall, or a ring that does not hold the frames below `W`,
//!   is a render fault.
//! * In the silent states (Priming, Concealing, Stalled, Idle) nothing is
//!   popped; the ring is skipped to `min(R, W)` and every discard the core
//!   plans is applied (the core repeats discards the ring cannot satisfy
//!   yet). This keeps the PLC discard floor at or below `R` in Streaming
//!   and Concealing, which a device reopen relies on. History for a
//!   re-prime in the same timeline (a re-buffer, a Concealing resume) is
//!   still there: those states keep `R` below the ring, which stays at the
//!   ASRC's `next_input()` (`≈ R + H`) from the last Streaming block.
//! * A reset on a Priming exit can find `R` below `ring_pos`: after a
//!   reopen from Streaming the ring sits at the ASRC's last `next_input()`
//!   (`≈ R + H + 1`). The block then renders from `max(R + skip,
//!   ring_pos)`. With a backlog above that raise (any real device
//!   downtime) the skip is the larger and the start is aligned (`e = 0`).
//!   Otherwise the start is up to `H + 1` frames late, which is
//!   unavoidable because the ring cannot go back, and the first PI error
//!   is in `[−(H + 1), 0]` frames. Applying the raise before computing
//!   the skip gives the same position, so it is not done separately.
//!
//! # Fades
//!
//! Every envelope is an integer level `0..=F` (`F = round(fs_out·0.002)`)
//! and the applied gain is the minimum of the levels over `F`, never a
//! product, so consecutive gains differ by at most `1/F` (TH-14):
//!
//! * the plan's envelope ([`BlockPlan::level`]): fade-in on entry, the
//!   watermark, re-buffer and end-of-timeline fade-outs;
//! * one envelope per pending `Gap{at, len}` (SPEC §5.5.3). Output frame `k`
//!   sits at `P_k = R + φ + ρ·k` and reads input frames
//!   `floor(P_k) − H + 1 ..= floor(P_k) + H`. The fade-out is latched in
//!   output frames once its start falls within this block or the first
//!   [`GAP_LATCH_MARGIN`] frames of the next, so `ρ` can change by at most
//!   one block boundary before the zero is reached; it reaches 0 one frame
//!   before the predicted first frame whose window contains `at`, which
//!   covers a `ρ` change of up to 2500 ppm over the rest of the fade. The
//!   fade-in starts at the first frame whose window lies wholly at or
//!   after `at + len` (computed from the position of the block it falls
//!   in). With less notice the fade-out starts from the current level;
//! * after a render fault, a fade-in from the first rendered frame.
//!
//! Gap envelopes are dropped on every entry into Streaming and on every
//! block that renders nothing (the core's own fade-in then covers the
//! entry), and pruned once their fade-in is done or, while not latched,
//! once no window at or after `R` can reach them.
//!
//! # Sessions: bind, park, release and the drain filter
//!
//! (c2fa21 Gate 1 decisions 2-4.) No audio, event or envelope of one
//! session may reach the next. The renderer therefore has an *expected
//! generation* and is in one of three modes:
//!
//! * **Parked** (no expectation; the state of a new renderer, and after
//!   [`SlotRenderer::park`]): the [`PlcCore`] is parked
//!   ([`PlcCore::park`]: Idle, nothing bound, pending list and fades
//!   cleared), the gap list is empty and the ASRC is marked for reset.
//!   Every event is dropped except a `Reset` of the live generation
//!   (below), and every block is silent.
//! * **Draining** ([`SlotRenderer::bind`]`(g)`: an unconditional park,
//!   then expect `g`): until a `Reset{g}` is popped, `Gap` and
//!   `EndOfStream` events and `Reset`s of other generations are dropped,
//!   and every block is silent with the ring skipped to the block's `W`
//!   snapshot. That skip never passes `Reset{g}.at`: ingest pushes the
//!   `Reset` before it publishes the `W` that covers its first frame, so a
//!   snapshot taken before a drain that did not see the `Reset` is at or
//!   below its `at`. The frame at `Reset{g}.at` is therefore still in the
//!   ring when the `Reset` reaches the core.
//! * **Synced** (`Reset{g}` popped and handed to the core): the ordinary
//!   per-block order above.
//!
//! A `Reset{g′}` with `g′` not the expected generation (or with no
//! expectation) triggers one load of the slot's live `state_gen`
//! generation (`live_generation`, after the pop). If it equals `g′`, the
//! gate has not yet reported `Bind(g′)` (a race with the control thread):
//! the event is **held**, the renderer parks and stops draining, and the
//! ring is never skipped past the held event's `at`. The next
//! [`SlotRenderer::bind`]`(g′)` delivers the held `Reset` first and is
//! synced at once. Otherwise the `Reset` is stale and dropped. A park
//! (gate `Off`, a release, a bind to another generation) drops a held
//! event.
//!
//! A bind or a hold while the slot is audible is an instant cut. The gate
//! reports a bind without a release only after the safety valve freed the
//! slot, which needs the device closed (SPEC §5.3.4), so with a device
//! open a session always ends with a release.
//!
//! **Release** ([`SlotRenderer::release`]): a renderer-level cap, not core
//! state. It latches `zero_at = t + last_level` in output frames (a fade
//! of `last_level + 1` frames including the zero frame) and
//! `apply_gains` takes the minimum of the plan level, the gap levels, the
//! fault ramp and `zero_at − t` (capped at `F`), so the release fades from
//! the current level by `1/F` per frame (TH-14) whatever the other
//! envelopes do. The renderer parks at the end of the block that holds the
//! zero frame (`zero_at`), or of the first block whose plan leaves
//! Streaming or ends silent. With a silent last frame it parks at once.
//! The render loop acknowledges the release once [`SlotRenderer::is_parked`].
//!
//! # Device loss and the service pass
//!
//! [`SlotRenderer::on_device_lost`] re-primes through the
//! [`SlotRenderer::on_device_open`] path at the current `fs_out` (and parks
//! a release, which is silent now). [`SlotRenderer::service`] is the
//! no-device pass (decision 4): snapshot `W`, drain through the filter,
//! then, when synced, [`PlcCore::block`] with `b = 0`,
//! `clocks_ready = false` and `target_frames = u64::MAX` (events apply,
//! nothing leaves Priming, nothing is counted), `discard_to`, then
//! `R = max(R, W)` and the ring skipped to `W`. It never calls the clock.
//!
//! # Faults
//!
//! A render fault never panics: a missing kernel (counted only when the
//! plan renders, `render_frames > 0` or `refill_history`), an ASRC error, a
//! ring that cannot reach `next_input()` or a block longer than
//! `max_block` gives a silent block and `render_faults += 1`. `(R, φ)`
//! moves to the plan's end position as if the block had rendered, and the
//! ASRC is reset (rule above) before it renders again.
//!
//! # Real time
//!
//! [`SlotRenderer::render`], [`SlotRenderer::service`],
//! [`SlotRenderer::bind`], [`SlotRenderer::park`],
//! [`SlotRenderer::release`], [`SlotRenderer::on_device_open`] and
//! [`SlotRenderer::on_device_lost`] never allocate, lock, log or panic,
//! and every index is checked. Allocation
//! happens in [`SlotRenderer::new`], [`KernelSet::new`] and
//! [`RenderScratch::new`].

use crate::asrc::{Asrc, AsrcKernel, MAX_LOOKAHEAD, MAX_RHO, lookahead_frames};
use crate::clock::{ClockShared, PostBlockInput, PreBlockInput, RenderDll, SlotClock};
use crate::ingest::{IngestEvent, StreamShared};
use crate::plc::{
    BlockInput, BlockPlan, Cause, PlcCore, Pushed, Rebind, StreamState, out_frames_until,
    prime_skip,
};
use crate::ringbuf::{EventConsumer, Frame, FrameConsumer, SLOT_EVENT_CAPACITY};
use crate::telemetry::RenderSample;

/// The six stream rates a [`KernelSet`] covers (SPEC §4.C).
pub const KERNEL_RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

/// Capacity of the per-slot gap list (the event-queue capacity).
pub const GAP_CAPACITY: usize = SLOT_EVENT_CAPACITY;

/// Output frames past the end of the block within which a gap fade-out
/// start is latched already (see the module docs).
pub const GAP_LATCH_MARGIN: u64 = 2;

// ---------------------------------------------------------------- kernels

/// The ASRC kernels for one `fs_out`, one per stream rate. Built off the
/// render thread at device open (it allocates: 869 KiB of tables for all
/// six at 48 kHz, 941 KiB at 44.1 kHz, 503 KiB at 96 kHz, 385 KiB at
/// 192 kHz); the renderer only borrows it.
#[derive(Debug, Clone)]
pub struct KernelSet {
    fs_out: u32,
    kernels: [Option<AsrcKernel>; KERNEL_RATES.len()],
}

impl KernelSet {
    /// All six kernels for `fs_out`. A conversion the ASRC does not support
    /// is left out (no kernel; the slot renders silence and counts
    /// `render_faults`).
    #[must_use]
    pub fn new(fs_out: u32) -> Self {
        Self::with_rates(fs_out, &KERNEL_RATES)
    }

    /// The kernels for the rates in `rates` that are also in
    /// [`KERNEL_RATES`] (the others are missing).
    #[must_use]
    pub fn with_rates(fs_out: u32, rates: &[u32]) -> Self {
        Self {
            fs_out,
            kernels: core::array::from_fn(|i| {
                let fs_in = KERNEL_RATES.get(i).copied()?;
                if !rates.contains(&fs_in) {
                    return None;
                }
                AsrcKernel::new(fs_in, fs_out).ok()
            }),
        }
    }

    /// Output rate.
    #[must_use]
    pub fn fs_out(&self) -> u32 {
        self.fs_out
    }

    /// The kernel for `fs_in → fs_out`, if present.
    #[must_use]
    pub fn get(&self, fs_in: u32) -> Option<&AsrcKernel> {
        let i = KERNEL_RATES.iter().position(|&r| r == fs_in)?;
        self.kernels.get(i)?.as_ref()
    }

    /// Total coefficient table size in bytes.
    #[must_use]
    pub fn table_bytes(&self) -> usize {
        self.kernels
            .iter()
            .flatten()
            .map(AsrcKernel::table_bytes)
            .sum()
    }
}

// ---------------------------------------------------------------- scratch

/// Scratch shared by every slot on one render thread: the ASRC input
/// buffer and the applied gain levels of the last block.
#[derive(Debug, Clone)]
pub struct RenderScratch {
    input: Box<[Frame]>,
    levels: Box<[u32]>,
}

impl RenderScratch {
    /// Scratch for blocks of up to `max_block` output frames. Allocates.
    #[must_use]
    pub fn new(max_block: usize) -> Self {
        Self {
            input: vec![[0.0; 2]; input_capacity(max_block)].into_boxed_slice(),
            levels: vec![0; max_block].into_boxed_slice(),
        }
    }

    /// Largest block.
    #[must_use]
    pub fn max_block(&self) -> usize {
        self.levels.len()
    }

    /// The gain level `0..=F` applied to each frame of the last block
    /// rendered with this scratch (first `B` entries; 0 for silent frames).
    /// A test probe for TH-14 (`render_continuity`, and `pipeline_sim`
    /// through [`crate::mixer::Mixer::last_levels`]: the level step in
    /// every run, and the level-scaled bound at frames over zeroed
    /// history).
    #[must_use]
    pub fn levels(&self) -> &[u32] {
        &self.levels
    }
}

/// Input frames one `process` call can take for `max_block` output frames:
/// the window span `2H` plus `ρ·n`, at the largest `H` and `ρ`.
fn input_capacity(max_block: usize) -> usize {
    (MAX_RHO * max_block as f64).ceil() as usize + 2 * MAX_LOOKAHEAD as usize + 4
}

// ---------------------------------------------------------------- gaps

/// The fade envelope of one pending `Gap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GapRamp {
    at: u64,
    len: u64,
    /// Absolute output frame at which the fade-out reaches 0 (latched).
    zero_at: Option<u64>,
    /// Absolute output frame of the first fade-in frame.
    up_start: Option<u64>,
}

impl GapRamp {
    const EMPTY: Self = Self {
        at: 0,
        len: 0,
        zero_at: None,
        up_start: None,
    };

    /// Level at absolute output frame `t`.
    fn level(&self, t: u64, f: u32) -> u32 {
        let f64_ = u64::from(f);
        let Some(z) = self.zero_at else {
            return f;
        };
        if t < z {
            return (z - t).min(f64_) as u32;
        }
        match self.up_start {
            Some(s) => {
                let s = s.max(z);
                if t >= s {
                    (t - s).saturating_add(1).min(f64_) as u32
                } else {
                    0
                }
            }
            None => 0,
        }
    }

    /// The fade-in is complete before output frame `t`.
    fn done_before(&self, t: u64, f: u32) -> bool {
        match (self.zero_at, self.up_start) {
            (Some(z), Some(s)) => s.max(z).saturating_add(u64::from(f)) <= t,
            _ => false,
        }
    }

    /// No window at or after read index `r` touches the gap.
    fn behind(&self, r: u64, h: u32) -> bool {
        r.saturating_add(1)
            >= self
                .at
                .saturating_add(self.len)
                .saturating_add(u64::from(h))
    }
}

/// Fixed-capacity list of pending gaps, oldest first.
#[derive(Debug, Clone)]
struct GapList {
    items: [GapRamp; GAP_CAPACITY],
    len: usize,
    dropped: u64,
}

impl GapList {
    fn new() -> Self {
        Self {
            items: [GapRamp::EMPTY; GAP_CAPACITY],
            len: 0,
            dropped: 0,
        }
    }

    fn active(&self) -> &[GapRamp] {
        self.items.get(..self.len).unwrap_or(&[])
    }

    fn active_mut(&mut self) -> &mut [GapRamp] {
        self.items.get_mut(..self.len).unwrap_or(&mut [])
    }

    fn push(&mut self, at: u64, len: u32) {
        if len == 0 {
            return;
        }
        match self.items.get_mut(self.len) {
            Some(cell) => {
                *cell = GapRamp {
                    at,
                    len: u64::from(len),
                    zero_at: None,
                    up_start: None,
                };
                self.len += 1;
            }
            None => {
                // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
                self.dropped = self.dropped.wrapping_add(1);
            }
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn clear_latches(&mut self) {
        for g in self.active_mut() {
            g.zero_at = None;
            g.up_start = None;
        }
    }

    /// Latches the envelopes for a block of `b` frames from output frame
    /// `t0` rendered from `(r, φ)` at `ρ` with look-ahead `h`; `last` is
    /// the applied level of the frame before. See the module docs.
    fn plan_block(
        &mut self,
        (r, phi, rho): (u64, f64, f64),
        h: u32,
        t0: u64,
        b: u64,
        last: u32,
        f: u32,
    ) {
        self.prune(r, h, t0, f);
        let horizon = t0
            .saturating_add(b)
            .saturating_add(u64::from(f))
            .saturating_add(GAP_LATCH_MARGIN);
        let h64 = u64::from(h);
        for g in self.active_mut() {
            if g.zero_at.is_none() {
                // One frame before the first frame whose window holds `at`.
                let first = out_frames_until(r, phi, rho, g.at.saturating_sub(h64));
                let z = t0.saturating_add(first).saturating_sub(1);
                if z >= horizon {
                    // Gaps arrive in `at` order: the rest are later still.
                    break;
                }
                g.zero_at = Some(z.max(t0.saturating_add(u64::from(last))));
            }
            if g.up_start.is_none() {
                // The first frame whose window lies wholly at or after the
                // gap end.
                let clean =
                    g.at.saturating_add(g.len)
                        .saturating_add(h64.saturating_sub(1));
                let c = out_frames_until(r, phi, rho, clean);
                if c < b {
                    g.up_start = Some(t0.saturating_add(c));
                }
            }
        }
    }

    /// The minimum gap level at output frame `t` (`f` with no gap).
    fn level(&self, t: u64, f: u32) -> u32 {
        self.active().iter().fold(f, |l, g| l.min(g.level(t, f)))
    }

    /// Drops gaps whose fade-in completed before `t`, and unlatched gaps
    /// whose window lies wholly behind `r`.
    fn prune(&mut self, r: u64, h: u32, t: u64, f: u32) {
        let mut keep = 0;
        for i in 0..self.len {
            let Some(g) = self.items.get(i).copied() else {
                break;
            };
            // A latched gap stays until its fade-in is done; an unlatched
            // one goes once no window can reach it.
            let stale = g.done_before(t, f) || (g.zero_at.is_none() && g.behind(r, h));
            if !stale {
                if let Some(cell) = self.items.get_mut(keep) {
                    *cell = g;
                }
                keep += 1;
            }
        }
        self.len = keep;
    }
}

// ---------------------------------------------------------------- renderer

/// Per-slot counters and gauges (SPEC §5.12), a plain snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SlotTelemetry {
    /// Entries into Concealing.
    pub underrun: u64,
    /// Re-buffers (§5.5.2).
    pub rebuffers: u64,
    /// Same-generation `Reset`s that took effect in Streaming: timeline
    /// ends under an audible stream (§5.12).
    pub restarts: u64,
    /// Returns of the clock loop from tracking to acquisition (0 since
    /// c11f29: the clock no longer re-acquires).
    pub reacquires: u64,
    /// Pending-list drops: `PlcCore` overflow plus dropped Gaps.
    pub pending_overflow: u64,
    /// Silent blocks forced by a missing kernel, an ASRC error, a ring
    /// that could not supply the ASRC, or a block over `max_block`.
    pub render_faults: u64,
    /// Stream state.
    pub state: Option<StreamState>,
    /// Filtered fill (§5.6.2, at the read position the block rendered
    /// from), ms; `None` while either DLL has no point.
    pub fill_ms: Option<f64>,
    /// The applied `target_frames` in ms of `fs_in`.
    pub target_ms: f64,
    /// Trim `δ`, ppm.
    pub delta_ppm: f64,
    /// The PI setpoint, ms of `fs_in` (§5.6.3).
    pub setpoint_ms: f64,
    /// `observed_burst_ms` as the clock loaded it in the last block.
    pub burst_ms: f64,
    /// The applied target is below the uncapped one (`max_target_ms`).
    pub target_capped: bool,
}

impl From<SlotTelemetry> for RenderSample {
    /// Field for field: the cumulative counters and the gauges a
    /// [`RenderTelemetryPublisher`](crate::telemetry::RenderTelemetryPublisher)
    /// publishes.
    fn from(t: SlotTelemetry) -> Self {
        Self {
            underrun: t.underrun,
            rebuffers: t.rebuffers,
            restarts: t.restarts,
            reacquires: t.reacquires,
            pending_overflow: t.pending_overflow,
            render_faults: t.render_faults,
            state: t.state,
            fill_ms: t.fill_ms,
            target_ms: t.target_ms,
            delta_ppm: t.delta_ppm,
            setpoint_ms: t.setpoint_ms,
            burst_ms: t.burst_ms,
            target_capped: t.target_capped,
        }
    }
}

/// What one [`SlotRenderer::render`] call did. Plain data for tests and
/// telemetry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockReport {
    /// State at the start of the block.
    pub before: StreamState,
    /// State at the end of the block.
    pub after: StreamState,
    /// `BlockPlan::cause`.
    pub cause: Option<Cause>,
    /// `BlockPlan::rebind`.
    pub rebind: Option<Rebind>,
    /// The `W` snapshot of step 1.
    pub w: u64,
    /// Read index the block rendered from (after `discard_to`, the skip and
    /// any ASRC reset).
    pub r: u64,
    /// Fractional phase the block rendered from.
    pub phi: f64,
    /// Ratio the block rendered with (`BlockPlan::rho`).
    pub rho: f64,
    /// Look-ahead `H` of the binding at the block start.
    pub h: u32,
    /// Fade length `F`.
    pub fade_len: u32,
    /// ASRC frames rendered (first in the block).
    pub render_frames: u32,
    /// The plan entered Streaming (`refill_history`).
    pub refill_history: bool,
    /// Start-of-Streaming skip applied, input frames.
    pub skip: f64,
    /// `BlockPlan::zero_from`.
    pub zero_from: Option<u64>,
    /// The block was forced silent by a render fault.
    pub fault: bool,
    /// The ASRC was reset in this block, to this read index (frames below
    /// it read as zero).
    pub asrc_reset: Option<u64>,
    /// The block was silent under the session filter: parked, or bound and
    /// still waiting for its `Reset` (see the module docs). Steps 3-8 did
    /// not run; only `w` is meaningful.
    pub draining: bool,
    /// The ASRC read zeros from the `W` snapshot on in this block instead
    /// of frames the snapshot did not cover (the defensive branch of the
    /// module docs). Never set in normal operation: SPEC §5.5.1 gives
    /// `W_low` a `δ` margin. Also set when the block then faults.
    pub zeros_past_w: bool,
}

/// Everything the render loop shares between the slots of one block.
#[derive(Debug, Clone, Copy)]
pub struct BlockCtx<'a> {
    /// Block timestamp, monotonic ns (the one given to
    /// [`RenderDll::on_block`]).
    pub t_ns: u64,
    /// Output frames before this block, `Y_j`.
    pub y: u64,
    /// The render DLL, already updated for this block.
    pub render: &'a RenderDll,
    /// The kernels for the current `fs_out`.
    pub kernels: &'a KernelSet,
}

/// The render side of one slot. See the module docs.
#[derive(Debug)]
pub struct SlotRenderer {
    frames: FrameConsumer,
    events: EventConsumer<IngestEvent>,
    fs_out: u32,
    max_block: usize,
    plc: PlcCore,
    clock: SlotClock,
    asrc: Asrc,
    /// `(fs_in, fs_out)` of the kernel the ASRC is bound to.
    asrc_rates: Option<(u32, u32)>,
    /// A `Reset`, `EndOfStream`, Stalled, reopen or fault since the last
    /// render: the next render resets the ASRC.
    asrc_dirty: bool,
    r: u64,
    phi: f64,
    ring_pos: u64,
    /// Output frames so far (the gap envelopes' time base).
    t: u64,
    /// Applied level of the last output frame.
    last_level: u32,
    gaps: GapList,
    fault_pending: bool,
    fault_ramp: Option<u64>,
    /// Where `place_asrc` reset the ASRC in this block.
    reset_to: Option<u64>,
    /// The block read zeros past the `W` snapshot (the defensive branch in
    /// `process`).
    zeros_past_w: bool,
    underrun: u64,
    rebuffers: u64,
    restarts: u64,
    render_faults: u64,
    /// The generation the renderer is bound to (`None`: parked).
    expect: Option<u32>,
    /// `Reset{expect}` reached the core: the drain filter is off.
    synced: bool,
    /// A `Reset` of the live generation, held for the next bind.
    held: Option<IngestEvent>,
    /// A release is in progress: output frame of its zero frame.
    release_zero: Option<u64>,
    /// [`Self::request_rebuffer`]: the next rendered block requests a
    /// re-buffer.
    forced_rebuffer: bool,
}

impl SlotRenderer {
    /// A renderer for one slot. Allocates the ASRC state for blocks of up
    /// to `max_block` output frames (size it for the largest device period
    /// at the highest `fs_out` it will see, ≤ 40 ms, Appendix B.1).
    /// `target_latency_ms` is the configured target floor (§3.3).
    ///
    /// The renderer starts parked: it drops every event and renders
    /// silence until [`Self::bind`].
    #[must_use]
    pub fn new(
        frames: FrameConsumer,
        events: EventConsumer<IngestEvent>,
        fs_out: u32,
        max_block: usize,
        target_latency_ms: Option<f64>,
    ) -> Self {
        Self {
            frames,
            events,
            fs_out,
            max_block,
            plc: PlcCore::new(fs_out),
            clock: SlotClock::new(fs_out, target_latency_ms),
            asrc: Asrc::new(max_block),
            asrc_rates: None,
            asrc_dirty: true,
            r: 0,
            phi: 0.0,
            ring_pos: 0,
            t: 0,
            last_level: 0,
            gaps: GapList::new(),
            fault_pending: false,
            fault_ramp: None,
            reset_to: None,
            zeros_past_w: false,
            underrun: 0,
            rebuffers: 0,
            restarts: 0,
            render_faults: 0,
            expect: None,
            synced: false,
            held: None,
            release_zero: None,
            forced_rebuffer: false,
        }
    }

    /// The same renderer with the `server.max_target_ms` cap on its clock
    /// (§3.3, §5.6.4); `None` applies no cap.
    #[must_use]
    pub fn with_max_target_ms(mut self, max_target_ms: Option<f64>) -> Self {
        self.clock = self.clock.with_max_target_ms(max_target_ms);
        self
    }

    /// Test hook (c11f29 D12): the next block that reaches step 5 passes a
    /// re-buffer request to `PlcCore`, whatever the clock asks for. The
    /// clock requests one in Streaming only for the fill bound (709261)
    /// and the pre-lock backlog bound (d0e2a9; SPEC §5.5.2), so the
    /// renderer-level tests of the PLC's handling (TH-14 across the fade,
    /// the final segment after it) force one with this hook. The PLC
    /// applies its own conditions (state, pending list). Not used by the
    /// server.
    pub fn request_rebuffer(&mut self) {
        self.forced_rebuffer = true;
    }

    /// The generation the renderer is bound to; `None` while parked.
    #[must_use]
    pub fn expected_generation(&self) -> Option<u32> {
        self.expect
    }

    /// Parked: no expected generation, silent (see the module docs).
    #[must_use]
    pub fn is_parked(&self) -> bool {
        self.expect.is_none()
    }

    /// Bound and its `Reset` reached the core (the drain filter is off).
    #[must_use]
    pub fn is_synced(&self) -> bool {
        self.synced
    }

    /// A release fade is in progress.
    #[must_use]
    pub fn is_releasing(&self) -> bool {
        self.release_zero.is_some()
    }

    /// The `Reset` held for the next bind, if any.
    #[must_use]
    pub fn held_reset(&self) -> Option<IngestEvent> {
        self.held
    }

    /// Parks the renderer (see the module docs): the core is parked
    /// ([`PlcCore::park`]), the expectation, any held `Reset`, the gap list,
    /// latched fades, a fault ramp and a release are dropped, the ASRC is
    /// marked for reset and the last level is 0. Counters, `(R, φ)`, the
    /// ring position and the output time base are kept. Idempotent; an
    /// instant cut if the slot was audible.
    pub fn park(&mut self) {
        self.plc.park();
        self.expect = None;
        self.synced = false;
        self.held = None;
        self.release_zero = None;
        // Defence in depth: the `Reset` that syncs the next session drops
        // the ASRC history anyway (`plan.rebind` marks it dirty), and an
        // old session's gaps lie below its `at`, so the first block's
        // prune would drop them. Clearing both here keeps the next
        // session independent of that reasoning.
        self.gaps.clear();
        self.asrc_dirty = true;
        self.last_level = 0;
        self.fault_pending = false;
        self.fault_ramp = None;
    }

    /// A new session with generation `g` (the gate's `Bind(g)`): an
    /// unconditional [`Self::park`], then expect `g` with the drain filter
    /// on. A `Reset{g}` held by the filter is delivered to the core first,
    /// so the renderer is then synced at once.
    pub fn bind(&mut self, g: u32) {
        let held = self.held.take();
        self.park();
        self.expect = Some(g);
        if let Some(ev @ IngestEvent::Reset { generation, .. }) = held
            && generation == g
        {
            self.synced = true;
            self.push(ev);
        }
    }

    /// The session is releasing (the gate's `Release`): fade out from the
    /// current level by `1/F` per frame, then park (see the module docs).
    /// With a silent last frame, when not synced, or when the core is not
    /// Streaming, it parks at once. A repeat, or a call while parked, does nothing.
    ///
    /// The fade from level `L = last_level` (`1..=F`) applies `L, L − 1, …,
    /// 1` and then 0: `L` audible frames and the zero frame, `L + 1`
    /// frames in all (at most `F + 1`, 2 ms plus one frame), counted from
    /// the first frame of the next rendered block. The renderer parks at
    /// the end of the block that holds the zero frame.
    pub fn release(&mut self) {
        if self.expect.is_none() || self.release_zero.is_some() {
            return;
        }
        if self.last_level == 0 || !self.synced || self.plc.state() != StreamState::Streaming {
            self.park();
            return;
        }
        self.release_zero = Some(self.t.saturating_add(u64::from(self.last_level)));
    }

    /// The PLC core (read only).
    #[must_use]
    pub fn plc(&self) -> &PlcCore {
        &self.plc
    }

    /// The slot clock (read only).
    #[must_use]
    pub fn clock(&self) -> &SlotClock {
        &self.clock
    }

    /// The ASRC state (read only).
    #[must_use]
    pub fn asrc(&self) -> &Asrc {
        &self.asrc
    }

    /// Read position `(R, φ)` after the last block.
    #[must_use]
    pub fn position(&self) -> (u64, f64) {
        (self.r, self.phi)
    }

    /// Absolute ring read index: the ring holds frames from here on.
    #[must_use]
    pub fn read_index(&self) -> u64 {
        self.ring_pos
    }

    /// Output rate.
    #[must_use]
    pub fn fs_out(&self) -> u32 {
        self.fs_out
    }

    /// Largest block.
    #[must_use]
    pub fn max_block(&self) -> usize {
        self.max_block
    }

    /// Counters and gauges.
    #[must_use]
    pub fn telemetry(&self) -> SlotTelemetry {
        SlotTelemetry {
            underrun: self.underrun,
            rebuffers: self.rebuffers,
            restarts: self.restarts,
            reacquires: self.clock.reacquires(),
            // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
            pending_overflow: self.plc.dropped_events().wrapping_add(self.gaps.dropped),
            render_faults: self.render_faults,
            state: Some(self.plc.state()),
            fill_ms: self.clock.fill_ms(),
            target_ms: self.clock.target_ms(),
            delta_ppm: self.clock.delta_ppm(),
            setpoint_ms: self.clock.setpoint_ms(),
            burst_ms: self.clock.burst_ms(),
            target_capped: self.clock.target_capped(),
        }
    }

    /// The output device was (re)opened at `fs_out` (SPEC §5.6.2). Call it
    /// before the first block on the new device, after reopening the
    /// [`RenderDll`] and swapping the [`KernelSet`]. A slot in Streaming or
    /// Concealing re-primes with `R` kept (no discard); the loop restarts;
    /// latched fades are dropped; the ASRC is reset before it renders again.
    /// A release in progress parks (the new device starts silent). The
    /// expectation, the filter state and a held `Reset` are kept.
    pub fn on_device_open(&mut self, fs_out: u32) {
        self.plc.on_device_open(fs_out);
        self.clock.on_device_open(fs_out);
        self.fs_out = fs_out;
        self.gaps.clear_latches();
        self.last_level = 0;
        self.fault_pending = false;
        self.fault_ramp = None;
        self.asrc_dirty = true;
        if self.release_zero.is_some() {
            self.park();
        }
    }

    /// The output device was lost: re-prime as for a reopen at the current
    /// `fs_out` ([`Self::on_device_open`]), so a slot keeps Priming through
    /// the [`Self::service`] passes and nothing in it is audible.
    pub fn on_device_lost(&mut self) {
        self.on_device_open(self.fs_out);
    }

    /// One no-device service pass (see the module docs, "Device loss and
    /// the service pass"): drain through the filter, apply `Reset` and
    /// `EndOfStream` with a `b = 0` core block that cannot leave Priming,
    /// then discard everything up to `W` and leave the ring empty. No clock
    /// call, nothing rendered, nothing counted. A slot still in Streaming
    /// or Concealing (no [`Self::on_device_lost`] yet) is re-primed first.
    pub fn service(&mut self, stream: &StreamShared, live_generation: &dyn Fn() -> u32) {
        if matches!(
            self.plc.state(),
            StreamState::Streaming | StreamState::Concealing
        ) || self.release_zero.is_some()
        {
            self.on_device_lost();
        }
        let w = stream.load_write_index();
        self.drain(live_generation);
        if !self.synced {
            self.skip_ring_to(self.drain_limit(w));
            return;
        }
        let h = lookahead_frames(self.plc.fs_in(), self.fs_out);
        let plan = self.plc.block(&BlockInput {
            w,
            r: self.r,
            phi: self.phi,
            rho: 0.0,
            b: 0,
            target_frames: u64::MAX,
            h,
            clocks_ready: false,
            rebuffer: false,
        });
        if let Some(s) = plan.discard_to {
            self.r = s.to;
            self.phi = s.phi;
        }
        if let Some(a) = plan.discard_after
            && self.r < a
        {
            self.r = a;
            self.phi = 0.0;
        }
        if let Some(g) = plan.restart_request {
            stream.request_restart(g);
        }
        if plan.rebind.is_some()
            || plan.after == StreamState::Stalled
            || plan.cause == Some(Cause::EndOfStream)
        {
            self.asrc_dirty = true;
        }
        if self.r < w {
            self.r = w;
            self.phi = 0.0;
        }
        self.skip_ring_to(w);
        self.gaps.prune(self.r, h, self.t, self.plc.fade_len());
    }

    /// Renders one block of `out.len()` frames (SPEC §5.5 steps 1-8 for
    /// this slot). See the module docs. `live_generation` loads the slot's
    /// live `state_gen` generation; the drain filter calls it at most once
    /// per foreign `Reset`.
    pub fn render(
        &mut self,
        ctx: &BlockCtx<'_>,
        stream: &StreamShared,
        clock: &ClockShared,
        live_generation: &dyn Fn() -> u32,
        scratch: &mut RenderScratch,
        out: &mut [Frame],
    ) -> BlockReport {
        let f = self.plc.fade_len();
        let state = self.plc.state();
        let mut report = BlockReport {
            before: state,
            after: state,
            cause: None,
            rebind: None,
            w: 0,
            r: self.r,
            phi: self.phi,
            rho: 0.0,
            h: 0,
            fade_len: f,
            render_frames: 0,
            refill_history: false,
            skip: 0.0,
            zero_from: None,
            fault: false,
            asrc_reset: None,
            draining: false,
            zeros_past_w: false,
        };
        let b_len = out.len();
        let Ok(b) = u32::try_from(b_len) else {
            self.oversized(out, scratch);
            report.fault = true;
            return report;
        };
        if b_len > self.max_block || b_len > scratch.max_block() {
            self.oversized(out, scratch);
            report.fault = true;
            return report;
        }

        // 1-2. Snapshot, then drain.
        let w = stream.load_write_index();
        self.drain(live_generation);
        if !self.synced {
            // Parked or waiting for Reset{g}: silent, the ring skipped to
            // the snapshot (never past a held Reset).
            self.skip_ring_to(self.drain_limit(w));
            out.fill([0.0; 2]);
            if let Some(l) = scratch.levels.get_mut(..b_len) {
                l.fill(0);
            }
            self.last_level = 0;
            self.t = self.t.saturating_add(u64::from(b));
            report.after = self.plc.state();
            report.w = w;
            report.draining = true;
            return report;
        }

        // 3. Binding at the block start.
        let fs_in = self.plc.fs_in();
        let h = lookahead_frames(fs_in, self.fs_out);
        let kernel = ctx
            .kernels
            .get(fs_in)
            .filter(|k| k.design().fs_out == self.fs_out);
        let (r0, phi0) = (self.r, self.phi);

        // 4. Target, fill, re-buffer predicate, ρ.
        let pre = self.clock.pre_block(
            clock,
            ctx.render,
            &PreBlockInput {
                t_ns: ctx.t_ns,
                y: ctx.y,
                state: self.plc.state(),
                generation: self.plc.generation(),
                fs_in,
                b,
                h,
                r: r0,
                phi: phi0,
                w,
            },
        );
        let w_low = self.plc.w_low(b, h);

        // 5. State checks.
        let plan = self.plc.block(&BlockInput {
            w,
            r: r0,
            phi: phi0,
            rho: pre.rho,
            b,
            target_frames: pre.target_frames.max(w_low),
            h,
            clocks_ready: pre.clocks_ready,
            rebuffer: pre.rebuffer || std::mem::take(&mut self.forced_rebuffer),
        });

        // 6. Discards, start-of-Streaming skip, ASRC position.
        if let Some(s) = plan.discard_to {
            self.r = s.to;
            self.phi = s.phi;
        }
        let mut skip = 0.0;
        if plan.cause == Some(Cause::Primed)
            && plan.zero_from.is_none()
            && let Some(fill) = pre.fill_frames
        {
            let moved = self.r.saturating_sub(r0) as f64 + (self.phi - phi0);
            let avail = w.saturating_sub(self.r);
            skip = prime_skip(fill - pre.target_frames as f64 - moved, avail, w_low);
            let s = self.phi + skip;
            let whole = s.floor();
            self.r = self.r.saturating_add(whole as u64);
            self.phi = clamp_phi(s - whole);
        }
        let renders = plan.render_frames > 0 || plan.refill_history;
        let mut ok = true;
        self.reset_to = None;
        self.zeros_past_w = false;
        if renders {
            ok = match kernel {
                Some(k) => self.place_asrc(k, plan.refill_history, fs_in),
                None => false,
            };
        }

        // 7. PI update at the position the block renders from.
        self.clock.post_block(&PostBlockInput {
            after: plan.after,
            cause: plan.cause,
            rebuffered: plan.rebuffered,
            r: self.r,
            phi: self.phi,
            final_segment_pending: self.plc.final_segment_pending(),
        });

        // 8. Render.
        let (rr, rphi) = (self.r, self.phi);
        report.r = rr;
        report.phi = rphi;
        let n = (plan.render_frames as usize).min(b_len);
        if plan.refill_history || n == 0 {
            self.gaps.clear_latches();
        }
        if ok && n > 0 {
            ok = match kernel {
                Some(k) => self.process(k, &plan, w, h, n, scratch, out),
                None => false,
            };
        }
        if ok && n > 0 {
            self.apply_gains(&plan, (rr, rphi), h, n, scratch, out);
        }
        if !ok {
            if let Some(o) = out.get_mut(..n) {
                o.fill([0.0; 2]);
            }
            self.fault(&plan, rr, rphi, n, w);
        }
        if let Some(o) = out.get_mut(n..) {
            o.fill([0.0; 2]);
        }
        if let Some(l) = scratch.levels.get_mut(if ok { n } else { 0 }..b_len) {
            l.fill(0);
        }
        self.last_level = if ok && n == b_len && n > 0 {
            scratch.levels.get(n - 1).copied().unwrap_or(0)
        } else if b_len == 0 {
            self.last_level
        } else {
            0
        };

        if let Some(a) = plan.discard_after
            && self.r < a
        {
            self.r = a;
            self.phi = 0.0;
        }
        if plan.after != StreamState::Streaming {
            self.skip_ring_to(self.r.min(w));
        }
        if let Some(g) = plan.restart_request {
            stream.request_restart(g);
        }
        if plan.rebind.is_some()
            || plan.after == StreamState::Stalled
            || plan.cause == Some(Cause::EndOfStream)
        {
            self.asrc_dirty = true;
        }
        // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
        self.underrun = self.underrun.wrapping_add(u64::from(plan.underrun));
        self.rebuffers = self.rebuffers.wrapping_add(u64::from(plan.rebuffered));
        self.restarts = self.restarts.wrapping_add(u64::from(plan.restarted));
        self.t = self.t.saturating_add(u64::from(b));
        // A release parks once its zero frame was rendered, or once the
        // block ended silent or left Streaming (nothing audible to fade).
        if let Some(z) = self.release_zero
            && (z < self.t || plan.after != StreamState::Streaming || self.last_level == 0)
        {
            self.park();
        }

        report.after = self.plc.state();
        report.cause = plan.cause;
        report.rebind = plan.rebind;
        report.w = w;
        report.rho = plan.rho;
        report.h = h;
        report.render_frames = plan.render_frames;
        report.refill_history = plan.refill_history;
        report.skip = skip;
        report.zero_from = plan.zero_from;
        report.fault = !ok;
        report.asrc_reset = self.reset_to;
        report.zeros_past_w = self.zeros_past_w;
        report
    }

    /// Step 2: at most one queue's worth of events, so the drain is bounded
    /// even while ingest keeps pushing, through the session filter (module
    /// docs). Nothing is popped while a `Reset` is held.
    fn drain(&mut self, live_generation: &dyn Fn() -> u32) {
        if self.held.is_some() {
            return;
        }
        for _ in 0..SLOT_EVENT_CAPACITY {
            let Some(ev) = self.events.pop() else {
                break;
            };
            match ev {
                IngestEvent::Reset { generation, .. } => {
                    if self.expect == Some(generation) {
                        self.synced = true;
                        self.push(ev);
                    } else if live_generation() == generation {
                        // The gate has not reported Bind(generation) yet.
                        self.park();
                        self.held = Some(ev);
                        break;
                    }
                    // Otherwise a stale Reset: dropped.
                }
                _ if self.synced => self.push(ev),
                // Gap or EndOfStream before Reset{g}: dropped.
                _ => {}
            }
        }
    }

    /// Hands one event of the bound session to the core (a `Gap` to the
    /// gap list).
    fn push(&mut self, ev: IngestEvent) {
        if let Pushed::Gap { at, len } = self.plc.push_event(ev) {
            if self.gaps.len >= GAP_CAPACITY {
                let h = lookahead_frames(self.plc.fs_in(), self.fs_out);
                self.gaps.prune(self.r, h, self.t, self.plc.fade_len());
            }
            self.gaps.push(at, len);
        }
    }

    /// How far a silent filter block may skip the ring: the snapshot `w`,
    /// but never past a held `Reset`'s `at`.
    fn drain_limit(&self, w: u64) -> u64 {
        match self.held {
            Some(IngestEvent::Reset { at, .. }) => w.min(at),
            _ => w,
        }
    }

    /// Moves the ASRC to `(R, φ)` for this block (see the module docs) and
    /// the ring to `next_input()`. `false` if the ring cannot reach it.
    fn place_asrc(&mut self, kernel: &AsrcKernel, refill: bool, fs_in: u32) -> bool {
        let rates = (fs_in, self.fs_out);
        let mut need_reset = self.reset_pending(fs_in);
        if refill && !need_reset {
            if self.asrc.seek(self.r, self.phi).is_err() {
                // SeekBackward: a broken invariant. Fault (silent block,
                // counted); the next render resets.
                return false;
            }
            need_reset = self.asrc.next_input() < self.ring_pos;
        }
        if need_reset {
            let to = self.r.max(self.ring_pos);
            if to > self.r {
                self.phi = 0.0;
            }
            self.r = to;
            self.asrc.reset(kernel, to, self.phi);
            self.reset_to = Some(to);
            self.asrc_rates = Some(rates);
            self.asrc_dirty = false;
        }
        let ni = self.asrc.next_input();
        self.skip_ring_to(ni);
        self.ring_pos == ni
    }

    /// The next render resets the ASRC (before any seek is tried).
    fn reset_pending(&self, fs_in: u32) -> bool {
        self.asrc_dirty || self.asrc_rates != Some((fs_in, self.fs_out)) || !self.asrc.is_bound()
    }

    /// Pops this block's input and runs the ASRC into `out[..n]`.
    #[allow(clippy::too_many_arguments)]
    fn process(
        &mut self,
        kernel: &AsrcKernel,
        plan: &BlockPlan,
        w: u64,
        h: u32,
        n: usize,
        scratch: &mut RenderScratch,
        out: &mut [Frame],
    ) -> bool {
        let need = self.asrc.input_needed(n, plan.rho);
        let (limit, zero_from) = match plan.zero_from {
            None => {
                let limit = w.saturating_sub(self.ring_pos);
                // Defence only: `W_low` has a δ margin (SPEC §5.5.1), so no
                // plan in normal operation needs frames past the snapshot.
                // Should one need up to H more, read zeros there instead
                // of failing. A shortfall the ring cannot cover still
                // fails `process`.
                let short = (need as u64).saturating_sub(limit);
                if short > 0 && short <= u64::from(h) {
                    self.zeros_past_w = true;
                    (limit, Some(w))
                } else {
                    (limit, None)
                }
            }
            Some(at) => (at.saturating_sub(self.ring_pos), Some(at)),
        };
        let take = need.min(usize::try_from(limit).unwrap_or(usize::MAX));
        let Some(buf) = scratch.input.get_mut(..take) else {
            return false;
        };
        let got = self.frames.pop_frames(buf);
        self.ring_pos = self.ring_pos.saturating_add(got as u64);
        let (Some(input), Some(dst)) = (scratch.input.get(..got), out.get_mut(..n)) else {
            return false;
        };
        if self
            .asrc
            .process(kernel, plan.rho, input, zero_from, dst)
            .is_err()
        {
            return false;
        }
        (self.r, self.phi) = self.asrc.position();
        debug_assert_eq!(self.ring_pos, self.asrc.next_input());
        true
    }

    /// Gap envelopes for this block, then the gains on `out[..n]`.
    fn apply_gains(
        &mut self,
        plan: &BlockPlan,
        (r, phi): (u64, f64),
        h: u32,
        n: usize,
        scratch: &mut RenderScratch,
        out: &mut [Frame],
    ) {
        let f = plan.fade_len();
        let t0 = self.t;
        let b = out.len() as u64;
        self.gaps
            .plan_block((r, phi, plan.rho), h, t0, b, self.last_level, f);
        if self.fault_pending {
            self.fault_pending = false;
            self.fault_ramp = Some(t0);
        }
        if let Some(s) = self.fault_ramp
            && s.saturating_add(u64::from(f)) <= t0
        {
            self.fault_ramp = None;
        }
        let fault_ramp = self.fault_ramp;
        let release_zero = self.release_zero;
        let gaps = &self.gaps;
        let fl = f as f32;
        for (k, (o, l)) in out
            .iter_mut()
            .zip(scratch.levels.iter_mut())
            .take(n)
            .enumerate()
        {
            let t = t0 + k as u64;
            let mut level = plan.level(k as u64).min(gaps.level(t, f));
            if let Some(s) = fault_ramp {
                let up = t.saturating_sub(s).saturating_add(1).min(u64::from(f)) as u32;
                level = level.min(up);
            }
            if let Some(z) = release_zero {
                level = level.min(z.saturating_sub(t).min(u64::from(f)) as u32);
            }
            *l = level;
            let g = level as f32 / fl;
            *o = [o[0] * g, o[1] * g];
        }
    }

    /// A render fault: silent block, count, `(R, φ)` to the plan's end
    /// position, ASRC reset before the next render.
    fn fault(&mut self, plan: &BlockPlan, r: u64, phi: f64, n: usize, w: u64) {
        // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
        self.render_faults = self.render_faults.wrapping_add(1);
        if n > 0 {
            let end = phi + plan.rho * n as f64;
            let whole = end.floor();
            self.r = r.saturating_add(whole as u64);
            self.phi = clamp_phi(end - whole);
        }
        self.asrc_dirty = true;
        self.fault_pending = true;
        self.fault_ramp = None;
        self.gaps.clear_latches();
        self.skip_ring_to(self.r.min(w));
    }

    /// A block over `max_block`: silent, counted, nothing else changes.
    fn oversized(&mut self, out: &mut [Frame], scratch: &mut RenderScratch) {
        out.fill([0.0; 2]);
        scratch.levels.fill(0);
        // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
        self.render_faults = self.render_faults.wrapping_add(1);
        self.last_level = 0;
        self.gaps.clear_latches();
        self.fault_pending = true;
        self.fault_ramp = None;
    }

    /// Skips the ring forward to absolute index `to` (as far as it holds).
    fn skip_ring_to(&mut self, to: u64) {
        if to > self.ring_pos {
            let want = usize::try_from(to - self.ring_pos).unwrap_or(usize::MAX);
            let got = self.frames.skip(want);
            self.ring_pos = self.ring_pos.saturating_add(got as u64);
        }
    }
}

/// `φ` forced into `[0, 1)`.
fn clamp_phi(phi: f64) -> f64 {
    if phi >= 1.0 {
        1.0 - f64::EPSILON / 2.0
    } else if phi >= 0.0 {
        phi
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    //! White-box tests: the gap envelope against the interpolation windows
    //! under `ρ` steps, and a forced `SeekBackward`.

    use super::*;
    use crate::clock::DllSnapshot;
    use crate::ringbuf::{SLOT_RING_FRAMES, event_queue, frame_ring};
    use lanmixer_testkit::no_alloc::assert_no_alloc;

    const F: u32 = 96;

    /// Simulates the envelope of one gap over consecutive blocks of `b`
    /// frames, with the read position advancing as the ASRC advances it
    /// and `ρ` stepping by `step` (relative) from block `step_block` on.
    /// Checks every output frame against its window
    /// `[floor(P) − H + 1, floor(P) + H]`.
    fn sim(h: u32, rho_nom: f64, b: u64, at: u64, len: u32, step_block: u64, step: f64) {
        let mut list = GapList::new();
        list.push(at, len);
        let (mut r, mut phi) = (at.saturating_sub(4000), 0.37);
        let mut t = 0u64;
        let mut prev = F;
        let mut seen_gap = false;
        let mut faded_in = false;
        let h64 = u64::from(h);
        for blk in 0..(12_000 / b) {
            let rho = if blk >= step_block {
                rho_nom * (1.0 + step)
            } else {
                rho_nom
            };
            list.plan_block((r, phi, rho), h, t, b, prev, F);
            for k in 0..b {
                let fl = r + (phi + rho * k as f64).floor() as u64;
                let (lo, hi) = ((fl + 1).saturating_sub(h64), fl + h64);
                let hit = lo < at + u64::from(len) && hi >= at;
                let lvl = list.level(t + k, F);
                assert!(
                    lvl.abs_diff(prev) <= 1,
                    "step at t {} (H {h}, ρ {rho_nom}, B {b}, len {len}, step {step} at block {step_block})",
                    t + k
                );
                if hit {
                    assert_eq!(lvl, 0, "window holds the gap at t {}", t + k);
                    seen_gap = true;
                } else if seen_gap && !faded_in {
                    // The first clean frame after the gap starts the fade-in.
                    assert_eq!(lvl, 1, "fade-in start at t {}", t + k);
                    faded_in = true;
                }
                prev = lvl;
            }
            let end = phi + rho * b as f64;
            r += end.floor() as u64;
            phi = end - end.floor();
            t += b;
        }
        assert!(seen_gap && faded_in);
        assert_eq!(prev, F);
        assert_eq!(list.len, 0, "pruned");
    }

    #[test]
    fn gap_fades_align_with_the_windows_under_rho_steps() {
        for (h, rho_nom) in [(32, 1.0), (35, 48_000.0 / 44_100.0), (64, 2.0)] {
            for b in [48u64, 480] {
                for len in [1u32, 48, 300] {
                    // A step at every block boundary from well before the
                    // fade to after the gap.
                    let first = 3000 / b;
                    for sb in first..=first + 1500 / b + 2 {
                        for step in [2000e-6, -2000e-6] {
                            sim(h, rho_nom, b, 10_000, len, sb, step);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn late_gap_fades_from_the_current_level() {
        // Seen with a window already on it: level 0 at once when the output
        // is silent, else a 1/F ramp down from the current level.
        let mut list = GapList::new();
        list.push(1000, 10);
        list.plan_block((990, 0.0, 1.0), 32, 0, 48, 0, F);
        assert_eq!(list.level(0, F), 0);
        let mut list = GapList::new();
        list.push(1000, 10);
        list.plan_block((990, 0.0, 1.0), 32, 500, 48, 40, F);
        assert_eq!(list.level(500, F), 40);
        assert_eq!(list.level(539, F), 1);
        assert_eq!(list.level(540, F), 0);
    }

    #[test]
    fn gap_list_drops_when_full_and_prunes_behind_r() {
        let mut list = GapList::new();
        for i in 0..(GAP_CAPACITY as u64 + 3) {
            list.push(100 + i * 10, 2);
        }
        assert_eq!((list.len, list.dropped), (GAP_CAPACITY, 3));
        // Every window behind R: pruned.
        list.prune(100_000, 32, 0, F);
        assert_eq!(list.len, 0);
        list.push(5, 0);
        assert_eq!(list.len, 0, "empty gaps are ignored");
    }

    /// A renderer on a hand-fed ring with an exact arrival line, B = 480.
    struct Hand {
        fp: crate::ringbuf::FrameProducer,
        ep: crate::ringbuf::EventProducer<IngestEvent>,
        stream: StreamShared,
        shared: ClockShared,
        ren: SlotRenderer,
        dll: RenderDll,
        kernels: KernelSet,
        scratch: RenderScratch,
        w: u64,
        y: u64,
        out: Vec<Frame>,
    }

    impl Hand {
        fn new() -> Self {
            let (fp, fc) = frame_ring(SLOT_RING_FRAMES);
            let (ep, ec) = event_queue(SLOT_EVENT_CAPACITY);
            let shared = ClockShared::new();
            shared.publish_burst(1_000_000, 1_000_000);
            Self {
                fp,
                ep,
                stream: StreamShared::new(),
                shared,
                ren: {
                    let mut ren = SlotRenderer::new(fc, ec, 48_000, 480, None);
                    ren.bind(1);
                    ren
                },
                dll: RenderDll::new(48_000),
                kernels: KernelSet::with_rates(48_000, &[48_000]),
                scratch: RenderScratch::new(480),
                w: 0,
                y: 0,
                out: vec![[0.0; 2]; 480],
            }
        }

        fn block(&mut self, push: u64) -> BlockReport {
            let line = (self.w + push) as f64;
            self.block_line(push, 0, Some((line, 48_000.0)))
        }

        /// Pushes `push` frames, publishes `W` = frames pushed + `lie`
        /// and, if given, an arrival line `(p at the block time, rate)`,
        /// then renders one block.
        fn block_line(&mut self, push: u64, lie: i64, line: Option<(f64, f64)>) -> BlockReport {
            assert!(self.fp.push_with(push as usize, |_| [0.5, 0.5]));
            self.w += push;
            let t = self.y * 1_000_000 / 48;
            self.stream.write_index.store(
                self.w.saturating_add_signed(lie),
                std::sync::atomic::Ordering::Release,
            );
            if let Some((p, r)) = line {
                self.shared.publish_dll(&DllSnapshot {
                    has_point: true,
                    p,
                    r,
                    t_p_ns: t,
                    sigma_r: 0.0,
                });
            }
            self.dll.on_block(t, self.y);
            let ctx = BlockCtx {
                t_ns: t,
                y: self.y,
                render: &self.dll,
                kernels: &self.kernels,
            };
            let (ren, stream, shared, scratch, out) = (
                &mut self.ren,
                &self.stream,
                &self.shared,
                &mut self.scratch,
                &mut self.out,
            );
            let rep = assert_no_alloc(|| ren.render(&ctx, stream, shared, &|| 1, scratch, out));
            self.y += 480;
            rep
        }
    }

    #[test]
    fn render_faults_wrap_at_u64_max() {
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        for _ in 0..20 {
            h.block(480);
        }
        // Site 1: an ASRC fault, as in the forced-seek test.
        assert_no_alloc(|| h.ren.on_device_open(48_000));
        h.ren.asrc_dirty = false;
        let ahead = h.ren.r + 1_000_000;
        h.ren.asrc.seek(ahead, 0.0).unwrap();
        h.ren.render_faults = u64::MAX;
        let rep = h.block(480);
        assert!(rep.fault);
        assert_eq!(h.ren.telemetry().render_faults, 0);
        // Site 2: a block longer than `max_block`.
        h.ren.render_faults = u64::MAX;
        let mut big = vec![[0.0; 2]; 481];
        let ctx = BlockCtx {
            t_ns: h.y * 1_000_000 / 48,
            y: h.y,
            render: &h.dll,
            kernels: &h.kernels,
        };
        let rep = h
            .ren
            .render(&ctx, &h.stream, &h.shared, &|| 1, &mut h.scratch, &mut big);
        assert!(rep.fault);
        assert_eq!(h.ren.telemetry().render_faults, 0);
    }

    #[test]
    fn gap_list_dropped_wraps_at_u64_max() {
        let mut list = GapList::new();
        for i in 0..GAP_CAPACITY as u64 {
            list.push(100 + i * 10, 2);
        }
        list.dropped = u64::MAX;
        list.push(10_000, 2);
        assert_eq!(list.dropped, 0);
    }

    #[test]
    fn pending_overflow_sum_wraps() {
        let mut h = Hand::new();
        for i in 0..=SLOT_EVENT_CAPACITY as u64 {
            h.ren
                .plc
                .push_event(IngestEvent::EndOfStream { at: 1_000_000 + i });
        }
        assert_eq!(h.ren.plc.dropped_events(), 1);
        h.ren.gaps.dropped = u64::MAX;
        assert_eq!(h.ren.telemetry().pending_overflow, 0);
    }

    #[test]
    fn forced_seek_backward_is_a_silent_counted_fault_then_a_reset() {
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        for _ in 0..20 {
            h.block(480);
        }
        assert_eq!(h.ren.plc().state(), StreamState::Streaming);
        // Re-prime (reopen), then break the invariant: the ASRC is ahead of
        // R and not marked for reset, so the Priming exit's seek fails.
        assert_no_alloc(|| h.ren.on_device_open(48_000));
        h.ren.asrc_dirty = false;
        let ahead = h.ren.r + 1_000_000;
        h.ren.asrc.seek(ahead, 0.0).unwrap();
        let rep = h.block(480);
        assert_eq!(rep.cause, Some(Cause::Primed));
        assert!(rep.fault);
        assert!(h.out.iter().all(|f| *f == [0.0, 0.0]));
        assert!(h.scratch.levels().iter().all(|&l| l == 0));
        assert_eq!(h.ren.telemetry().render_faults, 1);
        // The fault skips the ring only to R, not to W: the backlog above R
        // stays in the ring.
        let after = h.ren.position().0;
        assert_eq!(h.ren.ring_pos, after.min(h.w));
        assert!(h.ren.ring_pos < h.w);
        // The next block resets the ASRC at the current position and fades
        // in from silence.
        let rep = h.block(480);
        assert!(!rep.fault);
        assert_eq!(rep.r, after, "no raise to W");
        assert_eq!(rep.asrc_reset, Some(rep.r));
        assert_eq!(h.scratch.levels()[0], 1);
        assert_eq!(h.scratch.levels()[95], 96);
        assert!(h.out[200][0] > 0.4);
        assert_eq!(h.ren.read_index(), h.ren.asrc().next_input());
        assert_eq!(h.ren.telemetry().render_faults, 1);
    }

    /// Tolerance of the fade audio check in `watermark_cycles`. Worst
    /// deviation measured: 1.2e-7 (f32 rounding); the tolerance is under ten
    /// times that.
    const WATERMARK_AUDIO_TOL: f32 = 1.0e-6;

    /// Streams with a sender `eps` fast (so the loop settles at `δ ≈ eps`),
    /// then repeats `cycles` times: a few steady blocks, one block that
    /// leaves exactly `W − R = W_low` (611) for the next, a two-block
    /// stall (the second block is the watermark fade; with `missing > 0`
    /// the ring lacks `missing` frames below the ring's end in that block,
    /// and with `w_lag > 0` the published `W` trails the frames already in
    /// the ring by `w_lag`, as a snapshot taken between ingest's ring write
    /// and its `W` store sees), and a late burst that resumes.
    /// The read phase differs from cycle to cycle. Returns each fade block.
    fn watermark_cycles(eps: f64, cycles: usize, w_lag: u64, missing: usize) -> Vec<BlockReport> {
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        let rate = 48_000.0 * (1.0 + eps);
        let mut line = 0.0f64;
        let steady = |h: &mut Hand, line: &mut f64| {
            *line += 480.0 * (1.0 + eps);
            let push = (line.floor() as u64).saturating_sub(h.w);
            h.block_line(push, 0, Some((*line, rate)))
        };
        for _ in 0..300 {
            steady(&mut h, &mut line);
        }
        let mut fades = Vec::new();
        for _ in 0..cycles {
            for _ in 0..6 {
                steady(&mut h, &mut line);
            }
            assert_eq!(h.ren.plc().state(), StreamState::Streaming);
            let (r, phi) = h.ren.position();
            let rho = 1.0 + h.ren.clock().delta();
            let w_low = h.ren.plc().w_low(480, 32);
            assert_eq!(w_low, 611);
            let want = r + (phi + rho * 480.0).floor() as u64 + w_low;
            assert!(want >= h.w);
            line += 480.0 * (1.0 + eps);
            let rep = h.block_line(want - h.w, 0, Some((line, rate)));
            assert!(!rep.fault);
            assert_eq!(h.w - h.ren.position().0, w_low);
            // Stall: the arrival DLL extrapolates. The first block still
            // passes the watermark; the second fades.
            let rep1 = h.block_line(0, 0, None);
            assert!(!rep1.fault && rep1.render_frames == 480, "{rep1:?}");
            assert_eq!(h.scratch.levels()[479], 96);
            if missing > 0 {
                // The ring loses the last `missing` frames below W (taken
                // from the consumer side, so the content shifts; it is DC).
                assert_eq!(h.ren.frames.skip(missing), missing);
            }
            let rep2 = h.block_line(0, -(w_lag as i64), None);
            if !rep2.fault {
                for (k, &l) in h.scratch.levels().iter().take(97).enumerate() {
                    assert_eq!(l, 96u32.saturating_sub(k as u32), "fade frame {k}");
                }
                // The audio: DC 0.5 through the fade's levels and the
                // kernel row, with the taps at or after the published W
                // left out (the defence branch reads zeros from W on). The
                // window of frame k starts at input index
                // `r + floor(phi + rho k) + 1 - H` and has `2H` taps.
                let kernel = h.kernels.get(48_000).expect("kernel");
                let taps = 2 * rep2.h as usize;
                for k in 0..rep2.render_frames as usize {
                    let p = rep2.phi + rep2.rho * k as f64;
                    let fl = p.floor();
                    let ql = (p - fl) * crate::asrc::PHASES as f64;
                    let q0 = (ql as usize).min(crate::asrc::PHASES - 1);
                    let a = (ql - q0 as f64) as f32;
                    let first = (rep2.r + fl as u64 + 1).saturating_sub(u64::from(rep2.h));
                    let m = (rep2.w.saturating_sub(first) as usize).min(taps);
                    let r0 = kernel.row(q0).expect("row");
                    let r1 = kernel.row(q0 + 1).expect("row");
                    let gain: f64 = (0..m).map(|j| f64::from(r0[j] + a * (r1[j] - r0[j]))).sum();
                    let want = (0.5 * f64::from(h.scratch.levels()[k]) / 96.0 * gain) as f32;
                    for (c, &got) in h.out[k].iter().enumerate() {
                        assert!(
                            (got - want).abs() <= WATERMARK_AUDIO_TOL,
                            "fade frame {k} ch {c}: {got} vs {want}"
                        );
                    }
                }
            } else {
                // A fault is silent: no audio, no levels.
                assert!(h.out.iter().all(|f| *f == [0.0, 0.0]));
                assert!(h.scratch.levels().iter().all(|&l| l == 0));
            }
            fades.push(rep2);
            // The sender kept time: a late burst covers the debt.
            line += 2.0 * 480.0 * (1.0 + eps);
            if missing > 0 {
                // Give the ring its frame count back (W unchanged).
                assert!(h.fp.push_with(missing, |_| [0.5, 0.5]));
            }
            steady(&mut h, &mut line);
            for _ in 0..3 {
                if h.ren.plc().state() == StreamState::Streaming {
                    break;
                }
                steady(&mut h, &mut line);
            }
        }
        fades
    }

    #[test]
    fn watermark_fade_with_positive_trim_stays_within_w() {
        // Gate 2 B1 regression, now with the SPEC §5.5.1 δ margin: the fade
        // after a block that left exactly W_low reads nothing past W at any
        // trim, so neither the fault nor the zeros-past-W defence is taken.
        // (Without a margin about 5 % (+100 ppm) and 23 % (+400 ppm) of
        // phases needed a frame or two past W.) The loop is driven to its
        // 2000 ppm clamp too.
        for (eps, cycles) in [
            (2500e-6, 30),
            (400e-6, 60),
            (100e-6, 60),
            (0.0, 15),
            (-400e-6, 15),
        ] {
            for (i, rep) in watermark_cycles(eps, cycles, 0, 0).iter().enumerate() {
                assert!(!rep.fault, "eps {eps:e} cycle {i}: {rep:?}");
                assert!(!rep.zeros_past_w, "eps {eps:e} cycle {i}: {rep:?}");
                assert_eq!(rep.cause, Some(Cause::LowWatermark));
                assert_eq!(rep.render_frames, 96);
            }
        }
    }

    #[test]
    fn a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting() {
        // The defence: a snapshot that trails the ring by more than the
        // margin's slack leaves the fade a few frames short. The block reads
        // zeros from W on, renders the full fade and does not fault.
        for w_lag in [12, 30] {
            let fades = watermark_cycles(400e-6, 30, w_lag, 0);
            assert!(fades.iter().all(|r| !r.fault), "{fades:?}");
            assert_eq!(fades.iter().filter(|r| r.zeros_past_w).count(), 30);
        }
    }

    #[test]
    fn a_ring_short_of_w_still_faults() {
        // W is honest; the ring lacks frames below it: a fault, never read
        // as zeros.
        let fades = watermark_cycles(400e-6, 30, 0, 8);
        assert!(fades.iter().all(|r| r.fault), "{fades:?}");
    }

    #[test]
    fn a_ring_short_of_a_lagging_w_still_faults() {
        // The published W trails the ring by 12 and the ring lacks 20
        // frames: it is 8 short of the published W, while the fade alone
        // would take the zeros-past-W defence (`zeros_past_w` is set: the
        // branch is taken, but the zeros do not cover the shortfall). The
        // block faults, silent (the fault path forces silence; the audio
        // check of `watermark_cycles` runs only without a fault).
        let fades = watermark_cycles(400e-6, 30, 12, 20);
        assert_eq!(fades.len(), 30);
        for (i, rep) in fades.iter().enumerate() {
            assert!(rep.fault, "cycle {i}: {rep:?}");
            assert!(rep.zeros_past_w, "cycle {i}: {rep:?}");
        }
    }

    #[test]
    fn gap_latched_before_a_rebuffer_is_relatched_at_the_reprime() {
        // Gate 2 N1: a gap fade latched in the block that starts a
        // re-buffer fade. Priming keeps R while output time runs on, so
        // that latch is stale at the re-prime; the entry drops it and the
        // gap is latched again from the new trajectory.
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        for _ in 0..300 {
            h.block(480);
        }
        assert!(h.ren.clock().locked_once());
        // Next block j: a 48-frame gap 420 frames after R_j (first window
        // on it about 388 frames in: latched in block j), and a burst rise
        // that re-buffers in block j.
        let (rj, _) = h.ren.position();
        let pre = (rj + 420).checked_sub(h.w).unwrap();
        assert!(h.fp.push_with(pre as usize, |_| [0.5, 0.5]));
        h.w += pre;
        let g = h.w;
        assert!(h.ep.push(IngestEvent::Gap { at: g, len: 48 }));
        assert!(h.fp.push_zeros(48));
        h.w += 48;
        h.shared.publish_burst(10_000_000, 1_000_000);
        // c11f29: the clock no longer requests a Streaming re-buffer on a
        // rise; the PLC path is driven through the test hook.
        h.ren.request_rebuffer();
        let rep = h.block(480 - pre - 48);
        assert_eq!(rep.cause, Some(Cause::Rebuffer));
        assert_eq!(rep.r, rj);
        let (r_kept, _) = h.ren.position();
        // Fill exactly to the new target: the Priming exit takes no skip
        // and the re-prime starts at the kept R, before the gap.
        let mut rep = h.block(0);
        for _ in 0..10 {
            if rep.cause == Some(Cause::Primed) {
                break;
            }
            let target = h.ren.clock().target_frames().max(611);
            let push = (r_kept + target).saturating_sub(h.w);
            rep = h.block(push);
        }
        assert_eq!(rep.cause, Some(Cause::Primed));
        assert_eq!((rep.r, rep.skip), (r_kept, 0.0), "{rep:?}");
        // The gap's first window comes 324 − 32 frames into the block: a
        // full fade-in first, then the gap's fade-out ending one frame
        // before it.
        let l = h.scratch.levels();
        for (k, &v) in l.iter().take(96).enumerate() {
            assert_eq!(v, k as u32 + 1, "fade-in frame {k}");
        }
        let first = (0..480)
            .find(|&k| rep.r + (rep.phi + rep.rho * k as f64).floor() as u64 + 32 >= g)
            .unwrap();
        assert_eq!(l[first - 1], 0);
        assert_eq!(l[first - 2], 1);
        assert_eq!(l[first - 97], 96);
        assert_eq!(h.ren.telemetry().render_faults, 0);
    }

    #[test]
    fn gap_latched_in_the_fade_block_is_dropped_by_a_direct_reprime() {
        // Gate 2 N1, c8af7c item 2: as the test above, but the block right
        // after the re-buffer fade already has the fill at the new target,
        // so it is itself `Primed`. The stale latch is dropped by
        // `refill_history`, not by a silent (`n == 0`) block.
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        for _ in 0..300 {
            h.block(480);
        }
        assert!(h.ren.clock().locked_once());
        // Next block j: a 48-frame gap 420 frames after R_j (first window
        // on it about 388 frames in: latched in block j), and a burst rise
        // that re-buffers in block j.
        let (rj, _) = h.ren.position();
        let pre = (rj + 420).checked_sub(h.w).unwrap();
        assert!(h.fp.push_with(pre as usize, |_| [0.5, 0.5]));
        h.w += pre;
        let g = h.w;
        assert!(h.ep.push(IngestEvent::Gap { at: g, len: 48 }));
        assert!(h.fp.push_zeros(48));
        h.w += 48;
        h.shared.publish_burst(10_000_000, 1_000_000);
        // c11f29: the clock no longer requests a Streaming re-buffer on a
        // rise; the PLC path is driven through the test hook.
        h.ren.request_rebuffer();
        let rep = h.block(480 - pre - 48);
        assert_eq!(rep.cause, Some(Cause::Rebuffer));
        assert_eq!(rep.r, rj);
        let (r_kept, _) = h.ren.position();
        // Fill to the new target in the first block after the fade: no
        // silent block in between, so the entry is the direct Priming
        // exit of the block itself (not the `n == 0` clearing).
        let target = h.ren.clock().target_frames().max(611);
        let push = (r_kept + target).saturating_sub(h.w);
        let rep = h.block(push);
        assert_eq!(rep.cause, Some(Cause::Primed), "{rep:?}");
        assert_eq!((rep.r, rep.skip), (r_kept, 0.0), "{rep:?}");
        // The gap's first window comes 324 − 32 frames into the block: a
        // full fade-in first, then the gap's fade-out ending one frame
        // before it.
        let l = h.scratch.levels();
        for (k, &v) in l.iter().take(96).enumerate() {
            assert_eq!(v, k as u32 + 1, "fade-in frame {k}");
        }
        let first = (0..480)
            .find(|&k| rep.r + (rep.phi + rep.rho * k as f64).floor() as u64 + 32 >= g)
            .unwrap();
        assert_eq!(l[first - 1], 0);
        assert_eq!(l[first - 2], 1);
        assert_eq!(l[first - 97], 96);
        assert_eq!(h.ren.telemetry().render_faults, 0);
    }

    #[test]
    fn stale_gap_and_eos_before_the_reset_never_reach_the_next_session() {
        // Gate 2 N1: bound to 2 but not synced, a stale Gap that ends just
        // below the next Reset.at (within H of it) and a stale EndOfStream
        // are drained. Were the Gap passed through, its envelope would
        // latch on the new session's first frames (level 0 for about H
        // frames); dropped, the session fades in from its first frame.
        let mut h = Hand::new();
        assert!(h.ep.push(IngestEvent::Reset {
            at: 0,
            generation: 1,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        for _ in 0..300 {
            h.block(480);
        }
        assert_no_alloc(|| h.ren.bind(2));
        assert!(h.fp.push_zeros(16));
        assert!(h.ep.push(IngestEvent::Gap { at: h.w, len: 16 }));
        h.w += 16;
        assert!(h.ep.push(IngestEvent::EndOfStream { at: h.w }));
        let rep = h.block(0);
        assert!(rep.draining);
        assert_eq!(h.ren.gaps.len, 0, "stale Gap dropped");
        assert_eq!(h.ren.plc().pending_events(), 0, "stale EndOfStream dropped");
        let at = h.w;
        assert!(h.ep.push(IngestEvent::Reset {
            at,
            generation: 2,
            fs_in: 48_000,
            channels: 2,
            epoch: 0,
        }));
        let mut rep = h.block(0);
        assert!(
            rep.rebind
                .is_some_and(|r| r.generation == 2 && r.new_session)
        );
        let w_low = crate::plc::w_low_frames(48_000, 48_000, 480, 32);
        for _ in 0..20 {
            if rep.cause == Some(Cause::Primed) {
                break;
            }
            let target = h.ren.clock().target_frames().max(w_low);
            let push = (at + target).saturating_sub(h.w);
            rep = h.block(push);
        }
        assert_eq!(rep.cause, Some(Cause::Primed));
        assert_eq!((rep.r, rep.skip), (at, 0.0), "{rep:?}");
        for (k, &l) in h.scratch.levels().iter().take(96).enumerate() {
            assert_eq!(l, k as u32 + 1, "fade-in frame {k}");
        }
        assert_eq!(h.ren.telemetry().render_faults, 0);
    }

    #[test]
    fn inline_state_sizes() {
        // Per-slot state outside the heap buffers (Gate 2 N6): the gap
        // list and PlcCore's pending array dominate.
        let gaps = core::mem::size_of::<GapList>();
        let plc = core::mem::size_of::<PlcCore>();
        let ren = core::mem::size_of::<SlotRenderer>();
        eprintln!("GapList {gaps} B, PlcCore {plc} B, SlotRenderer {ren} B");
        assert_eq!(core::mem::size_of::<GapRamp>() * GAP_CAPACITY + 16, gaps);
        assert!(ren < 24 * 1024);
    }

    #[test]
    fn input_capacity_covers_the_largest_window() {
        for n in [1usize, 48, 480, 1920, 7680] {
            let need = (MAX_RHO * (n - 1) as f64).floor() as usize + 2 * MAX_LOOKAHEAD as usize;
            assert!(input_capacity(n) > need);
        }
    }
}
