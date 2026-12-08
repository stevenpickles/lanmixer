//! Render stalls before the first lock (story 9a7ea3): the "pre-lock
//! render stall" run and its checks.
//!
//! Each case places one or more [`sim::RenderStall`]s at fixed offsets
//! from the first Primed block of the same seed's run without a stall
//! (the loss-free matrix cell: the run's name, which seeds the RNG, is the
//! cell's, and a stall changes no RNG draw). A case whose run without a
//! stall has locked before the (first) stall starts is not a pre-lock case:
//! it is reported, not judged.
//!
//! Bounds of the asserted set (judged runs):
//!
//! * (a) the first lock at most 15 s after the first Primed block (TH-6,
//!   [`Stats::lock_s`]);
//! * (b) TH-9 over the whole run;
//! * (c) no re-buffer and no re-acquire;
//! * (d) `target_ms` at the end within 0.25 ms of the run without a stall.
//!
//! The printed-only cases (the frames-lost pattern, a 2 s catch-up stall
//! and the PR #74 holds without the stalls) assert nothing. The PR #74
//! pattern itself (three 115 ms stalls, each 0.1 s after a 40 ms network
//! hold, on an unseeded session) is asserted since story dcf2fb with the
//! bounds of the pre-lock hold case H2 (`prelock_hold::hold_checks`, from
//! a second run without the pre-lock refill) instead of (a) to (d): its
//! holds underrun before the first lock, which now re-buffers.
//!
//! The Priming cases (story 045908) start the render loop at 0.0 s, before
//! the first datagram, and begin the stall about half a render period
//! before the first Primed block of the run without a stall (a negative
//! offset), so the block that would have been the Primed one is the first
//! one held. They add the check "stall in Priming": at least one render
//! block comes before the stall's gap and none of the blocks before it is
//! Primed. A late render start is `clock_sim_startup`'s
//! `manual_render_start_sweep`.

use std::fmt::Write as _;

use lanmixer_dsp::clock::ACQ_CLAMP;
use lanmixer_dsp::plc::{Cause, StreamState};

use crate::report::{Table, f};
use crate::scenarios::{
    Check, Drift, RunResult, Stats, classify, fmt_opt, matrix_config, result, stats,
};
use crate::sim::{self, Config, FS_OUT, Hold, RenderStall, StallPattern, Trace};

/// Length of every run, s.
pub const DURATION_S: f64 = 60.0;
/// Capture block of every run.
pub const CAPTURE: u32 = 480;
/// Spacing of the overdue blocks of the catch-up pattern, ns.
pub const SPACING_NS: u64 = 100_000;
/// Bound (a): the first lock after the first Primed block, s (TH-6).
pub const LOCK_BOUND_S: f64 = 15.0;
/// Bound (d): `|target_ms − target_ms without a stall|` at the end, ms.
pub const TARGET_BOUND_MS: f64 = 0.25;
/// The largest `|e_f|` is taken from this long after the first lock, s.
pub const EF_FROM_LOCK_S: f64 = 5.0;
/// The PR #74 pattern: a network hold of this length, ns, ...
pub const PR74_HOLD_NS: u64 = 40_000_000;
/// ... starting this long before each render stall, s.
pub const PR74_HOLD_BEFORE_S: f64 = 0.1;

/// Stall lengths of the single-stall cases, s.
pub const LENGTHS_S: [f64; 6] = [0.020, 0.050, 0.099, 0.115, 0.150, 0.500];
/// Stall offsets from the first Primed block, s.
pub const OFFSETS_S: [f64; 3] = [0.3, 1.0, 2.5];
/// Render start of the Priming cases, s: the render loop runs before the
/// first datagram.
pub const PRIMING_RENDER_START_S: f64 = 0.0;

/// One pre-lock render-stall case.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub drift: Drift,
    pub render: u32,
    /// Nominal render start, s ([`sim::RENDER_START_S`] unless a Priming
    /// case).
    pub render_start_s: f64,
    /// `(offset from the first Primed block, length)`, s, in time order.
    pub stalls: Vec<(f64, f64)>,
    pub pattern: StallPattern,
    /// Offsets of 40 ms network holds from the first Primed block, s (the
    /// PR #74 pattern: 0.1 s before each stall).
    pub holds: Vec<f64>,
    /// Bounds (a) to (d) are asserted on judged runs.
    pub asserted: bool,
    /// The bounds of the pre-lock hold case H2 are asserted on judged
    /// runs instead of (a) to (d) (the PR #74 row; story dcf2fb).
    pub hold_bounds: bool,
}

impl Case {
    pub fn name(&self) -> String {
        let st: Vec<String> = self
            .stalls
            .iter()
            .map(|(at, len)| {
                let d = if at.abs() < 0.1 { 3 } else { 1 };
                format!("{:.0}ms@{at:.d$}s", len * 1000.0)
            })
            .collect();
        let p = match self.pattern {
            StallPattern::CatchUp { spacing_ns } => format!("catch-up {}us", spacing_ns / 1000),
            StallPattern::CatchUpPause { .. } => unreachable!("not a pre-lock case"),
            StallPattern::FramesLost => "frames lost".into(),
        };
        let h = if self.holds.is_empty() {
            String::new()
        } else {
            let at: Vec<String> = self.holds.iter().map(|at| format!("{at:.1}s")).collect();
            format!(" + 40ms holds@{}", at.join(","))
        };
        let st = if st.is_empty() {
            "none".to_string()
        } else {
            format!("{} {p}", st.join(","))
        };
        let rs = if self.priming() { " start 0.0s" } else { "" };
        format!(
            "pre-lock stall {st}{h} {} C{CAPTURE} B{}{rs}",
            self.drift.name(),
            self.render
        )
    }

    /// A Priming case: the (first) stall begins before the first Primed
    /// block of the run without a stall.
    pub fn priming(&self) -> bool {
        self.stalls.first().is_some_and(|st| st.0 < 0.0)
    }
}

fn case(drift: Drift, render: u32, stalls: &[(f64, f64)]) -> Case {
    Case {
        drift,
        render,
        render_start_s: sim::RENDER_START_S,
        stalls: stalls.to_vec(),
        pattern: StallPattern::CatchUp {
            spacing_ns: SPACING_NS,
        },
        holds: Vec::new(),
        asserted: true,
        hold_bounds: false,
    }
}

/// The default-run case: one 115 ms stall 1.0 s after the first Primed
/// block, 48 kHz +100 ppm, 480/480.
pub fn reference() -> Case {
    case(Drift::Plus100, 480, &[(1.0, 0.115)])
}

/// A Priming case: render start 0.0 s, one stall of `len_s` beginning half
/// a render period before the first Primed block of the run without a
/// stall.
fn priming_case(render: u32, len_s: f64) -> Case {
    let half_period_s = f64::from(render) / f64::from(FS_OUT) / 2.0;
    let mut c = case(Drift::Plus100, render, &[(-half_period_s, len_s)]);
    c.render_start_s = PRIMING_RENDER_START_S;
    c
}

/// The asserted set: every length at every offset (48 kHz +100 ppm,
/// 480/480); three 115 ms stalls at 1.0, 2.5 and 4.0 s; the 115 ms
/// stall at 1.0 s at −100 ppm, at 44.1 kHz and with render blocks 128 and
/// 1024; and the Priming cases (50, 115 and 500 ms at render 480, 115 ms
/// at render 128).
pub fn asserted_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for len in LENGTHS_S {
        for at in OFFSETS_S {
            out.push(case(Drift::Plus100, 480, &[(at, len)]));
        }
    }
    out.push(case(
        Drift::Plus100,
        480,
        &[(1.0, 0.115), (2.5, 0.115), (4.0, 0.115)],
    ));
    out.push(case(Drift::Minus100, 480, &[(1.0, 0.115)]));
    out.push(case(Drift::In44k1, 480, &[(1.0, 0.115)]));
    out.push(case(Drift::Plus100, 128, &[(1.0, 0.115)]));
    out.push(case(Drift::Plus100, 1024, &[(1.0, 0.115)]));
    for (render, len) in [(480, 0.05), (480, 0.115), (480, 0.5), (128, 0.115)] {
        out.push(priming_case(render, len));
    }
    out
}

/// The cases after the asserted set: the frames-lost pattern for 115 and
/// 500 ms at 1.0 s and a 2 s catch-up stall at 1.0 s (printed only), the
/// PR #74 pattern (three 115 ms stalls, each 0.1 s after a 40 ms network
/// hold, on an unseeded session; asserted with H2's bounds since story
/// dcf2fb), and the same holds without the stalls (printed only).
pub fn printed_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for len in [0.115, 0.5] {
        let mut c = case(Drift::Plus100, 480, &[(1.0, len)]);
        c.pattern = StallPattern::FramesLost;
        c.asserted = false;
        out.push(c);
    }
    let mut c = case(Drift::Plus100, 480, &[(1.0, 2.0)]);
    c.asserted = false;
    out.push(c);
    let mut c = case(
        Drift::Plus100,
        480,
        &[(1.0, 0.115), (2.5, 0.115), (4.0, 0.115)],
    );
    c.holds = c
        .stalls
        .iter()
        .map(|st| st.0 - PR74_HOLD_BEFORE_S)
        .collect();
    c.hold_bounds = true;
    let mut h = c.clone();
    h.stalls.clear();
    h.asserted = false;
    h.hold_bounds = false;
    out.push(c);
    out.push(h);
    out
}

/// The run without a stall of one seed, as the stall runs need it.
#[derive(Debug, Clone, Copy)]
pub struct Base {
    pub drift: Drift,
    pub render: u32,
    pub render_start_s: f64,
    pub seed: u64,
    /// The first Primed block, s.
    pub primed_s: f64,
    /// Render blocks before the first Primed one.
    pub blocks_before_primed: usize,
    /// The first block with the loop locked, s (absolute).
    pub lock_at_s: Option<f64>,
    /// [`Stats::lock_s`].
    pub lock_s: Option<f64>,
    pub target_end_ms: f64,
    /// Time with `δ` at the acquisition clamp, s.
    pub at_clamp_s: f64,
}

/// The config of the run without a stall: the loss-free matrix cell.
pub fn base_config(drift: Drift, render: u32, render_start_s: f64, seed: u64) -> Config {
    let mut cfg = matrix_config(drift, CAPTURE, render, seed);
    cfg.render_start_s = render_start_s;
    cfg.duration_s = DURATION_S;
    cfg
}

pub fn base(drift: Drift, render: u32, render_start_s: f64, seed: u64) -> Base {
    let tr = sim::run(&base_config(drift, render, render_start_s, seed));
    let (s, _) = stats(&tr, &classify(&tr, None), None);
    Base {
        drift,
        render,
        render_start_s,
        seed,
        primed_s: first_primed_s(&tr).expect("the run without a stall primes"),
        blocks_before_primed: tr
            .blocks
            .iter()
            .take_while(|b| b.cause != Some(Cause::Primed))
            .count(),
        lock_at_s: tr
            .blocks
            .iter()
            .find(|b| b.locked_once)
            .map(|b| secs(b.t_ns)),
        lock_s: s.lock_s,
        target_end_ms: tr.blocks.last().map_or(f64::NAN, |b| b.target_ms),
        at_clamp_s: at_acq_clamp_s(&tr),
    }
}

/// The config of `case` for `base`'s seed: the matrix cell with the stalls
/// (and holds) placed from `base`'s first Primed block.
pub fn config(case: &Case, base: &Base) -> Config {
    let mut cfg = base_config(case.drift, case.render, case.render_start_s, base.seed);
    cfg.render_stalls = case
        .stalls
        .iter()
        .map(|&(at, len_s)| RenderStall {
            at_s: base.primed_s + at,
            len_s,
            pattern: case.pattern,
        })
        .collect();
    cfg.holds = case
        .holds
        .iter()
        .map(|&at| Hold {
            at_s: base.primed_s + at,
            gap_ns: PR74_HOLD_NS,
        })
        .collect();
    cfg
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

fn ns(s: f64) -> u64 {
    (s * 1e9).round() as u64
}

fn first_primed_s(tr: &Trace) -> Option<f64> {
    tr.blocks
        .iter()
        .find(|b| b.cause == Some(Cause::Primed))
        .map(|b| secs(b.t_ns))
}

/// Time with `δ` at the acquisition clamp (acquisition blocks only), s.
fn at_acq_clamp_s(tr: &Trace) -> f64 {
    tr.blocks
        .iter()
        .filter(|b| !b.tracking && b.delta.abs() >= ACQ_CLAMP * 0.999_999)
        .count() as f64
        * tr.cfg.tb_s()
}

/// What one stall run measured.
#[derive(Debug, Clone, Copy)]
pub struct Measured {
    /// The run without a stall had not locked when the first stall (or
    /// hold) began.
    pub judged: bool,
    pub lock_s: Option<f64>,
    /// `lock_s` minus that of the run without a stall, s.
    pub dlock_s: Option<f64>,
    pub at_clamp_s: f64,
    pub base_at_clamp_s: f64,
    pub conceal: usize,
    pub underruns: u32,
    pub rebuffers: u32,
    pub reacquires: u64,
    pub th9: f64,
    pub target_end_ms: f64,
    /// `target_ms` at the end minus that of the run without a stall, ms.
    pub dtarget_ms: f64,
    pub max_target_ms: f64,
    /// Largest `|Ŷ − Y|` from the first stall (or hold) on, ms of output.
    pub yhat_ms: f64,
    pub th7_settle: f64,
    pub th7_steady: f64,
    /// Largest `|e_f|` from 5 s after the first lock, ms.
    pub ef_ms: f64,
    /// Longest interval between two render blocks, s.
    pub longest_gap_s: f64,
    /// Bounds (a) to (d).
    pub bounds: [bool; 4],
    /// The stall began in Priming (see [`in_priming`]).
    pub in_priming: bool,
    /// Stream state after the last block before the stall's gap.
    pub state_before_gap: Option<StreamState>,
    /// The first Primed block of the stall run, s.
    pub primed_s: Option<f64>,
    /// ... minus that of the run without a stall, s.
    pub primed_delay_s: Option<f64>,
}

/// One stall run's result: the checks (judged runs of the asserted set
/// only) and the measurements.
#[derive(Debug, Clone)]
pub struct PreLock {
    pub r: RunResult,
    pub m: Measured,
}

pub fn measure(case: &Case, tr: &Trace, base: &Base) -> (Stats, Measured) {
    let (s, _) = stats(tr, &classify(tr, None), None);
    // The first stall, or the first hold if it comes earlier.
    let first_at = base.primed_s
        + case
            .stalls
            .iter()
            .map(|st| st.0)
            .chain(case.holds.iter().copied())
            .fold(f64::INFINITY, f64::min);
    let judged = base.lock_at_s.is_none_or(|l| l >= first_at);
    let before_gap = &tr.blocks[..tr
        .blocks
        .iter()
        .position(|b| b.t_ns >= ns(first_at))
        .unwrap_or(tr.blocks.len())];
    let in_priming = base.blocks_before_primed > 0
        && !before_gap.is_empty()
        && before_gap.iter().all(|b| b.cause != Some(Cause::Primed));
    let primed_s = first_primed_s(tr);
    let gap = tr
        .blocks
        .iter()
        .position(|b| b.t_ns >= ns(first_at))
        .unwrap_or(tr.blocks.len());
    let yhat_ms = tr.blocks[gap..]
        .iter()
        .filter_map(|b| b.yhat_err)
        .map(f64::abs)
        .fold(0.0, f64::max)
        / f64::from(FS_OUT)
        * 1000.0;
    let conceal = tr
        .blocks
        .iter()
        .filter(|b| b.before != StreamState::Concealing && b.after == StreamState::Concealing)
        .count();
    let lock_at = tr.blocks.iter().find(|b| b.locked_once).map(|b| b.t_ns);
    let ef_ms = lock_at.map_or(f64::NAN, |l| {
        tr.blocks
            .iter()
            .filter(|b| b.t_ns >= l + ns(EF_FROM_LOCK_S))
            .map(|b| b.e_f_ms.abs())
            .fold(0.0, f64::max)
    });
    let target_end_ms = tr.blocks.last().map_or(f64::NAN, |b| b.target_ms);
    let dtarget_ms = target_end_ms - base.target_end_ms;
    let max_target_ms = tr.blocks.iter().map(|b| b.target_ms).fold(0.0, f64::max);
    let th9 = s.th9_ratio;
    let bounds = [
        s.lock_s.is_some_and(|l| l <= LOCK_BOUND_S),
        th9 <= 1.0,
        s.rebuffers == 0 && s.reacquires == 0,
        dtarget_ms.abs() <= TARGET_BOUND_MS,
    ];
    let longest_gap_s = tr
        .blocks
        .windows(2)
        .map(|w| secs(w[1].t_ns - w[0].t_ns))
        .fold(0.0, f64::max);
    let m = Measured {
        judged,
        longest_gap_s,
        lock_s: s.lock_s,
        dlock_s: s.lock_s.zip(base.lock_s).map(|(a, b)| a - b),
        at_clamp_s: at_acq_clamp_s(tr),
        base_at_clamp_s: base.at_clamp_s,
        conceal,
        underruns: s.underruns,
        rebuffers: s.rebuffers,
        reacquires: s.reacquires,
        th9,
        target_end_ms,
        dtarget_ms,
        max_target_ms,
        yhat_ms,
        th7_settle: s.th7_settle_peak,
        th7_steady: s.th7_peak,
        ef_ms,
        bounds,
        in_priming,
        state_before_gap: before_gap.last().map(|b| b.after),
        primed_s,
        primed_delay_s: primed_s.map(|p| p - base.primed_s),
    };
    (s, m)
}

fn bounds_str(b: [bool; 4]) -> String {
    ["a", "b", "c", "d"]
        .iter()
        .zip(b)
        .map(|(n, ok)| if ok { (*n).to_string() } else { "-".into() })
        .collect()
}

/// Every stall of `case` shows in the blocks: the first block at or after
/// its end follows its predecessor by at least its length less 1 ms (the
/// predecessor, due before the stall, may wake inside it by its jitter).
fn stalls_seen(case: &Case, tr: &Trace, base: &Base) -> bool {
    case.stalls.iter().all(|&(at, len)| {
        let to = ns(base.primed_s + at + len);
        tr.blocks
            .iter()
            .position(|b| b.t_ns >= to)
            .is_some_and(|i| i > 0 && tr.blocks[i].t_ns - tr.blocks[i - 1].t_ns >= ns(len - 1e-3))
    })
}

/// Checks one stall run: on every run of the asserted set that the stalls
/// happened, and bounds (a) to (d) on its judged runs (H2's bounds for a
/// `hold_bounds` case, with `off` its run without the pre-lock refill);
/// nothing on any other run.
pub fn check(case: &Case, tr: &Trace, off: Option<&Trace>, base: &Base) -> PreLock {
    let (s, m) = measure(case, tr, base);
    let mut c = Vec::new();
    if case.asserted {
        c.push(Check::yes("stall seen", stalls_seen(case, tr, base)));
    }
    if case.asserted && case.priming() {
        c.push(Check::yes("stall in Priming", m.in_priming));
    }
    let hold = off.map(|off| {
        (
            crate::prelock_hold::measure(tr).1,
            crate::prelock_hold::measure(off).1,
        )
    });
    if let Some((on, off)) = hold.as_ref().filter(|_| m.judged) {
        c.extend(crate::prelock_hold::hold_checks(on, off, base, false));
    } else if case.asserted && m.judged {
        c.push(Check::le(
            "(a) TH-6 lock (s)",
            m.lock_s.unwrap_or(f64::INFINITY),
            LOCK_BOUND_S,
        ));
        c.push(Check::le("(b) TH-9 |delta|/clamp", m.th9, 1.0).no_margin());
        c.push(Check::eq("(c) rebuffers", f64::from(m.rebuffers), 0.0));
        c.push(Check::eq("(c) reacquires", m.reacquires as f64, 0.0));
        c.push(Check::le(
            "(d) |target end - no stall| (ms)",
            m.dtarget_ms.abs(),
            TARGET_BOUND_MS,
        ));
    }
    let mut r = result(&tr.cfg, case.name(), s, c);
    let mut prime_info = Vec::new();
    if case.priming() {
        prime_info = vec![
            (
                "state before gap",
                m.state_before_gap
                    .map_or("none".into(), |s| format!("{s:?}")),
            ),
            ("first Primed, stall (s)", fmt_opt(m.primed_s, 3)),
            (
                "first Primed delay (ms)",
                fmt_opt(m.primed_delay_s.map(|d| d * 1000.0), 1),
            ),
        ];
    }
    r.info = vec![
        ("judged", if m.judged { "yes" } else { "no" }.into()),
        ("first Primed (s)", format!("{:.3}", base.primed_s)),
        (
            "no-stall lock at (s)",
            fmt_opt(base.lock_at_s.map(|l| l - base.primed_s), 2),
        ),
        ("lock (s)", fmt_opt(m.lock_s, 2)),
        ("dlock (s)", fmt_opt(m.dlock_s, 2)),
        ("at acq clamp (s)", format!("{:.2}", m.at_clamp_s)),
        ("same, no stall (s)", format!("{:.2}", m.base_at_clamp_s)),
        (
            "longest render gap (ms)",
            format!("{:.1}", m.longest_gap_s * 1000.0),
        ),
        ("Concealing entries", m.conceal.to_string()),
        ("underruns", m.underruns.to_string()),
        ("rebuf/reacq", format!("{}/{}", m.rebuffers, m.reacquires)),
        ("TH-9 |delta|/clamp", format!("{:.3}", m.th9)),
        ("target end (ms)", format!("{:.3}", m.target_end_ms)),
        ("dtarget (ms)", format!("{:+.3}", m.dtarget_ms)),
        ("max target (ms)", format!("{:.3}", m.max_target_ms)),
        ("max |Yhat-Y| after (ms)", format!("{:.4}", m.yhat_ms)),
        ("TH-7 settle (ppm)", format!("{:.2}", m.th7_settle)),
        ("TH-7 steady (ppm)", format!("{:.2}", m.th7_steady)),
        ("max |e_f| lock+5 s (ms)", f(m.ef_ms, 4)),
        ("bounds", bounds_str(m.bounds)),
    ];
    r.info.extend(prime_info);
    if let Some((on, off)) = &hold {
        r.info
            .extend(crate::prelock_hold::info(on, off, base).into_iter().skip(2));
    }
    PreLock { r, m }
}

/// Runs `case` for `base` and checks it; a `hold_bounds` case also runs
/// without the pre-lock refill.
pub fn run(case: &Case, base: &Base) -> PreLock {
    let cfg = config(case, base);
    let off = case.hold_bounds.then(|| {
        let mut cfg = cfg.clone();
        cfg.prelock_refill = false;
        sim::run(&cfg)
    });
    check(case, &sim::run(&cfg), off.as_ref(), base)
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        f64::midpoint(v[n / 2 - 1], v[n / 2])
    }
}

/// The largest of `v`, ignoring NaN (not measured); NaN if all are.
fn worst(v: &[f64]) -> f64 {
    v.iter()
        .copied()
        .filter(|x| !x.is_nan())
        .fold(f64::NAN, f64::max)
}

/// Pre-lock summary: one row per case, over its seeds. Lock and clamp
/// figures are over every seed; the bound counts are over judged runs.
pub fn summary(all: &[(Case, Vec<PreLock>)], out: &mut String) {
    let _ = writeln!(out, "\n## Pre-lock render-stall summary (over seeds)\n");
    let mut t = Table::new(&[
        "case",
        "judged",
        "lock med/worst s",
        "dlock med/worst s",
        "at clamp med/worst s",
        "Conceal max",
        "UR max",
        "max |dtarget| ms",
        "max target ms",
        "max |Yhat-Y| ms",
        "TH-7 settle ppm",
        "TH-7 steady ppm",
        "max |e_f| ms",
        "a/b/c/d (judged)",
    ]);
    for (c, ps) in all {
        let col =
            |g: &dyn Fn(&Measured) -> f64| -> Vec<f64> { ps.iter().map(|p| g(&p.m)).collect() };
        let pair = |g: &dyn Fn(&Measured) -> f64, d: usize| {
            let mut v = col(g);
            let w = worst(&v);
            format!("{} / {}", f(median(&mut v), d), f(w, d))
        };
        let judged: Vec<&PreLock> = ps.iter().filter(|p| p.m.judged).collect();
        let n_ok = |k: usize| judged.iter().filter(|p| p.m.bounds[k]).count();
        t.row(vec![
            c.name(),
            format!("{}/{}", judged.len(), ps.len()),
            pair(&|m| m.lock_s.unwrap_or(f64::INFINITY), 2),
            pair(&|m| m.dlock_s.unwrap_or(f64::INFINITY), 2),
            pair(&|m| m.at_clamp_s, 2),
            f(worst(&col(&|m| m.conceal as f64)), 0),
            f(worst(&col(&|m| f64::from(m.underruns))), 0),
            f(worst(&col(&|m| m.dtarget_ms.abs())), 3),
            f(worst(&col(&|m| m.max_target_ms)), 2),
            f(worst(&col(&|m| m.yhat_ms)), 4),
            f(worst(&col(&|m| m.th7_settle)), 2),
            f(worst(&col(&|m| m.th7_steady)), 2),
            f(worst(&col(&|m| m.ef_ms)), 4),
            format!("{}/{}/{}/{}", n_ok(0), n_ok(1), n_ok(2), n_ok(3)),
        ]);
    }
    t.render(out);
    summary_priming(all, out);
}

/// Summary of the Priming cases: the stream state before the gap (counts
/// over the seeds) and the first Primed block of the stall run.
fn summary_priming(all: &[(Case, Vec<PreLock>)], out: &mut String) {
    if !all.iter().any(|(c, _)| c.priming()) {
        return;
    }
    let _ = writeln!(out, "\n## Priming-phase stall summary (over seeds)\n");
    let mut t = Table::new(&[
        "case",
        "stall in Priming",
        "state before gap Priming/Idle",
        "first Primed delay med/worst ms",
    ]);
    for (c, ps) in all.iter().filter(|(c, _)| c.priming()) {
        let n = |st: StreamState| {
            ps.iter()
                .filter(|p| p.m.state_before_gap == Some(st))
                .count()
        };
        let mut d: Vec<f64> = ps
            .iter()
            .map(|p| p.m.primed_delay_s.map_or(f64::INFINITY, |d| d * 1000.0))
            .collect();
        let w = worst(&d);
        t.row(vec![
            c.name(),
            format!(
                "{}/{}",
                ps.iter().filter(|p| p.m.in_priming).count(),
                ps.len()
            ),
            format!("{}/{}", n(StreamState::Priming), n(StreamState::Idle)),
            format!("{} / {}", f(median(&mut d), 1), f(w, 1)),
        ]);
    }
    t.render(out);
}
