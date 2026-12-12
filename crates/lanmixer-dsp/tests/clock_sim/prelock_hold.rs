//! Network holds before the first lock on an unseeded session (story
//! dcf2fb): the "pre-lock hold" runs and their checks.
//!
//! Each case places [`sim::Hold`]s at fixed offsets from the first Primed
//! block of the same seed's run without holds (the loss-free matrix cell
//! with `burst_seed_ns = 0`, as `prelock_stall.rs` places its stalls; a
//! hold changes no RNG draw). Every case runs twice per seed: with the
//! pre-lock refill (§5.5.2) and without it (`Config::prelock_refill =
//! false`, the behaviour before the story), and the table puts the two
//! side by side ("off" and "on").
//!
//! * H1: one 40 ms hold 1.0 s after the first Primed block.
//! * H2: 40 ms holds at 0.9, 2.4 and 3.9 s (the PR #74 pattern without its
//!   render stalls).
//! * H3: holds of 20, 30 and 40 ms at 0.9, 2.4 and 3.9 s (each raises the
//!   target again).
//! * H4: H2 at −100 ppm, at 44.1 kHz → 48 kHz, and with render blocks 128
//!   and 1024.
//! * H5: one 15 ms hold at 1.0 s (the target rises; no re-buffer is
//!   expected): printed, asserted only for TH-9 and `rebuffers ≤
//!   underrun`.
//!
//! Bounds of H1 to H4 (judged runs: the run without holds has not locked
//! when the first hold starts), on the run with the rule:
//!
//! * `rebuffers ≥ 1` and `rebuffers ≤ underrun`;
//! * no underrun later than 1 s after the last rise of the applied target;
//! * the first lock at most 15 s after the first Primed block (TH-6);
//! * `δ` at the acquisition clamp for at most 2.0 s more than the run
//!   without holds, except in H3 (orchestrator decision on the story's
//!   question): there a seed over the allowance must be the residual
//!   that the story leaves to d0e2a9, a rise of the target in Streaming
//!   with no underrun after the last pre-lock re-prime (followed at the
//!   clamp, §5.6.4); such seeds are listed as residual rows, and their
//!   time at the clamp over the run without holds is bounded by 2.0 s plus
//!   the target rises in Streaming after the last pre-lock re-prime at
//!   the clamp rate of 2 ms of fill per second
//!   ([`Measured::streaming_rises_ms`], [`CLAMP_RATE_MS_PER_S`]);
//! * `reacquires == 0`; TH-9;
//! * `target_ms` at the end within 0.25 ms of the run without the rule
//!   (same holds).

use std::fmt::Write as _;

use lanmixer_dsp::plc::Cause;

use crate::prelock_stall::{self, Base, CAPTURE};
use crate::report::{Table, f};
use crate::scenarios::{Check, Drift, RunResult, Stats, classify, fmt_opt, result, stats};
use crate::sim::{self, Config, Hold, RENDER_START_S, Trace};

/// Bound: the first lock after the first Primed block, s (TH-6).
pub const LOCK_BOUND_S: f64 = 15.0;
/// Bound: time at the acquisition clamp over that of the run without
/// holds, s.
pub const CLAMP_EXTRA_S: f64 = 2.0;
/// The acquisition clamp (2000 ppm) as ms of fill per second: the rate at
/// which a pre-lock target rise in Streaming is followed. A literal on
/// purpose: derived from the product's clamp, a change of that clamp would
/// cancel out of the check that uses it.
pub const CLAMP_RATE_MS_PER_S: f64 = 2.0;
/// Bound: the last underrun at most this long after the last rise of the
/// applied target, s.
pub const LATE_UNDERRUN_S: f64 = 1.0;
/// Bound: `|target_ms − target_ms without the rule|` at the end, ms.
pub const TARGET_BOUND_MS: f64 = 0.25;
/// The overshoot after a pre-lock re-prime is the largest `fill − target`
/// of the loop updates within this long of its Primed block (and before
/// the next underrun and the lock), s.
pub const OVERSHOOT_WINDOW_S: f64 = 5.0;

/// One pre-lock hold case.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub tag: &'static str,
    pub drift: Drift,
    pub render: u32,
    /// `(offset from the first Primed block, s; hold length, ms)`, in time
    /// order.
    pub holds: Vec<(f64, f64)>,
    /// The bounds of H1 to H4 are asserted (H5: TH-9 and `rebuffers ≤
    /// underrun` only).
    pub asserted: bool,
    /// H3: the clamp bound admits the d0e2a9 residual ([`hold_checks`]).
    pub residual: bool,
}

impl Case {
    pub fn name(&self) -> String {
        let h: Vec<String> = self
            .holds
            .iter()
            .map(|(at, ms)| format!("{ms:.0}ms@{at:.1}s"))
            .collect();
        format!(
            "pre-lock hold {} {} {} C{CAPTURE} B{}",
            self.tag,
            h.join(","),
            self.drift.name(),
            self.render
        )
    }
}

const H2: [(f64, f64); 3] = [(0.9, 40.0), (2.4, 40.0), (3.9, 40.0)];

fn case(tag: &'static str, drift: Drift, render: u32, holds: &[(f64, f64)]) -> Case {
    Case {
        tag,
        drift,
        render,
        holds: holds.to_vec(),
        asserted: true,
        residual: false,
    }
}

/// The default-run case: H2, 48 kHz +100 ppm, 480/480.
pub fn reference() -> Case {
    case("H2", Drift::Plus100, 480, &H2)
}

/// H1 to H5.
pub fn cases() -> Vec<Case> {
    let mut h5 = case("H5", Drift::Plus100, 480, &[(1.0, 15.0)]);
    h5.asserted = false;
    let mut h3 = case(
        "H3",
        Drift::Plus100,
        480,
        &[(0.9, 20.0), (2.4, 30.0), (3.9, 40.0)],
    );
    h3.residual = true;
    vec![
        case("H1", Drift::Plus100, 480, &[(1.0, 40.0)]),
        reference(),
        h3,
        case("H4", Drift::Minus100, 480, &H2),
        case("H4", Drift::In44k1, 480, &H2),
        case("H4", Drift::Plus100, 128, &H2),
        case("H4", Drift::Plus100, 1024, &H2),
        h5,
    ]
}

/// The run without holds of one seed (`prelock_stall`'s [`Base`]).
pub fn base(c: &Case, seed: u64) -> Base {
    prelock_stall::base(c.drift, c.render, RENDER_START_S, seed)
}

/// The config of `case` for `base`'s seed, with the rule on or off.
pub fn config(case: &Case, base: &Base, rule: bool) -> Config {
    let mut cfg =
        prelock_stall::base_config(case.drift, case.render, base.render_start_s, base.seed);
    cfg.holds = case
        .holds
        .iter()
        .map(|&(at, ms)| Hold {
            at_s: base.primed_s + at,
            gap_ns: (ms * 1e6).round() as u64,
        })
        .collect();
    cfg.prelock_refill = rule;
    cfg
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

/// What one run (rule on or off) measured.
#[derive(Debug, Clone, Copy)]
pub struct Measured {
    /// TH-6: the first lock after the first Primed block, s.
    pub lock_s: Option<f64>,
    /// The first lock after the last Primed block before it (the last
    /// Start of Streaming), s.
    pub lock_sos_s: Option<f64>,
    pub at_clamp_s: f64,
    pub underruns: u32,
    pub rebuffers: u32,
    /// Re-buffers before the first lock.
    pub prelock_rebuffers: u32,
    pub reacquires: u64,
    pub th9: f64,
    pub target_end_ms: f64,
    pub max_target_ms: f64,
    /// The last rise of the applied target, s after the first Primed block.
    pub last_rise_s: Option<f64>,
    /// The last underrun minus the last rise of the applied target, s;
    /// `None` without an underrun.
    pub late_underrun_s: Option<f64>,
    /// Pre-lock Concealing entries and the largest deficit at one, ms.
    pub entries: usize,
    pub max_deficit_ms: f64,
    /// The largest `fill − target` after a pre-lock re-prime, ms (R3);
    /// `None` without one.
    pub overshoot_ms: Option<f64>,
    /// The Primed block after the last pre-lock re-buffer, s after the
    /// first Primed block; `None` without one.
    pub last_reprime_s: Option<f64>,
    /// The last rise of the applied target came in a block that started
    /// in Streaming, after the last pre-lock re-prime, with no underrun
    /// from that re-prime to the end of the run: the residual the story
    /// leaves to d0e2a9 (a rise in Streaming, followed at the clamp).
    pub streaming_rise_residual: bool,
    /// The sum of the `target_ms` rises over blocks that started in
    /// Streaming, after the Primed block of the last pre-lock re-prime and
    /// before the first lock, with `fs_in` unchanged, ms (0 without a
    /// pre-lock re-prime): what the clamp has to follow after it.
    pub streaming_rises_ms: f64,
}

pub fn measure(tr: &Trace) -> (Stats, Measured) {
    let (s, _) = stats(tr, &classify(tr, None), None);
    let b = &tr.blocks;
    let primed = b.iter().find(|x| x.cause == Some(Cause::Primed));
    let t0 = primed.map_or(0, |x| x.t_ns);
    let lock = b.iter().position(|x| x.locked_once);
    let lock_sos_s = lock.and_then(|l| {
        b[..=l]
            .iter()
            .rposition(|x| x.cause == Some(Cause::Primed))
            .map(|p| secs(b[l].t_ns) - secs(b[p].t_ns))
    });
    let rise = b
        .windows(2)
        .rev()
        .find(|w| w[1].target_frames > w[0].target_frames && w[1].fs_in == w[0].fs_in)
        .map(|w| w[1]);
    let last_rise = rise.map(|x| x.t_ns);
    let last_reprime = b
        .iter()
        .rposition(|x| x.rebuffered && !x.locked_once)
        .and_then(|i| {
            b[i..]
                .iter()
                .find(|y| y.cause == Some(Cause::Primed))
                .map(|y| y.t_ns)
        });
    let last_ur = b.iter().rev().find(|x| x.underrun).map(|x| x.t_ns);
    let late_underrun_s = last_ur.map(|u| secs(u) - last_rise.map_or(0.0, secs));
    let streaming_rise_residual = match (rise, last_reprime) {
        (Some(r), Some(p)) => {
            r.before == lanmixer_dsp::plc::StreamState::Streaming
                && r.t_ns > p
                && last_ur.is_none_or(|u| u < p)
        }
        _ => false,
    };
    let streaming_rises_ms = last_reprime.map_or(0.0, |p| {
        b.windows(2)
            .filter(|w| {
                w[1].before == lanmixer_dsp::plc::StreamState::Streaming
                    && w[1].t_ns > p
                    && !w[1].locked_once
                    && w[1].fs_in == w[0].fs_in
                    && w[1].target_ms > w[0].target_ms
            })
            .map(|w| w[1].target_ms - w[0].target_ms)
            .sum()
    });
    // R3: the overshoot after each pre-lock re-prime.
    let mut overshoot_ms: Option<f64> = None;
    for (i, x) in b.iter().enumerate() {
        if !(x.rebuffered && !x.locked_once) {
            continue;
        }
        let Some(p) = b[i..].iter().position(|y| y.cause == Some(Cause::Primed)) else {
            continue;
        };
        let p = i + p;
        let end = b[p].t_ns + (OVERSHOOT_WINDOW_S * 1e9) as u64;
        let worst = b[p..]
            .iter()
            .take_while(|y| y.t_ns < end && !y.locked_once)
            .take_while(|y| !y.underrun)
            .filter(|y| y.pi_updated)
            .filter_map(|y| y.fill_err_ms)
            .fold(f64::NEG_INFINITY, f64::max);
        if worst.is_finite() {
            overshoot_ms = Some(overshoot_ms.map_or(worst, |o| o.max(worst)));
        }
    }
    let m = Measured {
        lock_s: s.lock_s,
        lock_sos_s,
        at_clamp_s: s.acq_clamp_s,
        underruns: s.underruns,
        rebuffers: s.rebuffers,
        prelock_rebuffers: b.iter().filter(|x| x.rebuffered && !x.locked_once).count() as u32,
        reacquires: s.reacquires,
        th9: s.th9_ratio,
        target_end_ms: b.last().map_or(f64::NAN, |x| x.target_ms),
        max_target_ms: b.iter().map(|x| x.target_ms).fold(0.0, f64::max),
        last_rise_s: last_rise.map(|r| secs(r) - secs(t0)),
        late_underrun_s,
        entries: s.prelock_deficits_ms.len(),
        max_deficit_ms: s
            .prelock_deficits_ms
            .iter()
            .copied()
            .fold(f64::NAN, f64::max),
        overshoot_ms,
        last_reprime_s: last_reprime.map(|p| secs(p) - secs(t0)),
        streaming_rise_residual,
        streaming_rises_ms,
    };
    (s, m)
}

/// Over the clamp allowance of [`hold_checks`].
pub fn over_allowance(on: &Measured, base: &Base) -> bool {
    on.at_clamp_s - base.at_clamp_s > CLAMP_EXTRA_S
}

/// The bounds of H1 to H4 on the run with the rule (`on`), given the run
/// without the rule (`off`) and the run without holds (`base`). With
/// `residual` (H3) the clamp time is printed, not bounded, and a run over
/// the allowance must be the d0e2a9 residual
/// ([`Measured::streaming_rise_residual`]).
pub fn hold_checks(on: &Measured, off: &Measured, base: &Base, residual: bool) -> Vec<Check> {
    let clamp = on.at_clamp_s - base.at_clamp_s;
    let clamp_checks = if residual {
        vec![
            Check::yes(
                "over the clamp allowance only by a rise in Streaming after the last re-prime (d0e2a9)",
                !over_allowance(on, base) || on.streaming_rise_residual,
            ),
            Check::le(
                "at acq clamp - no holds - rises after the last re-prime at 2 ms/s (s)",
                clamp_beyond_rises(on, base),
                CLAMP_EXTRA_S,
            ),
        ]
    } else {
        vec![Check::le(
            "at acq clamp - no holds (s)",
            clamp,
            CLAMP_EXTRA_S,
        )]
    };
    let mut checks = vec![
        Check::ge("rebuffers", f64::from(on.rebuffers), 1.0),
        Check::le(
            "rebuffers <= underrun",
            f64::from(on.rebuffers),
            f64::from(on.underruns),
        )
        .no_margin(),
        Check::le(
            "last underrun - last target rise (s)",
            on.late_underrun_s.unwrap_or(f64::NEG_INFINITY),
            LATE_UNDERRUN_S,
        )
        .no_margin(),
        Check::le(
            "TH-6 lock (s)",
            on.lock_s.unwrap_or(f64::INFINITY),
            LOCK_BOUND_S,
        ),
        Check::eq("reacquires", on.reacquires as f64, 0.0),
        Check::le("TH-9 |delta|/clamp", on.th9, 1.0).no_margin(),
        Check::le(
            "|target end - rule off| (ms)",
            (on.target_end_ms - off.target_end_ms).abs(),
            TARGET_BOUND_MS,
        ),
    ];
    // After TH-6 (the order of the report), before the rest.
    let at = checks
        .iter()
        .position(|c| c.th == "TH-6 lock (s)")
        .map_or(0, |i| i + 1);
    for (k, c) in clamp_checks.into_iter().enumerate() {
        checks.insert(at + k, c);
    }
    checks
}

/// The time at the acquisition clamp over the run without holds, less the
/// time the clamp needs to follow the rises in Streaming after the last
/// pre-lock re-prime ([`Measured::streaming_rises_ms`] at
/// [`CLAMP_RATE_MS_PER_S`]), s.
pub fn clamp_beyond_rises(on: &Measured, base: &Base) -> f64 {
    on.at_clamp_s - base.at_clamp_s - on.streaming_rises_ms / CLAMP_RATE_MS_PER_S
}

/// The before/after report values of one run pair, for the event table.
pub fn info(on: &Measured, off: &Measured, base: &Base) -> Vec<(&'static str, String)> {
    let pair = |a: String, b: String| format!("{a} / {b}");
    let late = |m: &Measured| m.late_underrun_s.map_or("none".into(), |x| f(x, 2));
    vec![
        ("first Primed (s)", format!("{:.3}", base.primed_s)),
        (
            "no-hold lock at (s)",
            fmt_opt(base.lock_at_s.map(|l| l - base.primed_s), 2),
        ),
        (
            "lock off/on (s)",
            pair(fmt_opt(off.lock_s, 2), fmt_opt(on.lock_s, 2)),
        ),
        ("lock from last SoS on (s)", fmt_opt(on.lock_sos_s, 2)),
        (
            "at acq clamp off/on (s)",
            pair(f(off.at_clamp_s, 2), f(on.at_clamp_s, 2)),
        ),
        ("same, no holds (s)", f(base.at_clamp_s, 2)),
        (
            "pre-lock entries off/on",
            pair(off.entries.to_string(), on.entries.to_string()),
        ),
        (
            "max deficit off/on (ms)",
            pair(f(off.max_deficit_ms, 2), f(on.max_deficit_ms, 2)),
        ),
        (
            "underruns off/on",
            pair(off.underruns.to_string(), on.underruns.to_string()),
        ),
        (
            "rebuf off/on",
            pair(off.rebuffers.to_string(), on.rebuffers.to_string()),
        ),
        ("pre-lock rebuf on", on.prelock_rebuffers.to_string()),
        ("last rise (s)", fmt_opt(on.last_rise_s, 2)),
        ("last UR - last rise off/on (s)", pair(late(off), late(on))),
        ("overshoot on (ms)", fmt_opt(on.overshoot_ms, 3)),
        ("max target (ms)", f(on.max_target_ms, 3)),
        (
            "target end off/on (ms)",
            pair(f(off.target_end_ms, 3), f(on.target_end_ms, 3)),
        ),
        ("TH-9 on", f(on.th9, 3)),
        ("reacq on", on.reacquires.to_string()),
    ]
}

/// One seed of one case: both runs, measured and checked.
#[derive(Debug, Clone)]
pub struct HoldRun {
    pub r: RunResult,
    pub judged: bool,
    pub on: Measured,
    pub off: Measured,
    pub base_at_clamp_s: f64,
}

/// Runs `case` for `base` with and without the rule and checks the run
/// with it: the bounds of H1 to H4 on judged runs of asserted cases, TH-9
/// and `rebuffers ≤ underrun` on every run.
pub fn run(case: &Case, base: &Base) -> HoldRun {
    let tr_on = sim::run(&config(case, base, true));
    let tr_off = sim::run(&config(case, base, false));
    let (s, on) = measure(&tr_on);
    let (_, off) = measure(&tr_off);
    let first_at = base.primed_s + case.holds.first().map_or(0.0, |h| h.0);
    let judged = base.lock_at_s.is_none_or(|l| l >= first_at);
    let c = if case.asserted && judged {
        hold_checks(&on, &off, base, case.residual)
    } else {
        vec![
            Check::le(
                "rebuffers <= underrun",
                f64::from(on.rebuffers),
                f64::from(on.underruns),
            )
            .no_margin(),
            Check::le("TH-9 |delta|/clamp", on.th9, 1.0).no_margin(),
        ]
    };
    let mut r = result(&tr_on.cfg, case.name(), s, c);
    r.info = vec![("judged", if judged { "yes" } else { "no" }.into())];
    r.info.extend(info(&on, &off, base));
    HoldRun {
        r,
        judged,
        on,
        off,
        base_at_clamp_s: base.at_clamp_s,
    }
}

fn worst(v: impl Iterator<Item = f64>) -> f64 {
    v.filter(|x| !x.is_nan()).fold(f64::NAN, f64::max)
}

fn least(v: impl Iterator<Item = f64>) -> f64 {
    v.filter(|x| !x.is_nan()).fold(f64::NAN, f64::min)
}

/// The before/after summary: one row per case over its seeds ("off" is
/// the run without the rule, "on" with it).
pub fn summary(all: &[(Case, Vec<HoldRun>)], out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Pre-lock hold summary (over seeds; off = without the rule, on = with it)\n"
    );
    let mut t = Table::new(&[
        "case",
        "judged",
        "lock max off/on s",
        "lock from SoS max on s",
        "at clamp max off/on s",
        "no-hold clamp max s",
        "UR max off/on",
        "rebuf min/max on",
        "pre-lock entries max off/on",
        "max deficit off/on ms",
        "last UR - rise max off/on s",
        "overshoot max on ms",
        "target end off/on ms",
        "pass",
    ]);
    for (c, hs) in all {
        let w = |g: &dyn Fn(&HoldRun) -> f64| worst(hs.iter().map(g));
        let lo = |g: &dyn Fn(&HoldRun) -> f64| least(hs.iter().map(g));
        let pair = |a: f64, b: f64, d: usize| format!("{} / {}", f(a, d), f(b, d));
        let late = |m: &Measured| m.late_underrun_s.unwrap_or(f64::NAN);
        let target = |m: &Measured| m.target_end_ms;
        t.row(vec![
            c.name(),
            format!("{}/{}", hs.iter().filter(|h| h.judged).count(), hs.len()),
            pair(
                w(&|h| h.off.lock_s.unwrap_or(f64::INFINITY)),
                w(&|h| h.on.lock_s.unwrap_or(f64::INFINITY)),
                2,
            ),
            f(w(&|h| h.on.lock_sos_s.unwrap_or(f64::INFINITY)), 2),
            pair(w(&|h| h.off.at_clamp_s), w(&|h| h.on.at_clamp_s), 2),
            f(w(&|h| h.base_at_clamp_s), 2),
            pair(
                w(&|h| f64::from(h.off.underruns)),
                w(&|h| f64::from(h.on.underruns)),
                0,
            ),
            pair(
                lo(&|h| f64::from(h.on.rebuffers)),
                w(&|h| f64::from(h.on.rebuffers)),
                0,
            ),
            pair(w(&|h| h.off.entries as f64), w(&|h| h.on.entries as f64), 0),
            pair(w(&|h| h.off.max_deficit_ms), w(&|h| h.on.max_deficit_ms), 2),
            pair(w(&|h| late(&h.off)), w(&|h| late(&h.on)), 2),
            f(w(&|h| h.on.overshoot_ms.unwrap_or(f64::NAN)), 3),
            format!(
                "{}..{} / {}..{}",
                f(lo(&|h| target(&h.off)), 3),
                f(w(&|h| target(&h.off)), 3),
                f(lo(&|h| target(&h.on)), 3),
                f(w(&|h| target(&h.on)), 3)
            ),
            format!(
                "{}/{}",
                hs.iter().filter(|h| h.r.passed()).count(),
                hs.len()
            ),
        ]);
    }
    t.render(out);
    residual(all, out);
}

/// The residual rows: every run of an asserted case over the clamp
/// allowance (H3 only may pass so), with the figures that show the cause.
/// H5 (printed only) has no re-prime in most seeds: its rise in Streaming
/// is in its own table.
fn residual(all: &[(Case, Vec<HoldRun>)], out: &mut String) {
    let _ = writeln!(
        out,
        "
## Pre-lock hold residual (over the clamp allowance; a rise in Streaming after the last re-prime is d0e2a9)
"
    );
    let mut t = Table::new(&[
        "case",
        "seed",
        "at clamp on s",
        "no-hold s",
        "lock on s",
        "lock from SoS s",
        "pre-lock rebuf",
        "underruns",
        "last re-prime s",
        "last rise s",
        "last UR - rise s",
        "rise in Streaming after re-prime",
        "Streaming rises after re-prime ms",
        "allowance s",
    ]);
    let mut any = false;
    for (c, hs) in all.iter().filter(|(c, _)| c.asserted) {
        for h in hs
            .iter()
            .filter(|h| h.on.at_clamp_s - h.base_at_clamp_s > CLAMP_EXTRA_S)
        {
            any = true;
            t.row(vec![
                c.name(),
                h.r.seed.to_string(),
                f(h.on.at_clamp_s, 2),
                f(h.base_at_clamp_s, 2),
                fmt_opt(h.on.lock_s, 2),
                fmt_opt(h.on.lock_sos_s, 2),
                h.on.prelock_rebuffers.to_string(),
                h.on.underruns.to_string(),
                fmt_opt(h.on.last_reprime_s, 2),
                fmt_opt(h.on.last_rise_s, 2),
                h.on.late_underrun_s.map_or("none".into(), |x| f(x, 2)),
                if h.on.streaming_rise_residual {
                    "yes"
                } else {
                    "no"
                }
                .into(),
                f(h.on.streaming_rises_ms, 2),
                f(
                    CLAMP_EXTRA_S + h.on.streaming_rises_ms / CLAMP_RATE_MS_PER_S,
                    2,
                ),
            ]);
        }
    }
    if any {
        t.render(out);
    } else {
        let _ = writeln!(out, "none");
    }
}
