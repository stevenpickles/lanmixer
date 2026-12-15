//! Clock recovery (SPEC §5.6): timestamp DLLs on the arrival and render
//! timelines, the fill at a common instant, the burst estimator, the
//! adaptive buffer target and the PI trim loop.
//!
//! Pure logic: no clock reads (callers pass timestamps, monotonic ns, from
//! the one time base of §5.6.2), no allocation, no locks, no syscalls. All
//! state is `f64`; timestamps are `u64` ns and every `Δt` is an integer ns
//! difference converted to seconds. The only libm call is `sqrt`.
//!
//! # Threads and data flow
//!
//! * **Network thread**, one [`ArrivalClock`] per slot. Its
//!   [`ArrivalClock::hook`] is the [`ArrivalSink`] passed to
//!   `SlotIngest::on_datagram`. In `pre` it applies the §5.6.2 timeline-start
//!   rules (shift, re-phase with a provisional phase, re-initialise) and
//!   publishes the arrival DLL before the `Reset` is pushed. In `post` it
//!   feeds the DLL (burst merge, min-delay window, least-squares start-up)
//!   and the burst estimator, and publishes both before `W`.
//! * **Shared words**, one [`ClockShared`] per slot: a seqlock of atomics
//!   over the DLL tuple `has_point, p, r, t_p, σ_r`, and the burst word
//!   (`observed_burst` and `period`, u32 ns each, in one `AtomicU64`).
//! * **Render thread**: one [`RenderDll`] per output device
//!   ([`RenderDll::on_block`] first in every block, [`RenderDll::on_device_open`]
//!   on a (re)open), and one [`SlotClock`] per slot. Per block the consumer
//!   (6e253b) calls [`SlotClock::pre_block`] after draining the events
//!   (target, fill, re-buffer request, `clocks_ready` and this block's
//!   `ρ`; §5.5 steps 3-5), feeds the result into `plc::BlockInput`
//!   (`rho: pre.rho`), runs `PlcCore::block`, applies the start-of-Streaming
//!   skip (`plc::prime_skip`), then calls [`SlotClock::post_block`] (§5.5
//!   step 7) with `PlcCore::final_segment_pending` read after the block.
//!
//! # One-block `δ` lag (§5.5)
//!
//! The stream logic needs `ρ` from step 6 on, before the block's PI update
//! (step 7) has run, so the update gives the trim `δ` for the **next**
//! block. The lag is on `δ`, not on `ρ`: [`SlotClock::pre_block`] builds
//! this block's `ρ = ρ_nom·(1 + δ_prev)` ([`PreBlock::rho`]) from the
//! `fs_in` bound at the start of the block and the current `fs_out`, so a
//! rebind (which `PlcCore` applies in step 6 and which takes effect from the
//! next block) or a device reopen never leaves a `ρ` built from the old
//! rates. `δ_prev` is the `δ` that step 7 of the previous block left
//! ([`SlotClock::delta`]); it is 0 for a new slot, after a new generation
//! is bound and after [`SlotClock::on_device_open`], so `ρ = ρ_nom` then.
//! [`SlotClock::post_block`] returns nothing: the `δ` it leaves is
//! [`SlotClock::delta`], and TH-8/TH-9 are judged on that value.
//! Step 7's recomputed fill uses the same `ρ` as step 4.
//!
//! # Rulings (a24577 Gate 1 and worker)
//!
//! * The "filtered fill" telemetry (§5.12) is the §5.6.2 DLL fill
//!   ([`SlotClock::fill_ms`]).
//! * A new generation clears both arrival estimators (DLL and burst window);
//!   an epoch or rate change re-initialises the DLL at the next timeline
//!   start and keeps the burst window.
//! * Publication happens only at arrivals.
//! * A re-phase request (`RESET_STREAM`, or a start while Idle) whose
//!   datagram is dropped for overrun or event overflow is remembered and
//!   applied at the start that is carried out (ingest keeps the start
//!   pending but clears `idle`).
//! * The least-squares gains are used only while the age `T` is positive;
//!   with `T = 0` (coincident timestamps) the steady-state gains apply.
//! * Target changes after the first lock never touch the loop mode
//!   (c11f29 D5): the PI error is taken against a *setpoint* that ramps to
//!   the target at [`SETPOINT_RATE`], and the clock never re-acquires.
//!   The setpoint moves before the PI update of a block that updates.
//! * The clock requests a re-buffer only in Concealing, from the state
//!   (`target_frames - setpoint_frames ≥ 1 ms`), never in Streaming
//!   (c11f29 D4), except for the §5.6.3 fill bound after the first lock
//!   (709261). Before the first lock the setpoint is the target, so the
//!   pre-lock refill compares the target with the fill of the loop's last
//!   update instead (`≥` [`PRELOCK_REFILL_MS`], in Concealing only;
//!   dcf2fb), and the pre-lock backlog bound (d0e2a9) requests in
//!   Streaming when the unfiltered PI error has stayed above
//!   [`FILL_BOUND_MS`] for [`FILL_BOUND_HOLD_S`] of loop updates while the
//!   ring itself holds more than [`PRELOCK_RING_EXCESS_MS`] above the
//!   target. It is one-sided: a pre-lock deficit (a target rise in a
//!   playing stream) is followed at the acquisition clamp.
//! * An `fs_in` change within a generation clears the target state at the
//!   first target update whose `fs_in` differs from the previous update's;
//!   the lock is kept (§5.6.4, 8cf6ce).

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering, fence};

use crate::ingest::{Arrival, ArrivalPre, ArrivalSink};
use crate::plc::{Cause, StreamState, w_low_frames};

const NS_PER_S: f64 = 1e9;

/// DLL closed-loop bandwidth, Hz (§5.6.2).
pub const DLL_F3DB_HZ: f64 = 0.05;
/// DLL damping (§5.6.2).
pub const DLL_ZETA: f64 = 0.7;
/// Arrival measurements closer than this to the previous one belong to
/// the same burst (§5.6.2).
pub const BURST_MERGE_NS: u64 = 500_000;
/// Bound on each DLL's rate, relative to its nominal rate: after every loop
/// step `r` is clamped to `nominal·(1 ± DLL_RATE_BOUND)` (§5.6.2, 139eac).
pub const DLL_RATE_BOUND: f64 = 1000e-6;
/// Min-delay window length in mean point spacings (§5.6.2).
pub const WINDOW_SPACINGS: f64 = 16.0;
/// Min-delay window cap, s (§5.6.2).
pub const WINDOW_MAX_S: f64 = 0.1;
/// Gain of the mean point spacing average `S` (§5.6.2).
pub const SPACING_GAIN: f64 = 0.05;
/// Time constant of the `σ_e²` average, s (§5.6.2).
pub const SIGMA_E_TAU_S: f64 = 2.0;
/// Render gap (§5.6.2, *provisional*; a00397): a render block this long or
/// longer after the previous block's timestamp, ns. 100 ms is the largest
/// min-delay window ([`WINDOW_MAX_S`]).
pub const RENDER_GAP_NS: u64 = 100_000_000;
/// Catch-up restart (§5.6.2, *provisional*; 9d75c4): while the window after
/// a catch-up is open, a point that is this many mean point spacings `S`
/// less late than the window's reference (`X − X_ref − r·(t − t_ref) ≥
/// r·CATCH_UP_RESTART_SPACINGS·S`) shows that the backlog is still
/// draining: it restarts the window and becomes the reference.
pub const CATCH_UP_RESTART_SPACINGS: f64 = 0.5;
/// Catch-up pause (§5.6.2, *provisional*; 87c19f): a point that follows
/// its predecessor by `pause_len = max(CATCH_UP_PAUSE_WINDOWS·W,
/// CATCH_UP_PAUSE_SPACINGS·S)` or more, with `W = min(16·S, 0.1 s)` the
/// window length, is a *pause point*: during the catch-up and the window
/// after it, it (re)starts the window and becomes its reference, provided
/// the best point has gained half a period since the last such re-base (or
/// on credit, [`CATCH_UP_PAUSE_CREDIT`]); it never closes the window.
/// 21.3 ms at 128 frames, 42.7 ms at 256, 50 ms at 480 (48 kHz).
pub const CATCH_UP_PAUSE_WINDOWS: f64 = 0.5;
/// Catch-up pause floor in mean point spacings `S` (§5.6.2, *provisional*;
/// 87c19f): see [`CATCH_UP_PAUSE_WINDOWS`]. Bursts of up to 4 callbacks
/// (an interval of about `4·S`; `S` frozen at the gap can sit below the
/// period on a burst device, leaving a few per cent of margin) stay below
/// it; longer bursts are kept from re-basing for ever by the gain test.
/// At periods of 22.2 ms or more it is `RENDER_GAP` or more, and the rule
/// is off.
pub const CATCH_UP_PAUSE_SPACINGS: f64 = 4.5;
/// Catch-up pause credit (§5.6.2, *provisional*; 7e8817): a pause point
/// that the gain test refuses (see [`CATCH_UP_PAUSE_WINDOWS`]) still
/// re-bases if its predecessor is off the best point of the last pause
/// re-base the gain test allowed (see [`CATCH_UP_PAUSE_CREDIT_SPACINGS`]),
/// at most this many times between two such re-bases. A second pause
/// before the first is won back looks so; so does a short burst after a
/// long one, which is why it is a credit and not a rule: the credit comes
/// back only when the best point has gained, which a burst device never
/// does. A drop re-base ([`CATCH_UP_DROP_SPACINGS`]; 3c5627) on credit
/// spends the same credit.
pub const CATCH_UP_PAUSE_CREDIT: u32 = 1;
/// Catch-up pause credit threshold in mean point spacings `S` (§5.6.2,
/// *provisional*; 7e8817): a pause re-base on credit
/// ([`CATCH_UP_PAUSE_CREDIT`]) needs the pause point's predecessor to be
/// this far or more, either way in `X − r·t` (`r·0.05·S`), from the best
/// point of the last pause re-base the gain test allowed. On a device with
/// uniform bursts with start jitter below `0.05·S` every burst ends on that
/// point and the credit is not used (with more jitter it is, at most
/// [`CATCH_UP_PAUSE_CREDIT`] times between two gain-test re-bases); a catch-up's predecessor is on it only at the
/// block where the backlog of the last pause is won back.
pub const CATCH_UP_PAUSE_CREDIT_SPACINGS: f64 = 0.05;
/// Catch-up drop in mean point spacings `S` (§5.6.2, *provisional*;
/// 3c5627): a point offered after a render gap that follows its
/// predecessor by this many `S` or more and is kept without a re-base is a
/// *drop point*; if the next point follows it by `S/2` or more but less
/// than this, the pause was a short one in a slow catch-up (a burst's next
/// callback comes back to back), and that point re-bases the open window
/// as a pause point does, by the gain test or on the credit it shares with
/// the pause rule ([`CATCH_UP_PAUSE_CREDIT`]).
pub const CATCH_UP_DROP_SPACINGS: f64 = 1.5;

/// Acquisition bandwidth, Hz, and design damping (§5.6.3).
pub const ACQ_F3DB_HZ: f64 = 1.0;
/// Acquisition design damping.
pub const ACQ_ZETA: f64 = 0.8;
/// Acquisition trim clamp (fraction; 2000 ppm).
pub const ACQ_CLAMP: f64 = 2000e-6;
/// Acquisition slew limit (fraction per s; 20000 ppm/s).
pub const ACQ_SLEW: f64 = 20_000e-6;
/// Tracking bandwidth, Hz (§5.6.3).
pub const TRK_F3DB_HZ: f64 = 0.065;
/// Tracking design damping.
pub const TRK_ZETA: f64 = 1.2;
/// Tracking error low-pass time constant, s.
pub const TRK_ERR_TAU_S: f64 = 1.0;
/// Tracking trim clamp (fraction; 500 ppm).
pub const TRK_CLAMP: f64 = 500e-6;
/// Tracking slew limit (fraction per s; 8 ppm/s).
pub const TRK_SLEW: f64 = 8e-6;
/// Minimum time in acquisition before the lock hold counts, s.
pub const LOCK_MIN_S: f64 = 0.5;
/// Lock hold, s.
pub const LOCK_HOLD_S: f64 = 0.5;
/// Lock error bound on the 0.5 s error average, ms.
pub const LOCK_ERR_MS: f64 = 0.01;
/// Lock bound on the DLL lock statistic (fraction; 2.5 ppm).
pub const LOCK_SIGMA: f64 = 2.5e-6;
/// Time constant of the error average `ē`, s.
pub const ERR_AVG_S: f64 = 0.5;

/// Burst-estimator window, ns of active time (§5.6.4; c11f29 D3: 600 s).
pub const BURST_WINDOW_NS: u64 = 600_000_000_000;
/// Bucket width of the burst window, ns (100 buckets of 6 s): an interval
/// leaves the window between 594 s and 600 s of active time after it was
/// recorded.
pub const BURST_BUCKET_NS: u64 = BURST_WINDOW_NS / BURST_BUCKETS as u64;
const BURST_BUCKETS: usize = 100;
/// The hint counts in `observed_burst` until this much active time exists,
/// ns (§5.6.4).
pub const HINT_ACTIVE_NS: u64 = 10_000_000_000;
/// Upper bound of `observed_burst`, `period`, the hint and the burst seed,
/// ns (50 ms).
pub const BURST_MAX_NS: u32 = 50_000_000;
/// Dead-band of the carried lateness, ns (§5.6.4; story efd07a;
/// *provisional*, Appendix B.1): lateness of the write index up to this
/// much adds nothing to a recorded interval. The minimum head
/// ([`MIN_HEAD_NS`]) already covers lateness of that size, and with it a
/// stream whose bursts stay within 2 ms of the line records its raw
/// intervals exactly.
pub const CARRY_DEADBAND_NS: u64 = 2_000_000;
/// Leak of the carried lateness, ppm of each interval (§5.6.4; story
/// efd07a; *provisional*, Appendix B.1): the DLL rate bound (1000 ppm), so
/// a sender clock up to that much slow does not accumulate lateness.
pub const LATE_LEAK_PPM: u64 = 1_000;
/// Intervals kept for the burst-period median.
pub const PERIOD_INTERVALS: usize = 32;
/// Below this many intervals the period is the hint.
pub const PERIOD_MIN_INTERVALS: usize = 8;
/// Intervals shorter than this do not feed the period median, ns.
pub const PERIOD_MIN_INTERVAL_NS: u32 = 500_000;
/// Jitter allowance of the shift plausibility test, ns (§5.6.2).
pub const PLAUSIBLE_MARGIN_NS: u64 = 10_000_000;
/// `plan_ms` cap, ns (§5.6.4).
pub const PLAN_CAP_NS: u64 = 100_000_000;
/// `plan_ms` margin, ns (§5.6.4).
pub const PLAN_MARGIN_NS: u64 = 2_000_000;
/// Minimum fresh head, ns (§5.6.4; 64caf1 raised it from 1 ms).
pub const MIN_HEAD_NS: u64 = 2_000_000;
/// Maximum fresh head, ns (§5.6.4; c11f29 D2).
pub const MAX_HEAD_NS: u64 = 10_000_000;
/// Fall hold of the target hysteresis, s (§5.6.4).
pub const FALL_HOLD_S: u64 = 20;
/// Largest rate at which the setpoint moves towards the target after the
/// first lock, as a fraction of `fs_in` per second of blocks with a PI
/// update: 5e-5 is 0.05 ms/s (§5.6.3; c11f29 D5).
pub const SETPOINT_RATE: f64 = 5e-5;
/// Re-buffer threshold: in Concealing the clock requests a re-buffer when
/// `target_frames - setpoint_frames` is at least `round(fs_in / 1000)`
/// frames, 1 ms (§5.5.2; c11f29 D4).
pub const REBUFFER_MIN_MS: u32 = 1;
/// Fill bound after the first lock: a filtered fill error `|e_f|` above
/// this, held for [`FILL_BOUND_HOLD_S`], requests a re-prime, ms (§5.6.3
/// "Fill bound"; *provisional*, Appendix B.1; story 709261).
pub const FILL_BOUND_MS: f64 = 10.0;
/// How long `|e_f|` must stay above [`FILL_BOUND_MS`], in blocks with a
/// loop update, before the fill bound requests a re-prime, s (§5.6.3;
/// *provisional*).
pub const FILL_BOUND_HOLD_S: f64 = 0.5;
/// Render time from the block that applied a fill-bound re-prime before
/// the rule may request the next one in the same generation, s (§5.6.3;
/// *provisional*).
pub const FILL_REPRIME_SPACING_S: f64 = 10.0;
/// Pre-lock backlog bound (story d0e2a9): before the first lock the
/// fill-bound hold counts only blocks in which the ring itself, `W − (R +
/// φ) − target_frames` at the position the block rendered from, is more
/// than this above the target, ms (§5.6.3 "Fill bound", "Before the first
/// lock"; *provisional*, Appendix B.1). A reading above the ring (a fill
/// estimate error) therefore never re-primes; a real backlog is in the ring.
pub const PRELOCK_RING_EXCESS_MS: f64 = 5.0;
/// Pre-lock refill: before the first lock, in Concealing, the clock
/// requests a re-buffer when the applied target is at least
/// `round(PRELOCK_REFILL_MS × fs_in / 1000)` frames above the fill of the
/// last block in which the loop updated, ms (§5.5.2 "Re-buffer", §5.6.3;
/// *provisional*, Appendix B.1; story dcf2fb).
pub const PRELOCK_REFILL_MS: f64 = 5.0;
/// Seqlock reader retries after the first attempt (a24577 decision 4).
pub const SEQLOCK_RETRIES: usize = 4;

/// `κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`: closed-loop −3 dB bandwidth over
/// natural frequency of the second-order loop (§5.6.2).
#[must_use]
pub fn kappa(zeta: f64) -> f64 {
    let a = 1.0 + 2.0 * zeta * zeta;
    (a + (a * a + 1.0).sqrt()).sqrt()
}

/// Natural angular frequency `ω = 2π·f3dB/κ(ζ)`, rad/s.
#[must_use]
pub fn omega(f3db: f64, zeta: f64) -> f64 {
    2.0 * PI * f3db / kappa(zeta)
}

/// DLL gains per unit time `(K1, K2) = (2ζω, ω²)`, in s⁻¹ and s⁻²
/// (0.2147 and 0.02351).
#[must_use]
pub fn dll_gains() -> (f64, f64) {
    let w = omega(DLL_F3DB_HZ, DLL_ZETA);
    (2.0 * DLL_ZETA * w, w * w)
}

/// `a - b` in seconds, from an integer ns difference (wrapping, signed).
fn secs(a: u64, b: u64) -> f64 {
    (a.wrapping_sub(b) as i64) as f64 / NS_PER_S
}

// ---------------------------------------------------------------- DLL

/// A `(time, cumulative frames)` point.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    t: u64,
    x: f64,
}

/// Where a DLL is in its life (§5.6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DllPhase {
    /// Re-initialised (or new): no point; the next offered point seeds it.
    Empty,
    /// Re-phased: rate, gains state, `σ_e²` and `S` kept; no point until
    /// the next offered point, which sets the provisional phase.
    Rephased,
    /// Has a point: `Ŵ(t)` is defined.
    Live,
    /// After a render gap (render DLL only, §5.6.2): rate, gains state,
    /// `σ_e²` and `S` kept; no point until the window after the catch-up
    /// closes and its best point sets the phase.
    CatchUp,
}

/// The published DLL tuple (§5.6.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DllSnapshot {
    /// The DLL has a point; `p`, `r` and `t_p_ns` are meaningful.
    pub has_point: bool,
    /// Frames at `t_p_ns` on the tracked line.
    pub p: f64,
    /// Rate, frames per second.
    pub r: f64,
    /// Time of `p`, monotonic ns.
    pub t_p_ns: u64,
    /// Relative standard error of `r` (infinite while `n < 3`).
    pub sigma_r: f64,
}

impl DllSnapshot {
    /// No point.
    pub const NONE: Self = Self {
        has_point: false,
        p: 0.0,
        r: 0.0,
        t_p_ns: 0,
        sigma_r: f64::INFINITY,
    };

    /// The line at `t_ns`, if the snapshot has a point.
    #[must_use]
    pub fn eval(&self, t_ns: u64) -> Option<f64> {
        self.has_point
            .then(|| self.p + self.r * secs(t_ns, self.t_p_ns))
    }
}

/// Second-order DLL over `(time, cumulative frames)` points with a burst
/// merge (arrival side), a min-delay window, least-squares start-up, a rate
/// bound ([`DLL_RATE_BOUND`]) and the three timeline-start updates of
/// §5.6.2. Ported from the S4 spike (`spikes/s4-clock-asrc/src/clock.rs`)
/// without the blend, `ls_max_s` and the single-point re-seed.
#[derive(Debug, Clone)]
pub struct Dll {
    nominal: f64,
    k1: f64,
    k2: f64,
    merge: bool,
    phase: DllPhase,
    /// The phase came from a provisional point; the first window close
    /// overwrites it instead of stepping the loop.
    provisional: bool,
    p: f64,
    r: f64,
    t_p: u64,
    n: u64,
    age: f64,
    var: f64,
    last_meas: Option<u64>,
    pending: Option<Point>,
    last_offer: Option<u64>,
    spacing: Option<f64>,
    win_start: u64,
    best: Option<Point>,
    last_ls: bool,
    /// [`DllPhase::CatchUp`]: the start of the window that follows the
    /// catch-up, once the catch-up is over.
    catch_up_win: Option<u64>,
    /// [`DllPhase::CatchUp`] with the window open: the reference point of
    /// the restart test ([`CATCH_UP_RESTART_SPACINGS`]), the best point
    /// collected when the window (last) started.
    catch_up_ref: Option<Point>,
    /// [`DllPhase::CatchUp`]: the best point collected when a pause point
    /// last re-based the window with the gain test (87c19f); a pause point
    /// re-bases again only once the best point has gained half a period on
    /// it, or on credit.
    catch_up_pause_best: Option<Point>,
    /// [`DllPhase::CatchUp`]: the last point offered since the gap
    /// (7e8817), the predecessor of the next one.
    catch_up_prev: Option<Point>,
    /// [`DllPhase::CatchUp`]: pause re-bases on credit since the last one
    /// the gain test allowed ([`CATCH_UP_PAUSE_CREDIT`]; 7e8817).
    catch_up_credit_used: u32,
    /// [`DllPhase::CatchUp`]: the previous point offered since the gap was
    /// a drop point ([`CATCH_UP_DROP_SPACINGS`]; 3c5627).
    catch_up_drop: bool,
}

impl Dll {
    /// An arrival DLL (burst merge on) with nominal rate `fs_in`.
    #[must_use]
    pub fn arrival(fs_in: u32) -> Self {
        Self::new(f64::from(fs_in), true)
    }

    /// A render DLL (no burst merge) with nominal rate `fs_out`.
    #[must_use]
    pub fn render(fs_out: u32) -> Self {
        Self::new(f64::from(fs_out), false)
    }

    fn new(nominal: f64, merge: bool) -> Self {
        let (k1, k2) = dll_gains();
        Self {
            nominal,
            k1,
            k2,
            merge,
            phase: DllPhase::Empty,
            provisional: false,
            p: 0.0,
            r: nominal,
            t_p: 0,
            n: 0,
            age: 0.0,
            var: 0.0,
            last_meas: None,
            pending: None,
            last_offer: None,
            spacing: None,
            win_start: 0,
            best: None,
            last_ls: false,
            catch_up_win: None,
            catch_up_ref: None,
            catch_up_pause_best: None,
            catch_up_prev: None,
            catch_up_credit_used: 0,
            catch_up_drop: false,
        }
    }

    /// Life phase.
    #[must_use]
    pub fn phase(&self) -> DllPhase {
        self.phase
    }

    /// `true` while `Ŵ(t)` (or `Ŷ(t)`) is defined.
    #[must_use]
    pub fn has_point(&self) -> bool {
        self.phase == DllPhase::Live
    }

    /// The current phase is still the provisional one of a re-phase.
    #[must_use]
    pub fn is_provisional(&self) -> bool {
        self.provisional
    }

    /// Rate `r`, frames per second.
    #[must_use]
    pub fn rate(&self) -> f64 {
        self.r
    }

    /// Points that reached the loop, `n` (the seed counts).
    #[must_use]
    pub fn points(&self) -> u64 {
        self.n
    }

    /// Age `T`, s: the sum of `Δt` over the points that reached the loop.
    #[must_use]
    pub fn age_s(&self) -> f64 {
        self.age
    }

    /// Mean point spacing `S`, s (`None` until the first interval).
    #[must_use]
    pub fn spacing_s(&self) -> Option<f64> {
        self.spacing
    }

    /// Time of the last measurement, ns.
    #[must_use]
    pub fn last_measurement(&self) -> Option<u64> {
        self.last_meas
    }

    /// The last loop step used the least-squares gains.
    #[must_use]
    pub fn last_step_least_squares(&self) -> bool {
        self.last_ls
    }

    /// `σ_r = σ_e·√(12/(n·T²)) / r`; infinite while `n < 3` or `T = 0`.
    #[must_use]
    pub fn sigma_r(&self) -> f64 {
        if self.n < 3 || self.age <= 0.0 || self.r <= 0.0 {
            return f64::INFINITY;
        }
        self.var.sqrt() * (12.0 / (self.n as f64 * self.age * self.age)).sqrt() / self.r
    }

    /// The tracked line at `t_ns`, if the DLL has a point.
    #[must_use]
    pub fn eval(&self, t_ns: u64) -> Option<f64> {
        self.has_point()
            .then(|| self.p + self.r * secs(t_ns, self.t_p))
    }

    /// The published tuple.
    #[must_use]
    pub fn snapshot(&self) -> DllSnapshot {
        if self.has_point() {
            DllSnapshot {
                has_point: true,
                p: self.p,
                r: self.r,
                t_p_ns: self.t_p,
                sigma_r: self.sigma_r(),
            }
        } else {
            DllSnapshot {
                sigma_r: self.sigma_r(),
                r: self.r,
                ..DllSnapshot::NONE
            }
        }
    }

    /// One measurement: time `t_ns`, cumulative frames `x` (the write index
    /// after the write, or the output frames before the block).
    pub fn measure(&mut self, t_ns: u64, x: f64) {
        let pt = Point { t: t_ns, x };
        let same_burst = self.merge
            && self
                .last_meas
                .is_some_and(|l| t_ns.saturating_sub(l) < BURST_MERGE_NS);
        self.last_meas = Some(t_ns);
        if same_burst {
            self.pending = Some(pt);
            return;
        }
        if let Some(b) = self.pending.take() {
            self.offer(b);
        }
        if self.merge {
            self.pending = Some(pt);
        } else {
            self.offer(pt);
        }
    }

    /// Shift by `-fd` frames: `p`, the pending burst point, the window's
    /// best point and the catch-up reference. Rate, gains, age, `S`, `σ_e²`
    /// and window are kept. Only the arrival DLL is shifted today and only
    /// the render DLL is ever in [`DllPhase::CatchUp`], so the reference is
    /// moved for the invariant's sake, not for a caller (87c19f).
    pub fn shift(&mut self, fd: f64) {
        self.p -= fd;
        if let Some(b) = &mut self.pending {
            b.x -= fd;
        }
        if let Some(b) = &mut self.best {
            b.x -= fd;
        }
        if let Some(b) = &mut self.catch_up_ref {
            b.x -= fd;
        }
        if let Some(b) = &mut self.catch_up_pause_best {
            b.x -= fd;
        }
        if let Some(b) = &mut self.catch_up_prev {
            b.x -= fd;
        }
    }

    /// Re-phase (§5.6.2): keep `r`, `n`, `T`, `σ_e²` and `S`; drop the
    /// pending burst point and the window's best point; no point until the
    /// next offered point. An `Empty` DLL stays re-initialised.
    pub fn rephase(&mut self) {
        match self.phase {
            DllPhase::Empty => self.reinit(self.nominal),
            DllPhase::Rephased | DllPhase::Live | DllPhase::CatchUp => {
                self.phase = DllPhase::Rephased;
                self.provisional = false;
                self.pending = None;
                self.best = None;
                self.catch_up_win = None;
                self.catch_up_ref = None;
                self.catch_up_pause_best = None;
                self.catch_up_prev = None;
                self.catch_up_credit_used = 0;
                self.catch_up_drop = false;
            }
        }
    }

    /// Render gap (§5.6.2): keep `r`, `n`, `T`, `σ_e²` and `S`; drop the
    /// window's best point; no point until the window after the catch-up
    /// closes. Without `S` (fewer than two points) the DLL re-initialises
    /// instead; an `Empty` DLL stays so. Call before offering the gap
    /// block's point.
    fn render_gap(&mut self) {
        if self.phase == DllPhase::Empty {
            return;
        }
        if self.spacing.is_none() {
            self.reinit(self.nominal);
            return;
        }
        self.phase = DllPhase::CatchUp;
        self.provisional = false;
        self.pending = None;
        self.best = None;
        self.catch_up_win = None;
        self.catch_up_ref = None;
        self.catch_up_pause_best = None;
        self.catch_up_prev = None;
        self.catch_up_credit_used = 0;
        self.catch_up_drop = false;
    }

    /// Re-initialise with nominal rate `nominal` (frames/s): clears the
    /// point, `r`, `n`, `T`, `σ_e²`, the pending burst point, the window
    /// and its best point, and `S`.
    pub fn reinit(&mut self, nominal: f64) {
        *self = Self::new(nominal, self.merge);
    }

    fn seed(&mut self, pt: Point) {
        self.p = pt.x;
        self.t_p = pt.t;
        self.r = self.nominal;
        self.n = 1;
        self.age = 0.0;
        self.var = 0.0;
        self.phase = DllPhase::Live;
        self.provisional = false;
        self.win_start = pt.t;
        self.best = None;
    }

    fn offer(&mut self, pt: Point) {
        match self.phase {
            DllPhase::Empty => {
                self.seed(pt);
                self.last_offer = Some(pt.t);
            }
            DllPhase::Rephased => {
                // Provisional phase: no loop step, no change to n or T, and
                // the interval to this point does not update S.
                self.p = pt.x;
                self.t_p = pt.t;
                self.phase = DllPhase::Live;
                self.provisional = true;
                self.win_start = pt.t;
                self.best = Some(pt);
                self.last_offer = Some(pt.t);
            }
            DllPhase::Live => {
                if let Some(prev) = self.last_offer {
                    let d = secs(pt.t, prev);
                    self.spacing = Some(match self.spacing {
                        None => d,
                        Some(s) => s + SPACING_GAIN * (d - s),
                    });
                }
                self.last_offer = Some(pt.t);
                let win = (WINDOW_SPACINGS * self.spacing.unwrap_or(0.0)).min(WINDOW_MAX_S);
                if secs(pt.t, self.win_start) >= win {
                    if let Some(b) = self.best.take() {
                        if self.provisional {
                            self.p = b.x;
                            self.t_p = b.t;
                            self.provisional = false;
                        } else {
                            self.step(b);
                        }
                    }
                    self.win_start = pt.t;
                }
                self.keep_if_best(pt);
            }
            DllPhase::CatchUp => self.offer_catch_up(pt),
        }
    }

    /// The point becomes the window's best if there is none, or if its
    /// `X − r·t` is larger than the best's.
    fn keep_if_best(&mut self, pt: Point) {
        let better = match self.best {
            None => true,
            Some(b) => pt.x - b.x > self.r * secs(pt.t, b.t),
        };
        if better {
            self.best = Some(pt);
        }
    }

    /// A point after a render gap (§5.6.2). During the catch-up and the
    /// window after it, points are collected without a loop step and
    /// without updating `S`. The catch-up counts as over at the first point
    /// that follows its predecessor by `S/2` or more; that point opens a
    /// window of `min(16·S, 0.1 s)`, and the best point collected so far
    /// (that point included) becomes the window's reference. While the
    /// window is open, a point at least [`CATCH_UP_RESTART_SPACINGS`]`·S`
    /// less late than the reference shows that the backlog is still
    /// draining (a pause in the catch-up, or a catch-up slower than `S/2`
    /// per block): it restarts the window at that point and becomes the
    /// reference.
    ///
    /// A *pause point* (87c19f) follows its predecessor by `pause_len =
    /// max(`[`CATCH_UP_PAUSE_WINDOWS`]`·W, `[`CATCH_UP_PAUSE_SPACINGS`]`·S)`
    /// or more, `W` the window length. It is about the pause more late than
    /// its predecessor, so a reference from before it would close the
    /// window on a point late by the backlog left. A pause point that opens
    /// the window is the reference itself; in the open window (if it is not
    /// draining) it restarts the window and becomes the reference. It never
    /// closes the window. A pause point re-bases only if the best point
    /// collected has gained half a period (`r·CATCH_UP_RESTART_SPACINGS·S`
    /// in `X − r·t`) on the best point at the last pause re-base (the first
    /// one always may): a draining catch-up gains, a device that delivers
    /// its callbacks in bursts does not (each burst ends where the one
    /// before it did).
    ///
    /// A pause point that the gain test refuses re-bases *on credit*
    /// (7e8817) if its predecessor is [`CATCH_UP_PAUSE_CREDIT_SPACINGS`]`·S`
    /// or more off, either way in `X − r·t`, the best point of the last
    /// pause re-base the gain test allowed, at most
    /// [`CATCH_UP_PAUSE_CREDIT`] times between two such re-bases. It
    /// re-bases as they do but leaves the gain measured from the last one;
    /// in the open window a draining point restarts as before and uses no
    /// credit. At the pause point a second pause before the first is won
    /// back and a short burst after a long one are the same sequence; only
    /// later does the catch-up pass its best point while the burst device
    /// never does, so the benefit of the doubt is given once and renewed
    /// only when the best point gains. On uniform bursts with start jitter
    /// below `0.05·S` every burst ends on the best point and the credit is
    /// not used.
    ///
    /// A *drop point* (3c5627) follows its predecessor by
    /// [`CATCH_UP_DROP_SPACINGS`]`·S` or more (no upper bound, so a pause
    /// point that the gain test and the credit refuse is one too) and is
    /// kept without a re-base: the fall-through of the open window, or the
    /// block that opens the window when it is not a pause point. A pause
    /// shorter than `pause_len` in a catch-up that gains little per block is
    /// neither a pause point nor won back within a window; its pause point
    /// looks like the first callback of a burst, but the point after it does
    /// not: a burst's next callback comes back to back, a slow catch-up's
    /// about a spacing later. So in the open window a point that follows a
    /// drop point by `S/2` or more and by less than
    /// [`CATCH_UP_DROP_SPACINGS`]`·S`, and is neither draining nor a pause
    /// re-base, re-bases as a pause point does (the *drop re-base*): by the
    /// gain test, or else on the credit it shares with the pause rule (no
    /// predecessor test: the interval does that job). It comes after the
    /// draining and pause re-bases and before the close test; a window that
    /// is due closes at the drop point itself.
    ///
    /// Termination: a re-base the gain test allows needs half a period of
    /// gain in the best point, which the backlog bounds; between two of them
    /// there are at most [`CATCH_UP_PAUSE_CREDIT`] re-bases on credit (pause
    /// or drop), and
    /// the draining restarts can only win back the pause and the backlog;
    /// so the restarts stop on any device back on its period and the window
    /// closes `W` after the last one. A device with bursts of mixed size
    /// pays one more re-base (a point again later by about one burst
    /// pattern). Limits (SPEC §5.6.2): a third pause (or short pause) before
    /// the best point has gained half a period on the best point at the
    /// first is refused (the credit is spent) and closes the window on a
    /// late point; so is a second pause whose predecessor is within `0.05·S`
    /// of that best point, a single block where the backlog of the first is
    /// just won back, when the next block comes closer than `S/2`; so is a
    /// pause below [`CATCH_UP_DROP_SPACINGS`]`·S` in a catch-up slower than
    /// about `0.91·S` per block, and a short pause near the slowest
    /// catch-up the window can see, where the window is due at the drop
    /// point.
    ///
    /// The point that closes the window sets the phase from the best point
    /// collected since the gap (no loop step, `n` and `T` unchanged) and
    /// opens the next ordinary window. O(1): three stored points, a count
    /// and a flag, no history.
    fn offer_catch_up(&mut self, pt: Point) {
        let s = self.spacing.unwrap_or(0.0);
        let win = (WINDOW_SPACINGS * s).min(WINDOW_MAX_S);
        let pause_len = (CATCH_UP_PAUSE_WINDOWS * win).max(CATCH_UP_PAUSE_SPACINGS * s);
        let interval = self.last_offer.replace(pt.t).map(|p| secs(pt.t, p));
        let prev = self.catch_up_prev.replace(pt);
        let half = self.r * CATCH_UP_RESTART_SPACINGS * s;
        let ahead = |a: Point, b: Point| a.x - b.x - self.r * secs(a.t, b.t);
        // A pause re-bases if the best point has gained half a period since
        // the last pause re-base of this kind (a draining catch-up does, a
        // device that delivers its callbacks in bursts does not), or else
        // once on credit if its predecessor is off the best point of that
        // re-base (a pause before the last one is won back, or a short burst
        // after a long one; not a uniform burst).
        let gained = match (self.catch_up_pause_best, self.best) {
            (Some(pb), Some(b)) => ahead(b, pb) >= half,
            _ => true,
        };
        let is_pause = interval.is_some_and(|d| d >= pause_len);
        let on_credit = is_pause
            && !gained
            && self.catch_up_credit_used < CATCH_UP_PAUSE_CREDIT
            && matches!((prev, self.catch_up_pause_best), (Some(q), Some(pb))
                if ahead(q, pb).abs() >= self.r * CATCH_UP_PAUSE_CREDIT_SPACINGS * s);
        let pause = is_pause && (gained || on_credit);
        // A drop point (3c5627) is kept without a re-base after an interval
        // of `CATCH_UP_DROP_SPACINGS·S` or more. The next point tells a short
        // pause in a slow catch-up (about a spacing later) from the first
        // callback of a burst (back to back).
        let was_drop = std::mem::replace(&mut self.catch_up_drop, false);
        let is_drop = interval.is_some_and(|d| d >= CATCH_UP_DROP_SPACINGS * s);
        let drop_rebase = was_drop
            && interval.is_some_and(|d| d >= 0.5 * s && d < CATCH_UP_DROP_SPACINGS * s)
            && (gained || self.catch_up_credit_used < CATCH_UP_PAUSE_CREDIT);
        match self.catch_up_win {
            None => {
                // The gap point itself only starts the collection.
                let opens = self.best.is_some() && interval.is_some_and(|d| d >= 0.5 * s);
                self.keep_if_best(pt);
                if opens {
                    self.catch_up_win = Some(pt.t);
                    // A pause point is the reference itself: the best point
                    // is from before the pause and less late by about it.
                    self.catch_up_ref = if pause { Some(pt) } else { self.best };
                    // `catch_up_pause_best` is `Some` only while the window
                    // is open (set with `catch_up_win`, cleared with it), so
                    // here it is `None`, `gained` is true and `on_credit`
                    // false: a pause is always a gain-test re-base.
                    if pause {
                        self.catch_up_pause_best = self.best;
                        self.catch_up_credit_used = 0;
                    } else {
                        self.catch_up_drop = is_drop;
                    }
                }
                return;
            }
            Some(ws) => {
                let draining = self.catch_up_ref.is_some_and(|rf| {
                    pt.x - rf.x - self.r * secs(pt.t, rf.t)
                        >= self.r * CATCH_UP_RESTART_SPACINGS * s
                });
                if draining || pause {
                    self.catch_up_win = Some(pt.t);
                    self.catch_up_ref = Some(pt);
                    self.keep_if_best(pt);
                    if pause && !draining {
                        if on_credit {
                            self.catch_up_credit_used += 1;
                        } else {
                            self.catch_up_pause_best = self.best;
                            self.catch_up_credit_used = 0;
                        }
                    }
                    return;
                }
                if drop_rebase {
                    // As a pause re-base: by the gain test, or on credit.
                    self.catch_up_win = Some(pt.t);
                    self.catch_up_ref = Some(pt);
                    self.keep_if_best(pt);
                    if gained {
                        self.catch_up_pause_best = self.best;
                        self.catch_up_credit_used = 0;
                    } else {
                        self.catch_up_credit_used += 1;
                    }
                    return;
                }
                if secs(pt.t, ws) >= win {
                    if let Some(b) = self.best.take() {
                        self.p = b.x;
                        self.t_p = b.t;
                    }
                    self.phase = DllPhase::Live;
                    self.catch_up_win = None;
                    self.catch_up_ref = None;
                    self.catch_up_pause_best = None;
                    self.catch_up_prev = None;
                    self.catch_up_credit_used = 0;
                    self.catch_up_drop = false;
                    self.win_start = pt.t;
                    self.best = Some(pt);
                    return;
                }
            }
        }
        self.catch_up_drop = is_drop;
        self.keep_if_best(pt);
    }

    fn step(&mut self, pt: Point) {
        let dt = secs(pt.t, self.t_p).max(0.0);
        let pred = self.p + self.r * dt;
        let e = pt.x - pred;
        self.n += 1;
        self.age += dt;
        let n = self.n as f64;
        let k1_ls = 2.0 * (2.0 * n - 1.0) / (n * (n + 1.0));
        let use_ls = k1_ls > self.k1 * dt && self.age > 0.0;
        let (k1, k2) = if use_ls {
            (k1_ls, 6.0 / (n * (n + 1.0) * (self.age / (n - 1.0))))
        } else {
            ((self.k1 * dt).min(1.0), self.k2 * dt)
        };
        self.last_ls = use_ls;
        self.p = pred + k1 * e;
        self.r += k2 * e;
        // Rate bound (§5.6.2, 139eac): the early least-squares steps
        // (k2 = 1/T at n = 2) over a one-spacing baseline from the
        // unfiltered seed can move r by tens of percent. `max`/`min`, not
        // `clamp`: no panic path. A NaN `e` also makes `p` NaN, which the
        // check below catches.
        let lim = self.nominal * DLL_RATE_BOUND;
        self.r = self.r.max(self.nominal - lim).min(self.nominal + lim);
        self.var += (dt / SIGMA_E_TAU_S).min(1.0) * (e * e - self.var);
        self.t_p = pt.t;
        if !(self.p.is_finite() && self.r.is_finite() && self.r > 0.0 && self.var.is_finite()) {
            // Unreachable with finite inputs; never publish NaN.
            self.reinit(self.nominal);
        }
    }
}

/// The render-side DLL of one output device (§5.6.2): one point per render
/// block, no burst merge. One instance may serve every slot.
#[derive(Debug, Clone)]
pub struct RenderDll {
    dll: Dll,
}

impl RenderDll {
    /// A render DLL for output rate `fs_out`.
    #[must_use]
    pub fn new(fs_out: u32) -> Self {
        Self {
            dll: Dll::render(fs_out),
        }
    }

    /// First call of every render block: `t_ns` is the block timestamp
    /// (`BlockInfo::timestamp_ns`), `y` the output frames before the block.
    /// A block [`RENDER_GAP_NS`] or more after the previous one is a render
    /// gap (§5.6.2): the DLL keeps its rate and has no point until the
    /// window after the catch-up closes.
    pub fn on_block(&mut self, t_ns: u64, y: u64) {
        if self
            .dll
            .last_meas
            .is_some_and(|l| t_ns.saturating_sub(l) >= RENDER_GAP_NS)
        {
            self.dll.render_gap();
        }
        self.dll.measure(t_ns, y as f64);
    }

    /// The output device was (re)opened, possibly at a new rate: the DLL
    /// re-initialises (§5.6.2). Call [`SlotClock::on_device_open`] for
    /// every slot too.
    pub fn on_device_open(&mut self, fs_out: u32) {
        self.dll.reinit(f64::from(fs_out));
    }

    /// The DLL has a point.
    #[must_use]
    pub fn has_point(&self) -> bool {
        self.dll.has_point()
    }

    /// `Ŷ(t)`, if the DLL has a point.
    #[must_use]
    pub fn eval(&self, t_ns: u64) -> Option<f64> {
        self.dll.eval(t_ns)
    }

    /// Rate `r_Y`, frames per second.
    #[must_use]
    pub fn rate(&self) -> f64 {
        self.dll.rate()
    }

    /// `σ_r` of the render DLL.
    #[must_use]
    pub fn sigma_r(&self) -> f64 {
        self.dll.sigma_r()
    }

    /// The underlying DLL.
    #[must_use]
    pub fn dll(&self) -> &Dll {
        &self.dll
    }
}

// ---------------------------------------------------------------- shared words

/// Packs the burst word: `observed_burst` ns in bits 63-32, `period` ns in
/// bits 31-0 (§5.6.4).
#[must_use]
pub const fn pack_burst(observed_ns: u32, period_ns: u32) -> u64 {
    ((observed_ns as u64) << 32) | period_ns as u64
}

/// Unpacks the burst word into `(observed_burst_ns, period_ns)`.
#[must_use]
pub const fn unpack_burst(word: u64) -> (u32, u32) {
    ((word >> 32) as u32, word as u32)
}

/// Lock-free words shared by one slot's [`ArrivalClock`] (single writer,
/// network thread) and [`SlotClock`] (reader, render thread).
///
/// The DLL tuple is a seqlock built from atomics only: the writer bumps the
/// sequence to odd, fences (Release), stores the fields and stores the even
/// sequence with Release; the reader loads the sequence (Acquire), the
/// fields, fences (Acquire) and re-loads the sequence. A reader gives up
/// after [`SEQLOCK_RETRIES`] retries and keeps its previous snapshot.
#[derive(Debug, Default)]
pub struct ClockShared {
    seq: AtomicU64,
    has_point: AtomicU64,
    p: AtomicU64,
    r: AtomicU64,
    t_p: AtomicU64,
    sigma_r: AtomicU64,
    burst: AtomicU64,
}

impl ClockShared {
    /// No point published, burst word 0.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            has_point: AtomicU64::new(0),
            p: AtomicU64::new(0),
            r: AtomicU64::new(0),
            t_p: AtomicU64::new(0),
            sigma_r: AtomicU64::new(0),
            burst: AtomicU64::new(0),
        }
    }

    /// Writer side (one thread only): publishes the DLL tuple (Release).
    pub fn publish_dll(&self, s: &DllSnapshot) {
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        self.has_point
            .store(u64::from(s.has_point), Ordering::Relaxed);
        self.p.store(s.p.to_bits(), Ordering::Relaxed);
        self.r.store(s.r.to_bits(), Ordering::Relaxed);
        self.t_p.store(s.t_p_ns, Ordering::Relaxed);
        self.sigma_r.store(s.sigma_r.to_bits(), Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// Reader side: a consistent DLL tuple, or `None` if every one of the
    /// `1 + SEQLOCK_RETRIES` attempts overlapped a write. Bounded; never
    /// blocks.
    #[must_use]
    pub fn read_dll(&self) -> Option<DllSnapshot> {
        for _ in 0..=SEQLOCK_RETRIES {
            let s1 = self.seq.load(Ordering::Acquire);
            if s1 & 1 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let has_point = self.has_point.load(Ordering::Relaxed) != 0;
            let p = f64::from_bits(self.p.load(Ordering::Relaxed));
            let r = f64::from_bits(self.r.load(Ordering::Relaxed));
            let t_p_ns = self.t_p.load(Ordering::Relaxed);
            let sigma_r = f64::from_bits(self.sigma_r.load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) == s1 {
                return Some(DllSnapshot {
                    has_point,
                    p,
                    r,
                    t_p_ns,
                    sigma_r,
                });
            }
            std::hint::spin_loop();
        }
        None
    }

    /// Writer side: stores the burst word (Release), before `W`.
    pub fn publish_burst(&self, observed_ns: u32, period_ns: u32) {
        self.burst
            .store(pack_burst(observed_ns, period_ns), Ordering::Release);
    }

    /// Reader side: loads the burst word (Acquire), once per block.
    #[must_use]
    pub fn load_burst(&self) -> (u32, u32) {
        unpack_burst(self.burst.load(Ordering::Acquire))
    }
}

// ---------------------------------------------------------------- burst estimator

/// `hint = min(capture_block_frames / fs_in, 50 ms)`, rounded to the
/// nearest ns (§5.6.4). 0 when `fs_in = 0`.
#[must_use]
pub fn hint_ns(capture_block_frames: u32, fs_in: u32) -> u32 {
    if fs_in == 0 {
        return 0;
    }
    let fs = u128::from(fs_in);
    let ns = (u128::from(capture_block_frames) * 1_000_000_000 + fs / 2) / fs;
    ns.min(u128::from(BURST_MAX_NS)) as u32
}

/// The §5.6.4 burst estimator: the largest accepted inter-arrival interval
/// plus carried lateness (story efd07a) in the trailing 600 s of *active*
/// time (100 buckets of 6 s; c11f29 D3), and the median of the last 32 raw
/// intervals of at least 0.5 ms. The carried lateness `late` is how far the
/// write index after the last accepted datagram is behind the earliest
/// recent arrivals: each valid interval `iv` records `iv + max(0, late −
/// CARRY_DEADBAND_NS)` (capped at 50 ms), then `late ← max(0, late + iv −
/// audio − iv·LATE_LEAK_PPM/10⁶)`, with `audio` the audio time the datagram
/// wrote. Consecutive long intervals therefore record their depth, not only
/// the largest one. Active time
/// advances by each accepted arrival's interval unless the tracking record
/// was idle (the pause freeze; a24577 decision 5). A burst seed (c11f29
/// D9) is one interval recorded in the window at active time 0; it never
/// feeds the median.
#[derive(Debug, Clone)]
pub struct BurstEstimator {
    max_ns: [u32; BURST_BUCKETS],
    /// Bucket number + 1 (0 = empty).
    bucket: [u64; BURST_BUCKETS],
    active_ns: u64,
    prev_t: Option<u64>,
    recent: [u32; PERIOD_INTERVALS],
    n_recent: u64,
    /// Carried lateness of the write index, ns (at most [`BURST_MAX_NS`]).
    late_ns: u64,
}

impl Default for BurstEstimator {
    fn default() -> Self {
        Self::new()
    }
}

impl BurstEstimator {
    /// Empty.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            max_ns: [0; BURST_BUCKETS],
            bucket: [0; BURST_BUCKETS],
            active_ns: 0,
            prev_t: None,
            recent: [0; PERIOD_INTERVALS],
            n_recent: 0,
            late_ns: 0,
        }
    }

    /// Forget everything (new generation).
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Active time since the first arrival, ns.
    #[must_use]
    pub fn active_ns(&self) -> u64 {
        self.active_ns
    }

    /// Carried lateness after the last arrival, ns.
    #[must_use]
    pub fn late_ns(&self) -> u64 {
        self.late_ns
    }

    /// One accepted arrival at `t_ns` that wrote `audio_ns` of audio
    /// (`frames_written × 10⁹ / fs_in`). `idle_before`: the tracking record
    /// was idle when it arrived. `interval_valid`: the interval to the
    /// previous arrival spans no `Gap`, `Reset` or stall. The first
    /// arrival, an invalid interval and an idle arrival reset the carried
    /// lateness to 0.
    pub fn on_arrival(
        &mut self,
        t_ns: u64,
        idle_before: bool,
        interval_valid: bool,
        audio_ns: u64,
    ) {
        let max = u64::from(BURST_MAX_NS);
        let mut late = 0;
        if let Some(prev) = self.prev_t {
            let iv = t_ns.saturating_sub(prev);
            if !idle_before {
                self.active_ns = self.active_ns.saturating_add(iv);
            }
            if interval_valid {
                let raw = iv.min(max) as u32;
                let window = if idle_before {
                    raw
                } else {
                    let carry = self.late_ns.saturating_sub(CARRY_DEADBAND_NS);
                    late = self
                        .late_ns
                        .saturating_add(iv)
                        .saturating_sub(audio_ns)
                        .saturating_sub(iv.saturating_mul(LATE_LEAK_PPM) / 1_000_000)
                        .min(max);
                    iv.saturating_add(carry).min(max) as u32
                };
                self.record(raw, window);
            }
        }
        self.late_ns = late;
        self.prev_t = Some(t_ns);
    }

    /// Records the burst seed `seed_ns` (capped at 50 ms) as one interval
    /// in the window at the current active time (§5.6.4; c11f29 D9). It
    /// does not feed the period median. 0 records nothing.
    pub fn seed(&mut self, seed_ns: u32) {
        if seed_ns > 0 {
            self.record_window(seed_ns.min(BURST_MAX_NS));
        }
    }

    /// Records the raw interval `iv` for the period median and `window`
    /// (the interval plus carried lateness) in the window.
    fn record(&mut self, iv: u32, window: u32) {
        if iv >= PERIOD_MIN_INTERVAL_NS {
            let i = (self.n_recent % PERIOD_INTERVALS as u64) as usize;
            if let Some(cell) = self.recent.get_mut(i) {
                *cell = iv;
            }
            self.n_recent = self.n_recent.wrapping_add(1);
        }
        self.record_window(window);
    }

    fn record_window(&mut self, iv: u32) {
        let s = self.active_ns / BURST_BUCKET_NS;
        let i = (s % BURST_BUCKETS as u64) as usize;
        if let (Some(b), Some(m)) = (self.bucket.get_mut(i), self.max_ns.get_mut(i)) {
            if *b != s + 1 {
                *b = s + 1;
                *m = 0;
            }
            *m = (*m).max(iv);
        }
    }

    /// `observed_burst`, ns: the window maximum, or `max(window, hint)`
    /// before [`HINT_ACTIVE_NS`] (10 s) of active time exist.
    #[must_use]
    pub fn observed_ns(&self, hint_ns: u32) -> u32 {
        let s = self.active_ns / BURST_BUCKET_NS;
        let mut m = 0;
        for (b, v) in self.bucket.iter().zip(&self.max_ns) {
            if *b != 0 {
                let idx = *b - 1;
                if idx + BURST_BUCKETS as u64 > s && idx <= s {
                    m = m.max(*v);
                }
            }
        }
        if self.active_ns >= HINT_ACTIVE_NS {
            m
        } else {
            m.max(hint_ns)
        }
    }

    /// `period`, ns: element `floor(n/2)` of the last `n ≤ 32` intervals
    /// of at least 0.5 ms in ascending order, or the hint while `n < 8`.
    #[must_use]
    pub fn period_ns(&self, hint_ns: u32) -> u32 {
        let n = self.n_recent.min(PERIOD_INTERVALS as u64) as usize;
        if n < PERIOD_MIN_INTERVALS {
            return hint_ns;
        }
        let mut v = self.recent;
        let v = &mut v[..n];
        v.sort_unstable();
        v.get(n / 2).copied().unwrap_or(hint_ns)
    }
}

// ---------------------------------------------------------------- arrival side

/// How the arrival DLL was updated at a timeline start (§5.6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineAction {
    /// Shifted by `-fd` frames.
    Shift(i32),
    /// Re-phased (or left re-initialised if it had no seed).
    Rephase,
    /// Re-initialised.
    Reinit,
}

/// The network-thread side of one slot's clock recovery: the arrival DLL,
/// the burst estimator and the timeline-start rules. Feed it through
/// [`Self::hook`] (an [`ArrivalSink`]) or [`Self::on_pre`] / [`Self::on_post`].
#[derive(Debug, Clone)]
pub struct ArrivalClock {
    dll: Dll,
    burst: BurstEstimator,
    generation: Option<u32>,
    epoch: u8,
    fs_in: u32,
    capture_block_frames: u32,
    burst_seed_ns: u32,
    reinit_latch: bool,
    rephase_latch: bool,
    idle_before: bool,
    last_action: Option<TimelineAction>,
}

impl Default for ArrivalClock {
    fn default() -> Self {
        Self::new()
    }
}

impl ArrivalClock {
    /// Unbound; the first accepted datagram binds it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            // The nominal rate 0 is a placeholder for an unbound clock. With
            // the rate bound applied to a nominal of 0, a loop step would
            // pin `r = 0` and re-initialise on every step. No step can run
            // here: a generation change sets `reinit_latch` in `on_pre`, so
            // the generation's first timeline start is
            // `TimelineAction::Reinit` with `pre.fs_in` (which rebuilds the
            // DLL at the real rate), and `on_post` measures only after a
            // write.
            dll: Dll::arrival(0),
            burst: BurstEstimator::new(),
            generation: None,
            epoch: 0,
            fs_in: 0,
            capture_block_frames: 0,
            burst_seed_ns: 0,
            reinit_latch: true,
            rephase_latch: false,
            idle_before: true,
            last_action: None,
        }
    }

    /// The session's `capture_block_frames` (§4.A.3), for the hint. The
    /// network thread sets it when it applies the slot's session or format.
    pub fn set_capture_block_frames(&mut self, frames: u32) {
        self.capture_block_frames = frames;
    }

    /// The session's burst seed, ns (§5.6.4; c11f29 D9; 0 = none). The
    /// network thread sets it with the hint, before the first datagram of
    /// the generation; the first datagram of a new generation records it as
    /// one interval in the cleared window.
    pub fn set_burst_seed(&mut self, seed_ns: u32) {
        self.burst_seed_ns = seed_ns;
    }

    /// The hint at the current rate, ns.
    #[must_use]
    pub fn hint_ns(&self) -> u32 {
        hint_ns(self.capture_block_frames, self.fs_in)
    }

    /// Current `observed_burst`, ns.
    #[must_use]
    pub fn observed_burst_ns(&self) -> u32 {
        self.burst.observed_ns(self.hint_ns())
    }

    /// Current burst `period`, ns.
    #[must_use]
    pub fn period_ns(&self) -> u32 {
        self.burst.period_ns(self.hint_ns())
    }

    /// The arrival DLL.
    #[must_use]
    pub fn dll(&self) -> &Dll {
        &self.dll
    }

    /// The burst estimator.
    #[must_use]
    pub fn burst(&self) -> &BurstEstimator {
        &self.burst
    }

    /// The update applied at the last timeline start.
    #[must_use]
    pub fn last_timeline_action(&self) -> Option<TimelineAction> {
        self.last_action
    }

    /// An [`ArrivalSink`] for `SlotIngest::on_datagram` that publishes to
    /// `shared`.
    pub fn hook<'a>(&'a mut self, shared: &'a ClockShared) -> ArrivalHook<'a> {
        ArrivalHook {
            clock: self,
            shared,
        }
    }

    /// [`ArrivalSink::pre`]: timeline-start rules; publishes the DLL before
    /// the `Reset` is pushed.
    pub fn on_pre(&mut self, shared: &ClockShared, pre: &ArrivalPre) {
        self.idle_before = pre.idle;
        if self.generation != Some(pre.generation) {
            self.generation = Some(pre.generation);
            self.burst.clear();
            self.burst.seed(self.burst_seed_ns);
            self.reinit_latch = true;
            self.rephase_latch = false;
        }
        if self.epoch != pre.epoch || self.fs_in != pre.fs_in {
            self.reinit_latch = true;
        }
        self.epoch = pre.epoch;
        self.fs_in = pre.fs_in;
        if pre.timeline_start {
            let action = self.timeline_action(pre);
            match action {
                TimelineAction::Shift(fd) => self.dll.shift(f64::from(fd)),
                TimelineAction::Rephase => self.dll.rephase(),
                TimelineAction::Reinit => self.dll.reinit(f64::from(self.fs_in)),
            }
            self.reinit_latch = false;
            self.rephase_latch = false;
            self.last_action = Some(action);
            shared.publish_dll(&self.dll.snapshot());
        } else if !pre.writes && (pre.reset_stream || pre.idle) {
            // The start stays pending in ingest, but `idle` is cleared and
            // the next datagram may not carry RESET_STREAM.
            self.rephase_latch = true;
        }
    }

    /// [`ArrivalSink::post`]: DLL measurement (if frames were written) and
    /// burst estimator; publishes both before `W`.
    pub fn on_post(&mut self, shared: &ClockShared, arrival: &Arrival) {
        if arrival.frames_written > 0 {
            self.dll.measure(arrival.t_ns, arrival.w_after as f64);
        }
        let audio_ns = (u128::from(arrival.frames_written) * 1_000_000_000)
            .checked_div(u128::from(self.fs_in))
            .map_or(0, |ns| u64::try_from(ns).unwrap_or(u64::MAX));
        self.burst.on_arrival(
            arrival.t_ns,
            self.idle_before,
            arrival.interval_valid,
            audio_ns,
        );
        shared.publish_dll(&self.dll.snapshot());
        shared.publish_burst(self.observed_burst_ns(), self.period_ns());
    }

    fn timeline_action(&self, pre: &ArrivalPre) -> TimelineAction {
        if self.reinit_latch || pre.resync_baseline {
            return TimelineAction::Reinit;
        }
        if pre.reset_stream || pre.idle || self.rephase_latch {
            return TimelineAction::Rephase;
        }
        match self.dll.phase() {
            DllPhase::Live if self.plausible(pre) => TimelineAction::Shift(pre.fd),
            DllPhase::Live | DllPhase::Empty => TimelineAction::Reinit,
            // `CatchUp` is render-only: unreachable on the arrival side.
            DllPhase::Rephased | DllPhase::CatchUp => TimelineAction::Rephase,
        }
    }

    /// `fd ≥ 0` and `|fd − fd_exp| ≤ r·(observed_burst + 10 ms)` with
    /// `fd_exp = r·(t_k − t_last) − frame_count`.
    fn plausible(&self, pre: &ArrivalPre) -> bool {
        let Some(t_last) = self.dll.last_measurement() else {
            return false;
        };
        if pre.fd < 0 {
            return false;
        }
        let r = self.dll.rate();
        let dt_ns = pre.t_ns.saturating_sub(t_last) as f64;
        let fd_exp = r * dt_ns / NS_PER_S - f64::from(pre.frame_count);
        let tol_ns = (u64::from(self.observed_burst_ns()) + PLAUSIBLE_MARGIN_NS) as f64;
        let tol = r * tol_ns / NS_PER_S;
        (f64::from(pre.fd) - fd_exp).abs() <= tol
    }
}

/// [`ArrivalSink`] adapter returned by [`ArrivalClock::hook`].
#[derive(Debug)]
pub struct ArrivalHook<'a> {
    clock: &'a mut ArrivalClock,
    shared: &'a ClockShared,
}

impl ArrivalSink for ArrivalHook<'_> {
    fn pre(&mut self, pre: &ArrivalPre) {
        self.clock.on_pre(self.shared, pre);
    }

    fn post(&mut self, arrival: &Arrival) {
        self.clock.on_post(self.shared, arrival);
    }
}

// ---------------------------------------------------------------- target

fn frames_ceil(ns: u128, fs_in: u32) -> u64 {
    let f = (ns * u128::from(fs_in)).div_ceil(1_000_000_000);
    u64::try_from(f).unwrap_or(u64::MAX)
}

/// `burst_frames = ceil(observed_burst × fs_in)` (§5.6.4).
#[must_use]
pub fn burst_frames(observed_ns: u32, fs_in: u32) -> u64 {
    frames_ceil(u128::from(observed_ns), fs_in)
}

/// `required_frames` of §5.6.4 in exact integer arithmetic:
/// `max(plan_frames, burst_frames + W_low + round(fs_in/1000))`, with
/// `plan = max(target_latency, observed_burst + B/fs_out + 2 ms)` capped at
/// 100 ms. `b` is the render period in output frames, `h` the ASRC
/// look-ahead in input frames.
#[must_use]
pub fn required_frames(
    observed_ns: u32,
    fs_in: u32,
    fs_out: u32,
    b: u32,
    h: u32,
    target_latency_ns: Option<u64>,
) -> u64 {
    let fo = u128::from(fs_out.max(1));
    // plan in ns, scaled by fs_out.
    let mut plan =
        (u128::from(observed_ns) + u128::from(PLAN_MARGIN_NS)) * fo + u128::from(b) * 1_000_000_000;
    if let Some(tl) = target_latency_ns {
        plan = plan.max(u128::from(tl) * fo);
    }
    plan = plan.min(u128::from(PLAN_CAP_NS) * fo);
    let plan_frames =
        u64::try_from((plan * u128::from(fs_in)).div_ceil(fo * 1_000_000_000)).unwrap_or(u64::MAX);
    let floor = burst_frames(observed_ns, fs_in)
        .saturating_add(w_low_frames(fs_in, fs_out, b, h))
        .saturating_add((u64::from(fs_in) + 500) / 1000);
    plan_frames.max(floor)
}

/// The fresh head of §5.6.4, frames: `head_ms = ceil(4·min(max(2 ms,
/// 1.5·excess), 10 ms))/4` with `excess = max(0, observed − period)`, then
/// `ceil(head_ms·fs_in/1000)` (c11f29 D1/D2: no burst-size-change rule).
#[must_use]
pub fn fresh_head(observed_ns: u32, period_ns: u32, fs_in: u32) -> u64 {
    let excess = u128::from(observed_ns).saturating_sub(u128::from(period_ns));
    // head / 0.25 ms = clamp(3·excess, 2·MIN_HEAD, 2·MAX_HEAD) / 0.5 ms,
    // rounded up.
    let quarters = (3 * excess)
        .max(2 * u128::from(MIN_HEAD_NS))
        .min(2 * u128::from(MAX_HEAD_NS))
        .div_ceil(500_000);
    frames_ceil(quarters * 250_000, fs_in)
}

/// What a target update did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TargetChange {
    /// `target_frames` changed.
    pub changed: bool,
    /// The after-lock rise case.
    pub rose: bool,
}

/// `target_frames` with hysteresis (§5.6.4), before the `max_target_ms`
/// cap: the target, the held head and the fall timer (counted in output
/// frames).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Target {
    frames: u64,
    held: u64,
    fall: u64,
}

impl Target {
    /// `target_frames` before the cap.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The held head, frames.
    #[must_use]
    pub fn held(&self) -> u64 {
        self.held
    }

    /// The fall timer, output frames.
    #[must_use]
    pub fn fall_frames(&self) -> u64 {
        self.fall
    }

    /// One block's update. `locked`: the loop has locked in this
    /// generation. `b` is the block in output frames.
    pub fn update(
        &mut self,
        required: u64,
        fresh: u64,
        locked: bool,
        b: u32,
        fs_out: u32,
    ) -> TargetChange {
        let old = self.frames;
        if !locked {
            self.held = self.held.max(fresh);
            self.frames = required.saturating_add(self.held);
            self.fall = 0;
            return TargetChange {
                changed: self.frames != old,
                rose: false,
            };
        }
        if required > self.frames {
            let head = self.held.max(fresh);
            self.frames = required.saturating_add(head);
            self.held = head;
            self.fall = 0;
            return TargetChange {
                changed: true,
                rose: true,
            };
        }
        if self.frames - required > 2 * fresh {
            self.fall = self.fall.saturating_add(u64::from(b));
            if self.fall >= FALL_HOLD_S * u64::from(fs_out) {
                self.frames = required.saturating_add(fresh);
                self.held = fresh;
                self.fall = 0;
                return TargetChange {
                    changed: self.frames != old,
                    rose: false,
                };
            }
        } else {
            self.fall = 0;
        }
        TargetChange::default()
    }
}

/// The held period floor of the cap (§5.6.4; c11f29 Gate 2): the floor
/// follows `period_floor` up at once, but down only when it falls more than
/// `round(fs_in / 1000)` frames (1 ms) below the held value, so the jitter
/// of the median period does not move a target held at the floor every
/// block. `held = 0` (a new generation or an `fs_in` change) takes
/// `period_floor`.
#[must_use]
pub fn hold_cap_floor(held: u64, period_floor: u64, fs_in: u32) -> u64 {
    let band = (u64::from(fs_in) + 500) / 1000;
    if held == 0 || period_floor > held || period_floor + band < held {
        period_floor
    } else {
        held
    }
}

/// The applied target of §5.6.4 under `server.max_target_ms` (c11f29 D7):
/// `min(uncapped, max(floor(max_target·fs_in), period_floor))`, where
/// `period_floor = required_frames(period) + ceil(2 ms·fs_in)` is what the
/// typical burst period needs. `max_target_ns = None` applies no cap.
#[must_use]
pub fn capped_target(
    uncapped: u64,
    max_target_ns: Option<u64>,
    fs_in: u32,
    period_floor: u64,
) -> u64 {
    match max_target_ns {
        None => uncapped,
        Some(cap) => {
            let cap_frames = u64::try_from(u128::from(cap) * u128::from(fs_in) / 1_000_000_000)
                .unwrap_or(u64::MAX);
            uncapped.min(cap_frames.max(period_floor))
        }
    }
}

// ---------------------------------------------------------------- PI loop

/// Clock-loop mode (§5.6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 1 Hz loop, no error low-pass, ±2000 ppm.
    Acquisition,
    /// 0.065 Hz loop with a 1 s error low-pass, ±500 ppm, 8 ppm/s.
    Tracking,
}

/// One mode's PI parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PiGains {
    /// Proportional gain, fraction per ms of error.
    pub kp: f64,
    /// Integral gain, fraction per (ms·s).
    pub ki: f64,
    /// Trim clamp, fraction.
    pub clamp: f64,
    /// Slew limit, fraction per s.
    pub slew: f64,
    /// Error low-pass time constant, s (0 = none).
    pub err_tau_s: f64,
}

/// `Kp = 2ζω/1000`, `Ki = ω²/1000` and the clamps of `mode` (§5.6.3).
#[must_use]
pub fn pi_gains(mode: Mode) -> PiGains {
    let (f, z, clamp, slew, tau) = match mode {
        Mode::Acquisition => (ACQ_F3DB_HZ, ACQ_ZETA, ACQ_CLAMP, ACQ_SLEW, 0.0),
        Mode::Tracking => (TRK_F3DB_HZ, TRK_ZETA, TRK_CLAMP, TRK_SLEW, TRK_ERR_TAU_S),
    };
    let w = omega(f, z);
    PiGains {
        kp: 2.0 * z * w / 1000.0,
        ki: w * w / 1000.0,
        clamp,
        slew,
        err_tau_s: tau,
    }
}

/// The §5.6.3 PI controller: modes, anti-windup, lock criterion and switch.
/// Freeze, start-of-Streaming, setpoint and target-change rules live in
/// [`SlotClock`].
#[derive(Debug, Clone)]
pub struct PiLoop {
    mode: Mode,
    acq: PiGains,
    trk: PiGains,
    t_mode: f64,
    i: f64,
    delta: f64,
    e_f: f64,
    /// `None`: restart from the `e` of the next update.
    e_avg: Option<f64>,
    hold: f64,
}

impl Default for PiLoop {
    fn default() -> Self {
        Self::new()
    }
}

impl PiLoop {
    /// Acquisition, `I = δ = 0`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            mode: Mode::Acquisition,
            acq: pi_gains(Mode::Acquisition),
            trk: pi_gains(Mode::Tracking),
            t_mode: 0.0,
            i: 0.0,
            delta: 0.0,
            e_f: 0.0,
            e_avg: Some(0.0),
            hold: 0.0,
        }
    }

    /// Mode.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Trim `δ` (fraction).
    #[must_use]
    pub fn delta(&self) -> f64 {
        self.delta
    }

    /// Integrator `I` (fraction).
    #[must_use]
    pub fn integrator(&self) -> f64 {
        self.i
    }

    /// Lock hold so far, s.
    #[must_use]
    pub fn hold_s(&self) -> f64 {
        self.hold
    }

    /// Time in the current mode (loop updates only), s.
    #[must_use]
    pub fn time_in_mode_s(&self) -> f64 {
        self.t_mode
    }

    /// Error average `ē`, ms (`None` until the next update after a restart).
    #[must_use]
    pub fn error_average(&self) -> Option<f64> {
        self.e_avg
    }

    /// Filtered error `e_f`, ms.
    #[must_use]
    pub fn filtered_error(&self) -> f64 {
        self.e_f
    }

    /// Start of Streaming in `mode` with `δ = I = trim`; the error
    /// low-pass, error average, hold and time in mode start from 0.
    pub fn start(&mut self, mode: Mode, trim: f64) {
        let trim = if trim.is_finite() { trim } else { 0.0 };
        self.mode = mode;
        self.t_mode = 0.0;
        self.i = trim;
        self.delta = trim;
        self.e_f = 0.0;
        self.e_avg = Some(0.0);
        self.hold = 0.0;
    }

    /// A target change: the hold restarts and the error average restarts
    /// from the `e` of the next [`Self::update`], which is the same block's
    /// `e` when the loop updates in the block of the change (§5.6.3: the
    /// restart is applied before the update). The time in acquisition is
    /// kept.
    pub fn target_moved(&mut self) {
        self.hold = 0.0;
        self.e_avg = None;
    }

    /// Tracking → acquisition with `I` (and `δ`) kept. Since c11f29 (D5)
    /// [`SlotClock`] never calls it; kept for the loop's own tests.
    pub fn reacquire(&mut self) {
        self.mode = Mode::Acquisition;
        self.t_mode = 0.0;
        self.hold = 0.0;
    }

    /// One block: error `e_ms = fill_ms − setpoint_ms`, block period `tb_s`,
    /// the drift estimate `d_hat` and the lock statistic `sigma`. Returns
    /// `true` if the loop locked (switched to tracking) in this block. A
    /// non-finite `e_ms` or `tb_s` leaves the loop unchanged.
    pub fn update(&mut self, e_ms: f64, tb_s: f64, d_hat: f64, sigma: f64) -> bool {
        if !(e_ms.is_finite() && tb_s.is_finite() && tb_s > 0.0) {
            return false;
        }
        let g = match self.mode {
            Mode::Acquisition => self.acq,
            Mode::Tracking => self.trk,
        };
        self.t_mode += tb_s;
        self.e_f = if g.err_tau_s > 0.0 {
            self.e_f + (e_ms - self.e_f) * tb_s / (g.err_tau_s + tb_s)
        } else {
            e_ms
        };
        let i_next = self.i + g.ki * self.e_f * tb_s;
        let raw = g.kp * self.e_f + i_next;
        let step = g.slew * tb_s;
        let limited = raw
            .clamp(-g.clamp, g.clamp)
            .clamp(self.delta - step, self.delta + step);
        if limited == raw {
            self.i = i_next;
        }
        self.delta = limited;

        let a = (tb_s / ERR_AVG_S).min(1.0);
        let avg = match self.e_avg {
            None => e_ms,
            Some(v) => v + a * (e_ms - v),
        };
        self.e_avg = Some(avg);
        if self.mode != Mode::Acquisition {
            return false;
        }
        if self.t_mode >= LOCK_MIN_S
            && avg.abs() <= LOCK_ERR_MS
            && sigma <= LOCK_SIGMA
            && d_hat.is_finite()
        {
            self.hold += tb_s;
        } else {
            self.hold = 0.0;
        }
        if self.hold < LOCK_HOLD_S {
            return false;
        }
        // Lock switch: δ = I = d̂, tracking gains at once, e_f from 0.
        let d = d_hat.clamp(-TRK_CLAMP, TRK_CLAMP);
        self.mode = Mode::Tracking;
        self.t_mode = 0.0;
        self.hold = 0.0;
        self.i = d;
        self.delta = d;
        self.e_f = 0.0;
        true
    }
}

// ---------------------------------------------------------------- slot clock

/// Inputs to [`SlotClock::pre_block`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreBlockInput {
    /// Render block timestamp `t_j`, ns (the one passed to
    /// [`RenderDll::on_block`]).
    pub t_ns: u64,
    /// Output frames before this block, `Y_j`.
    pub y: u64,
    /// Stream state at the start of the block (`PlcCore::state`).
    pub state: StreamState,
    /// Bound generation (`PlcCore::generation`).
    pub generation: Option<u32>,
    /// Bound input rate (`PlcCore::fs_in`).
    pub fs_in: u32,
    /// Render block `B`, output frames.
    pub b: u32,
    /// ASRC look-ahead `H`, input frames.
    pub h: u32,
    /// Read index `R` at the start of the block.
    pub r: u64,
    /// Fractional read phase `φ` at the start of the block.
    pub phi: f64,
    /// The block's step 1 write-index snapshot `W` (§5.5): the ring holds
    /// `W − (R + φ)` frames. The pre-lock backlog bound compares it with
    /// the target (story d0e2a9).
    pub w: u64,
}

/// Which rule made the clock's re-buffer request (§5.5.2), for telemetry
/// in the simulations and tests. When several hold in one block the first
/// in this order is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebufferRule {
    /// After the first lock, in Concealing, the setpoint at least 1 ms
    /// below the target (c11f29 D4).
    Refill,
    /// After the first lock, the §5.6.3 fill bound on `|e_f|` (709261).
    FillBound,
    /// Before the first lock, in Concealing, the target at least
    /// [`PRELOCK_REFILL_MS`] above the fill of the last loop update
    /// (dcf2fb).
    PrelockRefill,
    /// Before the first lock, in Streaming, the pre-lock backlog bound
    /// (d0e2a9).
    PrelockBacklog,
}

/// Result of [`SlotClock::pre_block`]; feeds `plc::BlockInput`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreBlock {
    /// The applied `target_frames` (§5.6.4, after the `max_target_ms` cap).
    pub target_frames: u64,
    /// The §5.6.2 fill at this block's instant, input frames; `None` while
    /// either DLL has no point.
    pub fill_frames: Option<f64>,
    /// Both DLLs have a point (`BlockInput::clocks_ready`).
    pub clocks_ready: bool,
    /// The clock's §5.5.2 re-buffer request (`BlockInput::rebuffer`), for
    /// any of four causes. After the first lock in the bound generation:
    /// in Concealing with `target_frames − setpoint_frames ≥
    /// round(fs_in / 1000)` (c11f29 D4); or the §5.6.3 fill bound, in
    /// Streaming or Concealing, when `|e_f|` has stayed above
    /// [`FILL_BOUND_MS`] for [`FILL_BOUND_HOLD_S`] of loop updates and no
    /// fill-bound re-prime was applied in the last
    /// [`FILL_REPRIME_SPACING_S`] of render time (story 709261). Before
    /// the first lock: in Concealing, when the loop has updated since the
    /// last Start of Streaming and `target_frames` is at least
    /// `round(PRELOCK_REFILL_MS × fs_in / 1000)` frames above the fill of
    /// the last block in which it updated (the pre-lock refill,
    /// [`PRELOCK_REFILL_MS`]; story dcf2fb); or in Streaming, the
    /// pre-lock backlog bound: the PI error `e` has stayed above
    /// [`FILL_BOUND_MS`] with the ring more than [`PRELOCK_RING_EXCESS_MS`]
    /// above the target for [`FILL_BOUND_HOLD_S`] of loop updates, with
    /// the same spacing as the fill bound (story d0e2a9). The pending-list
    /// and entry-block conditions are checked by `PlcCore`.
    pub rebuffer: bool,
    /// The ratio this block renders with (`BlockInput::rho`):
    /// `ρ_nom·(1 + δ_prev)` with `ρ_nom = fs_in / fs_out` from this block's
    /// `fs_in` and the current `fs_out`, and `δ_prev` the trim the previous
    /// block's step 7 left (§5.5, one-block `δ` lag). Finite and positive
    /// (`ρ_nom`, or 1 for unusable rates, otherwise).
    pub rho: f64,
}

/// Inputs to [`SlotClock::post_block`], from the executed `BlockPlan`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostBlockInput {
    /// State at the end of the block (`BlockPlan::after`).
    pub after: StreamState,
    /// `BlockPlan::cause`.
    pub cause: Option<Cause>,
    /// `BlockPlan::rebuffered`.
    pub rebuffered: bool,
    /// Read index `R` the block rendered from: after `discard_to` and the
    /// start-of-Streaming skip.
    pub r: u64,
    /// Fractional phase `φ` the block rendered from.
    pub phi: f64,
    /// `PlcCore::final_segment_pending` after the block.
    pub final_segment_pending: bool,
}

/// Per-block values carried from `pre_block` to `post_block`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scratch {
    tb_s: f64,
    arrival_ok: bool,
    render_ok: bool,
    w_hat: f64,
    y_off: f64,
    changed: bool,
    d_hat: f64,
    sigma: f64,
    /// This block's re-buffer request came from the fill bound or the
    /// pre-lock backlog bound (either starts the spacing).
    fill_bound: bool,
    /// The step 1 `W` snapshot of this block.
    w: u64,
    /// Which rule made this block's request.
    rule: Option<RebufferRule>,
}

/// The render-thread side of one slot's clock recovery: target (with the
/// `max_target_ms` cap), setpoint, fill, re-buffer request (the pre-lock
/// refill and the pre-lock backlog bound before the first lock, the c11f29
/// refill and the §5.6.3 fill bound after it) and the PI loop with its freeze and start rules (§5.5,
/// §5.6.3, §5.6.4).
#[derive(Debug, Clone)]
pub struct SlotClock {
    fs_out: u32,
    target_latency_ns: Option<u64>,
    max_target_ns: Option<u64>,
    generation: Option<u32>,
    fs_in: u32,
    snap: DllSnapshot,
    target: Target,
    /// The applied target (after the cap), frames.
    applied: u64,
    /// The applied target is below the uncapped one.
    capped: bool,
    /// The held period floor of the cap, frames (0: none yet; c11f29
    /// Gate 2): see [`hold_cap_floor`].
    cap_floor: u64,
    /// The PI setpoint, frames of `fs_in` (§5.6.3).
    setpoint: f64,
    /// `observed_burst` as loaded in the last block, ns.
    burst_ns: u32,
    pi: PiLoop,
    /// `fs_in` of the last target update in this generation (0: none).
    target_fs_in: u32,
    locked_once: bool,
    streamed: bool,
    last_locked: Option<f64>,
    reacquires: u64,
    /// `δ_prev`: the trim the last step 7 left (0 after a new generation or
    /// a device reopen).
    delta_used: f64,
    /// This block's ratio, set by `pre_block` (and `on_device_open`).
    rho: f64,
    fill: Option<f64>,
    blk: Scratch,
    /// Fill bound (§5.6.3): time with `|e_f| > FILL_BOUND_MS` in
    /// consecutive blocks with a loop update after the first lock, or
    /// before it with `e > FILL_BOUND_MS` and the ring excess above
    /// `PRELOCK_RING_EXCESS_MS` (d0e2a9), s.
    over_s: f64,
    /// Render time since the block that applied the last fill-bound
    /// re-prime (of either rule), s (meaningful once `reprimed`).
    since_reprime_s: f64,
    /// A fill-bound re-prime (of either rule) was applied in the bound
    /// generation.
    reprimed: bool,
    /// The ring above the target at the position the last block rendered
    /// from, `W − (R + φ) − target_frames`, input frames (d0e2a9).
    ring_excess: f64,
    /// The fill of the last block in which the loop updated, input frames
    /// (at the position that block rendered from); `None` from every
    /// Start of Streaming, new generation, `fs_in` change and device
    /// (re)open until the loop's next update. The pre-lock refill
    /// compares the target with it (story dcf2fb).
    fill_last: Option<f64>,
    /// The pre-lock refill request is on (always, except in the
    /// simulations' rule-off runs: [`Self::with_prelock_refill`]).
    prelock_refill: bool,
}

/// `ρ = (fs_in / fs_out)·(1 + δ)`, or the nominal ratio when that is not
/// finite and positive (1 when the nominal ratio itself is unusable).
fn ratio(fs_in: u32, fs_out: u32, delta: f64) -> f64 {
    let nominal = f64::from(fs_in) / f64::from(fs_out);
    let nominal = if nominal.is_finite() && nominal > 0.0 {
        nominal
    } else {
        1.0
    };
    let rho = nominal * (1.0 + delta);
    if rho.is_finite() && rho > 0.0 {
        rho
    } else {
        nominal
    }
}

/// A positive finite ms value in whole ns.
fn ms_to_ns(ms: Option<f64>) -> Option<u64> {
    ms.filter(|ms| ms.is_finite() && *ms > 0.0)
        .map(|ms| (ms * 1e6).round() as u64)
}

impl SlotClock {
    /// A slot clock for output rate `fs_out`. `target_latency_ms` is the
    /// configured floor (§3.3), if any; no `max_target_ms` cap (see
    /// [`Self::with_max_target_ms`]). Until the first [`Self::pre_block`]
    /// binds an `fs_in`, `fs_in` is taken as `fs_out` and [`Self::rho`] is
    /// that `ρ_nom` (1) with `δ = 0`.
    #[must_use]
    pub fn new(fs_out: u32, target_latency_ms: Option<f64>) -> Self {
        Self {
            fs_out,
            target_latency_ns: ms_to_ns(target_latency_ms),
            max_target_ns: None,
            generation: None,
            fs_in: fs_out,
            snap: DllSnapshot::NONE,
            target: Target::default(),
            applied: 0,
            capped: false,
            cap_floor: 0,
            setpoint: 0.0,
            burst_ns: 0,
            pi: PiLoop::new(),
            target_fs_in: 0,
            locked_once: false,
            streamed: false,
            last_locked: None,
            reacquires: 0,
            delta_used: 0.0,
            rho: ratio(fs_out, fs_out, 0.0),
            fill: None,
            blk: Scratch {
                tb_s: 0.0,
                arrival_ok: false,
                render_ok: false,
                w_hat: 0.0,
                y_off: 0.0,
                changed: false,
                d_hat: 0.0,
                sigma: f64::INFINITY,
                fill_bound: false,
                w: 0,
                rule: None,
            },
            over_s: 0.0,
            since_reprime_s: 0.0,
            reprimed: false,
            ring_excess: 0.0,
            fill_last: None,
            prelock_refill: true,
        }
    }

    /// The same clock with the `server.max_target_ms` cap (§3.3, §5.6.4;
    /// `None`, or a non-finite or non-positive value: no cap).
    #[must_use]
    pub fn with_max_target_ms(mut self, max_target_ms: Option<f64>) -> Self {
        self.max_target_ns = ms_to_ns(max_target_ms);
        self
    }

    /// The same clock with the pre-lock refill request on (`true`, the
    /// default and the only setting the server uses) or off. Off is the
    /// behaviour before story dcf2fb. This is a test seam: only the
    /// closed-loop simulation calls it, for the rule-off run its
    /// before/after tables compare with; the server never turns it off.
    #[doc(hidden)]
    #[must_use]
    pub fn with_prelock_refill(mut self, on: bool) -> Self {
        self.prelock_refill = on;
        self
    }

    /// Trim `δ`, ppm.
    #[must_use]
    pub fn delta_ppm(&self) -> f64 {
        self.pi.delta() * 1e6
    }

    /// Trim `δ` (fraction) as step 7 of the last block left it: the `δ`
    /// the next block renders with (§5.5, one-block `δ` lag), and the value
    /// TH-8 and TH-9 are judged on.
    #[must_use]
    pub fn delta(&self) -> f64 {
        self.pi.delta()
    }

    /// The ratio of the current block, as returned in [`PreBlock::rho`] by
    /// the last [`Self::pre_block`]; `ρ_nom` with `δ = 0` after
    /// [`Self::on_device_open`] and before the first `pre_block`. It is not
    /// updated by [`Self::post_block`]: the next block's ratio depends on
    /// the rates then in force.
    #[must_use]
    pub fn rho(&self) -> f64 {
        self.rho
    }

    /// Filtered fill (the §5.6.2 DLL fill), ms, at the last block.
    #[must_use]
    pub fn fill_ms(&self) -> Option<f64> {
        self.fill.map(|f| self.frames_to_ms(f))
    }

    fn frames_to_ms(&self, frames: f64) -> f64 {
        frames / f64::from(self.fs_in.max(1)) * 1000.0
    }

    /// The applied `target_frames` (after the `max_target_ms` cap): what
    /// Priming, the setpoint and the re-buffer request use.
    #[must_use]
    pub fn target_frames(&self) -> u64 {
        self.applied
    }

    /// `target_ms = target_frames / fs_in × 1000` (the applied target).
    #[must_use]
    pub fn target_ms(&self) -> f64 {
        self.frames_to_ms(self.applied as f64)
    }

    /// The applied target is below the uncapped one (§5.12
    /// `target_capped`).
    #[must_use]
    pub fn target_capped(&self) -> bool {
        self.capped
    }

    /// The PI setpoint, frames of `fs_in` (§5.6.3).
    #[must_use]
    pub fn setpoint_frames(&self) -> f64 {
        self.setpoint
    }

    /// The PI setpoint, ms (§5.12 `setpoint_ms`).
    #[must_use]
    pub fn setpoint_ms(&self) -> f64 {
        self.frames_to_ms(self.setpoint)
    }

    /// `observed_burst` as loaded in the last block, ms (§5.12 `burst_ms`).
    #[must_use]
    pub fn burst_ms(&self) -> f64 {
        f64::from(self.burst_ns) / 1e6
    }

    /// The target state before the cap.
    #[must_use]
    pub fn target(&self) -> &Target {
        &self.target
    }

    /// Loop mode.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.pi.mode()
    }

    /// The PI loop.
    #[must_use]
    pub fn pi(&self) -> &PiLoop {
        &self.pi
    }

    /// The §5.12 `reacquires` counter. Since c11f29 (D5) the clock never
    /// re-acquires, so it stays 0.
    #[must_use]
    pub fn reacquires(&self) -> u64 {
        self.reacquires
    }

    /// The loop has locked in the bound generation.
    #[must_use]
    pub fn locked_once(&self) -> bool {
        self.locked_once
    }

    /// The last arrival-DLL snapshot read.
    #[must_use]
    pub fn arrival_snapshot(&self) -> DllSnapshot {
        self.snap
    }

    /// The DLL lock statistic `√(σ_r,W² + σ_r,Y²)` of the last
    /// [`Self::pre_block`], which the loop update of the same block checks
    /// (fraction; §5.6.3 lock criterion).
    #[must_use]
    pub fn lock_statistic(&self) -> f64 {
        self.blk.sigma
    }

    /// The fill-bound hold (§5.6.3): how long `|e_f|` has stayed above
    /// [`FILL_BOUND_MS`] in consecutive blocks with a loop update after the
    /// first lock, or before it (the pre-lock backlog bound, d0e2a9) how
    /// long `e` has stayed above it with the ring more than
    /// [`PRELOCK_RING_EXCESS_MS`] above the target, s. 0 at every Start of
    /// Streaming, new generation, device (re)open and in the block in which
    /// the loop locks; frozen blocks leave it unchanged.
    #[must_use]
    pub fn fill_bound_hold_s(&self) -> f64 {
        self.over_s
    }

    /// The ring above the applied target at the position the last block
    /// rendered from, `W − (R + φ) − target_frames`, ms of `fs_in` (may be
    /// negative; story d0e2a9). Unlike [`Self::fill_ms`] it is the raw ring,
    /// without the arrival sawtooth smoothed out.
    #[must_use]
    pub fn ring_excess_ms(&self) -> f64 {
        self.frames_to_ms(self.ring_excess)
    }

    /// The rule that made the last [`Self::pre_block`]'s re-buffer
    /// request, if any.
    #[must_use]
    pub fn rebuffer_rule(&self) -> Option<RebufferRule> {
        self.blk.rule
    }

    /// The drift estimate `d̂` of the last [`Self::pre_block`] (fraction;
    /// §5.6.2), which the loop update of the same block checks.
    #[must_use]
    pub fn drift_estimate(&self) -> f64 {
        self.blk.d_hat
    }

    /// The output device was (re)opened at `fs_out` (§5.6.2 "Device
    /// (re)open", §5.6.3; provisional, Appendix B.1). `ρ_nom`, `T_block`,
    /// `W_low` and `required_frames` use the new `fs_out` from the next
    /// block. The loop restarts (acquisition, `I = δ = 0`), the slot is
    /// "not yet locked", and its next Start of Streaming is a first one,
    /// whatever its state. `target_frames` is kept (the pre-lock rule
    /// rebuilds it from the next block, and the setpoint follows it). The
    /// fill-bound hold restarts from 0, and the pre-lock refill waits for
    /// the loop's next update. The re-prime of a Streaming or Concealing
    /// slot is the consumer's: call `PlcCore::on_device_open`.
    pub fn on_device_open(&mut self, fs_out: u32) {
        self.fs_out = fs_out;
        self.pi = PiLoop::new();
        self.over_s = 0.0;
        self.fill_last = None;
        self.locked_once = false;
        self.last_locked = None;
        self.streamed = false;
        self.delta_used = 0.0;
        self.rho = ratio(self.fs_in, fs_out, 0.0);
    }

    fn new_generation(&mut self) {
        self.target = Target::default();
        self.applied = 0;
        self.capped = false;
        self.cap_floor = 0;
        self.setpoint = 0.0;
        self.target_fs_in = 0;
        self.pi = PiLoop::new();
        self.locked_once = false;
        self.streamed = false;
        self.last_locked = None;
        self.delta_used = 0.0;
        self.over_s = 0.0;
        self.since_reprime_s = 0.0;
        self.reprimed = false;
        self.fill_last = None;
    }

    /// §5.5 steps 3-5 for one slot, after the render DLL point, the `W`
    /// snapshot (passed as [`PreBlockInput::w`]) and the drain: loads the arrival DLL (seqlock) and the
    /// burst word, updates the target and the cap (skipped while Idle or
    /// unbound), computes the fill and the re-buffer request.
    pub fn pre_block(
        &mut self,
        shared: &ClockShared,
        render: &RenderDll,
        inp: &PreBlockInput,
    ) -> PreBlock {
        if inp.generation != self.generation {
            if inp.generation.is_some() {
                self.new_generation();
            }
            self.generation = inp.generation;
        }
        self.fs_in = inp.fs_in;
        if let Some(s) = shared.read_dll() {
            let usable = s.p.is_finite() && s.r.is_finite() && s.r > 0.0;
            self.snap = if s.has_point && !usable {
                DllSnapshot::NONE
            } else {
                s
            };
        }
        let (observed, period) = shared.load_burst();
        self.burst_ns = observed;
        let fs_in = inp.fs_in;

        // Step 3: target, then the cap.
        let mut changed = false;
        if self.generation.is_some() && inp.state != StreamState::Idle && fs_in > 0 {
            // §5.6.4: the target state is in frames of the previous
            // update's fs_in (updates are skipped while Idle, so not
            // necessarily the previous block's). The lock is kept.
            let rate_change = self.target_fs_in != 0 && self.target_fs_in != fs_in;
            if rate_change {
                self.target = Target::default();
                self.cap_floor = 0;
                // In frames of the old rate.
                self.fill_last = None;
            }
            self.target_fs_in = fs_in;
            let req = |burst: u32| {
                required_frames(
                    burst,
                    fs_in,
                    self.fs_out,
                    inp.b,
                    inp.h,
                    self.target_latency_ns,
                )
            };
            let required = req(observed);
            let fresh = fresh_head(observed, period, fs_in);
            self.target
                .update(required, fresh, self.locked_once, inp.b, self.fs_out);
            let uncapped = self.target.frames();
            let applied = if self.max_target_ns.is_some() {
                let period_floor =
                    req(period).saturating_add(frames_ceil(u128::from(MIN_HEAD_NS), fs_in));
                self.cap_floor = hold_cap_floor(self.cap_floor, period_floor, fs_in);
                capped_target(uncapped, self.max_target_ns, fs_in, self.cap_floor)
            } else {
                uncapped
            };
            changed = applied != self.applied;
            self.applied = applied;
            self.capped = applied < uncapped;
            if !self.locked_once || rate_change {
                // Before the first lock the setpoint is the target
                // (§5.6.3); after an fs_in change the old setpoint is in
                // frames of the old rate (the block is in Priming).
                self.setpoint = applied as f64;
            }
        }

        // Step 4: fill at t_j, with the ratio this block renders with.
        self.rho = ratio(fs_in, self.fs_out, self.delta_used);
        let rho = self.rho;
        let w_hat = self.snap.eval(inp.t_ns);
        let y_hat = render.eval(inp.t_ns);
        let arrival_ok = w_hat.is_some();
        let render_ok = y_hat.is_some();
        let w_hat = w_hat.unwrap_or(0.0);
        let y_off = y_hat.map_or(0.0, |y| y - inp.y as f64);
        let fill = if arrival_ok && render_ok {
            let f = w_hat - (inp.r as f64 + inp.phi + rho * y_off);
            f.is_finite().then_some(f)
        } else {
            None
        };
        self.fill = fill;

        // Step 5: re-buffer request (§5.5.2). After the first lock: (1)
        // c11f29 D4: in Concealing, when the setpoint is at least 1 ms
        // below the target. (2) The fill bound (§5.6.3; 709261): in
        // Streaming or Concealing, when |e_f| has been above the bound for
        // the hold and the last fill-bound re-prime is at least the
        // spacing of render time back. Every block counts for the spacing.
        // Before it: (3) the pre-lock refill (dcf2fb): in Concealing, when
        // the target is at least PRELOCK_REFILL_MS above the fill of the
        // loop's last update since the last Start of Streaming; (4) below.
        let tb_s = f64::from(inp.b) / f64::from(self.fs_out);
        self.since_reprime_s += tb_s;
        let refill_frames =
            f64::from(fs_in.saturating_mul(REBUFFER_MIN_MS).saturating_add(500) / 1000);
        let refill = self.locked_once
            && inp.state == StreamState::Concealing
            && self.applied as f64 - self.setpoint >= refill_frames;
        let fill_bound = self.locked_once
            && matches!(inp.state, StreamState::Streaming | StreamState::Concealing)
            && self.over_s >= FILL_BOUND_HOLD_S
            && (!self.reprimed || self.since_reprime_s >= FILL_REPRIME_SPACING_S);
        let prelock_frames = (PRELOCK_REFILL_MS * f64::from(fs_in) / 1000.0).round();
        let prelock = self.prelock_refill
            && !self.locked_once
            && inp.state == StreamState::Concealing
            && self
                .fill_last
                .is_some_and(|f| self.applied as f64 - f >= prelock_frames);
        // (4) The pre-lock backlog bound (d0e2a9): in Streaming, when the
        // pre-lock hold (e above the bound, the ring confirming it) has
        // reached the hold, with the fill bound's spacing.
        let backlog = !self.locked_once
            && inp.state == StreamState::Streaming
            && self.over_s >= FILL_BOUND_HOLD_S
            && (!self.reprimed || self.since_reprime_s >= FILL_REPRIME_SPACING_S);
        let rebuffer = refill || fill_bound || prelock || backlog;
        let rule = if refill {
            Some(RebufferRule::Refill)
        } else if fill_bound {
            Some(RebufferRule::FillBound)
        } else if prelock {
            Some(RebufferRule::PrelockRefill)
        } else if backlog {
            Some(RebufferRule::PrelockBacklog)
        } else {
            None
        };

        let r_y = render.rate();
        let d_hat = (self.snap.r / f64::from(fs_in)) / (r_y / f64::from(self.fs_out)) - 1.0;
        let (s_w, s_y) = (self.snap.sigma_r, render.sigma_r());
        self.blk = Scratch {
            tb_s,
            arrival_ok,
            render_ok,
            w_hat,
            y_off,
            changed,
            d_hat,
            sigma: (s_w * s_w + s_y * s_y).sqrt(),
            fill_bound: fill_bound || backlog,
            w: inp.w,
            rule,
        };
        PreBlock {
            target_frames: self.applied,
            fill_frames: fill,
            clocks_ready: arrival_ok && render_ok,
            rebuffer,
            rho,
        }
    }

    /// §5.5 step 7 for one slot, after `PlcCore::block` and the
    /// start-of-Streaming skip: start-of-Streaming modes and setpoint, the
    /// pre-lock target-change restart, the freeze rules, the setpoint ramp,
    /// the PI update and the fill-bound hold. It leaves the `δ` for the **next** block
    /// ([`Self::delta`]; held when frozen); that block's `ρ` comes from its
    /// own [`Self::pre_block`] (§5.5, one-block `δ` lag).
    pub fn post_block(&mut self, out: &PostBlockInput) {
        let blk = self.blk;
        if out.rebuffered && blk.fill_bound {
            // The spacing runs from the block that applied the request.
            self.since_reprime_s = 0.0;
            self.reprimed = true;
        }
        if out.cause == Some(Cause::Primed) {
            self.start_streaming();
        }
        let frozen = out.after != StreamState::Streaming
            || out.final_segment_pending
            || !blk.arrival_ok
            || !blk.render_ok;

        // A target change before the first lock restarts the hold and the
        // error average (§5.6.3). After it a change has no loop effect: the
        // setpoint follows the target (c11f29 D5).
        if blk.changed && !self.locked_once {
            self.pi.target_moved();
        }

        // The ring above the target at the same position (d0e2a9).
        self.ring_excess = blk.w as f64 - (out.r as f64 + out.phi) - self.applied as f64;

        // Fill at the position the block rendered from, with step 4's ρ.
        if blk.arrival_ok && blk.render_ok {
            let f = blk.w_hat - (out.r as f64 + out.phi + self.rho * blk.y_off);
            self.fill = f.is_finite().then_some(f);
        }

        if !frozen && let Some(f) = self.fill {
            let target = self.applied as f64;
            if self.locked_once {
                let step = f64::from(self.fs_in) * SETPOINT_RATE * blk.tb_s;
                self.setpoint = if self.setpoint < target {
                    (self.setpoint + step).min(target)
                } else {
                    (self.setpoint - step).max(target)
                };
            } else {
                self.setpoint = target;
            }
            let e = self.frames_to_ms(f) - self.frames_to_ms(self.setpoint);
            let was_locked = self.locked_once;
            if self.pi.update(e, blk.tb_s, blk.d_hat, blk.sigma) {
                self.locked_once = true;
            }
            self.fill_last = Some(f);
            // Fill-bound hold (§5.6.3), in blocks with a loop update only (a
            // frozen block leaves it unchanged). After the first lock on
            // |e_f| (709261); before it on the unfiltered e (acquisition has
            // no low-pass), one-sided, with the ring confirming the surplus
            // (d0e2a9). The lock block starts the post-lock hold from 0.
            let over = if self.locked_once && !was_locked {
                false
            } else if self.locked_once {
                self.pi.filtered_error().abs() > FILL_BOUND_MS
            } else {
                e > FILL_BOUND_MS && self.ring_excess_ms() > PRELOCK_RING_EXCESS_MS
            };
            if over {
                self.over_s += blk.tb_s;
            } else {
                self.over_s = 0.0;
            }
        }
        if self.pi.mode() == Mode::Tracking {
            self.last_locked = Some(self.pi.integrator());
        }
        self.delta_used = self.pi.delta();
    }

    fn start_streaming(&mut self) {
        self.setpoint = self.applied as f64;
        self.over_s = 0.0;
        self.fill_last = None;
        if !self.streamed {
            self.streamed = true;
            self.pi.start(Mode::Acquisition, 0.0);
        } else if let (true, Some(trim)) = (self.locked_once, self.last_locked) {
            self.pi.start(Mode::Tracking, trim);
        } else {
            let trim = self.pi.delta();
            self.pi.start(Mode::Acquisition, trim);
        }
    }
}

#[cfg(test)]
mod tests;
