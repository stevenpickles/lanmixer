//! The §7 M1 item 5 scenarios, the §5.11 metrics and the per-scenario
//! checks (aa635f acceptance).

use lanmixer_dsp::clock::{
    ACQ_CLAMP, FILL_BOUND_HOLD_S, FILL_BOUND_MS, RebufferRule, TRK_CLAMP, TimelineAction,
};
use lanmixer_dsp::plc::{Cause, StreamState};
use lanmixer_dsp::ringbuf::SLOT_RING_FRAMES;

use crate::sim::{self, Config, Event, FS_OUT, Mark, RENDER_START_S, Trace, WARMUP_S};

/// Capture and render block sizes of the matrix.
pub const BLOCKS: [u32; 4] = [48, 128, 480, 1024];

/// The five loss-free scenarios (aa635f decision 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drift {
    Plus100,
    Minus100,
    Ramp,
    In44k1,
    In96k,
}

impl Drift {
    pub const ALL: [Self; 5] = [
        Self::Plus100,
        Self::Minus100,
        Self::Ramp,
        Self::In44k1,
        Self::In96k,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Plus100 => "48k +100ppm",
            Self::Minus100 => "48k -100ppm",
            Self::Ramp => "48k -30ppm+0.3ppm/s",
            Self::In44k1 => "44.1k +100ppm",
            Self::In96k => "96k +100ppm",
        }
    }

    fn params(self) -> (u32, f64, f64) {
        match self {
            Self::Plus100 => (48_000, 100.0, 0.0),
            Self::Minus100 => (48_000, -100.0, 0.0),
            Self::Ramp => (48_000, -30.0, 0.3),
            Self::In44k1 => (44_100, 100.0, 0.0),
            Self::In96k => (96_000, 100.0, 0.0),
        }
    }
}

/// The event runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EventRun {
    BurstStep,
    PauseEos,
    PauseReset,
    Dropout,
    Jump,
    /// Long-outage probe: a shift outage of this many seconds.
    Outage(f64),
    /// Long-outage probe: a 30 s EOS pause.
    LongPause,
}

impl EventRun {
    pub const MAIN: [Self; 5] = [
        Self::BurstStep,
        Self::PauseEos,
        Self::PauseReset,
        Self::Dropout,
        Self::Jump,
    ];
    pub const OUTAGES: [Self; 5] = [
        Self::Outage(2.9),
        Self::Outage(10.0),
        Self::Outage(20.0),
        Self::Outage(30.0),
        Self::LongPause,
    ];

    pub fn name(self) -> String {
        match self {
            Self::BurstStep => "burst-step 480->1024".into(),
            Self::PauseEos => "pause/resume EOS".into(),
            Self::PauseReset => "pause/resume RESET_STREAM".into(),
            Self::Dropout => "dropout 200ms".into(),
            Self::Jump => "jump +fs_in".into(),
            Self::Outage(s) => format!("outage shift {s:.1}s"),
            Self::LongPause => "outage EOS pause 30.0s".into(),
        }
    }
}

/// A matrix cell's config. The scenario name, which seeds the RNG, names
/// the cell (scenario, capture and render block).
pub fn matrix_config(d: Drift, capture: u32, render: u32, seed: u64) -> Config {
    let (fs_in, drift_ppm, ramp_ppm_s) = d.params();
    Config {
        name: format!("{} C{capture} B{render}", d.name()),
        seed,
        fs_in,
        capture,
        render,
        drift_ppm,
        ramp_ppm_s,
        duration_s: 60.0,
        event: Event::None,
        render_start_s: RENDER_START_S,
        holds: Vec::new(),
        episodes: Vec::new(),
        burst_seed_ns: 0,
        max_target_ms: None,
        render_stalls: Vec::new(),
        render_steps: Vec::new(),
        prelock_refill: true,
    }
}

/// An event run's config: 48 kHz → 48 kHz, +100 ppm, 480/480.
pub fn event_config(e: EventRun, seed: u64) -> Config {
    let (event, duration_s) = match e {
        EventRun::BurstStep => (
            Event::CaptureStep {
                at_s: 30.0,
                frames: 1024,
            },
            60.0,
        ),
        EventRun::PauseEos => (
            Event::Eos {
                at_s: 25.0,
                resume_s: 30.0,
            },
            120.0,
        ),
        EventRun::PauseReset => (Event::Reset { at_s: 25.0 }, 120.0),
        EventRun::Dropout => (
            Event::Dropout {
                at_s: 30.0,
                dur_s: 0.2,
            },
            60.0,
        ),
        EventRun::Jump => (Event::Jump { at_s: 30.0 }, 60.0),
        EventRun::Outage(s) => (
            Event::Dropout {
                at_s: 30.0,
                dur_s: s,
            },
            30.0 + s + 30.0,
        ),
        EventRun::LongPause => (
            Event::Eos {
                at_s: 30.0,
                resume_s: 60.0,
            },
            90.0,
        ),
    };
    Config {
        name: e.name(),
        seed,
        fs_in: 48_000,
        capture: 480,
        render: 480,
        drift_ppm: 100.0,
        ramp_ppm_s: 0.0,
        duration_s,
        event,
        render_start_s: RENDER_START_S,
        holds: Vec::new(),
        episodes: Vec::new(),
        burst_seed_ns: 0,
        max_target_ms: None,
        render_stalls: Vec::new(),
        render_steps: Vec::new(),
        prelock_refill: true,
    }
}

// ------------------------------------------------------------------ checks

/// One asserted (or reported) quantity of one run.
#[derive(Debug, Clone)]
pub struct Check {
    pub th: &'static str,
    pub measured: f64,
    pub limit: f64,
    /// `true`: measured ≤ limit passes; `false`: measured ≥ limit passes.
    pub upper: bool,
    pub provisional: bool,
    /// Listed among the thinnest margins (continuous quantities only).
    pub has_margin: bool,
}

impl Check {
    pub fn le(th: &'static str, measured: f64, limit: f64) -> Self {
        Self {
            th,
            measured,
            limit,
            upper: true,
            provisional: false,
            has_margin: true,
        }
    }

    pub fn ge(th: &'static str, measured: f64, limit: f64) -> Self {
        Self {
            th,
            measured,
            limit,
            upper: false,
            provisional: false,
            has_margin: false,
        }
    }

    /// A yes/no requirement, as `1 ≤ 1` (pass) or `0 ≥ 1` (fail).
    pub fn yes(th: &'static str, ok: bool) -> Self {
        Self::ge(th, if ok { 1.0 } else { 0.0 }, 1.0)
    }

    pub fn eq(th: &'static str, measured: f64, want: f64) -> Self {
        // |measured − want| ≤ 0.
        Self::le(th, (measured - want).abs(), 0.0).no_margin()
    }

    /// Not listed among the thinnest margins (a clamp or a count).
    pub fn no_margin(mut self) -> Self {
        self.has_margin = false;
        self
    }

    pub fn prov(mut self) -> Self {
        self.provisional = true;
        self
    }

    pub fn pass(&self) -> bool {
        if self.upper {
            self.measured <= self.limit
        } else {
            self.measured >= self.limit
        }
    }

    /// Relative margin `(limit − measured)/limit` (upper) for a nonzero
    /// limit; `None` for yes/no, equality, count and clamp checks.
    pub fn margin(&self) -> Option<f64> {
        (self.has_margin && self.upper && self.limit > 0.0)
            .then(|| (self.limit - self.measured) / self.limit)
    }
}

/// Everything measured for one run.
#[derive(Debug, Clone)]
pub struct RunResult {
    pub label: String,
    pub capture: u32,
    pub render: u32,
    pub seed: u64,
    pub checks: Vec<Check>,
    pub stats: Stats,
    /// Event-specific report values (name, formatted value).
    pub info: Vec<(&'static str, String)>,
    /// TH-10's two measures disagree on pass/fail (decision 8).
    pub th10_disagree: bool,
    /// The pause/resume window-end check failed (stop rule).
    pub window_fail: bool,
}

impl RunResult {
    pub fn failures(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| !c.pass())
    }

    pub fn passed(&self) -> bool {
        self.checks.iter().all(Check::pass)
    }
}

/// §5.11 metrics of one run.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    /// Lock time from the first Primed block, s.
    pub lock_s: Option<f64>,
    /// Steady-state TH-7 peak (outside the settle window), ppm.
    pub th7_peak: f64,
    pub th7_rms: f64,
    /// TH-7 peak inside the post-lock settle window, ppm.
    pub th7_settle_peak: f64,
    /// TH-7 peak inside the setpoint-ramp window (§5.11; c11f29), ppm.
    pub th7_ramp_peak: f64,
    pub th7_n: usize,
    pub th8_max: f64,
    /// Largest `|δ|` over its mode's clamp (TH-9 holds at ≤ 1).
    pub th9_ratio: f64,
    pub th10_fill: f64,
    pub th10_ef: f64,
    /// Smallest `W − (R + φ) − ρ·B`, ms of input.
    pub th11_min_ms: f64,
    pub max_occupancy: usize,
    pub underruns_warm: u32,
    pub underruns: u32,
    pub overruns_warm: u32,
    pub overruns: u32,
    pub rebuffers: u32,
    pub reacquires: u64,
    /// Largest `|e_f|` over the blocks after the first lock in which the
    /// loop updated, ms (story 709261); `None` without such a block.
    pub ef_lock_max: Option<f64>,
    /// One value per stretch of blocks that start in Concealing before the
    /// first lock (a pre-lock Concealing entry): the largest `target_ms −
    /// fill_last` over its blocks, ms, where `fill_last` is the fill of the
    /// last block with a loop update since the last Primed block (the
    /// pre-lock refill's reference, story dcf2fb); NaN when there was no
    /// such update.
    pub prelock_deficits_ms: Vec<f64>,
    /// Time with `δ` at the acquisition clamp (acquisition blocks), s.
    pub acq_clamp_s: f64,
    /// Pre-lock fill-bound measures (story d0e2a9, R2), over the blocks
    /// before the first lock. The longest stretch of loop updates with the
    /// PI error `e` (`fill − setpoint`, the setpoint being the target)
    /// above `FILL_BOUND_MS`, the ring not checked, s; a Start of
    /// Streaming restarts it and a block without an update leaves it.
    pub prelock_e_run_s: f64,
    /// The largest `e` and the largest ring excess (`Blk::ring_excess_ms`)
    /// over the blocks in which that stretch had reached
    /// `FILL_BOUND_HOLD_S`, ms; `None` without such a block.
    pub prelock_e_held_ms: Option<f64>,
    pub prelock_ring_held_ms: Option<f64>,
    /// The largest pre-lock hold of the backlog bound itself (`e` above
    /// the bound and the ring above `PRELOCK_RING_EXCESS_MS`), s.
    pub prelock_hold_max_s: f64,
    /// The largest fall of the applied target in one block before the
    /// first lock (same `fs_in`), ms; 0 without a fall.
    pub prelock_target_fall_ms: f64,
    /// Re-buffers applied on the pre-lock backlog bound's request.
    pub prelock_backlog_rebuffers: u32,
}

/// Per-block classification for the "after lock" thresholds (§5.11).
#[derive(Debug, Clone, Copy, Default)]
pub struct Class {
    pub after_lock: bool,
    pub th8: bool,
    /// A lock switch (§5.11): the lock criterion moved the loop from
    /// acquisition to tracking (a Primed block resuming in tracking is
    /// not one). It opens a 5 s post-lock settle window.
    pub lock_switch: bool,
    /// The first Streaming block in tracking after a re-buffer: it starts
    /// the 15 s post-refill recovery window (§5.11; human decision
    /// 2026-12-01, aa635f Q2).
    pub refill: bool,
}

pub fn classify(tr: &Trace, loss_from_ns: Option<u64>) -> Vec<Class> {
    let mut out = Vec::with_capacity(tr.blocks.len());
    let mut prev_tracking = false;
    let mut prev_reacq = 0u64;
    let mut in_reacq = false;
    let mut in_rebuf = false;
    let mut rebuf_resumed = false;
    let mut rebuf_open = false;
    for (i, b) in tr.blocks.iter().enumerate() {
        let primed = b.cause == Some(Cause::Primed);
        let lock_switch = b.tracking && !prev_tracking && !primed;
        if b.reacquires > prev_reacq {
            in_reacq = true;
        }
        if b.rebuffered {
            in_rebuf = true;
            rebuf_resumed = false;
            rebuf_open = true;
        }
        if in_reacq && lock_switch {
            in_reacq = false;
        }
        if in_rebuf && primed {
            rebuf_resumed = true;
        }
        let streaming_trk = b.after == StreamState::Streaming && b.tracking;
        if in_rebuf && rebuf_resumed && streaming_trk {
            in_rebuf = false;
        }
        // For a re-buffer that takes more than one block, the end of the
        // re-buffer exclusion (`in_rebuf` cleared above) and `refill` fall
        // on the same block: the first Streaming block in tracking after
        // the `Primed` block that ends the re-buffer's Priming, as SPEC
        // §5.11 requires. A re-buffer applied in Concealing can exit
        // Priming in the same block (the plan has `rebuffered`, cause
        // `Primed`, `after` Streaming): there `in_rebuf` is cleared in
        // that block, and `refill` is set on the next Streaming block in
        // tracking (`!b.rebuffered`). Story 48eec6 (clock_sim: a re-buffer
        // that resumes in its own block is judged steady, not by the
        // recovery window) tracks this difference from §5.11.
        let mut refill = false;
        if rebuf_open && streaming_trk && !b.rebuffered {
            rebuf_open = false;
            refill = true;
        }
        let in_loss = loss_from_ns.is_some_and(|l| b.t_ns >= l);
        let after_lock = b.locked_once && streaming_trk && !in_reacq && !in_rebuf && !in_loss;
        out.push(Class {
            after_lock,
            th8: after_lock && !lock_switch && !primed && i > 0,
            lock_switch,
            refill,
        });
        prev_tracking = b.tracking;
        prev_reacq = b.reacquires;
    }
    out
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

/// `|δ − d|`, ppm.
fn trim_err(tr: &Trace, i: usize) -> f64 {
    let b = &tr.blocks[i];
    (b.delta * 1e6 - tr.cfg.drift_at(secs(b.t_ns))).abs()
}

/// Signed `δ − d`, ppm.
fn trim_err_signed(tr: &Trace, i: usize) -> f64 {
    let b = &tr.blocks[i];
    b.delta * 1e6 - tr.cfg.drift_at(secs(b.t_ns))
}

/// Per-block TH-7 rule (§5.11 "Combination with the exclusions").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Th7 {
    /// Rules 1 and 2: TH-7 does not apply.
    None,
    /// Rule 3: setpoint-ramp window, ±80 ppm peak only (c11f29).
    Ramp,
    /// Rule 4: settle window, ±16 ppm peak only.
    Settle,
    /// Rule 4: steady-state limits.
    Steady,
}

/// Where TH-7 applies, block by block.
pub struct Th7Map {
    rule: Vec<Th7>,
    /// First block 5 s of render time after the first lock switch:
    /// the steady-state sample floor counts blocks from here.
    steady_from: Option<usize>,
}

impl Th7Map {
    /// Steady-state samples and eligible blocks (from `steady_from`) among
    /// the blocks `sel` selects. Blocks in the setpoint-ramp window are not
    /// eligible (c11f29): they are judged by the ramp bound instead, and a
    /// fall's ramp can outlast a 60 s run.
    fn floor(&self, sel: impl Fn(usize) -> bool) -> (usize, usize) {
        let from = self.steady_from.unwrap_or(self.rule.len());
        let n = (0..self.rule.len())
            .filter(|&i| sel(i) && self.rule[i] == Th7::Steady)
            .count();
        let eligible = (from..self.rule.len())
            .filter(|&i| sel(i) && self.rule[i] != Th7::Ramp)
            .count();
        (n, eligible)
    }

    /// Blocks in the setpoint-ramp window.
    pub fn ramp_blocks(&self) -> usize {
        self.rule.iter().filter(|r| **r == Th7::Ramp).count()
    }
}

/// The steady-state TH-7 sample floor (PR #58 Gate 2 N2): at least half
/// the blocks from 5 s after the first lock to the end of the region.
fn floor_check(th: &'static str, (n, eligible): (usize, usize)) -> Check {
    Check::ge(th, n as f64, (eligible as f64 / 2.0).ceil().max(1.0))
}

/// §5.11 metrics. `th7_mask` limits TH-7/TH-10 to the given blocks (the
/// pause/resume run asserts them only outside its window).
pub fn stats(tr: &Trace, cls: &[Class], th7_mask: Option<&[bool]>) -> (Stats, Th7Map) {
    let tb = tr.cfg.tb_s();
    let fs_in = f64::from(tr.cfg.fs_in);
    let mut s = Stats {
        th11_min_ms: f64::INFINITY,
        max_occupancy: tr.max_occupancy,
        ..Stats::default()
    };
    let first_primed = tr.blocks.iter().find(|b| b.cause == Some(Cause::Primed));
    let lock = tr.blocks.iter().find(|b| b.locked_once);
    if let (Some(p), Some(l)) = (first_primed, lock) {
        s.lock_s = Some(secs(l.t_ns) - secs(p.t_ns));
    }
    let mut sq = 0.0;
    // Post-lock settle window (§5.11): from a lock-switch block j, every
    // block i with the sum of B over blocks j..i-1 below 5·fs_out.
    let settle_frames = 5 * u64::from(FS_OUT);
    let mut since_switch: Option<u64> = None;
    // Post-refill recovery window (§5.11): from the first Streaming block
    // in tracking after a re-buffer, 15·fs_out output frames.
    let recovery_frames = 15 * u64::from(FS_OUT);
    let mut since_refill: Option<u64> = None;
    let mut since_first: Option<u64> = None;
    // Setpoint-ramp window (§5.11; c11f29): while the setpoint differs
    // from the target, and 30 s of render time after.
    let ramp_frames = 30 * u64::from(FS_OUT);
    let mut since_ramp: Option<u64> = None;
    let mut map = Th7Map {
        rule: Vec::with_capacity(tr.blocks.len()),
        steady_from: None,
    };
    // Pre-lock Concealing entries (story dcf2fb): the fill of the last
    // loop update since the last Primed block, ms, and the open entry's
    // largest deficit.
    let mut fill_last: Option<f64> = None;
    let mut entry: Option<f64> = None;
    // Pre-lock fill-bound measures (d0e2a9).
    let mut e_run = 0.0;
    let mut prev_target: Option<(f64, u32)> = None;
    for (i, b) in tr.blocks.iter().enumerate() {
        let c = cls[i];
        if !b.locked_once {
            if b.cause == Some(Cause::Primed) {
                e_run = 0.0;
            }
            if b.pi_updated
                && let Some(e) = b.fill_err_ms
            {
                if e > FILL_BOUND_MS {
                    e_run += tb;
                    s.prelock_e_run_s = s.prelock_e_run_s.max(e_run);
                    if e_run >= FILL_BOUND_HOLD_S - 1e-9 {
                        let mx = |o: Option<f64>, v: f64| Some(o.map_or(v, |m: f64| m.max(v)));
                        s.prelock_e_held_ms = mx(s.prelock_e_held_ms, e);
                        s.prelock_ring_held_ms = mx(s.prelock_ring_held_ms, b.ring_excess_ms);
                    }
                } else {
                    e_run = 0.0;
                }
            }
            s.prelock_hold_max_s = s.prelock_hold_max_s.max(b.hold_s);
            if let Some((t, fs)) = prev_target
                && fs == b.fs_in
            {
                s.prelock_target_fall_ms = s.prelock_target_fall_ms.max(t - b.target_ms);
            }
        }
        prev_target = Some((b.target_ms, b.fs_in));
        if b.rebuffered && b.rebuffer_rule == Some(RebufferRule::PrelockBacklog) {
            s.prelock_backlog_rebuffers += 1;
        }
        if b.before == StreamState::Concealing && !b.locked_once {
            let d = fill_last.map_or(f64::NAN, |f| b.target_ms - f);
            entry = Some(entry.map_or(d, |e| e.max(d)));
        } else if let Some(e) = entry.take() {
            s.prelock_deficits_ms.push(e);
        }
        if b.cause == Some(Cause::Primed) {
            fill_last = None;
        }
        if b.pi_updated {
            fill_last = b.fill_err_ms.map(|e| e + b.setpoint_ms);
        }
        if !b.tracking && b.delta.abs() >= ACQ_CLAMP * 0.999_999 {
            s.acq_clamp_s += tb;
        }
        if c.refill {
            since_refill = Some(0);
        }
        if c.lock_switch {
            since_switch = Some(0);
            if since_first.is_none() {
                since_first = Some(0);
            }
        }
        if map.steady_from.is_none() && since_first.is_some_and(|f| f >= settle_frames) {
            map.steady_from = Some(i);
        }
        if b.setpoint_frames != b.target_frames as f64 {
            since_ramp = Some(0);
        }
        let ramp = since_ramp.is_some_and(|f| f < ramp_frames);
        let settle = since_switch.is_some_and(|f| f < settle_frames)
            || since_refill.is_some_and(|f| f < recovery_frames);
        let t = secs(b.t_ns);
        let clamp = if b.tracking { TRK_CLAMP } else { ACQ_CLAMP };
        s.th9_ratio = s.th9_ratio.max(b.delta.abs() / clamp);
        if let Some(m) = b.raw_margin {
            s.th11_min_ms = s.th11_min_ms.min(m / fs_in * 1000.0);
        }
        if b.underrun {
            s.underruns += 1;
            if t >= WARMUP_S {
                s.underruns_warm += 1;
            }
        }
        if b.rebuffered {
            s.rebuffers += 1;
        }
        if b.locked_once && b.pi_updated {
            let e = b.e_f_ms.abs();
            s.ef_lock_max = Some(s.ef_lock_max.map_or(e, |m: f64| m.max(e)));
        }
        if c.th8 {
            let d = (b.delta - tr.blocks[i - 1].delta).abs() * 1e6 / tb;
            s.th8_max = s.th8_max.max(d);
        }
        if let Some(f) = &mut since_switch {
            *f += u64::from(tr.cfg.render);
        }
        if let Some(f) = &mut since_first {
            *f += u64::from(tr.cfg.render);
        }
        if let Some(f) = &mut since_refill {
            *f += u64::from(tr.cfg.render);
        }
        if let Some(f) = &mut since_ramp {
            *f += u64::from(tr.cfg.render);
        }
        // TH-7, first matching rule: (1) not after lock or excluded;
        // (2) post-re-phase window; (3) setpoint-ramp window: ±80 ppm peak
        // only (`th7_ramp_peak`); (4) settle or post-refill recovery
        // window: ±16 ppm peak only (`th7_settle_peak`); (5) steady state.
        // TH-10 applies in (3) to (5) alike.
        let th7_ok = th7_mask.is_none_or(|m| m[i]);
        map.rule.push(match (c.after_lock && th7_ok, ramp, settle) {
            (false, _, _) => Th7::None,
            (true, true, _) => Th7::Ramp,
            (true, false, true) => Th7::Settle,
            (true, false, false) => Th7::Steady,
        });
        if c.after_lock && th7_ok {
            let e = trim_err(tr, i);
            if ramp {
                s.th7_ramp_peak = s.th7_ramp_peak.max(e);
            } else if settle {
                s.th7_settle_peak = s.th7_settle_peak.max(e);
            } else {
                s.th7_peak = s.th7_peak.max(e);
                sq += e * e;
                s.th7_n += 1;
            }
            if let Some(f) = b.fill_err_ms {
                s.th10_fill = s.th10_fill.max(f.abs());
            }
            s.th10_ef = s.th10_ef.max(b.e_f_ms.abs());
        }
    }
    s.th7_rms = if s.th7_n > 0 {
        (sq / s.th7_n as f64).sqrt()
    } else {
        0.0
    };
    for &t in &tr.overruns {
        s.overruns += 1;
        if secs(t) >= WARMUP_S {
            s.overruns_warm += 1;
        }
    }
    s.prelock_deficits_ms.extend(entry);
    s.reacquires = tr.blocks.last().map_or(0, |b| b.reacquires);
    (s, map)
}

pub fn common_checks(s: &Stats, checks: &mut Vec<Check>) {
    // δ reaches the clamp by design (acquisition), so no margin.
    checks.push(Check::le("TH-9 |delta|/clamp", s.th9_ratio, 1.0).no_margin());
}

pub fn th7_checks(s: &Stats, ramp: bool, checks: &mut Vec<Check>) {
    checks.push(Check::le("TH-7 setpoint-ramp peak", s.th7_ramp_peak, 80.0));
    checks.push(Check::le("TH-7 settle peak", s.th7_settle_peak, 16.0));
    if ramp {
        checks.push(Check::le("TH-7 peak (ramp)", s.th7_peak, 10.0));
    } else {
        checks.push(Check::le("TH-7 peak", s.th7_peak, 8.0));
        checks.push(Check::le("TH-7 rms", s.th7_rms, 3.0));
    }
    checks.push(Check::le("TH-10 fill", s.th10_fill, 0.5));
    checks.push(Check::le("TH-10 e_f", s.th10_ef, 0.5));
}

pub fn result(cfg: &Config, label: String, stats: Stats, checks: Vec<Check>) -> RunResult {
    let th10_disagree = {
        let f = checks
            .iter()
            .find(|c| c.th == "TH-10 fill")
            .map(Check::pass);
        let e = checks.iter().find(|c| c.th == "TH-10 e_f").map(Check::pass);
        matches!((f, e), (Some(a), Some(b)) if a != b)
    };
    RunResult {
        label,
        capture: cfg.capture,
        render: cfg.render,
        seed: cfg.seed,
        checks,
        stats,
        info: Vec::new(),
        th10_disagree,
        window_fail: false,
    }
}

/// A loss-free matrix run (§7 M1 item 5, loss-free runs).
pub fn check_matrix(d: Drift, tr: &Trace) -> RunResult {
    let cls = classify(tr, None);
    let (s, map) = stats(tr, &cls, None);
    let mut c = Vec::new();
    c.push(Check::le(
        "TH-6 lock (s)",
        s.lock_s.unwrap_or(f64::INFINITY),
        15.0,
    ));
    c.push(floor_check("TH-7 steady samples", map.floor(|_| true)));
    th7_checks(&s, d == Drift::Ramp, &mut c);
    c.push(Check::le("TH-8 slew (ppm/s)", s.th8_max, 10.0));
    common_checks(&s, &mut c);
    c.push(Check::ge("TH-11 raw - rho*B (ms)", s.th11_min_ms, 0.0));
    c.push(Check::le(
        "TH-11 occupancy",
        s.max_occupancy as f64,
        (SLOT_RING_FRAMES - 1) as f64,
    ));
    c.push(Check::eq(
        "TH-12 underruns",
        f64::from(s.underruns_warm),
        0.0,
    ));
    // Loss-free runs also allow no underrun inside the warm-up, from the
    // first Primed block on (§7 M1 item 5; human decision 2026-12-03,
    // story 139eac).
    c.push(Check::eq(
        "start-up underruns",
        f64::from(s.underruns - s.underruns_warm),
        0.0,
    ));
    c.push(Check::eq("TH-12 overruns", f64::from(s.overruns_warm), 0.0));
    c.push(Check::eq("rebuffers", f64::from(s.rebuffers), 0.0));
    c.push(Check::eq("reacquires", s.reacquires as f64, 0.0));
    c.push(Check::eq(
        "post-lock target changes",
        post_lock_target_changes(tr) as f64,
        0.0,
    ));
    result(&tr.cfg, d.name().into(), s, c)
}

/// Blocks after the first lock that start in Streaming or Concealing and
/// change `target_frames` (c11f29 Gate 2). `reacquires` is 0 by
/// construction since c11f29, so this is the check that no target change
/// (the cause of a re-acquire before c11f29, and of a setpoint ramp since)
/// happens in a run that should have none.
pub fn post_lock_target_changes(tr: &Trace) -> usize {
    tr.blocks
        .windows(2)
        .filter(|w| {
            w[0].locked_once
                && matches!(
                    w[1].before,
                    StreamState::Streaming | StreamState::Concealing
                )
                && w[1].target_frames != w[0].target_frames
        })
        .count()
}

fn mark(tr: &Trace, m: Mark) -> Option<&sim::MarkRec> {
    tr.marks.iter().find(|r| r.mark == m)
}

/// Index of the first block at or after `t_ns`.
pub fn block_at(tr: &Trace, t_ns: u64) -> Option<usize> {
    tr.blocks.iter().position(|b| b.t_ns >= t_ns)
}

/// Seconds from `t0_ns` until `bad` stops holding for good, over the
/// blocks at or after `t0_ns` that `consider` selects: the time of the
/// first considered block after the last bad one (or of the first
/// considered block). `None` if no block is considered after the last bad
/// one.
fn settle(
    tr: &Trace,
    t0_ns: u64,
    consider: impl Fn(usize) -> bool,
    bad: impl Fn(usize) -> bool,
) -> Option<f64> {
    let start = block_at(tr, t0_ns)?;
    let mut last_bad = None;
    for i in start..tr.blocks.len() {
        if consider(i) && bad(i) {
            last_bad = Some(i);
        }
    }
    let from = last_bad.map_or(start, |i| i + 1);
    (from..tr.blocks.len())
        .find(|&i| consider(i))
        .map(|i| secs(tr.blocks[i].t_ns) - secs(t0_ns))
}

/// TH-15 recovery from `t0_ns`: the fill within ±0.5 ms of target in every
/// Streaming block from then on. `None` if it never settles.
pub fn th15_recovery(tr: &Trace, t0_ns: u64) -> Option<f64> {
    settle(
        tr,
        t0_ns,
        |i| tr.blocks[i].after == StreamState::Streaming,
        |i| tr.blocks[i].fill_err_ms.is_none_or(|f| f.abs() > 0.5),
    )
}

/// Largest `|δ|` over its clamp from `t0_ns` on.
pub fn clamp_ratio_from(tr: &Trace, t0_ns: u64) -> f64 {
    tr.blocks
        .iter()
        .filter(|b| b.t_ns >= t0_ns)
        .map(|b| b.delta.abs() / if b.tracking { TRK_CLAMP } else { ACQ_CLAMP })
        .fold(0.0, f64::max)
}

/// Largest `|δ − d|` (signed) over Streaming blocks from `t0_ns` on.
pub fn peak_trim_err_from(tr: &Trace, t0_ns: u64) -> f64 {
    let mut peak = 0.0f64;
    for (i, b) in tr.blocks.iter().enumerate() {
        if b.t_ns >= t0_ns && b.after == StreamState::Streaming {
            let e = trim_err_signed(tr, i);
            if e.abs() > peak.abs() {
                peak = e;
            }
        }
    }
    peak
}

pub fn fmt_opt(v: Option<f64>, p: usize) -> String {
    v.map_or_else(|| "none".into(), |x| format!("{x:.p$}"))
}

fn action_name(a: Option<TimelineAction>) -> String {
    match a {
        Some(TimelineAction::Shift(fd)) => format!("Shift({fd})"),
        Some(TimelineAction::Rephase) => "Rephase".into(),
        Some(TimelineAction::Reinit) => "Reinit".into(),
        None => "none".into(),
    }
}

/// The first Primed block at or after `t_ns`.
fn primed_after(tr: &Trace, t_ns: u64) -> Option<&sim::Blk> {
    tr.blocks
        .iter()
        .find(|b| b.t_ns >= t_ns && b.cause == Some(Cause::Primed))
}

/// An event run.
#[allow(clippy::too_many_lines)]
pub fn check_event(e: EventRun, tr: &Trace) -> RunResult {
    let mut c = Vec::new();
    let mut info: Vec<(&'static str, String)> = Vec::new();
    let mut window_fail = false;
    let s;
    match e {
        EventRun::BurstStep => {
            let step_ns = 30_000_000_000;
            let cls = classify(tr, None);
            let map;
            (s, map) = stats(tr, &cls, None);
            common_checks(&s, &mut c);
            // TH-7 with the 15 s post-refill recovery window from the first
            // Streaming block in tracking after the re-buffer (human
            // decision 2026-12-01, aa635f Q2).
            c.push(floor_check("TH-7 steady samples", map.floor(|_| true)));
            th7_checks(&s, false, &mut c);
            let back8 = settle(
                tr,
                step_ns,
                |i| cls[i].after_lock,
                |i| trim_err(tr, i) > 8.0,
            );
            c.push(Check::eq("rebuffers", f64::from(s.rebuffers), 1.0));
            let ur_after = tr
                .blocks
                .iter()
                .filter(|b| b.t_ns >= step_ns && b.underrun)
                .count();
            c.push(
                Check::le("underruns after step", ur_after as f64, 1.0)
                    .no_margin()
                    .prov(),
            );
            let settled = settle(
                tr,
                step_ns,
                |_| true,
                |i| {
                    let b = &tr.blocks[i];
                    !(b.after == StreamState::Streaming && b.tracking)
                },
            );
            c.push(
                Check::le(
                    "tracking after step (s)",
                    settled.unwrap_or(f64::INFINITY),
                    15.0,
                )
                .prov(),
            );
            let before = block_at(tr, step_ns).and_then(|i| i.checked_sub(1));
            info.push((
                "target_ms before -> end",
                format!(
                    "{} -> {}",
                    fmt_opt(before.map(|i| tr.blocks[i].target_ms), 2),
                    fmt_opt(tr.blocks.last().map(|b| b.target_ms), 2)
                ),
            ));
            let peak_target = tr
                .blocks
                .iter()
                .filter(|b| b.t_ns >= step_ns)
                .map(|b| b.target_ms)
                .fold(0.0, f64::max);
            info.push(("max target_ms after step", format!("{peak_target:.2}")));
            info.push(("underruns after step", ur_after.to_string()));
            info.push(("tracking after step (s)", fmt_opt(settled, 2)));
            info.push(("reacquires", s.reacquires.to_string()));
            info.push((
                "TH-7 settle peak (ppm)",
                format!("{:.2}", s.th7_settle_peak),
            ));
            info.push(("TH-7 ramp peak (ppm)", format!("{:.2}", s.th7_ramp_peak)));
            info.push(("TH-7 steady peak (ppm)", format!("{:.2}", s.th7_peak)));
            info.push(("TH-7 rms (ppm)", format!("{:.2}", s.th7_rms)));
            info.push((
                "peak delta-d after step (ppm)",
                format!("{:+.2}", peak_trim_err_from(tr, step_ns)),
            ));
            info.push(("back within 8 ppm after step (s)", fmt_opt(back8, 2)));
            // Margin of the return to ±8 ppm inside the recovery window.
            let start = cls.iter().position(|x| x.refill).map(|i| tr.blocks[i].t_ns);
            let into = start
                .zip(back8)
                .map(|(t0, b8)| b8 - (secs(t0) - secs(step_ns)));
            info.push((
                "recovery start after step (s)",
                fmt_opt(start.map(|t0| secs(t0) - secs(step_ns)), 3),
            ));
            info.push(("back within 8 ppm into window (s)", fmt_opt(into, 2)));
            info.push(("margin to 15 s (s)", fmt_opt(into.map(|x| 15.0 - x), 2)));
        }
        EventRun::PauseEos | EventRun::PauseReset => {
            let eos = e == EventRun::PauseEos;
            let resume = mark(tr, Mark::Resume);
            let cut = if eos { mark(tr, Mark::EosLast) } else { resume };
            let cut_ns = cut.map_or(u64::MAX, |m| m.t_ns);
            let rp_ns = resume.map_or(u64::MAX, |m| m.t_ns);
            let ow = tr.overwrites.iter().find(|o| o.t_ns >= rp_ns).copied();
            // The window: from the re-phase datagram to 60 s of PI-updating
            // blocks counted from the first block reading the overwrite.
            let rb = ow.and_then(|o| block_at(tr, o.t_ns));
            let need = 60 * u64::from(FS_OUT);
            let mut we = None;
            if let Some(rb) = rb {
                let mut acc = 0u64;
                for i in rb..tr.blocks.len() {
                    if tr.blocks[i].pi_updated {
                        acc += u64::from(tr.cfg.render);
                        if acc >= need {
                            we = Some(i);
                            break;
                        }
                    }
                }
            }
            let n = tr.blocks.len();
            let mask: Vec<bool> = (0..n)
                .map(|i| tr.blocks[i].t_ns < cut_ns || we.is_some_and(|w| i > w))
                .collect();
            let cls = classify(tr, None);
            let map;
            (s, map) = stats(tr, &cls, Some(&mask));
            common_checks(&s, &mut c);
            c.push(Check::yes(
                "last action Rephase",
                tr.last_action == Some(TimelineAction::Rephase),
            ));
            c.push(Check::yes(
                "resume action Rephase",
                resume.and_then(|m| m.action) == Some(TimelineAction::Rephase),
            ));
            c.push(Check::eq("reacquires", s.reacquires as f64, 0.0));
            c.push(Check::eq(
                "post-lock target changes",
                post_lock_target_changes(tr) as f64,
                0.0,
            ));
            c.push(Check::eq("rebuffers", f64::from(s.rebuffers), 0.0));
            c.push(Check::eq("underruns", f64::from(s.underruns), 0.0));
            let resumed = primed_after(tr, rp_ns);
            c.push(Check::yes(
                "resumes in tracking",
                resumed.is_some_and(|b| b.tracking),
            ));
            c.push(Check::le("TH-8 slew (ppm/s)", s.th8_max, 10.0));
            // TH-7 steady samples before the cut and after the window,
            // separately: at least half the eligible blocks of each region.
            c.push(floor_check(
                "TH-7 steady samples before cut",
                map.floor(|i| tr.blocks[i].t_ns < cut_ns),
            ));
            c.push(floor_check(
                "TH-7 steady samples after window",
                map.floor(|i| we.is_some_and(|w| i > w)),
            ));
            th7_checks(&s, false, &mut c);
            let we_t = we.map(|i| secs(tr.blocks[i].t_ns));
            c.push(Check::le(
                "window end (s)",
                we_t.unwrap_or(f64::INFINITY),
                100.0,
            ));
            // Stop rule at the window end.
            let (we_trim, we_ef) = we.map_or((f64::INFINITY, f64::INFINITY), |i| {
                (trim_err(tr, i), tr.blocks[i].e_f_ms.abs())
            });
            let wt = Check::le("window-end |delta-d|", we_trim, 8.0);
            let wf = Check::le("window-end |e_f|", we_ef, 0.5);
            window_fail = !wt.pass() || !wf.pass();
            c.push(wt);
            c.push(wf);
            // Resume delay.
            let delay_ms = match (resume, tr.resume_audible_ns) {
                (Some(r), Some(a)) => Some((a as f64 - r.t_ns as f64) / 1e6),
                _ => None,
            };
            let bound = tr.resume_bound_ms.unwrap_or(0.0);
            c.push(Check::le(
                "resume delay (ms)",
                delay_ms.unwrap_or(f64::INFINITY),
                bound,
            ));
            // Pause freeze (EOS only; the RESET variant has no pause):
            // `target_frames` at the last block before Idle and at the first
            // block after the resume datagram; the burst word as published
            // by the EOS datagram and by the resume datagram. (The word a
            // block loads can already hold the next resumed burst's valid
            // interval, which is not a pause: seed 12 has its first block
            // 9.9 ms after the resume datagram.)
            if eos {
                let after = block_at(tr, rp_ns);
                let before_idx = (0..after.unwrap_or(n))
                    .rev()
                    .find(|&i| tr.blocks[i].before != StreamState::Idle);
                let words = cut.zip(resume).map(|(a, b)| (a.burst, b.burst));
                let targets = after
                    .zip(before_idx)
                    .map(|(a, bi)| (tr.blocks[bi].target_frames, tr.blocks[a].target_frames));
                let ok = matches!((targets, words), (Some((t0, t1)), Some((w0, w1))) if t0 == t1 && w0 == w1);
                c.push(Check::yes("pause freeze", ok));
                // Every block between the EOS and the resume datagram
                // loads the EOS datagram's word (PR #58 Gate 2 N5).
                let held = words.is_some_and(|(w0, _)| {
                    let mut between = tr
                        .blocks
                        .iter()
                        .filter(|b| b.t_ns >= cut_ns && b.t_ns < rp_ns)
                        .peekable();
                    between.peek().is_some() && between.all(|b| b.burst == w0)
                });
                c.push(Check::yes("pause freeze: blocks hold the EOS word", held));
                // Harness sanity: copies 2 and 3 of the EOS marker are
                // dropped as duplicates (§4.B.4).
                c.push(Check::eq(
                    "EOS marker duplicates",
                    tr.counters.duplicate as f64,
                    2.0,
                ));
                info.push((
                    "freeze target",
                    targets.map_or_else(|| "n/a".into(), |(a, b)| format!("{a}->{b}")),
                ));
                info.push((
                    "freeze burst word (ns)",
                    words.map_or_else(
                        || "n/a".into(),
                        |(a, b)| format!("{}/{}->{}/{}", a.0, a.1, b.0, b.1),
                    ),
                ));
            }
            // Report values.
            let rb_ns = rb.map_or(u64::MAX, |i| tr.blocks[i].t_ns);
            let mut peak = 0.0f64;
            if let (Some(rb), Some(we)) = (rb, we) {
                for (i, c) in cls.iter().enumerate().take(we + 1).skip(rb) {
                    let v = trim_err_signed(tr, i);
                    if c.after_lock && v.abs() > peak.abs() {
                        peak = v;
                    }
                }
            }
            let back8 = settle(tr, rb_ns, |i| cls[i].after_lock, |i| trim_err(tr, i) > 8.0);
            let back_ef = settle(
                tr,
                rb_ns,
                |i| cls[i].after_lock,
                |i| tr.blocks[i].e_f_ms.abs() > 0.5,
            );
            info.push(("overwrite step (ms)", fmt_opt(ow.map(|o| o.step_ms), 3)));
            info.push(("peak delta-d in window (ppm)", format!("{peak:+.1}")));
            info.push(("back within 8 ppm (s)", fmt_opt(back8, 1)));
            info.push(("e_f back within 0.5 ms (s)", fmt_opt(back_ef, 1)));
            info.push(("window end (s)", fmt_opt(we_t, 1)));
            info.push(("window-end |delta-d| (ppm)", format!("{we_trim:.2}")));
            info.push(("window-end |e_f| (ms)", format!("{we_ef:.4}")));
            info.push(("resume delay (ms)", fmt_opt(delay_ms, 2)));
            info.push(("bound target_ms+2T (ms)", format!("{bound:.2}")));
        }
        EventRun::Dropout | EventRun::Jump => {
            let m = if e == EventRun::Dropout {
                Mark::AfterLoss
            } else {
                Mark::Jump
            };
            let rec = mark(tr, m);
            let t0 = rec.map_or(u64::MAX, |r| r.t_ns);
            let loss_from = match tr.cfg.event {
                Event::Dropout { at_s, .. } | Event::Jump { at_s } => (at_s * 1e9) as u64,
                _ => t0,
            };
            let cls = classify(tr, Some(loss_from));
            (s, _) = stats(tr, &cls, None);
            common_checks(&s, &mut c);
            let action = rec.and_then(|r| r.action);
            if e == EventRun::Dropout {
                // The shift is exactly the frames of the lost datagrams.
                let want = i32::try_from(tr.lost_frames).unwrap_or(i32::MAX);
                c.push(Check::yes(
                    "action Shift(lost frames)",
                    want > 0 && action == Some(TimelineAction::Shift(want)),
                ));
                c.push(Check::eq("reacquires", s.reacquires as f64, 0.0));
                c.push(Check::eq(
                    "post-lock target changes",
                    post_lock_target_changes(tr) as f64,
                    0.0,
                ));
            } else {
                c.push(Check::yes(
                    "action Reinit",
                    action == Some(TimelineAction::Reinit),
                ));
                c.push(Check::yes(
                    "resumes in tracking",
                    primed_after(tr, t0).is_some_and(|b| b.tracking),
                ));
            }
            let rec_s = th15_recovery(tr, t0);
            let clamp = clamp_ratio_from(tr, t0);
            let mut r = Check::le("TH-15 recovery (s)", rec_s.unwrap_or(f64::INFINITY), 5.0);
            let mut cl = Check::le("TH-15 |delta|/clamp", clamp, 0.999_999);
            if e == EventRun::Jump {
                r = r.prov();
                cl = cl.prov();
            }
            c.push(r);
            c.push(cl);
            info.push(("action", action_name(action)));
            info.push(("TH-15 recovery (s)", fmt_opt(rec_s, 2)));
            info.push(("max |delta| after / clamp", format!("{clamp:.3}")));
            info.push((
                "peak delta-d after (ppm)",
                format!("{:+.1}", peak_trim_err_from(tr, t0)),
            ));
            info.push(("reacquires", s.reacquires.to_string()));
            info.push(("underruns", s.underruns.to_string()));
        }
        EventRun::Outage(_) | EventRun::LongPause => {
            let m = if e == EventRun::LongPause {
                Mark::Resume
            } else {
                Mark::AfterLoss
            };
            let rec = mark(tr, m);
            let t0 = rec.map_or(u64::MAX, |r| r.t_ns);
            let cls = classify(tr, Some(t0));
            (s, _) = stats(tr, &cls, None);
            common_checks(&s, &mut c);
            c.push(Check::yes("finite state", tr.finite));
            // The largest rate step in the first 5 s after the resume.
            let step = tr
                .steps
                .iter()
                .filter(|st| st.t_ns >= t0 && st.t_ns < t0.saturating_add(5_000_000_000))
                .max_by(|a, b| a.dr_ppm.abs().total_cmp(&b.dr_ppm.abs()));
            info.push(("action", action_name(rec.and_then(|r| r.action))));
            info.push(("max |dr| step (ppm)", fmt_opt(step.map(|x| x.dr_ppm), 1)));
            info.push(("its dt (s)", fmt_opt(step.map(|x| x.dt_s), 3)));
            info.push((
                "peak delta-d after (ppm)",
                format!("{:+.1}", peak_trim_err_from(tr, t0)),
            ));
            info.push(("TH-15 recovery (s)", fmt_opt(th15_recovery(tr, t0), 2)));
            info.push((
                "max |delta| after / clamp",
                format!("{:.3}", clamp_ratio_from(tr, t0)),
            ));
            info.push(("reacquires", s.reacquires.to_string()));
        }
    }
    let mut r = result(&tr.cfg, e.name(), s, c);
    r.info = info;
    r.window_fail = window_fail;
    r
}

// ------------------------------------------------------------------ runner

/// Runs `cfgs` with `f`, in order. With `parallel`, runs are spread over
/// threads (each run stays on one thread) and the results keep the input
/// order.
pub fn run_all<T: Sync, R: Send>(cfgs: &[T], parallel: bool, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if !parallel {
        return cfgs.iter().map(&f).collect();
    }
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut slots: Vec<Option<R>> = (0..cfgs.len()).map(|_| None).collect();
    let results = std::sync::Mutex::new(&mut slots);
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(cfg) = cfgs.get(i) else { break };
                    let r = f(cfg);
                    results.lock().expect("a run panicked")[i] = Some(r);
                }
            });
        }
    });
    let out: Vec<R> = slots.into_iter().flatten().collect();
    assert_eq!(out.len(), cfgs.len(), "every run returns a result");
    out
}
