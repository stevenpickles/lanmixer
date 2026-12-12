//! Story dcf2fb: a chain of underruns before the first lock on the real
//! ingest and `Mixer` path, with a sender that delivers like the loaded
//! test sender of be2d1b's batches (the sender's 2 ms naps take about
//! 17 ms; the server sees 17 ms bursts with pauses of 30 to 70 ms).
//!
//! The shape, adapted to the harness: the 48 kHz + 100 ppm cell with
//! capture blocks of 128 frames (2.7 ms datagrams) and render blocks of
//! 480 (one 10 ms window per block), an unseeded session, 30 s. From the
//! first datagram the sender is held in a chain of [`Hold`]s: a 17 ms nap
//! ([`NAP_MS`]), so the datagrams of a nap arrive as one burst at its end,
//! and every 100 to 300 ms ([`PAUSE_EVERY_S`]) a pause drawn uniformly
//! from the cadence's range instead, its backlog again sent at once. The
//! naps and pauses are measured from the last datagram delivered, so a
//! burst comes 17 to about 20 ms after the previous one. The draws use
//! their own RNG stream (`seed ^ FNV-1a("prelock chain " + cadence)`), so
//! the timing draws equal those of the cell.
//!
//! * The asserted cadence, pauses of 30 to 45 ms (below the 50 ms
//!   inter-arrival timer: no timeline ends), seeds 1 to 3: with the
//!   pre-lock refill, no underrun later than 1 s after the last rise of
//!   the applied target, `rebuffers ≤ underrun`, TH-13, TH-14 and
//!   `render_faults == 0`.
//! * The printed cadence of R6, pauses of 30 to 70 ms: every Priming
//!   entry with its cause (a re-buffer, a `Reset` taking effect in
//!   Concealing (the 50 ms timer ended the timeline), a `Reset` taking
//!   effect in Stalled (the debt passed 50 ms and the restart request came
//!   back), or a `Reset` in Streaming, the only one `restarts` counts) and
//!   the counters across it.
//!
//! The rule cannot be turned off through the `Mixer`, so the rule-off
//! figures come from the same test on a build without the rule (the
//! story's base logs).

use std::fmt::Write as _;

use lanmixer_dsp::clock::ACQ_CLAMP;
use lanmixer_dsp::plc::{Cause, StreamState};

use crate::checks::{self, DC};
use crate::harness::{self, Impair, PipeConfig, PipeTrace, Signal};
use crate::report::{Table, f};
use crate::rng::{Rng, hash_str};
use crate::scenarios::{self, Check, Drift, RunResult, fmt_opt};
use crate::sim::{FS_OUT, Hold};

/// The nap of the loaded sender, ms.
pub const NAP_MS: f64 = 17.0;
/// A pause comes this long after the previous one, s (uniform).
pub const PAUSE_EVERY_S: (f64, f64) = (0.1, 0.3);
/// Run length, s.
pub const DURATION_S: f64 = 30.0;
/// Capture and render blocks.
pub const CAPTURE: u32 = 128;
pub const RENDER: u32 = 480;
/// Seeds of each cadence.
pub const SEEDS: [u64; 3] = [1, 2, 3];
/// Bound: the last underrun at most this long after the last rise of the
/// applied target, s.
pub const LATE_UNDERRUN_S: f64 = 1.0;
/// A 10 ms window is loud above this share of the run's loudest window's
/// RMS (the tone test's `0.1 / (0.25/√2)`).
const LOUD_RATIO: f64 = 0.1 / (0.25 * std::f64::consts::FRAC_1_SQRT_2);

/// A pause range.
#[derive(Debug, Clone, Copy)]
pub struct Cadence {
    pub name: &'static str,
    pub lo_ms: f64,
    pub hi_ms: f64,
    /// The bounds are asserted.
    pub asserted: bool,
}

/// Pauses of 30 to 45 ms: asserted.
pub const ASSERTED: Cadence = Cadence {
    name: "pauses 30-45 ms",
    lo_ms: 30.0,
    hi_ms: 45.0,
    asserted: true,
};
/// Pauses of 30 to 70 ms: printed (R6).
pub const R6: Cadence = Cadence {
    name: "pauses 30-70 ms",
    lo_ms: 30.0,
    hi_ms: 70.0,
    asserted: false,
};

fn range(rng: &mut Rng, (lo, hi): (f64, f64)) -> f64 {
    lo + (hi - lo) * rng.uniform()
}

/// The chain of naps and pauses of one run.
pub fn holds(cad: &Cadence, seed: u64) -> Vec<Hold> {
    let mut rng = Rng::new(seed ^ hash_str(&format!("prelock chain {}", cad.name)));
    let mut out = Vec::new();
    let mut t = 0.0;
    let mut next_pause = range(&mut rng, PAUSE_EVERY_S);
    while t < DURATION_S {
        let ms = if t >= next_pause {
            next_pause = t + range(&mut rng, PAUSE_EVERY_S);
            range(&mut rng, (cad.lo_ms, cad.hi_ms))
        } else {
            NAP_MS
        };
        out.push(Hold {
            at_s: t,
            gap_ns: (ms * 1e6).round() as u64,
        });
        t += ms / 1000.0;
    }
    out
}

/// The run of `cad` for `seed`: DC at unity strip gain, recorded.
pub fn config(cad: &Cadence, seed: u64) -> PipeConfig {
    let mut sim = scenarios::matrix_config(Drift::Plus100, CAPTURE, RENDER, seed);
    sim.duration_s = DURATION_S;
    sim.holds = holds(cad, seed);
    PipeConfig {
        sim,
        impair: Impair::None,
        drop: None,
        signal: Signal::Dc(DC),
        strip_gain_db: 0.0,
        record: true,
    }
}

/// One Priming entry (R6).
#[derive(Debug, Clone)]
pub struct Entry {
    pub t_s: f64,
    /// What took the stream to Priming.
    pub kind: &'static str,
    /// Counters gained from the last Streaming block before the break to
    /// the block that ends the Priming: `underrun`, `rebuffers`,
    /// `restarts`.
    pub gained: (u64, u64, u64),
    /// Fill and target at the last Streaming block before the break, and
    /// 1 s after the end of the Priming, ms.
    pub fill_before_ms: Option<f64>,
    pub target_before_ms: f64,
    pub fill_after_ms: Option<f64>,
    pub target_after_ms: f64,
}

fn kind(before: StreamState, cause: Option<Cause>) -> &'static str {
    match (before, cause) {
        (_, Some(Cause::Rebuffer)) => "re-buffer",
        (StreamState::Concealing, Some(Cause::Reset)) => "Reset in Concealing",
        (StreamState::Stalled, Some(Cause::Reset)) => "Stalled restart",
        (StreamState::Streaming, Some(Cause::Reset)) => "restart (Streaming)",
        (StreamState::Idle, _) => "first Priming",
        _ => "other",
    }
}

/// What one run measured.
#[derive(Debug, Clone)]
pub struct ChainRun {
    pub r: RunResult,
    pub entries: Vec<Entry>,
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

/// The longest run of quiet 10 ms windows between loud ones, ms, and its
/// start, s.
fn longest_silence(pt: &PipeTrace) -> (f64, f64) {
    let b = pt.tr.cfg.render as usize;
    let levels: Vec<f64> = pt
        .out
        .chunks_exact(b)
        .map(|w| {
            let s: f64 = w.iter().map(|x| f64::from(x[0]).powi(2)).sum();
            (s / b as f64).sqrt()
        })
        .collect();
    let full = levels.iter().copied().fold(0.0, f64::max);
    let loud: Vec<bool> = levels.iter().map(|l| *l > LOUD_RATIO * full).collect();
    let mut best = (0usize, 0usize);
    let mut i = 1;
    while i < loud.len() {
        if loud[i - 1] && !loud[i] {
            let start = i;
            while i < loud.len() && !loud[i] {
                i += 1;
            }
            if i < loud.len() && i - start > best.1 - best.0 {
                best = (start, i);
            }
        } else {
            i += 1;
        }
    }
    let ms = 1000.0 * (best.1 - best.0) as f64 * b as f64 / f64::from(FS_OUT);
    let at = pt.tr.blocks.get(best.0).map_or(0.0, |x| secs(x.t_ns));
    (ms, at)
}

/// The Priming entries of a recorded run.
fn entries(pt: &PipeTrace) -> Vec<Entry> {
    let b = &pt.tr.blocks;
    let mut out = Vec::new();
    for (i, x) in b.iter().enumerate() {
        if !(x.after == StreamState::Priming && x.before != StreamState::Priming) {
            continue;
        }
        // The break began after the last Streaming block before it.
        let k0 = b[..i]
            .iter()
            .rposition(|x| x.after == StreamState::Streaming)
            .unwrap_or(0);
        let k1 = b[i..]
            .iter()
            .position(|x| x.before == StreamState::Priming && x.after != StreamState::Priming)
            .map_or(b.len() - 1, |p| i + p);
        let k2 = b[k1..]
            .iter()
            .position(|x| x.t_ns >= b[k1].t_ns + 1_000_000_000)
            .map_or(b.len() - 1, |p| k1 + p);
        let (t0, t1) = (pt.tel[k0], pt.tel[k1]);
        out.push(Entry {
            t_s: secs(x.t_ns),
            kind: kind(x.before, x.cause),
            gained: (
                t1.underrun - t0.underrun,
                t1.rebuffers - t0.rebuffers,
                t1.restarts - t0.restarts,
            ),
            fill_before_ms: t0.fill_ms,
            target_before_ms: t0.target_ms,
            fill_after_ms: pt.tel[k2].fill_ms,
            target_after_ms: pt.tel[k2].target_ms,
        });
    }
    out
}

/// Measures and checks one run of `cad`.
pub fn check(cad: &Cadence, pt: &PipeTrace) -> ChainRun {
    let tr = &pt.tr;
    let b = &tr.blocks;
    let (s, _) = scenarios::stats(tr, &scenarios::classify(tr, None), None);
    let last_rise = b
        .windows(2)
        .rev()
        .find(|w| w[1].target_frames > w[0].target_frames)
        .map(|w| w[1].t_ns);
    let last_ur = b.iter().rev().find(|x| x.underrun).map(|x| x.t_ns);
    let late = last_ur.map(|u| secs(u) - last_rise.map_or(0.0, secs));
    let at_clamp = |d: f64| d.abs() >= ACQ_CLAMP * 0.999_999;
    let ur_at_clamp = b
        .windows(2)
        .filter(|w| w[1].underrun && !w[1].locked_once && at_clamp(w[0].delta))
        .count();
    let pauses: Vec<f64> = tr
        .holds
        .iter()
        .map(|h| (h.to_ns - h.from_ns) as f64 / 1e6)
        .filter(|ms| *ms > NAP_MS + 1.0)
        .collect();
    let (silence_ms, silence_at) = longest_silence(pt);
    let tel = pt.tel.last().copied().unwrap_or_default();
    let peak = pt.out_peak / harness::ceiling();
    let th14_bound = checks::th14_bound(pt.th14.fade_len, tr.cfg.fs_in);
    let mut c = vec![
        Check::le(
            "rebuffers <= underrun",
            pt.rebuffers as f64,
            pt.underrun as f64,
        )
        .no_margin(),
        Check::yes("TH-13 finite", pt.out_finite),
        Check::le("TH-13 |out|/ceiling", peak, 1.0).no_margin(),
        Check::le("TH-14 level step", f64::from(pt.level_step_max), 1.0).no_margin(),
        Check::le("TH-14 DC step", pt.th14.max_step, th14_bound).no_margin(),
        Check::le(
            "TH-14 zeroed-window excess over level x 1.15 (ppm of DC)",
            pt.th14.zero_excess / f64::from(DC) * 1e6,
            1.0,
        )
        .no_margin(),
        Check::eq("render_faults", pt.render_faults as f64, 0.0),
    ];
    if cad.asserted {
        c.push(
            Check::le(
                "last underrun - last target rise (s)",
                late.unwrap_or(f64::NEG_INFINITY),
                LATE_UNDERRUN_S,
            )
            .no_margin(),
        );
    } else {
        // R6 is printed only.
        for x in &mut c {
            x.limit = if x.upper {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
        }
    }
    let label = format!(
        "prelock chain {} {} C{CAPTURE} B{RENDER}",
        cad.name,
        Drift::Plus100.name()
    );
    let mut r = scenarios::result(&tr.cfg, label, s.clone(), c);
    let first_primed = b.iter().find(|x| x.cause == Some(Cause::Primed));
    let ms_of = |t: Option<u64>| t.map(|t| secs(t) - first_primed.map_or(0.0, |p| secs(p.t_ns)));
    r.info = vec![
        (
            "pauses n/max ms",
            format!(
                "{}/{}",
                pauses.len(),
                f(pauses.iter().copied().fold(0.0, f64::max), 1)
            ),
        ),
        ("underrun", pt.underrun.to_string()),
        ("rebuffers", pt.rebuffers.to_string()),
        ("restarts", tel.restarts.to_string()),
        ("timeline_reset", pt.counters.timeline_reset.to_string()),
        ("UR at acq clamp", ur_at_clamp.to_string()),
        ("lock (s)", fmt_opt(s.lock_s, 2)),
        ("at acq clamp (s)", f(s.acq_clamp_s, 2)),
        ("last rise (s)", fmt_opt(ms_of(last_rise), 2)),
        ("last UR (s)", fmt_opt(ms_of(last_ur), 2)),
        (
            "last UR - rise (s)",
            late.map_or("none".into(), |x| f(x, 2)),
        ),
        ("longest silence (ms)", f(silence_ms, 0)),
        ("at (s)", f(silence_at, 2)),
        (
            "max target (ms)",
            f(b.iter().map(|x| x.target_ms).fold(0.0, f64::max), 2),
        ),
        (
            "target end (ms)",
            f(b.last().map_or(f64::NAN, |x| x.target_ms), 2),
        ),
        ("TH-13 |out|/ceil", f(peak, 3)),
        (
            "TH-14 step/bound",
            format!("{}/{}", f(pt.th14.max_step, 5), f(th14_bound, 5)),
        ),
        ("level step", pt.level_step_max.to_string()),
        ("render_faults", pt.render_faults.to_string()),
    ];
    ChainRun {
        r,
        entries: entries(pt),
    }
}

/// Runs every seed of `cad`.
pub fn run(cad: &Cadence) -> Vec<ChainRun> {
    SEEDS
        .iter()
        .map(|&s| check(cad, &harness::run(&config(cad, s))))
        .collect()
}

/// The Priming entries of every run of `cad` (R6), then their count by
/// cause.
pub fn entry_table(cad: &Cadence, runs: &[ChainRun], out: &mut String) {
    let _ = writeln!(out, "\n## Priming entries: {}\n", cad.name);
    let mut t = Table::new(&[
        "seed",
        "t s",
        "cause",
        "+underrun",
        "+rebuffers",
        "+restarts",
        "fill before ms",
        "target before ms",
        "fill 1 s after ms",
        "target 1 s after ms",
    ]);
    let opt = |v: Option<f64>| v.map_or("none".into(), |x| f(x, 2));
    for run in runs {
        for e in &run.entries {
            t.row(vec![
                run.r.seed.to_string(),
                f(e.t_s, 3),
                e.kind.into(),
                e.gained.0.to_string(),
                e.gained.1.to_string(),
                e.gained.2.to_string(),
                opt(e.fill_before_ms),
                f(e.target_before_ms, 2),
                opt(e.fill_after_ms),
                f(e.target_after_ms, 2),
            ]);
        }
    }
    t.render(out);
    let _ = writeln!(out);
    let kinds = [
        "first Priming",
        "re-buffer",
        "Reset in Concealing",
        "Stalled restart",
        "restart (Streaming)",
        "other",
    ];
    let mut head = vec!["seed"];
    head.extend(kinds);
    let mut t = Table::new(&head);
    for run in runs {
        let mut row = vec![run.r.seed.to_string()];
        row.extend(kinds.iter().map(|k| {
            run.entries
                .iter()
                .filter(|e| e.kind == *k)
                .count()
                .to_string()
        }));
        t.row(row);
    }
    t.render(out);
}
