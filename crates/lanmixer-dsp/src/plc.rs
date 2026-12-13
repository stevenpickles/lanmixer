//! Packet loss concealment core (SPEC §5.5): the render-side stream-state
//! machine, the 2 ms fade envelope and the low watermark `W_low`.
//!
//! This module is pure decision logic. It moves no audio, touches no
//! atomics, never allocates and never panics. Each render block the slot
//! consumer ([`crate::render::SlotRenderer`], whose module docs hold the
//! full order and invariants):
//!
//! 1. snapshots the write index `W` (`StreamShared::load_write_index`),
//! 2. drains the event queue into [`PlcCore::push_event`] (42cc2c decision
//!    13: no peek; snapshot first, then drain), keeping each
//!    [`Pushed::Gap`] in its own gap list,
//! 3. calls `SlotClock::pre_block`, then [`PlcCore::block`] with the
//!    snapshot, its own read position `(R, φ)`, the ratio `ρ` from
//!    `pre_block`, the block size `B`, `max(target_frames, W_low)`, the
//!    ASRC look-ahead `H`, whether both clock DLLs are ready, and the
//!    re-buffer predicate (a24577),
//! 4. executes the returned [`BlockPlan`] in this order: `discard_to` (skip
//!    ring frames so `R = to`, set `φ`); on a [`Cause::Primed`] plan
//!    without `zero_from`, the start-of-Streaming skip ([`prime_skip`]);
//!    refill the ASRC history when `refill_history`; `SlotClock::post_block`
//!    with the position the block renders from and
//!    [`PlcCore::final_segment_pending`] read after the block; render `render_frames` ASRC output frames
//!    (inputs at or after `zero_from` read as zeros) multiplied by the
//!    minimum of [`BlockPlan::level`] and its gap envelopes over `F`,
//!    output `silent_frames` of silence, then `discard_after` (skip up to
//!    that index if `R` is below it, `φ = 0`),
//! 5. calls `StreamShared::request_restart` for `restart_request` and
//!    counts `underrun` / `rebuffered` / `restarted`. The clock loop's start and freeze
//!    rules key on `cause` and `after` (in `SlotClock::post_block`); a
//!    target change has no loop effect after the first lock (c11f29), and
//!    [`PlcCore::rebuffer_fade_latched`] is a probe for the PLC's own tests.
//!
//! On an output device (re)open the consumer calls
//! [`PlcCore::on_device_open`] before the first block on the new device
//! (SPEC §5.6.2): Streaming and Concealing re-prime with `R` kept.
//!
//! **Final segment after a re-buffer** (SPEC §5.3.4, §5.5.3). A re-buffer
//! keeps `R` inside a timeline that has not ended. While the core is in a
//! Priming entered by a re-buffer and an `EndOfStream{at}` or
//! same-generation `Reset{at}` with `at > R + φ` is at the front of the
//! pending list, the event is not applied in Priming and nothing past `R`
//! is discarded. In the first block whose snapshot has `W ≥ at` the core
//! enters Streaming with [`Cause::FinalSegment`]: a fade-in from `R`, then
//! the usual play-out to `at`. Until then the ordinary Priming exit
//! ([`Cause::Primed`]) may still be taken, and Streaming then plays through
//! to `at` as well. A foreign-generation `Reset`, or an event with
//! `at ≤ R + φ`, is handled as in any Priming. The exception ends when the
//! core leaves Priming or applies an event; an output device (re)open
//! ends it too.
//!
//! The canonical position mapping is [`out_frames_until`]: output frame `k`
//! of a block that starts at `(R, φ)` sits at input position `R + φ + ρ·k`,
//! and rendering `k` frames advances `R` by `floor(φ + ρ·k)`.
//!
//! **Fades** (SPEC §5.5, TH-14) use an integer level `0..=F`,
//! `F = round(fs_out × 0.002)`, gain `level / F`. The level is the minimum
//! of an up ramp (a fade-in, +1 per frame) and a down ramp (a fade-out
//! that reaches 0 at a fixed output frame), so consecutive gains never
//! differ by more than `1/F`. A started fade-out is latched in output
//! frames: a later change of `ρ` never re-times it. There is no instant
//! cut: an event that must end the audio "now" fades out from the current
//! level first. The state leaves Streaming at the frame where the level
//! reaches 0, so with `B < F` a fade spans several blocks.

use crate::ingest::{IngestEvent, gap_limit_frames};
use crate::ringbuf::SLOT_EVENT_CAPACITY;

/// Fade length `F = round(fs_out × 0.002)` output frames (SPEC §5.5):
/// 88, 96, 192 and 384 at 44.1, 48, 96 and 192 kHz.
#[must_use]
pub const fn fade_frames(fs_out: u32) -> u32 {
    ((fs_out as u64 * 2 + 500) / 1000) as u32
}

/// Largest trim `δ` the clock can apply, in ppm (the acquisition clamp,
/// SPEC §5.6.3). [`w_low_frames`] sizes its `δ` margin with it.
pub const W_LOW_DELTA_MAX_PPM: u32 = 2000;

/// Low watermark in input frames, SPEC §5.5.1 integer form:
/// `W_low = ceil(D) + M + H`, with
/// `D = (2·fs_out + 1000·B) × fs_in / (1000·fs_out)` (2 ms plus one render
/// block, in input frames at `ρ_nom`), the `δ` margin
/// `M = ceil(D × δ_max) + 1` (`δ_max` = [`W_LOW_DELTA_MAX_PPM`]), `B` the
/// render block in output frames and `H` the ASRC look-ahead in input
/// frames.
///
/// The margin makes the SPEC's full-fade guarantee hold at any trim the
/// clock can apply: a block that starts with exactly `W_low` available,
/// followed by an `F`-frame fade-out, reads at most
/// `floor(φ + ρ·(B + F − 1)) + H + 1 ≤ W_low` frames with
/// `ρ ≤ ρ_nom·(1 + δ_max)` and `φ < 1`, because `F − 1 < 2 ms` of output
/// frames.
///
/// The arithmetic is exact integer arithmetic, so an exact product never
/// rounds up by a frame (48 kHz → 44.1 kHz, `B` = 441, `H` = 35:
/// `D` = 576 exactly, `M` = 3, `W_low` = 614).
/// It is evaluated in `u128` so that no `u32` input can overflow; for every
/// supported rate and block size the intermediate values fit in `u64`. The
/// result saturates at `u64::MAX`; `fs_out = 0` is treated as 1.
#[must_use]
pub const fn w_low_frames(fs_in: u32, fs_out: u32, b: u32, h: u32) -> u64 {
    let fs_out = if fs_out == 0 { 1 } else { fs_out as u128 };
    let num = (2 * fs_out + 1000 * b as u128) * fs_in as u128;
    let den = 1000 * fs_out;
    let q = num.div_ceil(den);
    // M = ceil(D·δ_max) + 1, with δ_max = ppm / 10^6.
    let m = (num * W_LOW_DELTA_MAX_PPM as u128).div_ceil(den * 1_000_000) + 1;
    let q = q.saturating_add(m);
    let q = if q > u64::MAX as u128 {
        u64::MAX
    } else {
        q as u64
    };
    q.saturating_add(h as u64)
}

/// Largest `f64` below 1, the upper clamp for `φ`.
const PHI_MAX: f64 = 1.0 - f64::EPSILON / 2.0;

/// `φ` forced into `[0, 1)`: NaN and negatives become 0, values ≥ 1 (and
/// +∞) become the largest value below 1.
fn sanitize_phi(phi: f64) -> f64 {
    if phi >= 1.0 {
        PHI_MAX
    } else if phi >= 0.0 {
        phi
    } else {
        0.0
    }
}

/// Input frames consumed by `k` output frames from fraction `phi`.
fn consumed(phi: f64, rho: f64, k: u64) -> u64 {
    // `as` saturates (and maps NaN to 0), so this cannot panic.
    (phi + rho * k as f64).floor() as u64
}

/// The canonical position mapping (Gate 1 decision 3): the smallest output
/// frame count `k` with `r + floor(phi + rho·k) ≥ x`, that is the index
/// (relative to the block start at `(r, phi)`) of the first output frame
/// whose input position is at or after `x`.
///
/// Returns 0 when `x ≤ r`, and `u64::MAX` when `rho` is not finite and
/// positive (the position never advances). `phi` is clamped into `[0, 1)`.
/// Exact (it re-checks the defining predicate around the closed-form guess)
/// for every `k` below 2^53.
#[must_use]
pub fn out_frames_until(r: u64, phi: f64, rho: f64, x: u64) -> u64 {
    if x <= r {
        return 0;
    }
    if !(rho.is_finite() && rho > 0.0) {
        return u64::MAX;
    }
    let phi = sanitize_phi(phi);
    let d = x - r;
    // `consumed` is non-decreasing in k, so the guess only needs a short
    // fix-up in either direction for floating-point rounding.
    let mut k = ((d as f64 - phi) / rho).ceil() as u64;
    for _ in 0..8 {
        if k > 0 && consumed(phi, rho, k - 1) >= d {
            k -= 1;
        } else {
            break;
        }
    }
    for _ in 0..8 {
        if consumed(phi, rho, k) < d {
            k = k.saturating_add(1);
        } else {
            break;
        }
    }
    k
}

/// Frames to skip on Priming → Streaming (S4 note §8.6, "Start of
/// Streaming"): `max(0, min(fill − target_frames, avail − W_low))`, in
/// input frames. The integer part is discarded from the ring and the
/// fraction goes into `φ`, so the clock loop starts with zero error.
///
/// `fill_minus_target` is the fill at the common instant minus
/// `target_frames` (§5.6.2); a non-finite value skips nothing, as does
/// `avail ≤ w_low`.
#[must_use]
pub fn prime_skip(fill_minus_target: f64, avail: u64, w_low: u64) -> f64 {
    if !fill_minus_target.is_finite() || avail <= w_low {
        return 0.0;
    }
    let room = (avail - w_low) as f64;
    fill_minus_target.max(0.0).min(room)
}

/// Render-side stream state of an Active slot (SPEC §5.3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamState {
    /// Silence; waiting for `target_frames` and the clocks. `R` stays put,
    /// except that frames before the latest `Reset.at` are discarded.
    Priming,
    /// ASRC output with the fade envelope.
    Streaming,
    /// Silence after a low-watermark fade-out; `R` advances virtually by
    /// `ρ` per output frame ("debt").
    Concealing,
    /// Silence; everything available is discarded; a restart was requested.
    Stalled,
    /// Silence; frames up to the last `EndOfStream.at` are discarded. Also
    /// the state of a new core before its first `Reset`.
    Idle,
}

/// Why the state changed (the last change in a block).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Priming → Streaming: enough frames and both clocks ready. This is a
    /// Start of Streaming (SPEC §5.6.3): the consumer applies
    /// [`prime_skip`] and the start-of-Streaming loop rules. When the plan
    /// has `zero_from` set (a final segment is already pending, possible
    /// after a re-buffer), the fade-out was latched from the position before
    /// any skip, so the consumer applies no skip on such a plan.
    Primed,
    /// Priming → Streaming: the final segment after a re-buffer (SPEC
    /// §5.5.3). An `EndOfStream{at}` or same-generation `Reset{at}` with
    /// `at > R + φ` reached a Priming entered by a re-buffer, and the
    /// snapshot has `W ≥ at`. Streaming starts from `R` with a fade-in and
    /// plays out to `at`. This is **not** a Start of Streaming (§5.6.3):
    /// the consumer applies no [`prime_skip`], no mode change and no reset
    /// of loop state; the loop stays frozen
    /// ([`PlcCore::final_segment_pending`]) and `ρ` comes from the held
    /// `δ`. `target_frames` and `clocks_ready` are not required. Never in
    /// a plan with `rebind`. A segment short enough to end in its entry
    /// block reports the event's cause instead (the last change), with
    /// `before` Priming, `refill_history` and `render_frames > 0`; like
    /// this cause, that is never `Primed`, so no skip applies.
    FinalSegment,
    /// Concealing → Streaming: the debt was covered (§5.5.2 check 1).
    Resumed,
    /// Streaming → Concealing: the low watermark faded the output out.
    LowWatermark,
    /// Streaming or Concealing → Priming on the re-buffer input, `R` kept.
    ///
    /// Not reliable as the mark of a re-buffer: one applied in Concealing
    /// can exit Priming in the same block, and that plan has cause `Primed`
    /// (the last change). Use [`BlockPlan::rebuffered`].
    Rebuffer,
    /// An `EndOfStream` took effect: Idle.
    EndOfStream,
    /// A `Reset` took effect: Priming (rebound).
    Reset,
    /// Concealing → Stalled: the debt passed `G` (§5.5.2 check 4).
    DebtLimit,
}

/// A read-position jump: skip ring frames so that `R = to`, then use `phi`
/// as the fractional position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seek {
    /// New read index `R`.
    pub to: u64,
    /// New fractional position `φ`, in `[0, 1)`.
    pub phi: f64,
}

/// The stream binding loaded from a `Reset` (§5.5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rebind {
    /// Slot generation now bound.
    pub generation: u32,
    /// Stream sample rate, Hz.
    pub fs_in: u32,
    /// Stream channel count.
    pub channels: u8,
    /// Stream epoch.
    pub epoch: u8,
    /// The generation differs from the previously bound one (a new
    /// session): reset clock and ASRC state rather than re-seeding them.
    pub new_session: bool,
}

/// Result of [`PlcCore::push_event`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    /// Stored in the pending buffer.
    Queued,
    /// A `Gap`, passed through untouched: the core does not interpret gaps.
    /// The caller aligns the gap fades (6e253b). `at` is an absolute write
    /// index, so a gap below a later `discard_to` is simply stale.
    Gap {
        /// Write index of the first zero frame.
        at: u64,
        /// Number of zero frames.
        len: u32,
    },
    /// The pending buffer was full. An `EndOfStream` is dropped; a `Reset`
    /// replaces the newest pending event (never the front one), so the
    /// latest binding is never lost. Counted in
    /// [`PlcCore::dropped_events`].
    Overflow,
}

/// Inputs to one render block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockInput {
    /// Write index `W`, snapshot taken **before** draining the events.
    pub w: u64,
    /// The consumer's read index `R`.
    pub r: u64,
    /// The consumer's fractional position `φ` in `[0, 1)`.
    pub phi: f64,
    /// Ratio `ρ`, input frames per output frame. A non-finite or
    /// non-positive value is replaced by the nominal `fs_in / fs_out`.
    pub rho: f64,
    /// Block size `B` in output frames.
    pub b: u32,
    /// Priming target in input frames (§5.6.4).
    pub target_frames: u64,
    /// ASRC look-ahead `H` in input frames.
    pub h: u32,
    /// Both DLLs have a point (Priming exit condition).
    pub clocks_ready: bool,
    /// The re-buffer predicate (a24577): the target rose and the current
    /// fill would underrun.
    pub rebuffer: bool,
}

/// The fade envelope for one block: `level(t) = min(up(t), down(t))`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Envelope {
    f: u32,
    t0: u64,
    up_start: Option<u64>,
    zero_at: Option<u64>,
}

impl Envelope {
    fn level(&self, t: u64) -> u32 {
        let f = u64::from(self.f);
        let up = match self.up_start {
            None => 0,
            Some(s) => t.checked_sub(s).map_or(0, |d| d.saturating_add(1).min(f)),
        };
        let down = match self.zero_at {
            None => f,
            Some(z) => z.saturating_sub(t).min(f),
        };
        // Both are ≤ f ≤ u32::MAX.
        up.min(down) as u32
    }
}

/// What the consumer does in one render block. See the module docs for
/// the execution order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockPlan {
    /// State at the start of the block.
    pub before: StreamState,
    /// State at the end of the block.
    pub after: StreamState,
    /// Cause of the last state change in this block, if any.
    pub cause: Option<Cause>,
    /// Before rendering: discard ring frames up to `to` and set `φ`.
    pub discard_to: Option<Seek>,
    /// Refill the ASRC history from the `H` frames before the (new) read
    /// position, or zeros where they are gone. Set on every entry into
    /// Streaming.
    ///
    /// It can be set on a plan that does not end in Streaming, when
    /// Streaming is entered and left in the same block. There are two
    /// cases: a resume from Concealing (debt covered) with a
    /// foreign-generation `Reset`, or an end of timeline at or below the
    /// position at the front, whose fade from level 0 ends at once; and a
    /// final segment after a re-buffer short enough to end in its entry
    /// block (see [`Cause::FinalSegment`]). Consumers refill the history
    /// whenever the flag is set, whatever `after` is.
    pub refill_history: bool,
    /// ASRC output frames to render, first in the block.
    pub render_frames: u32,
    /// Silent output frames after them; `render_frames + silent_frames = B`.
    pub silent_frames: u32,
    /// While rendering, input frames at or after this index read as zeros
    /// (the final segment of a timeline, §5.5.1). When the fade cannot end
    /// exactly at `at` (a foreign-generation `Reset`, or an event seen with
    /// less than a fade's notice, including `at ≤ R`), it runs over the
    /// current level, so `R` can pass `at` by up to `F·ρ` frames: up to
    /// 2 ms of the next timeline's head is consumed as zeros. This is also
    /// set for the front event while an earlier watermark or re-buffer
    /// fade-out is latched: that fade keeps its timing, and `R` may pass
    /// `at` before it ends.
    pub zero_from: Option<u64>,
    /// After rendering: if `R` is below this index, discard up to it and
    /// set `φ = 0`. The ring may not hold all of it yet; the core repeats
    /// the discard in the next blocks.
    pub discard_after: Option<u64>,
    /// Entered Concealing (telemetry `underrun`, §5.12).
    pub underrun: bool,
    /// Returned to Priming on the re-buffer input (telemetry `rebuffers`).
    ///
    /// A re-buffer applied in Concealing returns to Priming and can leave
    /// it in the same block, so one plan can have `before` Concealing,
    /// `after` Streaming, `rebuffered` set and cause `Primed` (the last
    /// change), never [`Cause::Rebuffer`]. Consumers count the re-buffer
    /// and its re-prime on `rebuffered`, not on `cause` or on
    /// `before`/`after`.
    pub rebuffered: bool,
    /// A same-generation `Reset` took effect while the state was Streaming
    /// and that Streaming run played something (telemetry `restarts`,
    /// §5.12): the timeline ended under an audible stream. Set in the block
    /// whose fade-out applies the `Reset`, if the block started in
    /// Streaming or rendered frames, including a `Reset` with `at ≤ R` and
    /// the end of a final segment after a re-buffer. Never for a `Reset`
    /// applied in Priming, Concealing, Stalled or Idle, for one that ends a
    /// Streaming entered in the same block before any frame was rendered
    /// (a resume from Concealing with `at ≤ R + debt`: the silence is the
    /// `underrun` already counted), a foreign-generation `Reset` or an
    /// `EndOfStream`. `underrun`, `rebuffered` and `restarted` count the
    /// three exits from an audible stream and exclude each other per break.
    pub restarted: bool,
    /// Entered Stalled: store this generation in `restart_request`.
    pub restart_request: Option<u32>,
    /// A `Reset` was applied (the last one, if several). There is no
    /// Priming exit in the block that applies a rebind, so a plan with
    /// `rebind` never ends in Streaming and never has cause `Primed`.
    pub rebind: Option<Rebind>,
    /// The ratio used for this block; render with it. It is the input `ρ`
    /// clamped to `nominal × [0.5, 2]` (`nominal = fs_in / fs_out`), or the
    /// nominal ratio when the input is not finite and positive.
    pub rho: f64,
    env: Envelope,
}

impl BlockPlan {
    /// Fade length `F` (the gain denominator).
    #[must_use]
    pub fn fade_len(&self) -> u32 {
        self.env.f
    }

    /// Integer gain numerator `0..=F` for output frame `k` of the block
    /// (0 for silent frames and for `k ≥ B`).
    #[must_use]
    pub fn level(&self, k: u64) -> u32 {
        if k < u64::from(self.render_frames) {
            self.env.level(self.env.t0.saturating_add(k))
        } else {
            0
        }
    }

    /// Gain `level(k) / F` for output frame `k` of the block.
    #[must_use]
    pub fn gain(&self, k: u64) -> f32 {
        self.level(k) as f32 / self.env.f as f32
    }

    /// Writes [`Self::gain`] for frames `0..out.len()` of the block.
    pub fn gains(&self, out: &mut [f32]) {
        for (k, g) in (0u64..).zip(out.iter_mut()) {
            *g = self.gain(k);
        }
    }
}

/// The stream binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding {
    generation: u32,
    fs_in: u32,
}

/// What a latched fade-out leads to when it reaches 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// Low watermark: Concealing.
    Conceal,
    /// Re-buffer: Priming with `R` kept.
    Rebuffer,
    /// The front pending event (`EndOfStream` or `Reset`).
    Front,
}

/// Filler for unused pending-buffer cells (never read).
const EMPTY: IngestEvent = IngestEvent::Gap { at: 0, len: 0 };

/// The render-side concealment state machine of one slot (SPEC §5.3.4,
/// §5.5). Allocation-free; build it once per slot.
#[derive(Debug, Clone)]
pub struct PlcCore {
    fs_out: u32,
    f: u32,
    state: StreamState,
    bound: Option<Binding>,
    events: [IngestEvent; SLOT_EVENT_CAPACITY],
    head: usize,
    len: usize,
    dropped: u64,
    /// Output frames processed so far (the envelope's time base).
    t: u64,
    up_start: Option<u64>,
    zero_at: Option<u64>,
    /// Level of the last output frame.
    last_level: u32,
    fading_to: Option<Pending>,
    zero_from: Option<u64>,
    debt: f64,
    /// Discard floor: the latest `Reset.at` (Priming) or
    /// `EndOfStream.at` (Idle).
    floor: u64,
    /// In a Priming entered by a re-buffer (the final-segment exit of
    /// SPEC §5.5.3 applies). Cleared on every Priming exit, every applied
    /// event and on a device (re)open.
    rebuffered_priming: bool,
}

impl PlcCore {
    /// A core for output rate `fs_out`, Idle with nothing bound: it renders
    /// silence and consumes nothing until the first `Reset`.
    #[must_use]
    pub fn new(fs_out: u32) -> Self {
        Self {
            fs_out,
            f: fade_frames(fs_out).max(1),
            state: StreamState::Idle,
            bound: None,
            events: [EMPTY; SLOT_EVENT_CAPACITY],
            head: 0,
            len: 0,
            dropped: 0,
            t: 0,
            up_start: None,
            zero_at: None,
            last_level: 0,
            fading_to: None,
            zero_from: None,
            debt: 0.0,
            floor: 0,
            rebuffered_priming: false,
        }
    }

    /// Current stream state.
    #[must_use]
    pub fn state(&self) -> StreamState {
        self.state
    }

    /// Concealment debt in input frames (0 outside Concealing).
    #[must_use]
    pub fn debt(&self) -> f64 {
        self.debt
    }

    /// Bound generation, if a `Reset` was ever applied.
    #[must_use]
    pub fn generation(&self) -> Option<u32> {
        self.bound.map(|b| b.generation)
    }

    /// Bound input rate (`fs_out` before the first `Reset`).
    #[must_use]
    pub fn fs_in(&self) -> u32 {
        self.bound.map_or(self.fs_out, |b| b.fs_in)
    }

    /// Fade length `F` in output frames (at least 1).
    #[must_use]
    pub fn fade_len(&self) -> u32 {
        self.f
    }

    /// Gain numerator of the last output frame.
    #[must_use]
    pub fn level(&self) -> u32 {
        self.last_level
    }

    /// Events waiting in the pending buffer.
    #[must_use]
    pub fn pending_events(&self) -> usize {
        self.len
    }

    /// Events lost to a full pending buffer: the SPEC §5.12
    /// `pending_overflow` counter. The core stores no Gaps, so dropping a
    /// Gap on overflow is the consumer's rule (6e253b).
    #[must_use]
    pub fn dropped_events(&self) -> u64 {
        self.dropped
    }

    /// A known final segment is pending: an `EndOfStream` or a
    /// same-generation `Reset` is at the front of the pending list (SPEC
    /// §5.5.3). The clock loop is frozen in Streaming while this holds
    /// (§5.6.3); read it after [`Self::block`].
    #[must_use]
    pub fn final_segment_pending(&self) -> bool {
        !self.rebuffer_allowed()
    }

    /// A re-buffer fade-out is latched: the stream is still in Streaming
    /// but leaves it for Priming (`rebuffered`) when the fade reaches 0.
    /// With `B < F` this spans several blocks. Read it after
    /// [`Self::block`] and pass it to the clock (SPEC §5.6.3, "A rise that
    /// re-buffers").
    #[must_use]
    pub fn rebuffer_fade_latched(&self) -> bool {
        self.fading_to == Some(Pending::Rebuffer)
    }

    /// The output device was (re)opened at `fs_out` (SPEC §5.6.2, "Device
    /// (re)open"; provisional, Appendix B.1). `F` and the nominal ratio
    /// follow the new rate. A slot in Streaming or Concealing enters an
    /// ordinary Priming with `R` kept (no `discard_to` is issued), any debt
    /// and any latched fade dropped, and no `rebuffered` count. Priming,
    /// Stalled and Idle keep their state. Pending events are kept. Call it
    /// before the first block on the new device.
    ///
    /// The re-prime is not a Priming entered by a re-buffer, so the
    /// final-segment exit (§5.5.3) does not apply after a reopen: a pending
    /// `EndOfStream` or `Reset` discards as in any Priming. This also holds
    /// for a slot that was already in a re-buffered Priming, whose held
    /// tail is a stale backlog after the reopen.
    ///
    /// Invariant relied on here: in Streaming and Concealing the discard
    /// floor is at or below `R`. Every discard the core plans moves `R` to
    /// at least the floor (`discard_to`, or `discard_after` on leaving
    /// Streaming), so this holds as long as the consumer applies every
    /// `discard_to` it is given. The re-prime therefore keeps `R` without a
    /// `discard_to` of its own, and the next Priming exit starts from
    /// `max(R, floor) = R`. Story 6e253b may debug-assert it.
    pub fn on_device_open(&mut self, fs_out: u32) {
        self.fs_out = fs_out;
        self.f = fade_frames(fs_out).max(1);
        if matches!(self.state, StreamState::Streaming | StreamState::Concealing) {
            self.state = StreamState::Priming;
        }
        self.debt = 0.0;
        self.up_start = None;
        self.zero_at = None;
        self.fading_to = None;
        self.zero_from = None;
        self.last_level = 0;
        self.rebuffered_priming = false;
    }

    /// Parks the core (c2fa21 Gate 1 decision 2): Idle with nothing bound,
    /// the pending list cleared, every fade, latch and the debt dropped,
    /// the last level 0. The counters ([`Self::dropped_events`]), the
    /// output-frame time base, `F` and `fs_out` are kept, and so is the
    /// discard floor (the next `Reset` replaces it). The next `Reset` is a
    /// new session ([`Rebind::new_session`]) whatever its generation.
    ///
    /// The consumer parks on every session boundary (a bind, the end of a
    /// release, a gate `Off`), so nothing of a previous session's
    /// binding, pending events or envelope reaches the next one.
    pub fn park(&mut self) {
        self.state = StreamState::Idle;
        self.bound = None;
        self.head = 0;
        self.len = 0;
        self.up_start = None;
        self.zero_at = None;
        self.last_level = 0;
        self.fading_to = None;
        self.zero_from = None;
        self.debt = 0.0;
        self.rebuffered_priming = false;
    }

    /// `W_low` for block size `b` and look-ahead `h` at the bound rate.
    #[must_use]
    pub fn w_low(&self, b: u32, h: u32) -> u64 {
        w_low_frames(self.fs_in(), self.fs_out, b, h)
    }

    /// Takes one drained event. `Reset` and `EndOfStream` go into the
    /// fixed pending buffer (capacity [`SLOT_EVENT_CAPACITY`]); a `Gap` is
    /// returned untouched.
    pub fn push_event(&mut self, ev: IngestEvent) -> Pushed {
        if let IngestEvent::Gap { at, len } = ev {
            return Pushed::Gap { at, len };
        }
        if self.len < SLOT_EVENT_CAPACITY {
            let i = (self.head + self.len) % SLOT_EVENT_CAPACITY;
            if let Some(cell) = self.events.get_mut(i) {
                *cell = ev;
                self.len += 1;
            }
            return Pushed::Queued;
        }
        // Counters wrap (§5.12); a u64 cannot reach the wrap in practice.
        self.dropped = self.dropped.wrapping_add(1);
        if matches!(ev, IngestEvent::Reset { .. }) && self.len >= 2 {
            let i = (self.head + self.len - 1) % SLOT_EVENT_CAPACITY;
            if let Some(cell) = self.events.get_mut(i) {
                *cell = ev;
            }
        }
        Pushed::Overflow
    }

    fn front(&self) -> Option<IngestEvent> {
        if self.len == 0 {
            None
        } else {
            self.events.get(self.head).copied()
        }
    }

    fn pop_front(&mut self) -> Option<IngestEvent> {
        let ev = self.front()?;
        self.head = (self.head + 1) % SLOT_EVENT_CAPACITY;
        self.len -= 1;
        Some(ev)
    }

    fn is_bound(&self, generation: u32) -> bool {
        self.bound.is_some_and(|b| b.generation == generation)
    }

    /// `ρ` clamped to `nominal × [0.5, 2]`, or the nominal ratio
    /// `fs_in / fs_out` when it is not finite and positive (1 if the
    /// nominal ratio itself is unusable).
    fn rho(&self, rho: f64) -> f64 {
        let nominal = f64::from(self.fs_in()) / f64::from(self.fs_out);
        let nominal = if nominal.is_finite() && nominal > 0.0 {
            nominal
        } else {
            1.0
        };
        if rho.is_finite() && rho > 0.0 {
            rho.max(nominal * 0.5).min(nominal * 2.0)
        } else {
            nominal
        }
    }

    /// The re-buffer input applies only when no known end of timeline is
    /// pending: the front event is absent or a foreign-generation `Reset`.
    fn rebuffer_allowed(&self) -> bool {
        match self.front() {
            None => true,
            Some(IngestEvent::Reset { generation, .. }) => !self.is_bound(generation),
            Some(_) => false,
        }
    }

    /// Runs one render block. See [`BlockPlan`] and the module docs.
    pub fn block(&mut self, inp: &BlockInput) -> BlockPlan {
        let t0 = self.t;
        let b = inp.b;
        let mut plan = BlockPlan {
            before: self.state,
            after: self.state,
            cause: None,
            discard_to: None,
            refill_history: false,
            render_frames: 0,
            silent_frames: b,
            zero_from: None,
            discard_after: None,
            underrun: false,
            rebuffered: false,
            restarted: false,
            restart_request: None,
            rebind: None,
            rho: self.rho(inp.rho),
            env: Envelope {
                f: self.f,
                t0,
                up_start: None,
                zero_at: None,
            },
        };
        let mut r = inp.r;
        let mut phi = sanitize_phi(inp.phi);
        // Entered Streaming at frame 0 of this block.
        let mut entered = false;

        if self.state == StreamState::Concealing {
            self.conceal_checks(inp, &mut plan, &mut r, &mut phi, &mut entered);
        }
        if let Some(at) = self.held_final_segment(r) {
            // §5.5.3, final segment after a re-buffer: the event stays at
            // the front, and nothing past R is discarded.
            self.floor = self.floor.min(r);
            if inp.w >= at {
                self.enter_streaming(&mut plan, Cause::FinalSegment, &mut entered);
            } else {
                // The ordinary Priming exit may still come first.
                self.silent_exit(inp, &mut plan, &mut r, &mut phi, &mut entered);
            }
        } else if matches!(
            self.state,
            StreamState::Priming | StreamState::Stalled | StreamState::Idle
        ) {
            while let Some(ev) = self.pop_front() {
                self.apply_event(ev, &mut plan);
            }
            self.silent_exit(inp, &mut plan, &mut r, &mut phi, &mut entered);
        }

        // The binding may have changed; render with the current ratio.
        plan.rho = self.rho(inp.rho);
        if self.state == StreamState::Streaming {
            self.stream(inp, &mut plan, r, phi, entered);
        } else if self.state == StreamState::Concealing {
            self.debt += plan.rho * f64::from(b);
        }

        self.t = t0.saturating_add(u64::from(b));
        if self.state != StreamState::Streaming || plan.silent_frames > 0 {
            self.last_level = 0;
        } else if b > 0 {
            self.last_level = plan.level(u64::from(b) - 1);
        }
        plan.after = self.state;
        plan
    }

    /// §5.5.2 checks, in order, at the start of a Concealing block.
    fn conceal_checks(
        &mut self,
        inp: &BlockInput,
        plan: &mut BlockPlan,
        r: &mut u64,
        phi: &mut f64,
        entered: &mut bool,
    ) {
        let pos = *r as f64 + *phi + self.debt;
        let front = self.front();
        let final_segment = match front {
            Some(IngestEvent::EndOfStream { at }) => at as f64 > pos,
            Some(IngestEvent::Reset { at, generation, .. }) => {
                self.is_bound(generation) && at as f64 > pos
            }
            _ => false,
        };
        let avail = inp.w.saturating_sub(*r) as f64;
        let covered = avail - self.debt >= self.w_low(inp.b, inp.h) as f64;
        let rebuffer = inp.rebuffer && self.rebuffer_allowed();
        if final_segment || (covered && !rebuffer) {
            // 1. Debt covered: discard the debt and fade in.
            let s = *phi + self.debt;
            let whole = s.floor();
            let to = r.saturating_add(whole as u64);
            let frac = sanitize_phi(s - whole);
            plan.discard_to = Some(Seek { to, phi: frac });
            *r = to;
            *phi = frac;
            self.enter_streaming(plan, Cause::Resumed, entered);
        } else if rebuffer {
            // Re-buffer (no EOS or same-generation Reset pending): R kept.
            self.debt = 0.0;
            self.floor = self.floor.min(*r);
            self.state = StreamState::Priming;
            self.rebuffered_priming = true;
            plan.rebuffered = true;
            plan.cause = Some(Cause::Rebuffer);
        } else if let Some(ev) = front {
            // 2. EndOfStream with at ≤ R + φ + debt (a later one would be
            // a final segment), or 3. Reset.
            self.pop_front();
            self.apply_event(ev, plan);
        } else if self.debt > f64::from(gap_limit_frames(self.fs_in())) {
            // 4. Debt > G: Stalled, ask for a new timeline.
            self.debt = 0.0;
            self.state = StreamState::Stalled;
            plan.restart_request = self.generation();
            plan.cause = Some(Cause::DebtLimit);
        }
    }

    /// In a Priming entered by a re-buffer, the `at` of an `EndOfStream`
    /// or same-generation `Reset` at the front of the pending list with
    /// `at > R + φ` (§5.5.3, final segment after a re-buffer). With `at`
    /// and `R` integers and `φ < 1`, `at > R + φ` is `at > R`.
    ///
    /// Liveness: the event is held (not applied) while the snapshot has
    /// `W < at`, and so is everything queued behind it. This ends within
    /// one block only because ingest pushes an `EndOfStream` or `Reset`
    /// with `at` set to its write index at that point, which is at most
    /// the `W` it publishes at the end of the same datagram (`ingest.rs`,
    /// §5.4 steps 5, 7 and 8). Only a snapshot taken before that store can
    /// show `W < at` (SPEC §5.5.3). A producer that pushed `at` beyond its
    /// published `W` would hold the event, and the events behind it, until
    /// `W` reached `at`.
    fn held_final_segment(&self, r: u64) -> Option<u64> {
        if self.state != StreamState::Priming || !self.rebuffered_priming {
            return None;
        }
        let at = match self.front()? {
            IngestEvent::EndOfStream { at } => at,
            IngestEvent::Reset { at, generation, .. } if self.is_bound(generation) => at,
            _ => return None,
        };
        (at > r).then_some(at)
    }

    /// Applies an `EndOfStream` or `Reset` (§5.5.3): in a silent state, or
    /// at the end of a Front fade-out while still in Streaming.
    fn apply_event(&mut self, ev: IngestEvent, plan: &mut BlockPlan) {
        self.rebuffered_priming = false;
        match ev {
            IngestEvent::EndOfStream { at } => {
                self.floor = at;
                self.debt = 0.0;
                self.state = StreamState::Idle;
                plan.cause = Some(Cause::EndOfStream);
            }
            IngestEvent::Reset {
                at,
                generation,
                fs_in,
                channels,
                epoch,
            } => {
                plan.rebind = Some(Rebind {
                    generation,
                    fs_in,
                    channels,
                    epoch,
                    new_session: !self.is_bound(generation),
                });
                self.bound = Some(Binding { generation, fs_in });
                self.floor = at;
                self.debt = 0.0;
                self.state = StreamState::Priming;
                plan.cause = Some(Cause::Reset);
            }
            IngestEvent::Gap { .. } => {}
        }
    }

    /// Priming exit and the discards of the silent states. A discard moves
    /// `(r, phi)` to the new read position, so a Streaming entered here
    /// latches its fades from the position it renders from.
    fn silent_exit(
        &mut self,
        inp: &BlockInput,
        plan: &mut BlockPlan,
        r: &mut u64,
        phi: &mut f64,
        entered: &mut bool,
    ) {
        let r0 = *r;
        let to = match self.state {
            StreamState::Priming => {
                let start = r0.max(self.floor);
                let avail = inp.w.saturating_sub(start);
                // No Priming exit in the block that applies a rebind: the
                // caller computed ρ, target, H and clocks_ready for the old
                // binding.
                if plan.rebind.is_none()
                    && inp.clocks_ready
                    && start <= inp.w
                    && avail >= inp.target_frames
                {
                    self.enter_streaming(plan, Cause::Primed, entered);
                    start
                } else {
                    self.floor.min(inp.w)
                }
            }
            StreamState::Idle => self.floor.min(inp.w),
            StreamState::Stalled => inp.w,
            _ => r0,
        };
        if to > r0 {
            plan.discard_to = Some(Seek { to, phi: 0.0 });
            *r = to;
            *phi = 0.0;
        }
    }

    fn enter_streaming(&mut self, plan: &mut BlockPlan, cause: Cause, entered: &mut bool) {
        self.state = StreamState::Streaming;
        self.rebuffered_priming = false;
        self.debt = 0.0;
        self.up_start = Some(self.t);
        self.zero_at = None;
        self.fading_to = None;
        self.zero_from = None;
        plan.refill_history = true;
        plan.cause = Some(cause);
        *entered = true;
    }

    /// Latches a fade-out that reaches 0 at output frame `deadline`, or
    /// later if the current level needs longer (no instant cut).
    fn start_fade_out(&mut self, deadline: u64, then: Pending) {
        let z = deadline.max(self.t.saturating_add(u64::from(self.last_level)));
        self.zero_at = Some(self.zero_at.map_or(z, |old| old.min(z)));
        self.fading_to = Some(then);
    }

    /// A block that starts in Streaming (or entered it at frame 0).
    fn stream(&mut self, inp: &BlockInput, plan: &mut BlockPlan, r: u64, phi: f64, entered: bool) {
        let t0 = self.t;
        let b = u64::from(inp.b);
        let rebuffer = inp.rebuffer && self.rebuffer_allowed();
        if rebuffer && matches!(self.fading_to, Some(Pending::Conceal | Pending::Front)) {
            // A re-buffer during a latched watermark fade, or during the
            // fade for a foreign-generation Reset (the only Front that
            // allows it), changes only the target; the fade keeps its
            // timing. The foreign Reset is applied in the next block.
            self.fading_to = Some(Pending::Rebuffer);
        }
        let front_at = self.front().map(|ev| match ev {
            IngestEvent::Reset { at, .. }
            | IngestEvent::EndOfStream { at }
            | IngestEvent::Gap { at, .. } => at,
        });
        if self.fading_to.is_none() {
            if let (Some(ev), Some(at)) = (self.front(), front_at) {
                // A known end of timeline: exempt from the watermark and
                // the re-buffer input; fade to 0 where the position reaches
                // `at`. A foreign-generation Reset fades out now from the
                // current level; it does not block the re-buffer input,
                // which then becomes the fade's target (as in Concealing).
                let deadline = match ev {
                    IngestEvent::Reset { generation, .. } if !self.is_bound(generation) => t0,
                    _ => t0.saturating_add(out_frames_until(r, phi, plan.rho, at)),
                };
                self.start_fade_out(
                    deadline,
                    if rebuffer {
                        Pending::Rebuffer
                    } else {
                        Pending::Front
                    },
                );
                self.zero_from = Some(at);
            } else if !entered {
                if rebuffer {
                    self.start_fade_out(t0, Pending::Rebuffer);
                } else if inp.w.saturating_sub(r) < self.w_low(inp.b, inp.h) {
                    self.start_fade_out(t0, Pending::Conceal);
                }
            }
        } else {
            // A fade is already latched and keeps its timing, so it is not
            // re-timed to an event that arrives now (a watermark or
            // re-buffer fade; a Front fade already set `zero_from` for the
            // same event). With less notice than the rest of the fade, `R`
            // can then pass `at`: the frames from `at` on belong to the
            // next timeline and are consumed as zeros (§5.5.3).
            self.zero_from = self.zero_from.or(front_at);
        }
        plan.zero_from = self.zero_from;
        plan.env.up_start = self.up_start;
        plan.env.zero_at = self.zero_at;
        match self.zero_at {
            Some(z) if z < t0.saturating_add(b) => {
                // Frame `z`, the first at level 0, lies in this block
                // (z ≥ t0 always), so the block ends silent.
                let k = z.saturating_sub(t0).min(b);
                plan.render_frames = k as u32;
                plan.silent_frames = (b - k) as u32;
                self.finish_fade(plan);
            }
            _ => {
                plan.render_frames = inp.b;
                plan.silent_frames = 0;
            }
        }
    }

    /// The fade-out reached 0: leave Streaming.
    fn finish_fade(&mut self, plan: &mut BlockPlan) {
        let then = self.fading_to.take();
        self.up_start = None;
        self.zero_at = None;
        self.zero_from = None;
        match then {
            Some(Pending::Rebuffer) => {
                self.state = StreamState::Priming;
                self.rebuffered_priming = true;
                plan.rebuffered = true;
                plan.cause = Some(Cause::Rebuffer);
            }
            Some(Pending::Front) => {
                if let Some(ev) = self.pop_front() {
                    // A same-generation Reset ends the timeline under an
                    // audible stream (`restarts`, §5.12) only if this
                    // Streaming run played something: it started before
                    // this block, or this block rendered. A Streaming
                    // entered in this block (from Concealing) that ends at
                    // frame 0 played nothing: that silence is the one
                    // `underrun` already counted.
                    let audible = plan.before == StreamState::Streaming || plan.render_frames > 0;
                    if audible
                        && matches!(ev, IngestEvent::Reset { generation, .. }
                            if self.is_bound(generation))
                    {
                        plan.restarted = true;
                    }
                    self.apply_event(ev, plan);
                    plan.discard_after = Some(self.floor);
                } else {
                    self.state = StreamState::Concealing;
                    plan.underrun = true;
                    plan.cause = Some(Cause::LowWatermark);
                }
            }
            Some(Pending::Conceal) | None => {
                self.state = StreamState::Concealing;
                self.debt = plan.rho * f64::from(plan.silent_frames);
                plan.underrun = true;
                plan.cause = Some(Cause::LowWatermark);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! Table tests for §5.5 and a seeded TH-14 property test; every core
    //! call runs under `assert_no_alloc`.

    use super::*;
    use lanmixer_testkit::no_alloc::assert_no_alloc;
    use std::collections::VecDeque;

    const H: u32 = 32;

    fn reset(at: u64, generation: u32, fs_in: u32) -> IngestEvent {
        IngestEvent::Reset {
            at,
            generation,
            fs_in,
            channels: 2,
            epoch: 0,
        }
    }

    fn eos(at: u64) -> IngestEvent {
        IngestEvent::EndOfStream { at }
    }

    /// A model consumer: the write side is just `W`, the read side `(R, φ)`
    /// advancing by `floor(φ + ρ·n)`.
    struct Rig {
        core: PlcCore,
        w: u64,
        r: u64,
        phi: f64,
        b: u32,
        rho: f64,
        target: u64,
        clocks_ready: bool,
        rebuffer: bool,
        /// Gain levels of every output frame so far.
        levels: Vec<u32>,
        plans: Vec<BlockPlan>,
    }

    impl Rig {
        fn new(fs_out: u32, b: u32) -> Self {
            Self {
                core: PlcCore::new(fs_out),
                w: 0,
                r: 0,
                phi: 0.0,
                b,
                rho: 1.0,
                target: 0,
                clocks_ready: true,
                rebuffer: false,
                levels: Vec::new(),
                plans: Vec::new(),
            }
        }

        fn push(&mut self, ev: IngestEvent) -> Pushed {
            let core = &mut self.core;
            assert_no_alloc(|| core.push_event(ev))
        }

        fn write(&mut self, n: u64) {
            self.w += n;
        }

        fn input(&self) -> BlockInput {
            BlockInput {
                w: self.w,
                r: self.r,
                phi: self.phi,
                rho: self.rho,
                b: self.b,
                target_frames: self.target,
                h: H,
                clocks_ready: self.clocks_ready,
                rebuffer: self.rebuffer,
            }
        }

        fn step(&mut self) -> BlockPlan {
            let inp = self.input();
            let core = &mut self.core;
            let p = assert_no_alloc(|| core.block(&inp));
            self.apply(&p);
            p
        }

        fn apply(&mut self, p: &BlockPlan) {
            if let Some(s) = p.discard_to {
                assert!(s.to >= self.r, "discard_to went backwards: {p:?}");
                self.r = s.to;
                self.phi = s.phi;
            }
            let t = sanitize_phi(self.phi) + p.rho * f64::from(p.render_frames);
            self.r = self.r.saturating_add(t.floor() as u64);
            self.phi = t - t.floor();
            if let Some(x) = p.discard_after
                && x > self.r
            {
                self.r = x;
                self.phi = 0.0;
            }
            for k in 0..u64::from(p.render_frames + p.silent_frames) {
                self.levels.push(p.level(k));
            }
            self.plans.push(*p);
        }

        /// Writes the nominal input for one block, then runs it.
        fn stream_block(&mut self) -> BlockPlan {
            let rho = if self.rho.is_finite() && self.rho > 0.0 {
                self.rho
            } else {
                1.0
            };
            let n = (rho * f64::from(self.b)).round() as u64;
            self.write(n);
            self.step()
        }

        fn w_low(&self) -> u64 {
            self.core.w_low(self.b, H)
        }

        /// 48 kHz → 48 kHz, bound to generation 1 and Streaming with the
        /// fill at `fill` frames, envelope at unity.
        fn streaming(b: u32, fill: u64) -> Self {
            let mut rig = Self::new(48_000, b);
            rig.push(reset(0, 1, 48_000));
            rig.write(fill);
            rig.target = fill;
            // The rebind block holds Priming; the next one exits.
            let p = rig.step();
            assert_eq!(p.after, StreamState::Priming);
            assert!(p.rebind.is_some());
            let p = rig.step();
            assert_eq!(p.after, StreamState::Streaming);
            assert_eq!(p.cause, Some(Cause::Primed));
            // Run the fade-in to unity with a steady fill.
            while rig.core.level() < rig.core.fade_len() {
                let p = rig.stream_block();
                assert_eq!(p.after, StreamState::Streaming, "{p:?}");
            }
            rig
        }

        /// Stops writing until the core is Concealing.
        fn conceal(&mut self) {
            for _ in 0..1000 {
                if self.step().after == StreamState::Concealing {
                    return;
                }
            }
            panic!("never concealed");
        }

        fn max_step(&self) -> u32 {
            self.levels
                .windows(2)
                .map(|w| w[0].abs_diff(w[1]))
                .max()
                .unwrap_or(0)
        }
    }

    // ---- Pure helpers -------------------------------------------------------

    #[test]
    fn fade_frames_per_rate() {
        assert_eq!(fade_frames(44_100), 88);
        assert_eq!(fade_frames(48_000), 96);
        assert_eq!(fade_frames(96_000), 192);
        assert_eq!(fade_frames(192_000), 384);
        assert_eq!(fade_frames(0), 0);
        assert_eq!(PlcCore::new(0).fade_len(), 1);
        let _ = fade_frames(u32::MAX);
    }

    #[test]
    fn w_low_integer_form() {
        // ceil(D) + (ceil(D·δ_max) + 1) + H (SPEC §5.5.1 examples).
        assert_eq!(w_low_frames(48_000, 48_000, 480, 32), 576 + 3 + 32);
        assert_eq!(w_low_frames(48_000, 48_000, 480, 32), 611);
        assert_eq!(w_low_frames(48_000, 48_000, 128, 32), 258);
        assert_eq!(w_low_frames(44_100, 48_000, 480, 32), 565);
        assert_eq!(w_low_frames(96_000, 48_000, 480, 64), 1220);
        assert_eq!(w_low_frames(192_000, 48_000, 480, 128), 2438);
        // Exact product 576: must not round up to 577 (and its margin
        // ceil(1.152) + 1 = 3 must not become 4).
        assert_eq!(w_low_frames(48_000, 44_100, 441, 35), 614);
        assert_eq!(w_low_frames(44_100, 48_000, 128, 32), 240);
        // Ring-fit worst case (§5.6.4): 192 kHz in, 44.1 kHz out, 40 ms.
        assert_eq!(w_low_frames(192_000, 44_100, 1764, 140), 8064 + 18 + 140);
        // Totality.
        let _ = w_low_frames(u32::MAX, 0, u32::MAX, u32::MAX);
        assert_eq!(w_low_frames(u32::MAX, 1, u32::MAX, u32::MAX), u64::MAX);
        assert_eq!(w_low_frames(0, 48_000, 480, 7), 1 + 7);
    }

    #[test]
    fn w_low_covers_a_full_fade_at_the_trim_clamp() {
        // SPEC §5.5.1 margin: after a block that starts with exactly W_low
        // available, the F-frame fade-out at ρ = ρ_nom·(1 + δ_max) with
        // φ → 1 reads no frame past W.
        let rates = [44_100u32, 48_000, 88_200, 96_000, 176_400, 192_000];
        // The clamp the clock really applies (the acquisition clamp), not
        // the constant the margin is sized with: the margin must cover it.
        let dmax = crate::clock::ACQ_CLAMP;
        assert_eq!(dmax, 2000e-6);
        let mut tight = u64::MAX;
        for fs_out in rates {
            let f = u64::from(fade_frames(fs_out));
            for fs_in in rates {
                let h = crate::asrc::lookahead_frames(fs_in, fs_out);
                for b in (16..=fs_out / 25).step_by(16).chain([fs_out / 25]) {
                    let rho = f64::from(fs_in) / f64::from(fs_out) * (1.0 + dmax);
                    let x = rho * (u64::from(b) + f - 1) as f64;
                    let need = x.floor() as u64 + 1 + u64::from(h) + 1;
                    let w = w_low_frames(fs_in, fs_out, b, h);
                    assert!(w >= need, "{fs_in}->{fs_out} B={b}: {w} < {need}");
                    tight = tight.min(w - need);
                }
            }
        }
        // The bound is tight: some case has no slack at all.
        assert_eq!(tight, 0);
    }

    #[test]
    fn out_frames_until_matches_brute_force() {
        let mut rng = Rng(7);
        for _ in 0..20_000 {
            let r = rng.below(1000);
            let phi = rng.unit();
            let rho = 0.1 + rng.unit() * 4.0;
            let x = r + rng.below(400);
            let k = out_frames_until(r, phi, rho, x);
            let mut brute = 0u64;
            while r + consumed(phi, rho, brute) < x {
                brute += 1;
            }
            assert_eq!(k, brute, "r {r} phi {phi} rho {rho} x {x}");
        }
        assert_eq!(out_frames_until(10, 0.5, 1.0, 10), 0);
        assert_eq!(out_frames_until(10, 0.5, 1.0, 3), 0);
        // floor(0.5 + k) ≥ 1 first at k = 1 (exact boundary).
        assert_eq!(out_frames_until(0, 0.5, 0.5, 1), 1);
        assert_eq!(out_frames_until(0, 0.0, 0.5, 1), 2);
        for rho in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(out_frames_until(0, 0.0, rho, 5), u64::MAX);
        }
        let _ = out_frames_until(0, f64::NAN, 1e-300, u64::MAX);
        let _ = out_frames_until(0, 7.0, f64::MAX, u64::MAX);
    }

    #[test]
    fn prime_skip_clamps() {
        assert_eq!(prime_skip(100.5, 1000, 608), 100.5);
        assert_eq!(prime_skip(1000.0, 1000, 608), 392.0);
        assert_eq!(prime_skip(-3.0, 1000, 608), 0.0);
        assert_eq!(prime_skip(50.0, 500, 608), 0.0);
        assert_eq!(prime_skip(f64::NAN, 1000, 608), 0.0);
        assert_eq!(prime_skip(f64::INFINITY, 1000, 608), 0.0);
    }

    // ---- Priming ------------------------------------------------------------

    #[test]
    fn new_core_is_idle_and_consumes_nothing() {
        let mut rig = Rig::new(48_000, 480);
        rig.write(5000);
        let p = rig.step();
        assert_eq!((p.before, p.after), (StreamState::Idle, StreamState::Idle));
        assert_eq!(p.discard_to, None);
        assert_eq!(rig.r, 0);
        assert_eq!(p.silent_frames, 480);
    }

    #[test]
    fn priming_exit_needs_target_and_clocks() {
        let mut rig = Rig::new(48_000, 480);
        rig.write(100);
        rig.push(reset(100, 1, 48_000));
        rig.target = 1000;
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.discard_to, Some(Seek { to: 100, phi: 0.0 }));
        assert!(p.rebind.is_some_and(|b| b.new_session && b.generation == 1));
        rig.write(999);
        assert_eq!(rig.step().after, StreamState::Priming);
        rig.write(1);
        rig.clocks_ready = false;
        assert_eq!(rig.step().after, StreamState::Priming);
        rig.clocks_ready = true;
        let p = rig.step();
        assert_eq!(p.after, StreamState::Streaming);
        assert_eq!(p.cause, Some(Cause::Primed));
        assert!(p.refill_history);
        assert_eq!(p.render_frames, 480);
        assert_eq!(p.level(0), 1);
        assert_eq!(p.level(95), 96);
        assert_eq!(p.level(479), 96);
        // R did not move in Priming apart from the Reset discard.
        assert_eq!(rig.r, 100 + 480);
    }

    #[test]
    fn priming_discards_up_to_a_future_reset_at() {
        let mut rig = Rig::new(48_000, 480);
        rig.write(50);
        // Reset seen before W covers it (snapshot-then-drain race).
        rig.push(reset(80, 1, 48_000));
        rig.target = 10_000;
        let p = rig.step();
        assert_eq!(p.discard_to, Some(Seek { to: 50, phi: 0.0 }));
        rig.write(100);
        let p = rig.step();
        assert_eq!(p.discard_to, Some(Seek { to: 80, phi: 0.0 }));
        assert_eq!(rig.step().discard_to, None);
    }

    // ---- Streaming, watermark, fades ------------------------------------------

    #[test]
    fn low_watermark_fades_out_over_f_then_conceals() {
        for b in [48, 128, 480, 1024] {
            let mut rig = Rig::streaming(b, 3000);
            let n_before = rig.levels.len();
            rig.conceal();
            let tail = &rig.levels[n_before..];
            // Exactly F frames from unity down to 1, then 0.
            let first_drop = tail.iter().position(|&l| l < 96).unwrap();
            let zero = tail.iter().position(|&l| l == 0).unwrap();
            assert_eq!(zero - first_drop, 95, "b {b}");
            assert_eq!(rig.max_step(), 1);
            let underruns = rig.plans.iter().filter(|p| p.underrun).count();
            assert_eq!(underruns, 1);
            let p = rig.plans.last().unwrap();
            assert_eq!(p.cause, Some(Cause::LowWatermark));
            // Debt accrues ρ per silent frame.
            assert_eq!(rig.core.debt(), f64::from(p.silent_frames));
            if b < 96 {
                // The fade spanned blocks: Streaming → Streaming blocks
                // with a partial fade, before the Concealing one.
                let fading = rig.plans.iter().rev().nth(1).unwrap();
                assert_eq!(fading.after, StreamState::Streaming);
                assert!(fading.level(u64::from(b) - 1) < 96);
            }
        }
    }

    #[test]
    fn concealing_resumes_when_debt_is_covered() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        let r0 = rig.r;
        rig.phi = 0.25;
        rig.step();
        let debt = rig.core.debt();
        assert!(debt > 0.0);
        rig.write(5000);
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::Resumed));
        assert_eq!(p.after, StreamState::Streaming);
        assert!(p.refill_history);
        let s = 0.25 + debt;
        assert_eq!(
            p.discard_to,
            Some(Seek {
                to: r0 + s.floor() as u64,
                phi: s - s.floor()
            })
        );
        assert_eq!(p.level(0), 1);
        assert_eq!(rig.max_step(), 1);
        assert_eq!(rig.core.debt(), 0.0);
    }

    #[test]
    fn concealing_debt_limit_stalls_once_while_frames_keep_arriving() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        let g = f64::from(gap_limit_frames(48_000));
        let mut requests = Vec::new();
        let mut stalled_at = None;
        for i in 0..200 {
            // A trickle that never covers the debt.
            rig.write(100);
            let p = rig.step();
            if let Some(gen_) = p.restart_request {
                requests.push(gen_);
                assert_eq!(p.after, StreamState::Stalled);
                assert_eq!(p.cause, Some(Cause::DebtLimit));
                assert_eq!(
                    p.discard_to,
                    Some(Seek {
                        to: rig.w,
                        phi: 0.0
                    })
                );
                stalled_at = Some(i);
            }
            if stalled_at.is_none() {
                assert!(rig.core.debt() <= g + 480.0, "{}", rig.core.debt());
            } else {
                assert_eq!(p.after, StreamState::Stalled);
                assert_eq!(rig.r, rig.w);
            }
        }
        assert_eq!(requests, [1]);
        // The restart Reset brings it back to Priming.
        let at = rig.w;
        rig.push(reset(at, 1, 48_000));
        rig.write(10);
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.discard_to, None);
        assert_eq!(rig.r, at);
        assert!(p.rebind.is_some_and(|b| !b.new_session));
    }

    // ---- §5.5.2 order -----------------------------------------------------------

    #[test]
    fn late_burst_tail_and_eos_resume_before_idle() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        let debt = rig.core.debt();
        // A late burst too small to cover the watermark, then EOS: the
        // final segment is about 300 frames past R + debt.
        let avail = rig.w - rig.r;
        rig.write((debt.ceil() as u64 + 300).saturating_sub(avail));
        let at = rig.w;
        rig.push(eos(at));
        assert!(((at - rig.r) as f64) - debt < rig.w_low() as f64);
        let r0 = rig.r;
        let p = rig.step();
        // Check 1 (final segment) resumed before check 2 could go Idle: the
        // debt is discarded, the history refilled, and the ~300-frame
        // segment plays out inside this block, ending Idle at `at`.
        assert_eq!(p.before, StreamState::Concealing);
        assert!(p.refill_history);
        assert_eq!(
            p.discard_to,
            Some(Seek {
                to: r0 + debt as u64,
                phi: 0.0
            })
        );
        assert_eq!(p.zero_from, Some(at));
        assert_eq!(u64::from(p.render_frames), at - r0 - debt as u64);
        assert_eq!(p.after, StreamState::Idle);
        assert_eq!(p.cause, Some(Cause::EndOfStream));
        assert_eq!(p.discard_after, Some(at));
        assert_eq!(rig.r, at);
        assert_eq!(rig.max_step(), 1);
        // The segment (about 300 frames) was longer than 2F: it reached
        // unity and faded to 0 exactly where the position reaches `at`.
        assert!(rig.levels.iter().rev().take(300).any(|&l| l == 96));
    }

    #[test]
    fn eos_at_or_below_position_goes_idle_from_concealing() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        let at = rig.r + 3;
        rig.push(eos(at));
        let p = rig.step();
        assert_eq!(p.after, StreamState::Idle);
        assert_eq!(p.cause, Some(Cause::EndOfStream));
        assert_eq!(p.discard_to, Some(Seek { to: at, phi: 0.0 }));
        assert_eq!(p.render_frames, 0);
    }

    #[test]
    fn reset_from_concealing_primes() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        // Debt past the fill, so the Reset is not a final segment.
        rig.step();
        rig.step();
        rig.write(7);
        let at = rig.w;
        rig.push(reset(at, 1, 44_100));
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Reset));
        assert_eq!(p.discard_to, Some(Seek { to: at, phi: 0.0 }));
        assert_eq!(rig.core.fs_in(), 44_100);
        assert_eq!(rig.core.debt(), 0.0);
    }

    // ---- Final segments -------------------------------------------------------

    #[test]
    fn final_segment_is_exempt_and_fades_to_zero_at_at() {
        for (b, rho) in [(480, 1.0), (128, 0.918_75), (48, 2.0), (1024, 1.000_3)] {
            let mut rig = Rig::streaming(b, 3000);
            rig.rho = rho;
            // EOS pending; the fill drains far below the watermark.
            let at = rig.w;
            rig.push(eos(at));
            let mut frames = 0u64;
            let start = rig.levels.len();
            let (r0, phi0) = (rig.r, rig.phi);
            let z = out_frames_until(r0, phi0, rho, at);
            let mut last;
            loop {
                last = rig.step();
                assert_ne!(last.after, StreamState::Concealing);
                assert_eq!(
                    last.zero_from.is_some(),
                    last.before == StreamState::Streaming
                );
                frames += u64::from(last.render_frames);
                if last.after != StreamState::Streaming {
                    break;
                }
            }
            assert_eq!(last.after, StreamState::Idle);
            // The level is 0 exactly at the first frame at or past `at`.
            assert_eq!(frames, z, "b {b}");
            let tail = &rig.levels[start..];
            assert_eq!(tail[z as usize - 1], 1);
            assert_eq!(tail[z as usize], 0);
            assert_eq!(rig.max_step(), 1);
            assert_eq!(last.discard_after, Some(at));
        }
    }

    #[test]
    fn short_final_segment_uses_min_of_ramps() {
        let mut rig = Rig::new(48_000, 48);
        rig.push(reset(0, 1, 48_000));
        rig.write(2000);
        rig.target = 2000;
        assert_eq!(rig.step().after, StreamState::Priming);
        assert_eq!(rig.step().after, StreamState::Streaming);
        // EOS 150 output frames in (< 2F = 192): the ramps overlap.
        rig.write(1000);
        let at = rig.r + 150 - 48;
        rig.push(eos(at));
        while rig.step().after == StreamState::Streaming {}
        let peak = *rig.levels.iter().max().unwrap();
        assert!(peak < 96, "peak {peak}");
        assert_eq!(peak, 75);
        assert_eq!(rig.max_step(), 1);
        assert_eq!(rig.core.state(), StreamState::Idle);
    }

    #[test]
    fn event_at_or_below_position_fades_over_current_level() {
        let mut rig = Rig::streaming(48, 3000);
        let at = rig.r - 10;
        rig.push(eos(at));
        let start = rig.levels.len();
        while rig.step().after == StreamState::Streaming {}
        let tail = &rig.levels[start..];
        assert_eq!(tail.iter().position(|&l| l == 0), Some(96));
        assert_eq!(rig.max_step(), 1);
    }

    // ---- EOS and Reset in every state -------------------------------------------

    fn in_state(state: StreamState) -> Rig {
        let mut rig = Rig::streaming(480, 3000);
        match state {
            StreamState::Streaming => {}
            StreamState::Concealing => rig.conceal(),
            StreamState::Stalled => {
                rig.conceal();
                while rig.step().after != StreamState::Stalled {}
            }
            StreamState::Priming => {
                rig.push(reset(rig.w, 1, 48_000));
                while rig.step().after != StreamState::Priming {}
                rig.target = 1 << 40;
            }
            StreamState::Idle => {
                rig.push(eos(rig.w));
                while rig.step().after != StreamState::Idle {}
            }
        }
        assert_eq!(rig.core.state(), state);
        rig
    }

    const ALL: [StreamState; 5] = [
        StreamState::Priming,
        StreamState::Streaming,
        StreamState::Concealing,
        StreamState::Stalled,
        StreamState::Idle,
    ];

    #[test]
    fn eos_in_every_state_goes_idle() {
        for s in ALL {
            let mut rig = in_state(s);
            let at = rig.w;
            rig.push(eos(at));
            let mut p = rig.step();
            while p.after == StreamState::Streaming {
                p = rig.step();
            }
            assert_eq!(p.after, StreamState::Idle, "from {s:?}");
            assert_eq!(p.cause, Some(Cause::EndOfStream));
            assert_eq!(rig.r, at, "from {s:?}");
            assert_eq!(rig.max_step(), 1);
            // Idle discards up to `at` only.
            rig.write(50);
            assert_eq!(rig.step().discard_to, None);
            assert_eq!(rig.r, at);
        }
    }

    #[test]
    fn reset_in_every_state_primes_and_rebinds() {
        for s in ALL {
            for generation in [1, 2] {
                let mut rig = in_state(s);
                let at = rig.w + 5;
                rig.push(reset(at, generation, 96_000));
                rig.write(5);
                let start = rig.levels.len();
                let mut p = rig.step();
                let mut rebind = p.rebind;
                while p.after == StreamState::Streaming {
                    p = rig.step();
                    rebind = rebind.or(p.rebind);
                }
                assert_eq!(p.after, StreamState::Priming, "{s:?} gen {generation}");
                assert_eq!(p.cause, Some(Cause::Reset));
                let rb = rebind.unwrap();
                assert_eq!((rb.generation, rb.fs_in), (generation, 96_000));
                assert_eq!(rb.new_session, generation != 1);
                assert_eq!(rig.core.generation(), Some(generation));
                assert_eq!(rig.r, at, "{s:?} gen {generation}");
                assert_eq!(rig.max_step(), 1);
                if s == StreamState::Streaming {
                    // No instant cut, even for a foreign generation.
                    let tail = &rig.levels[start..];
                    let z = tail.iter().position(|&l| l == 0).unwrap();
                    assert!(z >= 96, "{z}");
                }
            }
        }
    }

    #[test]
    fn eos_marker_timeline_in_priming_goes_idle() {
        let mut rig = in_state(StreamState::Stalled);
        let at = rig.w;
        rig.push(reset(at, 1, 48_000));
        rig.write(1);
        rig.push(eos(at + 1));
        let p = rig.step();
        assert_eq!(p.after, StreamState::Idle);
        assert_eq!(p.cause, Some(Cause::EndOfStream));
        assert!(p.rebind.is_some());
        assert_eq!(rig.r, at + 1);
    }

    // ---- Timeline restarts (2161ad) ---------------------------------------------

    /// Blocks with `restarted` set.
    fn restarted(rig: &Rig) -> Vec<&BlockPlan> {
        rig.plans.iter().filter(|p| p.restarted).collect()
    }

    #[test]
    fn same_generation_reset_in_streaming_sets_restarted_in_one_block() {
        // B < F (the fade spans blocks), B > F, and a late Reset (at ≤ R)
        // that fades over the current level.
        for (b, late) in [(48, false), (480, false), (48, true), (480, true)] {
            let mut rig = Rig::streaming(b, 3000);
            let n0 = rig.plans.len();
            let at = if late { rig.r - 10 } else { rig.w };
            rig.push(reset(at, 1, 48_000));
            let mut p = rig.step();
            while p.after == StreamState::Streaming {
                assert!(!p.restarted, "b {b}: {p:?}");
                p = rig.step();
            }
            assert_eq!(
                (p.after, p.cause),
                (StreamState::Priming, Some(Cause::Reset))
            );
            assert!(p.restarted, "b {b} late {late}: {p:?}");
            assert!(!p.underrun && !p.rebuffered);
            assert_eq!(restarted(&rig).len(), 1, "b {b} late {late}");
            // Prime again and stream: nothing more is counted.
            rig.target = 1000;
            for _ in 0..20 {
                assert!(!rig.stream_block().restarted);
            }
            assert_eq!(rig.plans[n0..].iter().filter(|p| p.restarted).count(), 1);
        }
    }

    #[test]
    fn restarted_only_for_a_same_generation_reset_in_streaming() {
        for s in ALL {
            for generation in [1, 2] {
                let mut rig = in_state(s);
                if s == StreamState::Concealing {
                    // Debt past the fill: the Reset is applied in
                    // Concealing, not resumed as a final segment (that
                    // case is `resumed_final_segment_reset_counts_underrun_and_restart`).
                    rig.step();
                    rig.step();
                }
                let n0 = rig.plans.len();
                rig.push(reset(rig.w + 5, generation, 48_000));
                rig.write(5);
                while rig.step().after == StreamState::Streaming {}
                let n = rig.plans[n0..].iter().filter(|p| p.restarted).count();
                let want = usize::from(s == StreamState::Streaming && generation == 1);
                assert_eq!(n, want, "{s:?} gen {generation}");
            }
            // An EndOfStream never counts.
            let mut rig = in_state(s);
            let n0 = rig.plans.len();
            rig.push(eos(rig.w));
            while rig.step().after == StreamState::Streaming {}
            assert!(rig.plans[n0..].iter().all(|p| !p.restarted), "EOS {s:?}");
        }
        // Setting up Priming, Concealing and Stalled counted no restart.
        for s in ALL {
            let rig = in_state(s);
            let want = usize::from(s == StreamState::Priming);
            assert_eq!(restarted(&rig).len(), want, "setup of {s:?}");
        }
    }

    #[test]
    fn reset_during_a_latched_watermark_fade_counts_the_underrun_only() {
        // A low-watermark fade keeps its timing, so the Reset that arrives
        // during it is applied after the fade ended in Concealing: the
        // break is the underrun, and the Reset adds no restart.
        let mut rig = Rig::streaming(48, 3000);
        while rig.core.fading_to.is_none() {
            assert_eq!(rig.step().after, StreamState::Streaming);
        }
        assert_eq!(rig.core.fading_to, Some(Pending::Conceal));
        rig.push(reset(rig.r, 1, 48_000));
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert!(p.underrun);
        while p.rebind.is_none() {
            p = rig.step();
        }
        assert_eq!(
            (p.before, p.cause),
            (StreamState::Concealing, Some(Cause::Reset))
        );
        assert!(restarted(&rig).is_empty());
        assert_eq!(rig.plans.iter().filter(|p| p.underrun).count(), 1);
    }

    #[test]
    fn resume_that_ends_at_frame_0_counts_no_restart() {
        // Gate 2 round 1, finding 1: in Concealing, a same-generation Reset
        // with `at ≤ R + debt` arrives with enough new audio to cover the
        // debt. Check 1 resumes, the Reset's fade ends at frame 0, and the
        // Reset is applied with 0 frames rendered: one silence, already
        // counted as the underrun.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.step();
        let pos = rig.r as f64 + rig.phi + rig.core.debt();
        let at = rig.w;
        assert!((at as f64) <= pos, "the Reset is not a final segment");
        rig.push(reset(at, 1, 48_000));
        rig.write(10_000);
        let p = rig.step();
        assert_eq!(p.before, StreamState::Concealing);
        assert!(p.refill_history, "check 1 resumed: {p:?}");
        assert_eq!(p.render_frames, 0);
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.rebind.is_some_and(|rb| !rb.new_session));
        assert!(!p.restarted, "{p:?}");
        assert!(restarted(&rig).is_empty());
        assert_eq!(rig.plans.iter().filter(|p| p.underrun).count(), 1);
    }

    #[test]
    fn final_segment_reset_after_rebuffer_counts_rebuffer_and_restart() {
        // A segment that plays over several blocks, and one short enough to
        // end in its entry block.
        for (b, len) in [(48, 2000), (480, 2000), (480, 150)] {
            let mut rig = Rig::rebuffered(b);
            let at = rig.r + len;
            assert!(rig.w >= at);
            rig.push(reset(at, 1, 48_000));
            let p = rig.step();
            let last = if p.after == StreamState::Streaming {
                assert_final_segment_entry(&p, at);
                assert!(!p.restarted);
                rig.play_out().0
            } else {
                // Ended in its entry block (with the rebind).
                assert_eq!(p.before, StreamState::Priming);
                assert!(p.refill_history && p.render_frames > 0, "{p:?}");
                assert_eq!((p.zero_from, p.discard_to), (Some(at), None));
                p
            };
            assert_eq!(
                (last.after, last.cause),
                (StreamState::Priming, Some(Cause::Reset)),
                "b {b} len {len}"
            );
            assert!(last.restarted, "b {b} len {len}");
            assert_eq!(restarted(&rig).len(), 1);
            assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
            assert!(rig.plans.iter().all(|p| !p.underrun));
        }
    }

    #[test]
    fn resumed_final_segment_reset_counts_underrun_and_restart() {
        // Concealing, then a same-generation Reset past R + debt: check 1
        // resumes, the segment plays out, and the Reset ends it in
        // Streaming. Two dips, two counts.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        let debt = rig.core.debt();
        let avail = rig.w - rig.r;
        rig.write((debt.ceil() as u64 + 300).saturating_sub(avail));
        let at = rig.w;
        rig.push(reset(at, 1, 48_000));
        let p = rig.step();
        assert_eq!(p.before, StreamState::Concealing);
        assert!(p.refill_history);
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.restarted);
        assert_eq!(rig.plans.iter().filter(|p| p.underrun).count(), 1);
        assert_eq!(restarted(&rig).len(), 1);
    }

    // ---- Re-buffer -------------------------------------------------------------

    #[test]
    fn rebuffer_from_streaming_keeps_r_and_counts_once() {
        let mut rig = Rig::streaming(48, 3000);
        rig.rebuffer = true;
        let mut p = rig.stream_block();
        let r_seen = rig.r;
        assert!(r_seen > 0);
        while p.after == StreamState::Streaming {
            assert!(!p.rebuffered);
            p = rig.stream_block();
        }
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Rebuffer));
        assert!(p.rebuffered);
        assert_eq!(p.discard_after, None);
        rig.target = 1 << 40;
        for _ in 0..10 {
            let p = rig.stream_block();
            assert!(!p.rebuffered);
            assert_eq!(p.discard_to, None, "R kept");
            assert_eq!(p.after, StreamState::Priming);
        }
        assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
        assert_eq!(rig.max_step(), 1);
    }

    #[test]
    fn rebuffer_from_concealing_keeps_r() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        let r0 = rig.r;
        rig.write(10_000);
        rig.rebuffer = true;
        rig.target = 1 << 40;
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert!(p.rebuffered);
        assert_eq!(p.discard_to, None);
        assert_eq!(rig.r, r0);
        assert_eq!(rig.core.debt(), 0.0);
    }

    #[test]
    fn rebuffer_ignored_elsewhere_and_in_final_segments() {
        for s in [
            StreamState::Priming,
            StreamState::Stalled,
            StreamState::Idle,
        ] {
            let mut rig = in_state(s);
            rig.rebuffer = true;
            for _ in 0..5 {
                let p = rig.step();
                assert!(!p.rebuffered);
                assert_eq!(p.after, s);
            }
        }
        // Streaming final segment.
        let mut rig = Rig::streaming(480, 3000);
        let at = rig.w;
        rig.push(eos(at));
        rig.rebuffer = true;
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert_eq!(p.after, StreamState::Idle);
        assert!(rig.plans.iter().all(|p| !p.rebuffered));
        // Concealing final segment.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.write(2000);
        rig.push(eos(rig.w));
        rig.rebuffer = true;
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::Resumed));
        assert!(!p.rebuffered);
    }

    #[test]
    fn rebuffer_during_latched_watermark_fade_retargets_it() {
        let mut rig = Rig::streaming(48, 3000);
        let start = rig.levels.len();
        // Drain until the watermark fade starts (B = 48 < F = 96).
        loop {
            let p = rig.step();
            assert_eq!(p.after, StreamState::Streaming);
            if p.level(47) < 96 {
                break;
            }
        }
        assert_eq!(rig.core.fading_to, Some(Pending::Conceal));
        rig.rebuffer = true;
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Rebuffer));
        assert!(p.rebuffered);
        assert!(rig.plans.iter().all(|p| !p.underrun));
        // The fade kept its timing: F frames from unity to 0.
        let tail = &rig.levels[start..];
        let first_drop = tail.iter().position(|&l| l < 96).unwrap();
        let zero = tail.iter().position(|&l| l == 0).unwrap();
        assert_eq!(zero - first_drop, 95);
        assert_eq!(rig.max_step(), 1);
    }

    #[test]
    fn rebuffer_fade_latched_spans_the_fade_blocks() {
        // B = 48 < F = 96: the re-buffer fade spans two blocks.
        let mut rig = Rig::streaming(48, 3000);
        assert!(!rig.core.rebuffer_fade_latched());
        rig.rebuffer = true;
        let mut latched = 0;
        let mut p = rig.stream_block();
        while p.after == StreamState::Streaming {
            assert!(!p.rebuffered);
            assert!(rig.core.rebuffer_fade_latched());
            latched += 1;
            p = rig.stream_block();
        }
        assert!(latched >= 1, "the fade spanned blocks");
        assert!(p.rebuffered);
        assert!(!rig.core.rebuffer_fade_latched());
        // A watermark fade is not a re-buffer fade.
        let mut rig = Rig::streaming(48, 3000);
        loop {
            rig.step();
            if rig.core.fading_to.is_some() {
                break;
            }
        }
        assert!(!rig.core.rebuffer_fade_latched());
    }

    #[test]
    fn device_open_reprimes_streaming_and_concealing_with_r_kept() {
        // Streaming, mid re-buffer fade: Priming, fade dropped, no count.
        let mut rig = Rig::streaming(48, 3000);
        rig.rebuffer = true;
        let p = rig.stream_block();
        assert_eq!(p.after, StreamState::Streaming);
        assert!(rig.core.rebuffer_fade_latched());
        let r0 = rig.r;
        rig.core.on_device_open(96_000);
        assert_eq!(rig.core.state(), StreamState::Priming);
        assert!(!rig.core.rebuffer_fade_latched());
        assert_eq!((rig.core.fade_len(), rig.core.level()), (192, 0));
        assert_eq!(rig.core.w_low(48, H), w_low_frames(48_000, 96_000, 48, H));
        rig.rebuffer = false;
        rig.target = 1 << 40;
        for _ in 0..5 {
            let p = rig.step();
            assert_eq!(p.after, StreamState::Priming);
            assert_eq!(p.discard_to, None, "R kept");
            assert!(!p.rebuffered);
        }
        assert_eq!(rig.r, r0);
        // The re-prime exits as an ordinary Priming.
        rig.target = 0;
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::Primed));

        // Concealing: debt dropped, R kept.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        assert!(rig.core.debt() > 0.0);
        let r0 = rig.r;
        rig.core.on_device_open(48_000);
        assert_eq!(rig.core.state(), StreamState::Priming);
        assert_eq!(rig.core.debt(), 0.0);
        rig.target = 1 << 40;
        let p = rig.step();
        assert_eq!((p.after, p.discard_to), (StreamState::Priming, None));
        assert_eq!(rig.r, r0);
        assert!(rig.plans.iter().all(|p| !p.rebuffered));

        // Priming, Stalled and Idle keep their state.
        for s in [
            StreamState::Priming,
            StreamState::Stalled,
            StreamState::Idle,
        ] {
            let mut rig = in_state(s);
            rig.core.on_device_open(44_100);
            assert_eq!(rig.core.state(), s);
            assert_eq!(rig.core.fade_len(), 88);
        }
    }

    #[test]
    fn rebuffer_is_tested_before_the_watermark_in_streaming() {
        let mut rig = Rig::streaming(480, 3000);
        while rig.w - rig.r >= rig.w_low() {
            assert_eq!(rig.step().after, StreamState::Streaming);
        }
        rig.rebuffer = true;
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Rebuffer));
        assert!(p.rebuffered);
        assert!(rig.plans.iter().all(|p| !p.underrun));
    }

    #[test]
    fn foreign_reset_does_not_block_rebuffer_in_streaming() {
        let mut rig = Rig::streaming(480, 3000);
        let start = rig.levels.len();
        let at = rig.w;
        rig.push(reset(at, 2, 48_000));
        rig.rebuffer = true;
        let p = rig.step();
        // Fades from the current level now (foreign Reset), counted as a
        // re-buffer, like the Concealing path.
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Rebuffer));
        assert!(p.rebuffered);
        assert_eq!(p.render_frames, 96);
        assert_eq!(p.zero_from, Some(at));
        assert_eq!(rig.levels[start..].iter().position(|&l| l == 0), Some(96));
        // The foreign Reset is applied next block: rebind and discard. The
        // frames after `at` meet the target and the clocks are ready, so
        // only the rebind guard (no Priming exit in a block that applies a
        // `Reset`) holds Priming here.
        rig.write(3000);
        assert!(rig.clocks_ready && rig.target <= 3000);
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert!(p.rebind.is_some_and(|b| b.new_session && b.generation == 2));
        assert!(!p.rebuffered);
        assert_eq!(rig.r, at);
        // The guard holds Priming for exactly the rebind block.
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Streaming, Some(Cause::Primed))
        );
        assert_eq!(p.rebind, None);
        assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
        assert_eq!(rig.max_step(), 1);

        // Re-buffer arriving during the foreign Reset's fade (B < F).
        let mut rig = Rig::streaming(48, 3000);
        rig.push(reset(rig.w, 2, 48_000));
        let p = rig.step();
        assert_eq!(p.after, StreamState::Streaming);
        rig.rebuffer = true;
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert!(p.rebuffered);
        assert_eq!(p.cause, Some(Cause::Rebuffer));
        rig.rebuffer = false;
        rig.write(3000);
        let p = rig.step();
        assert!(p.rebind.is_some_and(|b| b.generation == 2));
        assert_eq!(p.after, StreamState::Priming, "{p:?}");
        assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
        assert_eq!(rig.max_step(), 1);

        // A same-generation Reset still blocks it.
        let mut rig = Rig::streaming(480, 3000);
        rig.push(reset(rig.w, 1, 48_000));
        rig.rebuffer = true;
        while rig.step().after == StreamState::Streaming {}
        assert!(rig.plans.iter().all(|p| !p.rebuffered));
    }

    #[test]
    fn rebuffer_in_concealing_only_without_a_known_end() {
        // EOS at <= R + debt pending: check 2, not a re-buffer.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.push(eos(rig.r + 1));
        rig.rebuffer = true;
        let p = rig.step();
        assert_eq!(p.after, StreamState::Idle);
        assert_eq!(p.cause, Some(Cause::EndOfStream));
        assert!(!p.rebuffered);
        // Same-generation Reset pending: check 3, not a re-buffer.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.push(reset(rig.r, 1, 48_000));
        rig.rebuffer = true;
        let p = rig.step();
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Reset));
        assert!(!p.rebuffered);
        // A foreign-generation Reset does not block it.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.push(reset(rig.w, 2, 48_000));
        rig.rebuffer = true;
        let p = rig.step();
        assert!(p.rebuffered);
        assert_eq!(p.after, StreamState::Priming);
        assert!(p.rebind.is_some_and(|b| b.new_session));
    }

    #[test]
    fn concealing_rebuffer_can_resume_in_the_same_block() {
        // A re-buffer applied in Concealing returns to Priming and, with
        // the target already met, leaves it in the same block: the cause
        // is the last change (`Primed`), never `Rebuffer`, so only
        // `rebuffered` tells the re-buffer.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.write(100);
        rig.target = 100;
        rig.rebuffer = true;
        let p = rig.step();
        assert_eq!(
            (p.before, p.after, p.cause, p.rebuffered),
            (
                StreamState::Concealing,
                StreamState::Streaming,
                Some(Cause::Primed),
                true
            ),
            "{p:?}"
        );
        assert!(p.refill_history);
        assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
    }

    #[test]
    fn checks_2_and_3_run_before_the_debt_limit() {
        let g = f64::from(gap_limit_frames(48_000));
        for ev in [0, 1] {
            let mut rig = Rig::streaming(480, 3000);
            rig.conceal();
            while rig.core.debt() <= g {
                assert_eq!(rig.step().after, StreamState::Concealing);
            }
            let at = rig.r;
            rig.push(if ev == 0 {
                eos(at)
            } else {
                reset(at, 1, 48_000)
            });
            let p = rig.step();
            assert_eq!(p.restart_request, None);
            if ev == 0 {
                assert_eq!(
                    (p.after, p.cause),
                    (StreamState::Idle, Some(Cause::EndOfStream))
                );
            } else {
                assert_eq!(
                    (p.after, p.cause),
                    (StreamState::Priming, Some(Cause::Reset))
                );
            }
        }
    }

    #[test]
    fn rebind_block_never_exits_priming() {
        // Idle -> Reset with enough frames: Priming for this block, because
        // ρ, target, H and clocks_ready were computed for the old binding.
        let mut rig = Rig::new(48_000, 480);
        rig.write(10_000);
        rig.push(reset(0, 1, 96_000));
        rig.target = 1000;
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.rebind.is_some_and(|b| b.fs_in == 96_000));
        assert_eq!(p.render_frames, 0);
        rig.rho = 2.0;
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Streaming, Some(Cause::Primed))
        );
        assert_eq!(p.rebind, None);
        assert_eq!(p.rho, 2.0);
        // Concealing -> Reset -> Priming, not Streaming, in one block.
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.write(10_000);
        rig.push(reset(rig.r, 1, 44_100));
        rig.target = 1000;
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert_eq!(p.render_frames, 0);
        assert_eq!(rig.step().after, StreamState::Streaming);
    }

    #[test]
    fn absurd_rho_is_clamped_to_half_and_double_nominal() {
        let mut rig = Rig::streaming(480, 3000);
        for (rho, want) in [(1e-300, 0.5), (1e300, 2.0), (f64::MAX, 2.0), (1.5, 1.5)] {
            rig.rho = rho;
            assert_eq!(rig.step().rho, want);
        }
    }

    // ---- Final segment after a re-buffer (§5.5.3) ----------------------------

    impl Rig {
        /// Streaming at 48 kHz with block `b`, then a re-buffer: returns in
        /// the Priming it entered, with an unreachable target, the re-buffer
        /// input off and the clocks ready.
        fn rebuffered(b: u32) -> Self {
            let mut rig = Self::streaming(b, 3000);
            rig.rebuffer = true;
            let mut p = rig.stream_block();
            while p.after == StreamState::Streaming {
                p = rig.stream_block();
            }
            assert_eq!(
                (p.after, p.cause),
                (StreamState::Priming, Some(Cause::Rebuffer))
            );
            assert!(p.rebuffered);
            assert!(rig.core.rebuffered_priming);
            rig.rebuffer = false;
            rig.target = 1 << 40;
            rig
        }

        /// Steps until the core leaves Streaming; returns the last plan and
        /// the ASRC frames rendered.
        fn play_out(&mut self) -> (BlockPlan, u64) {
            let mut frames = 0;
            for _ in 0..10_000 {
                let p = self.step();
                frames += u64::from(p.render_frames);
                if p.after != StreamState::Streaming {
                    return (p, frames);
                }
            }
            panic!("never left Streaming");
        }
    }

    /// The plan that entered Streaming with `FinalSegment` is well formed:
    /// from Priming, no rebind, no discard, a fade-in from the read
    /// position, and the fade-out latched to `at`. A segment that ends in
    /// the same block reports the last change (the event) as its cause.
    fn assert_final_segment_entry(p: &BlockPlan, at: u64) {
        assert_eq!(p.before, StreamState::Priming, "{p:?}");
        if p.after == StreamState::Streaming {
            assert_eq!(p.cause, Some(Cause::FinalSegment), "{p:?}");
        } else {
            assert!(p.render_frames > 0, "{p:?}");
        }
        assert_eq!(p.rebind, None);
        assert_eq!(p.discard_to, None, "nothing discarded: {p:?}");
        assert!(p.refill_history);
        assert!(!p.rebuffered);
        assert_eq!(p.zero_from, Some(at));
        assert_eq!(p.level(0), 1);
    }

    #[test]
    fn final_segment_after_rebuffer_from_streaming_plays_out_eos() {
        for (b, rho) in [(48, 1.0), (480, 1.0), (128, 0.918_75), (1024, 1.000_3)] {
            let mut rig = Rig::rebuffered(b);
            rig.rho = rho;
            rig.phi = 0.25;
            let (r0, phi0) = (rig.r, rig.phi);
            let at = rig.w;
            assert!(at - r0 > 2000, "a real tail is buffered");
            rig.push(eos(at));
            let start = rig.levels.len();
            let p = rig.step();
            assert_final_segment_entry(&p, at);
            let (last, frames) = rig.play_out();
            let frames = frames + u64::from(p.render_frames);
            assert_eq!(
                (last.after, last.cause),
                (StreamState::Idle, Some(Cause::EndOfStream)),
                "b {b}"
            );
            assert_eq!(last.discard_after, Some(at));
            assert_eq!(rig.r, at);
            // Every frame from R to `at` was rendered: the level is 0 from
            // the first output frame at or past `at`.
            let z = out_frames_until(r0, phi0, rho, at);
            assert_eq!(frames, z, "b {b}");
            let tail = &rig.levels[start..];
            assert_eq!(tail[0], 1, "fade-in from 0");
            assert!(tail.contains(&96), "reached unity");
            assert_eq!(tail[z as usize - 1], 1);
            assert_eq!(tail[z as usize], 0);
            assert_eq!(rig.max_step(), 1);
            assert!(!rig.core.rebuffered_priming);
            assert_eq!(rig.plans.iter().filter(|p| p.rebuffered).count(), 1);
            assert!(rig.plans.iter().all(|p| !p.underrun));
        }
    }

    #[test]
    fn final_segment_after_rebuffer_from_concealing_plays_out_reset() {
        let mut rig = Rig::streaming(480, 3000);
        rig.conceal();
        rig.step();
        rig.write(5000);
        rig.rebuffer = true;
        rig.target = 1 << 40;
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Rebuffer))
        );
        rig.rebuffer = false;
        let (r0, phi0) = (rig.r, rig.phi);
        let at = rig.w;
        rig.push(reset(at, 1, 44_100));
        let p = rig.step();
        assert_final_segment_entry(&p, at);
        let (last, frames) = rig.play_out();
        assert_eq!(
            (last.after, last.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        let rb = last.rebind.unwrap();
        assert_eq!(
            (rb.generation, rb.fs_in, rb.new_session),
            (1, 44_100, false)
        );
        assert_eq!(rig.r, at);
        let frames = frames + u64::from(p.render_frames);
        assert_eq!(frames, out_frames_until(r0, phi0, 1.0, at));
        assert_eq!(rig.max_step(), 1);
        // The rebound stream primes and exits normally.
        assert!(!rig.core.rebuffered_priming);
        rig.write(1000);
        rig.target = 500;
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Streaming, Some(Cause::Primed))
        );
    }

    #[test]
    fn eos_during_latched_rebuffer_fade_dips_then_plays_out() {
        let mut rig = Rig::streaming(48, 3000);
        let start = rig.levels.len();
        rig.rebuffer = true;
        let p = rig.stream_block();
        assert_eq!(
            p.after,
            StreamState::Streaming,
            "B < F: the fade is latched"
        );
        assert_eq!(rig.core.fading_to, Some(Pending::Rebuffer));
        rig.rebuffer = false;
        rig.target = 1 << 40;
        let at = rig.w;
        rig.push(eos(at));
        // The latched re-buffer fade keeps its timing and ends in Priming.
        let mut p = rig.step();
        while p.after == StreamState::Streaming {
            p = rig.step();
        }
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Rebuffer))
        );
        assert!(p.silent_frames > 0, "silence to the end of the block");
        let p = rig.step();
        assert_final_segment_entry(&p, at);
        let (last, _) = rig.play_out();
        assert_eq!(last.after, StreamState::Idle);
        assert_eq!(rig.r, at);
        let tail = &rig.levels[start..];
        // The dip: F frames from unity to 0, silence, then a fade-in.
        let first_drop = tail.iter().position(|&l| l < 96).unwrap();
        let zero = tail.iter().position(|&l| l == 0).unwrap();
        assert_eq!(zero - first_drop, 95);
        let back = zero + tail[zero..].iter().position(|&l| l > 0).unwrap();
        assert_eq!(back % 48, 0, "the fade-in starts a block");
        assert!(tail[back..].contains(&96));
        assert_eq!(rig.max_step(), 1);
    }

    #[test]
    fn event_during_a_latched_fade_publishes_zero_from() {
        // B = 48 < F = 96: a fade latched in one block runs on into the
        // next. An end of timeline that arrives then with less notice than
        // the rest of the fade does not re-time it, so R runs past `at`;
        // the frames from `at` on (the next timeline) must read as zeros.
        for latched in [Pending::Rebuffer, Pending::Conceal] {
            let mut rig = Rig::streaming(48, 3000);
            if latched == Pending::Rebuffer {
                rig.rebuffer = true;
                assert_eq!(rig.stream_block().after, StreamState::Streaming);
                rig.rebuffer = false;
                rig.target = 1 << 40;
            } else {
                // Stop writing until the watermark latches its fade.
                while rig.core.fading_to.is_none() {
                    assert_eq!(rig.step().after, StreamState::Streaming);
                }
            }
            assert_eq!(rig.core.fading_to, Some(latched));
            assert_eq!(rig.core.zero_from, None);
            assert_eq!(rig.core.level(), 49, "48 frames of the fade are left");
            // An EOS 12 frames ahead of R (W − R = 12), then frames that
            // belong to the next timeline.
            let at = rig.r + 12;
            assert!(rig.w >= at);
            rig.push(eos(at));
            rig.write(480);
            let p = rig.step();
            assert_eq!(p.zero_from, Some(at), "{latched:?}: {p:?}");
            // The latched fade kept its timing, and R ran 36 frames past
            // `at` while the gain was still above 0.
            assert_eq!(p.after, StreamState::Streaming);
            assert_eq!(p.render_frames, 48);
            assert_eq!((p.level(0), p.level(47)), (48, 1));
            assert_eq!(rig.r, at + 36);
            assert_eq!(rig.max_step(), 1);
            // The fade ends at the start of the next block, which still
            // carries `zero_from`.
            let p = rig.step();
            assert_eq!((p.render_frames, p.zero_from), (0, Some(at)), "{p:?}");
            assert_ne!(p.after, StreamState::Streaming);
            // The event, now at or below R, is then applied as in any
            // Priming or Concealing: discard, Idle, nothing more played.
            let p = rig.step();
            assert_eq!(
                (p.after, p.cause, p.render_frames),
                (StreamState::Idle, Some(Cause::EndOfStream), 0),
                "{latched:?}"
            );
            assert!(
                rig.plans
                    .iter()
                    .all(|q| q.cause != Some(Cause::FinalSegment))
            );
        }
    }

    #[test]
    fn event_at_or_below_r_during_a_latched_fade_publishes_its_at() {
        // As above, but the end of timeline is already at or below R when
        // it arrives (`at = R - 1`): `zero_from` is `at` itself, not
        // `max(at, R)`, so the frame `R - 1` already reads as the next
        // timeline's.
        for latched in [Pending::Rebuffer, Pending::Conceal] {
            let mut rig = Rig::streaming(48, 3000);
            if latched == Pending::Rebuffer {
                rig.rebuffer = true;
                assert_eq!(rig.stream_block().after, StreamState::Streaming);
                rig.rebuffer = false;
                rig.target = 1 << 40;
            } else {
                while rig.core.fading_to.is_none() {
                    assert_eq!(rig.step().after, StreamState::Streaming);
                }
            }
            assert_eq!(rig.core.fading_to, Some(latched));
            assert_eq!(rig.core.zero_from, None);
            let at = rig.r - 1;
            rig.push(eos(at));
            rig.write(480);
            let p = rig.step();
            assert_eq!(p.zero_from, Some(at), "{latched:?}: {p:?}");
            assert_eq!(p.after, StreamState::Streaming, "{latched:?}");
            assert_eq!(p.render_frames, 48, "{latched:?}");
        }
    }

    #[test]
    fn final_segment_waits_for_w_to_reach_at() {
        let mut rig = Rig::rebuffered(480);
        let r0 = rig.r;
        // Ingest pushed the EOS after this block's snapshot.
        let at = rig.w + 100;
        rig.push(eos(at));
        for _ in 0..3 {
            let p = rig.step();
            assert_eq!(p.after, StreamState::Priming);
            assert_eq!(p.cause, None);
            assert_eq!(p.discard_to, None);
            assert_eq!(rig.r, r0);
            assert_eq!(rig.core.pending_events(), 1);
            assert!(rig.core.final_segment_pending());
        }
        rig.write(100);
        let p = rig.step();
        assert_final_segment_entry(&p, at);
        let (last, _) = rig.play_out();
        assert_eq!(last.after, StreamState::Idle);
        assert_eq!(rig.r, at);
    }

    #[test]
    fn foreign_reset_after_rebuffer_discards() {
        let mut rig = Rig::rebuffered(480);
        let at = rig.w;
        rig.push(reset(at, 2, 48_000));
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.rebind.is_some_and(|b| b.new_session && b.generation == 2));
        assert_eq!(p.discard_to, Some(Seek { to: at, phi: 0.0 }));
        assert_eq!(p.render_frames, 0);
        assert!(!rig.core.rebuffered_priming);
        // An EOS of the new session is handled as in any Priming.
        rig.write(100);
        rig.push(eos(rig.w));
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Idle, Some(Cause::EndOfStream))
        );
        assert_eq!(p.render_frames, 0);
    }

    #[test]
    fn short_final_segment_after_rebuffer_uses_min_of_ramps() {
        for b in [48, 480] {
            let mut rig = Rig::rebuffered(b);
            // 150 output frames (< 2F): the fade-in and fade-out overlap.
            let at = rig.r + 150;
            rig.push(eos(at));
            let start = rig.levels.len();
            let p = rig.step();
            assert_final_segment_entry(&p, at);
            if p.after == StreamState::Streaming {
                rig.play_out();
            }
            assert_eq!(rig.core.state(), StreamState::Idle);
            let tail = &rig.levels[start..];
            assert_eq!(*tail.iter().max().unwrap(), 75, "b {b}");
            assert_eq!(tail.iter().filter(|&&l| l > 0).count(), 150);
            assert_eq!(rig.max_step(), 1);
            assert_eq!(rig.r, at);
        }
    }

    #[test]
    fn ordinary_priming_exit_while_w_below_at_plays_through() {
        let mut rig = Rig::rebuffered(480);
        rig.phi = 0.25;
        rig.target = 100;
        let (r0, phi0) = (rig.r, rig.phi);
        let at = rig.w + 50;
        rig.push(eos(at));
        let t0 = rig.core.t;
        let p = rig.step();
        // A Start of Streaming, but with the final segment already latched
        // from the position before any skip (6e253b applies no skip then).
        assert_eq!(
            (p.before, p.after),
            (StreamState::Priming, StreamState::Streaming)
        );
        assert_eq!(p.cause, Some(Cause::Primed));
        assert_eq!(p.discard_to, None);
        assert_eq!(p.zero_from, Some(at));
        let z = out_frames_until(r0, phi0, 1.0, at);
        assert_eq!(rig.core.zero_at, Some(t0 + z));
        rig.write(50);
        let (last, frames) = rig.play_out();
        assert_eq!(last.after, StreamState::Idle);
        assert_eq!(frames + u64::from(p.render_frames), z);
        assert_eq!(rig.r, at);
        assert_eq!(rig.max_step(), 1);
        assert!(
            rig.plans
                .iter()
                .all(|p| p.cause != Some(Cause::FinalSegment))
        );
    }

    #[test]
    fn primed_exit_latches_the_final_segment_from_the_pre_skip_position() {
        let mut rig = Rig::rebuffered(480);
        rig.phi = 0.75;
        rig.target = 100;
        rig.rho = 1.000_3;
        let (r0, phi0) = (rig.r, rig.phi);
        let at = rig.w + 1;
        rig.push(eos(at));
        let t0 = rig.core.t;
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::Primed));
        assert!(p.zero_from.is_some());
        assert_eq!(p.discard_to, None);
        let z = t0 + out_frames_until(r0, phi0, p.rho, at);
        assert_eq!(rig.core.zero_at, Some(z));
        assert_eq!(p.env.zero_at, Some(z));
    }

    #[test]
    fn eos_then_reset_after_rebuffer_plays_out_then_primes() {
        let mut rig = Rig::rebuffered(480);
        let at1 = rig.w;
        rig.push(eos(at1));
        rig.write(700);
        let at2 = rig.w;
        rig.push(reset(at2, 1, 48_000));
        let p = rig.step();
        assert_final_segment_entry(&p, at1);
        let (last, _) = rig.play_out();
        assert_eq!(
            (last.after, last.cause),
            (StreamState::Idle, Some(Cause::EndOfStream))
        );
        assert_eq!(rig.r, at1);
        assert_eq!(rig.core.pending_events(), 1);
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.rebind.is_some_and(|b| !b.new_session));
        assert_eq!(p.discard_to, Some(Seek { to: at2, phi: 0.0 }));
        assert!(!rig.core.rebuffered_priming);
    }

    #[test]
    fn event_at_or_below_position_after_rebuffer_fade_discards() {
        for ev in [0, 1] {
            let mut rig = Rig::streaming(48, 3000);
            rig.rebuffer = true;
            assert_eq!(rig.stream_block().after, StreamState::Streaming);
            rig.rebuffer = false;
            rig.target = 1 << 40;
            // Latched re-buffer fade; the event's `at` is passed by R.
            let at = rig.r;
            rig.push(if ev == 0 {
                eos(at)
            } else {
                reset(at, 1, 48_000)
            });
            while rig.step().after == StreamState::Streaming {}
            assert_eq!(rig.core.state(), StreamState::Priming);
            assert!(rig.r > at);
            rig.phi = 0.5;
            let p = rig.step();
            assert_eq!(p.render_frames, 0);
            assert_eq!(p.discard_to, None);
            if ev == 0 {
                assert_eq!(
                    (p.after, p.cause),
                    (StreamState::Idle, Some(Cause::EndOfStream))
                );
            } else {
                assert_eq!(
                    (p.after, p.cause),
                    (StreamState::Priming, Some(Cause::Reset))
                );
            }
            assert!(!rig.core.rebuffered_priming);
        }
        // at = R exactly, φ > 0: at ≤ R + φ, so not a final segment.
        let mut rig = Rig::rebuffered(480);
        rig.phi = 0.5;
        let at = rig.r;
        rig.push(eos(at));
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Idle, Some(Cause::EndOfStream))
        );
        assert_eq!(p.render_frames, 0);
        assert!(!p.refill_history, "never entered Streaming: {p:?}");
        // at = R + 1 is past R + φ: a final segment of one frame.
        let mut rig = Rig::rebuffered(480);
        rig.phi = 0.5;
        let at = rig.r + 1;
        rig.push(eos(at));
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::EndOfStream));
        assert_eq!(p.after, StreamState::Idle);
        assert!(p.render_frames > 0, "{p:?}");
        assert_eq!(rig.r, at);
    }

    #[test]
    fn primed_exit_to_the_floor_streams_from_the_discarded_position() {
        let mut rig = Rig::new(48_000, 480);
        rig.write(50);
        rig.push(reset(80, 1, 48_000));
        rig.target = 10_000;
        assert_eq!(rig.step().discard_to, Some(Seek { to: 50, phi: 0.0 }));
        rig.phi = 0.5;
        rig.write(1000);
        rig.target = 500;
        let p = rig.step();
        assert_eq!(p.cause, Some(Cause::Primed));
        assert_eq!(p.discard_to, Some(Seek { to: 80, phi: 0.0 }));
        assert_eq!(rig.r, 80 + 480);
        assert_eq!(p.level(0), 1);
        // A front event latched in such a block would be timed from the
        // discarded position: check the core's view directly.
        let mut core = PlcCore::new(48_000);
        assert_no_alloc(|| core.push_event(reset(80, 1, 48_000)));
        let mut inp = BlockInput {
            w: 50,
            r: 50,
            phi: 0.5,
            rho: 1.0,
            b: 480,
            target_frames: 10_000,
            h: H,
            clocks_ready: true,
            rebuffer: false,
        };
        let mut plan = assert_no_alloc(|| core.block(&inp));
        assert_eq!(core.state(), StreamState::Priming);
        plan.rebind = None;
        inp.w = 1050;
        inp.target_frames = 500;
        let (mut r, mut phi, mut entered) = (50u64, 0.5f64, false);
        assert_no_alloc(|| core.silent_exit(&inp, &mut plan, &mut r, &mut phi, &mut entered));
        assert_eq!(core.state(), StreamState::Streaming);
        assert!(entered);
        assert_eq!(plan.discard_to, Some(Seek { to: 80, phi: 0.0 }));
        assert_eq!((r, phi), (80, 0.0));
    }

    // ---- Output device (re)open (§5.6.2) ---------------------------------------

    #[test]
    fn rebuffer_then_device_open_then_eos_discards_the_tail() {
        for held in [false, true] {
            // Re-buffer, then reopen, then an EOS with at > R + φ (W ≥ at).
            let mut rig = Rig::rebuffered(480);
            rig.phi = 0.25;
            let r0 = rig.r;
            let at = rig.w;
            assert!(at > r0 + 2000, "a real tail is buffered");
            if held {
                // The EOS was already held in the re-buffered Priming
                // (snapshot before ingest's write) when the device reopened.
                rig.w -= 10;
                rig.push(eos(at));
                assert_eq!(rig.step().after, StreamState::Priming);
                rig.w += 10;
            }
            rig.core.on_device_open(48_000);
            assert!(!rig.core.rebuffered_priming);
            if !held {
                rig.push(eos(at));
            }
            let start = rig.levels.len();
            let p = rig.step();
            // An ordinary Priming: discard to `at`, Idle, nothing played.
            assert_eq!(
                (p.before, p.after, p.cause),
                (
                    StreamState::Priming,
                    StreamState::Idle,
                    Some(Cause::EndOfStream)
                )
            );
            assert_eq!(p.render_frames, 0);
            assert!(!p.refill_history);
            assert_eq!(p.discard_to, Some(Seek { to: at, phi: 0.0 }));
            assert_eq!(rig.r, at);
            assert!(rig.levels[start..].iter().all(|&l| l == 0));
            assert!(
                rig.plans
                    .iter()
                    .all(|p| p.cause != Some(Cause::FinalSegment))
            );
        }
    }

    #[test]
    fn device_open_during_a_latched_final_segment_discards_it() {
        // Streaming with a final segment latched: the reopen drops the fade
        // and the EOS then discards as in Priming.
        let mut rig = Rig::streaming(48, 3000);
        let at = rig.w;
        rig.push(eos(at));
        assert_eq!(rig.step().after, StreamState::Streaming);
        rig.core.on_device_open(48_000);
        assert_eq!(rig.core.state(), StreamState::Priming);
        let p = rig.step();
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Idle, Some(Cause::EndOfStream))
        );
        assert_eq!(p.render_frames, 0);
        assert_eq!(rig.r, at);
    }

    // ---- Robustness ------------------------------------------------------------

    #[test]
    fn hostile_inputs_never_panic() {
        let mut rig = Rig::streaming(480, 3000);
        for rho in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0] {
            rig.rho = rho;
            let p = rig.stream_block();
            assert_eq!(p.rho, 1.0);
        }
        rig.rho = 1.0;
        for phi in [f64::NAN, -1.0, 1.0, 7.5, f64::INFINITY] {
            rig.phi = phi;
            let _ = rig.stream_block();
        }
        rig.phi = 0.0;
        rig.r = rig.w + 1000; // r > w
        let _ = rig.step();
        let core = &mut rig.core;
        assert_no_alloc(|| {
            for b in [0, 1, u32::MAX] {
                for rho in [1e-300, 1e300, f64::MAX, f64::MIN_POSITIVE] {
                    let inp = BlockInput {
                        w: u64::MAX,
                        r: u64::MAX - 1,
                        phi: 0.5,
                        rho,
                        b,
                        target_frames: u64::MAX,
                        h: u32::MAX,
                        clocks_ready: true,
                        rebuffer: false,
                    };
                    let p = core.block(&inp);
                    let _ = p.level(u64::MAX);
                    let mut g = [0.0f32; 8];
                    p.gains(&mut g);
                    core.push_event(eos(0));
                    core.push_event(reset(u64::MAX, 9, 0));
                    core.push_event(IngestEvent::Gap {
                        at: u64::MAX,
                        len: u32::MAX,
                    });
                }
            }
        });
    }

    #[test]
    fn dropped_events_wrap_at_u64_max() {
        let mut rig = Rig::streaming(480, 3000);
        let at = rig.w + 1_000_000;
        for i in 0..SLOT_EVENT_CAPACITY as u64 {
            assert_eq!(rig.push(eos(at + i)), Pushed::Queued);
        }
        rig.core.dropped = u64::MAX;
        assert_eq!(rig.push(eos(at + 999)), Pushed::Overflow);
        assert_eq!(rig.core.dropped_events(), 0);
    }

    #[test]
    fn full_pending_buffer_keeps_newest_reset() {
        let mut rig = Rig::streaming(480, 3000);
        let at = rig.w + 1_000_000;
        // A far-off EOS holds the front; fill the buffer behind it.
        for i in 0..SLOT_EVENT_CAPACITY as u64 {
            assert_eq!(rig.push(eos(at + i)), Pushed::Queued);
        }
        assert_eq!(rig.push(eos(at + 999)), Pushed::Overflow);
        assert_eq!(rig.push(reset(at + 1000, 7, 48_000)), Pushed::Overflow);
        assert_eq!(rig.core.dropped_events(), 2);
        assert_eq!(rig.core.pending_events(), SLOT_EVENT_CAPACITY);
        assert_eq!(
            rig.push(IngestEvent::Gap { at: 5, len: 6 }),
            Pushed::Gap { at: 5, len: 6 }
        );
        // Drain: the last pending event is the Reset for generation 7.
        rig.w = at + 2000;
        let mut last_rebind = None;
        for _ in 0..10_000 {
            let p = rig.step();
            last_rebind = p.rebind.or(last_rebind);
            if rig.core.pending_events() == 0 && p.after != StreamState::Streaming {
                break;
            }
        }
        assert_eq!(rig.core.pending_events(), 0);
        assert_eq!(last_rebind.map(|b| b.generation), Some(7));
        assert_eq!(rig.core.state(), StreamState::Priming);
    }

    // ---- TH-14 property test ----------------------------------------------------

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

        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[derive(Debug, Default)]
    struct Coverage {
        states: [u64; 5],
        causes: [u64; 8],
        device_opens: u64,
        restarts: u64,
        timeline_restarts: u64,
        silent_resume_resets: u64,
        rebinds: u64,
        new_sessions: u64,
        multi_block_fades: u64,
    }

    fn state_ix(s: StreamState) -> usize {
        ALL.iter().position(|&x| x == s).unwrap()
    }

    fn cause_ix(c: Cause) -> usize {
        match c {
            Cause::Primed => 0,
            Cause::Resumed => 1,
            Cause::LowWatermark => 2,
            Cause::Rebuffer => 3,
            Cause::EndOfStream => 4,
            Cause::Reset => 5,
            Cause::DebtLimit => 6,
            Cause::FinalSegment => 7,
        }
    }

    /// One random run: a writer with bursts, stalls, gaps, EOS, Resets,
    /// new sessions and restart handling, and the model consumer. Checks
    /// TH-14 on the integer numerators and the structural invariants.
    fn run_random(seed: u64, fs_out: u32, b: u32, blocks: usize, cov: &mut Coverage) {
        let mut rng = Rng(seed ^ (u64::from(fs_out) << 20) ^ u64::from(b));
        let mut fs_out = fs_out;
        let mut f = fade_frames(fs_out);
        let mut core = PlcCore::new(fs_out);
        let mut queue: VecDeque<IngestEvent> = VecDeque::new();
        let (mut w, mut r, mut phi) = (0u64, 0u64, 0.0f64);
        let mut generation = 1u32;
        let mut fs_in = 48_000u32;
        let mut new_timeline = true;
        let mut silent_for = 0u32;
        let mut credit = 0.0f64;
        let mut restart: Option<u32> = None;
        let mut prev_level = 0u32;
        let mut fade_blocks = 0u32;
        let mut gains = vec![0.0f32; b as usize];

        let write = |n: u64,
                     w: &mut u64,
                     queue: &mut VecDeque<IngestEvent>,
                     new_timeline: &mut bool,
                     generation: u32,
                     fs_in: u32,
                     restart: &mut Option<u32>| {
            if n == 0 {
                return;
            }
            if restart.take() == Some(generation) {
                *new_timeline = true;
            }
            if *new_timeline {
                queue.push_back(reset(*w, generation, fs_in));
                *new_timeline = false;
            }
            *w += n;
        };

        for _ in 0..blocks {
            // Output device (re)open between blocks, sometimes at a new rate.
            if rng.permille(3) {
                fs_out = [44_100, 48_000, 96_000][rng.below(3) as usize];
                f = fade_frames(fs_out);
                let before = core.state();
                {
                    let core = &mut core;
                    assert_no_alloc(|| core.on_device_open(fs_out));
                }
                let want = match before {
                    StreamState::Streaming | StreamState::Concealing => StreamState::Priming,
                    s => s,
                };
                assert_eq!(core.state(), want);
                assert_eq!(core.level(), 0);
                assert_eq!(core.fade_len(), f);
                assert!(!core.rebuffered_priming);
                // The new device starts silent.
                prev_level = 0;
                cov.device_opens += 1;
            }
            // Writer, before the snapshot.
            let ratio = f64::from(fs_in) / f64::from(fs_out);
            if silent_for > 0 {
                silent_for -= 1;
            } else {
                credit += ratio * f64::from(b) * (0.9 + 0.2 * rng.unit());
                if rng.permille(300) {
                    let n = credit.floor() as u64;
                    credit -= n as f64;
                    write(
                        n,
                        &mut w,
                        &mut queue,
                        &mut new_timeline,
                        generation,
                        fs_in,
                        &mut restart,
                    );
                }
            }
            match rng.below(1000) {
                0..=7 => silent_for = rng.below(60) as u32,
                8..=12 => {
                    if !new_timeline {
                        queue.push_back(eos(w));
                        new_timeline = true;
                        silent_for = rng.below(30) as u32;
                    }
                }
                13..=16 => {
                    fs_in = [44_100, 48_000, 96_000][rng.below(3) as usize];
                    new_timeline = true;
                }
                17..=18 => {
                    generation = generation.wrapping_add(1).max(1);
                    new_timeline = true;
                }
                19..=21 => {
                    // EOS-marker timeline.
                    queue.push_back(reset(w, generation, fs_in));
                    w += 1;
                    queue.push_back(eos(w));
                    new_timeline = true;
                }
                22..=40 => {
                    if !new_timeline {
                        let len = 1 + rng.below(400);
                        queue.push_back(IngestEvent::Gap {
                            at: w,
                            len: len as u32,
                        });
                        w += len;
                    }
                }
                41..=60 => {
                    let n = rng.below(4 * u64::from(b));
                    write(
                        n,
                        &mut w,
                        &mut queue,
                        &mut new_timeline,
                        generation,
                        fs_in,
                        &mut restart,
                    );
                }
                _ => {}
            }

            let snapshot = w;
            // Sometimes the writer runs between the snapshot and the drain.
            if rng.permille(100) {
                let n = rng.below(2 * u64::from(b));
                write(
                    n,
                    &mut w,
                    &mut queue,
                    &mut new_timeline,
                    generation,
                    fs_in,
                    &mut restart,
                );
                if rng.permille(300) && !new_timeline {
                    queue.push_back(eos(w));
                    new_timeline = true;
                }
            }

            let bound_fs = core.fs_in();
            let w_low = core.w_low(b, H);
            let rho = match rng.below(100) {
                0 => f64::NAN,
                1 => -1.0,
                2 => 0.0,
                3 => f64::INFINITY,
                _ => f64::from(bound_fs) / f64::from(fs_out) * (1.0 + (rng.unit() - 0.5) * 0.004),
            };
            let inp = BlockInput {
                w: snapshot,
                r,
                phi,
                rho,
                b,
                target_frames: w_low + rng.below(2 * u64::from(b)),
                h: H,
                clocks_ready: rng.permille(800),
                rebuffer: rng.permille(10),
            };
            let before_gen = core.generation();
            let flag_before = core.rebuffered_priming;
            let events: Vec<IngestEvent> = queue.drain(..).collect();
            {
                let core = &mut core;
                assert_no_alloc(|| {
                    for ev in &events {
                        let pushed = core.push_event(*ev);
                        assert_eq!(
                            matches!(ev, IngestEvent::Gap { .. }),
                            matches!(pushed, Pushed::Gap { .. })
                        );
                    }
                });
            }
            // A known end of timeline is pending and no watermark fade is
            // already latched.
            let final_pending = core.front().is_some() && core.fading_to != Some(Pending::Conceal);
            let front_at = core.front().map(|ev| match ev {
                IngestEvent::Reset { at, .. }
                | IngestEvent::EndOfStream { at }
                | IngestEvent::Gap { at, .. } => at,
            });
            // A final segment held in a Priming entered by a re-buffer.
            let held = core.held_final_segment(r);
            let pending_before = core.pending_events();
            let plan = {
                let core = &mut core;
                let gains = &mut gains;
                assert_no_alloc(|| {
                    let p = core.block(&inp);
                    p.gains(gains);
                    p
                })
            };

            // ---- Invariants ----
            assert_eq!(plan.render_frames + plan.silent_frames, b);
            assert_eq!(plan.fade_len(), f);
            if plan.after == StreamState::Streaming {
                assert_eq!(plan.silent_frames, 0, "{plan:?}");
            }
            if plan.render_frames > 0 {
                assert!(
                    plan.before == StreamState::Streaming || plan.refill_history,
                    "{plan:?}"
                );
            }
            assert!(
                !(plan.cause == Some(Cause::Primed) && plan.rebind.is_some()),
                "Primed in a rebind block: {plan:?}"
            );
            if plan.rebind.is_some() {
                assert_ne!(plan.after, StreamState::Streaming, "{plan:?}");
            }
            // §5.5.3 final segment after a re-buffer: only from a Priming
            // entered by a re-buffer, never with a rebind, no discard.
            if plan.cause == Some(Cause::FinalSegment) {
                assert!(flag_before, "{plan:?}");
                assert_eq!(plan.before, StreamState::Priming);
                assert_eq!(plan.rebind, None);
                assert_eq!(plan.discard_to, None);
                assert!(plan.refill_history && plan.zero_from.is_some());
                assert!(!plan.rebuffered);
                // Entered only once the snapshot covers the segment.
                assert!(inp.w >= plan.zero_from.unwrap_or(u64::MAX), "{plan:?}");
            }
            // While a final segment is held, nothing past R is discarded
            // and the event stays queued.
            if held.is_some() {
                assert_eq!(plan.discard_to, None, "{plan:?}");
                if plan.cause.is_none() {
                    assert_eq!(plan.after, StreamState::Priming, "{plan:?}");
                    assert_eq!(core.pending_events(), pending_before, "{plan:?}");
                }
            }
            // §5.5.3: whenever a block renders while an end of timeline is
            // pending, the frames from its `at` read as zeros, also when an
            // earlier fade-out was already latched.
            if plan.render_frames > 0 && front_at.is_some() {
                assert_eq!(plan.zero_from, front_at, "{plan:?}");
            }
            // The flag lives only in a Priming entered by a re-buffer, and
            // is cleared by every Priming exit and every applied event.
            if core.rebuffered_priming {
                assert_eq!(plan.after, StreamState::Priming, "{plan:?}");
                assert!(flag_before || plan.rebuffered, "{plan:?}");
                assert!(plan.rebind.is_none(), "{plan:?}");
                assert_ne!(plan.cause, Some(Cause::EndOfStream));
            }
            if let Some(g) = plan.restart_request {
                assert_eq!(plan.before, StreamState::Concealing);
                assert_eq!(plan.after, StreamState::Stalled);
                assert_eq!(Some(g), before_gen);
                cov.restarts += 1;
                restart = Some(g);
            }
            if plan.after == StreamState::Concealing && plan.before == StreamState::Streaming {
                assert!(plan.underrun);
            }
            // 2161ad: `restarted` is exactly a same-generation Reset applied
            // in a Streaming run that played something (the block started
            // in Streaming, or rendered frames), and never shares a block
            // with the other two break counts.
            let streamed = plan.before == StreamState::Streaming || plan.render_frames > 0;
            assert_eq!(
                plan.restarted,
                streamed && plan.rebind.is_some_and(|rb| !rb.new_session),
                "{plan:?}"
            );
            if plan.rebind.is_some_and(|rb| !rb.new_session)
                && plan.refill_history
                && plan.render_frames == 0
                && plan.before != StreamState::Streaming
            {
                cov.silent_resume_resets += 1;
            }
            if plan.restarted {
                assert_eq!(plan.cause, Some(Cause::Reset), "{plan:?}");
                assert_eq!(plan.after, StreamState::Priming, "{plan:?}");
                assert!(!plan.underrun && !plan.rebuffered, "{plan:?}");
                cov.timeline_restarts += 1;
            }
            if final_pending && plan.before == StreamState::Streaming {
                assert!(!plan.underrun, "no Concealing during a final segment");
            }
            // TH-14 on integer numerators, and the f32 gains agree.
            for k in 0..u64::from(b) {
                let level = plan.level(k);
                assert!(level <= f);
                assert!(
                    level.abs_diff(prev_level) <= 1,
                    "seed {seed} fs_out {fs_out} b {b} k {k}: {prev_level} -> {level} {plan:?}"
                );
                if k >= u64::from(plan.render_frames) {
                    assert_eq!(level, 0);
                }
                assert_eq!(gains[k as usize], level as f32 / f as f32);
                prev_level = level;
            }
            if plan.after != StreamState::Streaming {
                assert_eq!(prev_level, 0);
                assert_eq!(core.level(), 0);
            }
            if plan.before == StreamState::Streaming
                && plan.after == StreamState::Streaming
                && plan.level(u64::from(b).saturating_sub(1)) < f
                && plan.cause.is_none()
            {
                fade_blocks += 1;
            } else {
                if fade_blocks > 1 {
                    cov.multi_block_fades += 1;
                }
                fade_blocks = 0;
            }

            // ---- Coverage ----
            cov.states[state_ix(plan.after)] += 1;
            if let Some(c) = plan.cause {
                cov.causes[cause_ix(c)] += 1;
            }
            if let Some(rb) = plan.rebind {
                cov.rebinds += 1;
                cov.new_sessions += u64::from(rb.new_session);
            }

            // ---- Model consumer ----
            if let Some(s) = plan.discard_to {
                if s.to > r {
                    r = s.to.min(w);
                }
                phi = s.phi;
            }
            let t = phi + plan.rho * f64::from(plan.render_frames);
            let r_end = r + t.floor() as u64;
            if plan.zero_from.is_none() {
                // Outside a final segment rendering stays within the
                // snapshot.
                assert!(
                    r_end <= inp.w,
                    "seed {seed} fs_out {fs_out} b {b}: render to {r_end} past w {} {plan:?}",
                    inp.w
                );
                r = r_end;
            } else {
                r = r_end.min(w);
            }
            phi = t - t.floor();
            if let Some(x) = plan.discard_after
                && x > r
            {
                r = x.min(w);
                phi = 0.0;
            }
        }
    }

    fn run_matrix(seed: u64, blocks: usize) -> Coverage {
        let mut cov = Coverage::default();
        for fs_out in [44_100, 48_000, 96_000, 192_000] {
            for b in [48, 128, 480, 1024] {
                run_random(seed, fs_out, b, blocks, &mut cov);
            }
        }
        cov
    }

    // ---- Service pass and park (c2fa21) ------------------------------------

    /// The no-device service pass (c2fa21 decision 4): `b = 0`,
    /// `clocks_ready = false`, `target_frames = u64::MAX`.
    fn service_input(w: u64, r: u64) -> BlockInput {
        BlockInput {
            w,
            r,
            phi: 0.0,
            rho: 0.0,
            b: 0,
            target_frames: u64::MAX,
            h: H,
            clocks_ready: false,
            rebuffer: false,
        }
    }

    #[test]
    fn service_block_applies_events_never_leaves_priming_and_counts_nothing() {
        let mut core = PlcCore::new(48_000);
        assert!(matches!(
            core.push_event(reset(100, 1, 48_000)),
            Pushed::Queued
        ));
        let p = assert_no_alloc(|| core.block(&service_input(5000, 0)));
        assert_eq!(p.after, StreamState::Priming);
        assert_eq!(p.cause, Some(Cause::Reset));
        assert!(p.rebind.is_some_and(|r| r.generation == 1 && r.new_session));
        assert_eq!((p.render_frames, p.silent_frames), (0, 0));
        assert!(!p.refill_history && !p.underrun && !p.rebuffered);
        assert_eq!(p.restart_request, None);
        // Frames before Reset.at are discarded; none after it.
        assert_eq!(p.discard_to, Some(Seek { to: 100, phi: 0.0 }));
        // With plenty of data and no clocks it never exits Priming.
        for w in [5000, 50_000, 500_000] {
            let p = assert_no_alloc(|| core.block(&service_input(w, 100)));
            assert_eq!(p.after, StreamState::Priming, "{p:?}");
            assert_eq!(p.cause, None);
            assert_eq!(p.discard_to, None);
            assert_eq!((p.render_frames, p.silent_frames), (0, 0));
        }
        // An EndOfStream is applied (Idle, discard to its at), a later
        // Reset rebinds; nothing is counted.
        core.push_event(eos(7000));
        let p = assert_no_alloc(|| core.block(&service_input(8000, 100)));
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Idle, Some(Cause::EndOfStream))
        );
        assert_eq!(p.discard_to, Some(Seek { to: 7000, phi: 0.0 }));
        core.push_event(reset(9000, 1, 48_000));
        let p = assert_no_alloc(|| core.block(&service_input(9500, 7000)));
        assert_eq!(
            (p.after, p.cause),
            (StreamState::Priming, Some(Cause::Reset))
        );
        assert!(p.rebind.is_some_and(|r| !r.new_session));
        assert_eq!(core.dropped_events(), 0);
        assert_eq!(core.pending_events(), 0);
        assert_eq!(core.level(), 0);
    }

    #[test]
    fn park_drops_binding_pending_and_fades_but_keeps_counters() {
        let mut rig = Rig::streaming(48, 2000);
        // A latched fade-out and pending events, plus one overflow.
        rig.push(eos(rig.r + 50_000));
        for i in 0..SLOT_EVENT_CAPACITY {
            rig.push(reset(rig.r + 60_000 + i as u64, 1, 48_000));
        }
        assert_eq!(rig.core.dropped_events(), 1);
        rig.stream_block();
        assert!(rig.core.level() > 0);
        let t_before = rig.core.t;
        let core = &mut rig.core;
        assert_no_alloc(|| core.park());
        assert_eq!(rig.core.state(), StreamState::Idle);
        assert_eq!(rig.core.generation(), None);
        assert_eq!(rig.core.fs_in(), 48_000);
        assert_eq!(rig.core.pending_events(), 0);
        assert_eq!(rig.core.level(), 0);
        assert_eq!(rig.core.debt(), 0.0);
        assert!(!rig.core.final_segment_pending());
        assert!(!rig.core.rebuffer_fade_latched());
        assert_eq!(rig.core.dropped_events(), 1, "counters kept");
        assert_eq!(rig.core.t, t_before, "time base kept");
        // Parked: silent, nothing rendered.
        let p = rig.stream_block();
        assert_eq!((p.after, p.render_frames), (StreamState::Idle, 0));
        // The next Reset, even of the same generation, is a new session.
        rig.push(reset(rig.w, 1, 44_100));
        let p = rig.step();
        assert!(p.rebind.is_some_and(|r| r.new_session && r.fs_in == 44_100));
        assert_eq!(p.after, StreamState::Priming);
    }

    #[test]
    fn th14_seeded_random_sequences() {
        let mut total = Coverage::default();
        for seed in [1, 2, 42, 0x5EED_0001] {
            let c = run_matrix(seed, 1500);
            for (t, n) in total.states.iter_mut().zip(c.states) {
                *t += n;
            }
            for (t, n) in total.causes.iter_mut().zip(c.causes) {
                *t += n;
            }
            total.restarts += c.restarts;
            total.timeline_restarts += c.timeline_restarts;
            total.silent_resume_resets += c.silent_resume_resets;
            total.rebinds += c.rebinds;
            total.new_sessions += c.new_sessions;
            total.multi_block_fades += c.multi_block_fades;
            total.device_opens += c.device_opens;
        }
        // Every state and cause was exercised.
        assert!(total.states.iter().all(|&n| n > 0), "{total:?}");
        assert!(total.causes.iter().all(|&n| n > 0), "{total:?}");
        assert!(total.restarts > 0 && total.new_sessions > 0, "{total:?}");
        assert!(total.timeline_restarts > 0, "{total:?}");
        // The resume-then-Reset-at-frame-0 case (2161ad Gate 2) occurs.
        assert!(total.silent_resume_resets > 0, "{total:?}");
        assert!(total.multi_block_fades > 0, "{total:?}");
        assert!(total.device_opens > 0, "{total:?}");
        // Optional extra seed: LANMIXER_PLC_SEED=<u64>.
        if let Ok(s) = std::env::var("LANMIXER_PLC_SEED") {
            let seed: u64 = s
                .parse()
                .unwrap_or_else(|e| panic!("LANMIXER_PLC_SEED={s:?} is not a u64: {e}"));
            run_matrix(seed, 5000);
        }
    }
}
