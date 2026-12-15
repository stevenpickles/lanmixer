//! Brief network holds (story c11f29): the hold model, the seven hold runs
//! ("A trace", "holds then quiet", "random holds", "reconnect", "capped",
//! "capped below the floor" and, story efd07a, "consecutive holds") and
//! their checks.
//!
//! Model: 48 kHz in and out, capture block 480 sent as 10 back-to-back
//! datagrams of 48 frames, render block 336, the §5.11 jitter budget, drift
//! +21 or −21 ppm. A *cluster* starts every 30 s from t = 30 s and lasts
//! 0.5 s: its first hold makes one interval between accepted datagrams
//! exactly the cluster's gap `G` ([`sim::Hold`]); four more holds, at 0.1,
//! 0.2, 0.3 and 0.4 s into the cluster, make intervals drawn uniformly in
//! 14 ms to `G`. The draws (and the random run's `G`) come from their own
//! RNG stream, `seed ^ FNV-1a(name + " holds")`, so they change no client
//! or render draw (c11f29 decision note).

use lanmixer_dsp::clock::{ACQ_CLAMP, TRK_CLAMP};
use lanmixer_dsp::plc::{Cause, StreamState};
use lanmixer_dsp::ringbuf::SLOT_RING_FRAMES;

use crate::rng::{Rng, hash_str};
use crate::scenarios::{Check, Class, RunResult, Stats, classify, fmt_opt, result, stats};
use crate::sim::{self, Config, Episode, Event, Hold, RENDER_START_S, Trace};

/// The cluster gaps of the A trace, ms: inverted from A's log of
/// 2026-12-06, 20.0 where the log shows none.
pub const A_TRACE_G_MS: [f64; 19] = [
    23.5, 19.8, 26.3, 18.8, 18.3, 23.0, 20.0, 20.0, 21.4, 20.0, 20.0, 20.0, 19.0, 20.0, 24.6, 24.8,
    20.0, 18.7, 21.3,
];
/// The first cluster and the cluster period, s.
pub const FIRST_CLUSTER_S: f64 = 30.0;
pub const CLUSTER_PERIOD_S: f64 = 30.0;
/// Length of a cluster, s.
pub const CLUSTER_LEN_S: f64 = 0.5;
/// Smallest gap of the four further holds of a cluster, ms.
pub const EXTRA_MIN_MS: f64 = 14.0;
/// From here on the run is settled: one cluster's underrun and re-buffer
/// are allowed only before it, s.
pub const SETTLED_S: f64 = 35.0;
/// The render block of the hold runs (A's DAC, 7 ms).
pub const RENDER: u32 = 336;
/// The capture block (C's loopback period, 10 ms).
pub const CAPTURE: u32 = 480;

/// The case 1 episode of story efd07a (L1 20:28:22): burst-to-burst
/// arrival intervals at A's NIC, ms. Three consecutive long intervals put
/// the third burst 20.8 ms late.
pub const EPISODE_MS: [f64; 9] = [15.25, 21.13, 14.37, 1.25, 0.06, 13.34, 4.64, 12.04, 7.87];
/// The episodes of the "consecutive holds" run, s.
pub const EPISODE_AT_S: [f64; 3] = [90.0, 150.0, 210.0];
/// The "consecutive holds" run is settled from here on, s: the first
/// episode's underrun and re-buffer are allowed only before it.
pub const EPISODE_SETTLED_S: f64 = 95.0;
/// From 90 s every underrun and re-buffer of the run falls within this
/// long after the start of one episode, s.
pub const EPISODE_WINDOW_S: f64 = 5.0;

/// The two drifts of every hold run, ppm.
pub const DRIFTS: [f64; 2] = [21.0, -21.0];

/// The hold runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldRun {
    ATrace,
    Quiet,
    Random,
    Reconnect,
    Capped,
    /// The A trace with `max_target_ms = 20.0`, below A's period floor
    /// (22.71 ms): the applied target is the held floor (c11f29 Gate 2).
    CappedLow,
    /// Story efd07a: one hold of 15.96 ms at 30 s and one of 21.56 ms at
    /// 60 s (as in L1), then the case 1 episode at 90, 150 and 210 s.
    Consecutive,
}

impl HoldRun {
    pub const ALL: [Self; 7] = [
        Self::ATrace,
        Self::Quiet,
        Self::Random,
        Self::Reconnect,
        Self::Capped,
        Self::CappedLow,
        Self::Consecutive,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ATrace => "holds A trace",
            Self::Quiet => "holds then quiet",
            Self::Random => "random holds",
            Self::Reconnect => "reconnect",
            Self::Capped => "capped 30 ms",
            Self::CappedLow => "capped 20 ms (below the floor)",
            Self::Consecutive => "consecutive holds",
        }
    }
}

/// The holds of `clusters` (`(start_s, G_ms)`), with the four further
/// holds of each drawn from `rng`.
pub fn cluster_holds(clusters: &[(f64, f64)], rng: &mut Rng) -> Vec<Hold> {
    let mut out = Vec::new();
    for &(start, g) in clusters {
        out.push(Hold {
            at_s: start,
            gap_ns: (g * 1e6).round() as u64,
        });
        for k in 1..=4 {
            let gap = EXTRA_MIN_MS + rng.uniform() * (g - EXTRA_MIN_MS).max(0.0);
            out.push(Hold {
                at_s: start + 0.1 * f64::from(k),
                gap_ns: (gap * 1e6).round() as u64,
            });
        }
    }
    out
}

/// The A-trace clusters, the first `n`.
pub fn a_trace(n: usize) -> Vec<(f64, f64)> {
    A_TRACE_G_MS
        .iter()
        .take(n)
        .enumerate()
        .map(|(k, &g)| (FIRST_CLUSTER_S + CLUSTER_PERIOD_S * k as f64, g))
        .collect()
}

fn base(name: String, seed: u64, drift_ppm: f64, duration_s: f64) -> Config {
    Config {
        name,
        seed,
        fs_in: 48_000,
        capture: CAPTURE,
        render: RENDER,
        drift_ppm,
        ramp_ppm_s: 0.0,
        duration_s,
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

fn hold_rng(cfg: &Config) -> Rng {
    Rng::new(cfg.seed ^ hash_str(&format!("{} holds", cfg.name)))
}

/// The config of a single-session hold run (not [`HoldRun::Reconnect`]).
pub fn hold_config(run: HoldRun, drift_ppm: f64, seed: u64) -> Config {
    let name = format!("{} {drift_ppm:+.0}ppm", run.name());
    if run == HoldRun::Consecutive {
        return consecutive_config(name, seed, drift_ppm);
    }
    let duration = if run == HoldRun::Quiet { 1300.0 } else { 600.0 };
    let mut cfg = base(name, seed, drift_ppm, duration);
    let mut rng = hold_rng(&cfg);
    let clusters = match run {
        HoldRun::ATrace
        | HoldRun::Capped
        | HoldRun::CappedLow
        | HoldRun::Reconnect
        | HoldRun::Consecutive => a_trace(19),
        HoldRun::Quiet => a_trace(3),
        HoldRun::Random => (0..19)
            .map(|k| {
                (
                    FIRST_CLUSTER_S + CLUSTER_PERIOD_S * f64::from(k),
                    18.0 + 8.0 * rng.uniform(),
                )
            })
            .collect(),
    };
    cfg.holds = cluster_holds(&clusters, &mut rng);
    if run == HoldRun::Capped {
        cfg.max_target_ms = Some(30.0);
    }
    if run == HoldRun::CappedLow {
        cfg.max_target_ms = Some(20.0);
    }
    cfg
}

/// The "consecutive holds" run (story efd07a), 300 s: a hold of 15.96 ms
/// at 30 s (sets the target as in L1), one of 21.56 ms at 60 s (no
/// underrun, no target change in L1), and the case 1 episode
/// ([`EPISODE_MS`]) at each of [`EPISODE_AT_S`]. No cluster: nothing is
/// drawn from the holds' RNG stream.
fn consecutive_config(name: String, seed: u64, drift_ppm: f64) -> Config {
    let mut cfg = base(name, seed, drift_ppm, 300.0);
    cfg.holds = vec![
        Hold {
            at_s: 30.0,
            gap_ns: 15_960_000,
        },
        Hold {
            at_s: 60.0,
            gap_ns: 21_560_000,
        },
    ];
    cfg.episodes = EPISODE_AT_S
        .iter()
        .map(|&at_s| Episode {
            at_s,
            intervals_ns: EPISODE_MS
                .iter()
                .map(|ms| (ms * 1e6).round() as u64)
                .collect(),
        })
        .collect();
    cfg
}

/// Session 1 of the reconnect run: the first four A-trace clusters, 125 s.
pub fn reconnect_first(drift_ppm: f64, seed: u64) -> Config {
    let mut cfg = base(
        format!("reconnect {drift_ppm:+.0}ppm session 1"),
        seed,
        drift_ppm,
        125.0,
    );
    let mut rng = hold_rng(&cfg);
    cfg.holds = cluster_holds(&a_trace(4), &mut rng);
    cfg
}

/// Session 2 of the reconnect run: 300 s, a cluster 5 s after its start
/// (before the first lock) and every 30 s after, `G` = 26.3, 24.6, 23.0,
/// then 20.0 ms; burst seed `seed_ns` (0: none).
pub fn reconnect_second(drift_ppm: f64, seed: u64, seed_ns: u32) -> Config {
    let mut cfg = base(
        format!("reconnect {drift_ppm:+.0}ppm session 2"),
        seed,
        drift_ppm,
        300.0,
    );
    let mut rng = hold_rng(&cfg);
    let clusters: Vec<(f64, f64)> = (0..10)
        .map(|k| {
            let g = match k {
                0 => 26.3,
                1 => 24.6,
                2 => 23.0,
                _ => 20.0,
            };
            (5.0 + 30.0 * f64::from(k), g)
        })
        .collect();
    cfg.holds = cluster_holds(&clusters, &mut rng);
    cfg.burst_seed_ns = seed_ns;
    cfg
}

// ------------------------------------------------------------------ checks

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

fn ns(s: f64) -> u64 {
    (s * 1e9).round() as u64
}

/// `|δ − d|`, ppm.
fn trim_err(tr: &Trace, i: usize) -> f64 {
    let b = &tr.blocks[i];
    (b.delta * 1e6 - tr.cfg.drift_at(secs(b.t_ns))).abs()
}

/// The cluster (index into the first holds) whose window `[start, start +
/// 1 s)` holds `t_ns`, with its `G`, ms.
fn cluster_of(cfg: &Config, t_ns: u64) -> Option<(usize, f64)> {
    cfg.holds
        .iter()
        .step_by(5)
        .enumerate()
        .find(|(_, h)| (ns(h.at_s)..ns(h.at_s + CLUSTER_LEN_S + 0.5)).contains(&t_ns))
        .map(|(k, h)| (k, h.gap_ns as f64 / 1e6))
}

/// Times of `pred` blocks, s.
fn times(tr: &Trace, pred: impl Fn(&sim::Blk) -> bool) -> Vec<f64> {
    tr.blocks
        .iter()
        .filter(|b| pred(b))
        .map(|b| secs(b.t_ns))
        .collect()
}

/// Every change of the applied `target_frames` after the first lock:
/// `(t_s, old ms, new ms)`.
pub fn target_changes(tr: &Trace) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    for w in tr.blocks.windows(2) {
        if w[0].locked_once && w[1].target_frames != w[0].target_frames {
            out.push((secs(w[1].t_ns), w[0].target_ms, w[1].target_ms));
        }
    }
    out
}

/// The per-run report values the acceptance asks for, plus `extra`.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub underruns: Vec<f64>,
    pub rebuffers: Vec<f64>,
    pub changes: Vec<(f64, f64, f64)>,
    /// Largest `|δ − d|` over Streaming blocks after the first lock, ppm,
    /// and from the settled time on.
    pub max_trim: f64,
    pub max_trim_settled: f64,
    /// Largest `|e_f|` after the first lock, and from the settled time
    /// on, ms.
    pub max_ef: f64,
    pub max_ef_settled: f64,
    /// Lowest raw fill above `W_low` over Streaming blocks, ms (whole run,
    /// and from the settled time on).
    pub min_above_wlow: f64,
    pub min_above_wlow_settled: f64,
}

fn report(tr: &Trace, settled_s: f64) -> Report {
    let fs_in = f64::from(tr.cfg.fs_in);
    let settled = ns(settled_s);
    let mut r = Report {
        underruns: times(tr, |b| b.underrun),
        rebuffers: times(tr, |b| b.rebuffered),
        changes: target_changes(tr),
        min_above_wlow: f64::INFINITY,
        min_above_wlow_settled: f64::INFINITY,
        ..Report::default()
    };
    for (i, b) in tr.blocks.iter().enumerate() {
        if let Some(m) = b.raw_above_wlow {
            let ms = m / fs_in * 1000.0;
            r.min_above_wlow = r.min_above_wlow.min(ms);
            if b.t_ns >= settled {
                r.min_above_wlow_settled = r.min_above_wlow_settled.min(ms);
            }
        }
        if b.locked_once && b.after == StreamState::Streaming {
            let e = trim_err(tr, i);
            r.max_trim = r.max_trim.max(e);
            r.max_ef = r.max_ef.max(b.e_f_ms.abs());
            if b.t_ns >= settled {
                r.max_trim_settled = r.max_trim_settled.max(e);
                r.max_ef_settled = r.max_ef_settled.max(b.e_f_ms.abs());
            }
        }
    }
    r
}

fn list(v: &[f64]) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.iter()
        .map(|t| format!("{t:.2}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn changes(v: &[(f64, f64, f64)]) -> String {
    if v.is_empty() {
        return "none".into();
    }
    v.iter()
        .map(|(t, a, b)| format!("{t:.2}s {a:.2}->{b:.2}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn push_report(r: &Report, info: &mut Vec<(&'static str, String)>) {
    info.push(("underruns (s)", list(&r.underruns)));
    info.push(("rebuffers (s)", list(&r.rebuffers)));
    info.push(("target changes after lock (ms)", changes(&r.changes)));
    info.push(("max |delta-d| (ppm)", format!("{:.2}", r.max_trim)));
    info.push((
        "max |delta-d| settled (ppm)",
        format!("{:.2}", r.max_trim_settled),
    ));
    info.push(("max |e_f| (ms)", format!("{:.4}", r.max_ef)));
    info.push(("max |e_f| settled (ms)", format!("{:.4}", r.max_ef_settled)));
    info.push((
        "min raw above W_low (ms)",
        format!("{:.3}", r.min_above_wlow),
    ));
    info.push((
        "min raw above W_low settled (ms)",
        format!("{:.3}", r.min_above_wlow_settled),
    ));
}

/// The "A trace" asserts over `[from_s, to_s)`, after one cluster's
/// underrun and re-buffer allowed before `from_s` (in the first cluster).
/// `target` bounds `target_ms`, ms. `th8` and `cls` from [`classify`].
#[allow(clippy::too_many_arguments)]
fn settled_checks(
    tr: &Trace,
    cls: &[Class],
    from_s: f64,
    to_s: f64,
    target: (f64, f64),
    first_cluster: (f64, f64),
    c: &mut Vec<Check>,
) {
    let (from, to) = (ns(from_s), ns(to_s));
    let early = |b: &sim::Blk| b.t_ns < from;
    let in_first = |b: &sim::Blk| (ns(first_cluster.0)..ns(first_cluster.1)).contains(&b.t_ns);
    let ur_early: Vec<&sim::Blk> = tr
        .blocks
        .iter()
        .filter(|b| early(b) && b.underrun)
        .collect();
    let rb_early: Vec<&sim::Blk> = tr
        .blocks
        .iter()
        .filter(|b| early(b) && b.rebuffered)
        .collect();
    c.push(Check::le("underruns before settled", ur_early.len() as f64, 1.0).no_margin());
    c.push(Check::le("rebuffers before settled", rb_early.len() as f64, 1.0).no_margin());
    c.push(Check::yes(
        "early underrun/rebuffer in the first cluster",
        ur_early.iter().chain(&rb_early).all(|b| in_first(b)),
    ));
    let range: Vec<usize> = (0..tr.blocks.len())
        .filter(|&i| (from..to).contains(&tr.blocks[i].t_ns))
        .collect();
    let blk = |i: usize| &tr.blocks[i];
    c.push(Check::eq(
        "underruns settled",
        range.iter().filter(|&&i| blk(i).underrun).count() as f64,
        0.0,
    ));
    c.push(Check::eq(
        "rebuffers settled",
        range.iter().filter(|&&i| blk(i).rebuffered).count() as f64,
        0.0,
    ));
    c.push(Check::yes(
        "settled: every block Streaming in tracking",
        range.iter().all(|&i| {
            blk(i).before == StreamState::Streaming
                && blk(i).after == StreamState::Streaming
                && blk(i).tracking
        }),
    ));
    let t0 = range.first().map(|&i| blk(i).target_frames);
    c.push(Check::yes(
        "settled: target_frames constant",
        t0.is_some() && range.iter().all(|&i| Some(blk(i).target_frames) == t0),
    ));
    let (lo, hi) = range.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), &i| {
        (lo.min(blk(i).target_ms), hi.max(blk(i).target_ms))
    });
    c.push(Check::ge("settled: target_ms low", lo, target.0));
    c.push(Check::le("settled: target_ms high", hi, target.1).no_margin());
    c.push(Check::yes(
        "settled: target_capped false",
        range.iter().all(|&i| !blk(i).target_capped),
    ));
    let trim = range.iter().map(|&i| trim_err(tr, i)).fold(0.0, f64::max);
    c.push(Check::le("settled |delta-d| (ppm)", trim, 16.0).prov());
    settled_th(tr, cls, &range, c);
}

/// TH-8, TH-10 (against the setpoint), TH-11 and TH-12 over `range`.
fn settled_th(tr: &Trace, cls: &[Class], range: &[usize], c: &mut Vec<Check>) {
    let tb = tr.cfg.tb_s();
    let fs_in = f64::from(tr.cfg.fs_in);
    let blk = |i: usize| &tr.blocks[i];
    let th8 = range
        .iter()
        .filter(|&&i| cls[i].th8)
        .map(|&i| (blk(i).delta - blk(i - 1).delta).abs() * 1e6 / tb)
        .fold(0.0, f64::max);
    c.push(Check::le("TH-8 slew (ppm/s)", th8, 10.0));
    let fill = range
        .iter()
        .filter(|&&i| cls[i].after_lock)
        .filter_map(|&i| blk(i).fill_err_ms)
        .fold(0.0, |m: f64, f| m.max(f.abs()));
    let ef = range
        .iter()
        .filter(|&&i| cls[i].after_lock)
        .map(|&i| blk(i).e_f_ms.abs())
        .fold(0.0, f64::max);
    c.push(Check::le("TH-10 fill vs setpoint", fill, 0.5));
    c.push(Check::le("TH-10 e_f", ef, 0.5));
    let th11 = range
        .iter()
        .filter_map(|&i| blk(i).raw_margin)
        .fold(f64::INFINITY, f64::min);
    c.push(Check::ge(
        "TH-11 raw - rho*B (ms)",
        th11 / fs_in * 1000.0,
        0.0,
    ));
    c.push(Check::eq(
        "TH-12 underruns",
        range.iter().filter(|&&i| blk(i).underrun).count() as f64,
        0.0,
    ));
}

/// Whole-run asserts every hold run makes. TH-11's raw-fill bound is
/// asserted only where no underrun is allowed (`settled_th`): an allowed
/// underrun is a raw fill below one render block.
fn whole_run(tr: &Trace, s: &Stats, c: &mut Vec<Check>) {
    c.push(Check::le("TH-9 |delta|/clamp", s.th9_ratio, 1.0).no_margin());
    c.push(Check::eq("reacquires", s.reacquires as f64, 0.0));
    c.push(Check::le(
        "TH-11 occupancy",
        s.max_occupancy as f64,
        (SLOT_RING_FRAMES - 1) as f64,
    ));
    c.push(Check::yes("finite state", tr.finite));
    c.push(Check::eq("overruns", f64::from(s.overruns), 0.0));
}

fn first_cluster(cfg: &Config) -> (f64, f64) {
    let s = cfg.holds.first().map_or(0.0, |h| h.at_s);
    (s, s + CLUSTER_LEN_S + 0.5)
}

/// A single-session hold run.
pub fn check_hold(run: HoldRun, tr: &Trace) -> RunResult {
    let cls = classify(tr, None);
    let (s, map) = stats(tr, &cls, None);
    let mut c = Vec::new();
    let mut info: Vec<(&'static str, String)> = Vec::new();
    whole_run(tr, &s, &mut c);
    let end = tr.cfg.duration_s + 1.0;
    let fc = first_cluster(&tr.cfg);
    match run {
        HoldRun::ATrace => {
            settled_checks(tr, &cls, SETTLED_S, end, (43.5, 45.5), fc, &mut c);
        }
        HoldRun::Random => {
            settled_checks(tr, &cls, SETTLED_S, end, (38.5, 49.5), fc, &mut c);
        }
        HoldRun::Quiet => quiet_checks(tr, &cls, &s, &map, fc, &mut c, &mut info),
        HoldRun::Capped => capped_checks(tr, &cls, &mut c, &mut info),
        HoldRun::CappedLow => capped_low_checks(tr, &s, &mut c, &mut info),
        HoldRun::Consecutive => consecutive_checks(tr, &cls, &mut c, &mut info),
        HoldRun::Reconnect => unreachable!("two sessions: check_reconnect"),
    }
    let settled_s = if run == HoldRun::Consecutive {
        EPISODE_SETTLED_S
    } else {
        SETTLED_S
    };
    let r = report(tr, settled_s);
    push_report(&r, &mut info);
    info.push((
        "final target_ms",
        fmt_opt(tr.blocks.last().map(|b| b.target_ms), 2),
    ));
    let mut res = result(&tr.cfg, tr.cfg.name.clone(), s, c);
    res.info = info;
    res
}

#[allow(clippy::too_many_arguments)]
fn quiet_checks(
    tr: &Trace,
    cls: &[Class],
    s: &Stats,
    map: &crate::scenarios::Th7Map,
    fc: (f64, f64),
    c: &mut Vec<Check>,
    info: &mut Vec<(&'static str, String)>,
) {
    // The A-trace asserts up to t = 95 s.
    settled_checks(tr, cls, SETTLED_S, 95.0, (43.5, 45.5), fc, c);
    let from = ns(SETTLED_S);
    let after: Vec<usize> = (0..tr.blocks.len())
        .filter(|&i| tr.blocks[i].t_ns >= from)
        .collect();
    let blk = |i: usize| &tr.blocks[i];
    // Exactly one change of target_frames after 35 s: a fall in 700-715 s.
    let ch: Vec<(f64, f64, f64)> = target_changes(tr)
        .into_iter()
        .filter(|(t, _, _)| *t >= SETTLED_S)
        .collect();
    c.push(Check::eq("target changes after 35 s", ch.len() as f64, 1.0));
    let fall = ch.first().copied();
    c.push(Check::yes(
        "the change is a fall in 700-715 s",
        fall.is_some_and(|(t, a, b)| b < a && (700.0..=715.0).contains(&t)),
    ));
    info.push(("fall at (s)", fmt_opt(fall.map(|f| f.0), 2)));
    c.push(Check::yes(
        "every block from 35 s Streaming in tracking",
        after
            .iter()
            .all(|&i| blk(i).after == StreamState::Streaming && blk(i).tracking),
    ));
    c.push(Check::eq(
        "underruns/rebuffers from 35 s",
        after
            .iter()
            .filter(|&&i| blk(i).underrun || blk(i).rebuffered)
            .count() as f64,
        0.0,
    ));
    // The ramp and 30 s after it: |δ − d| ≤ 80 ppm, |e_f| ≤ 0.5 ms.
    let ramp_end = after
        .iter()
        .rev()
        .find(|&&i| blk(i).setpoint_frames != blk(i).target_frames as f64)
        .map(|&i| blk(i).t_ns);
    let ramp_start = after
        .iter()
        .find(|&&i| blk(i).setpoint_frames != blk(i).target_frames as f64)
        .map(|&i| blk(i).t_ns);
    let window: Vec<usize> = match (ramp_start, ramp_end) {
        (Some(a), Some(b)) => after
            .iter()
            .copied()
            .filter(|&i| (a..=b + ns(30.0)).contains(&blk(i).t_ns))
            .collect(),
        _ => Vec::new(),
    };
    c.push(Check::yes("a setpoint ramp", !window.is_empty()));
    let peak = window.iter().map(|&i| trim_err(tr, i)).fold(0.0, f64::max);
    let ef = window
        .iter()
        .map(|&i| blk(i).e_f_ms.abs())
        .fold(0.0, f64::max);
    c.push(Check::le("ramp |delta-d| (ppm)", peak, 80.0));
    c.push(Check::le("ramp |e_f| vs setpoint (ms)", ef, 0.5));
    info.push((
        "ramp (s)",
        match (ramp_start, ramp_end) {
            (Some(a), Some(b)) => format!("{:.1}-{:.1}", secs(a), secs(b)),
            _ => "none".into(),
        },
    ));
    info.push(("ramp peak |delta-d| (ppm)", format!("{peak:.2}")));
    info.push(("ramp peak |e_f| (ms)", format!("{ef:.4}")));
    // TH-8, TH-10, TH-11, TH-12 from 35 s to the end.
    settled_th(tr, cls, &after, c);
    // The end: setpoint on the target, target ≤ 25 ms, the last 60 s
    // steady TH-7.
    let last = tr.blocks.last();
    c.push(Check::yes(
        "end: setpoint = target",
        last.is_some_and(|b| b.setpoint_frames == b.target_frames as f64),
    ));
    c.push(Check::le(
        "end: target_ms",
        last.map_or(f64::INFINITY, |b| b.target_ms),
        25.5,
    ));
    let t_last = last.map_or(0, |b| b.t_ns);
    let tail: Vec<usize> = (0..tr.blocks.len())
        .filter(|&i| blk(i).t_ns + ns(60.0) > t_last)
        .collect();
    let tail_ok = tail.iter().all(|&i| cls[i].after_lock);
    let errs: Vec<f64> = tail.iter().map(|&i| trim_err(tr, i)).collect();
    let tpeak = errs.iter().copied().fold(0.0, f64::max);
    let trms = (errs.iter().map(|e| e * e).sum::<f64>() / errs.len().max(1) as f64).sqrt();
    c.push(Check::yes(
        "last 60 s after lock",
        tail_ok && !tail.is_empty(),
    ));
    c.push(Check::le("last 60 s TH-7 peak", tpeak, 8.0));
    c.push(Check::le("last 60 s TH-7 rms", trms, 3.0));
    info.push(("ramp blocks (TH-7 rule 3)", map.ramp_blocks().to_string()));
    info.push((
        "TH-7 ramp peak whole run (ppm)",
        format!("{:.2}", s.th7_ramp_peak),
    ));
}

fn capped_checks(
    tr: &Trace,
    cls: &[Class],
    c: &mut Vec<Check>,
    info: &mut Vec<(&'static str, String)>,
) {
    let cap = tr.cfg.max_target_ms.unwrap_or(f64::INFINITY);
    let fs_in = f64::from(tr.cfg.fs_in);
    let w_low_ms = tr.w_low as f64 / fs_in * 1000.0;
    let blk = |i: usize| &tr.blocks[i];
    let n = tr.blocks.len();
    let max_t = tr.blocks.iter().map(|b| b.target_ms).fold(0.0, f64::max);
    c.push(Check::le("applied target_ms", max_t, cap).no_margin());
    // target_capped from the end of the first hold on.
    let first_end = tr.holds.first().map_or(u64::MAX, |h| h.to_ns);
    let after_first: Vec<usize> = (0..n)
        .filter(|&i| blk(i).t_ns > first_end + ns(0.1))
        .collect();
    c.push(Check::yes(
        "target_capped from the first cluster on",
        !after_first.is_empty() && after_first.iter().all(|&i| blk(i).target_capped),
    ));
    let fc = first_cluster(&tr.cfg);
    let rb: Vec<usize> = (0..n).filter(|&i| blk(i).rebuffered).collect();
    c.push(Check::le("rebuffers", rb.len() as f64, 1.0).no_margin());
    c.push(Check::yes(
        "rebuffer in the first cluster",
        rb.iter()
            .all(|&i| (ns(fc.0)..ns(fc.1)).contains(&blk(i).t_ns)),
    ));
    // Underruns: their cluster, its G against the setpoint, the resume.
    let mut ok_cluster = true;
    let mut ok_g = true;
    let mut ok_resume = true;
    let mut ok_th15 = true;
    let mut lines = Vec::new();
    for i in (0..n).filter(|&i| blk(i).underrun) {
        let b = blk(i);
        let Some((k, g)) = cluster_of(&tr.cfg, b.t_ns) else {
            ok_cluster = false;
            lines.push(format!("{:.2}s no cluster", secs(b.t_ns)));
            continue;
        };
        if g <= 19.0 {
            ok_g = false;
        }
        let bound = b.setpoint_ms - w_low_ms - 0.5;
        if g <= bound {
            ok_g = false;
        }
        // The next state change out of Concealing.
        let exit = (i + 1..n).find(|&j| {
            blk(j).before == StreamState::Concealing && blk(j).after != StreamState::Concealing
        });
        let resumed = exit.is_some_and(|j| blk(j).cause == Some(Cause::Resumed));
        if !resumed && k != 0 {
            ok_resume = false;
        }
        // TH-15 from the resume: fill within ±0.5 ms of the setpoint
        // within 5 s, without δ reaching its clamp.
        let (rec, clamp, peak) = match exit {
            Some(j) => {
                let t0 = blk(j).t_ns;
                let rec = crate::scenarios::th15_recovery(tr, t0);
                let clamp = (j..n)
                    .filter(|&x| blk(x).t_ns < t0 + ns(5.0))
                    .map(|x| {
                        blk(x).delta.abs()
                            / if blk(x).tracking {
                                TRK_CLAMP
                            } else {
                                ACQ_CLAMP
                            }
                    })
                    .fold(0.0, f64::max);
                let peak = (j..n)
                    .filter(|&x| {
                        blk(x).t_ns < t0 + ns(30.0) && blk(x).after == StreamState::Streaming
                    })
                    .map(|x| trim_err(tr, x))
                    .fold(0.0, f64::max);
                (rec, clamp, peak)
            }
            None => (None, 1.0, f64::NAN),
        };
        if k != 0 && !(rec.is_some_and(|r| r <= 5.0) && clamp < 0.999_999) {
            ok_th15 = false;
        }
        lines.push(format!(
            "{:.2}s c{k} G{g:.1} sp{:.2} {} rec{} pk{peak:.1}",
            secs(b.t_ns),
            b.setpoint_ms,
            exit.and_then(|j| blk(j).cause)
                .map_or("-".into(), |c| format!("{c:?}")),
            fmt_opt(rec, 2),
        ));
    }
    c.push(Check::yes("every underrun in a cluster", ok_cluster));
    c.push(Check::yes(
        "underrun clusters: G > 19.0 and G > setpoint - W_low - 0.5",
        ok_g,
    ));
    c.push(Check::yes(
        "later underruns resume by the debt-covered rule",
        ok_resume,
    ));
    c.push(Check::yes("later underruns meet TH-15", ok_th15));
    let _ = cls;
    info.push((
        "underruns: t cluster G setpoint exit TH-15 peak|delta-d|30s",
        if lines.is_empty() {
            "none".into()
        } else {
            lines.join("; ")
        },
    ));
}

/// The "consecutive holds" asserts (story efd07a, Gate 1 as amended):
/// up to 65 s at most two underruns and two re-buffers (the two holds of
/// an unseeded session); none from 65 s to 90 s; from 90 s to the end at
/// most two underruns and one re-buffer in total, all within
/// [`EPISODE_WINDOW_S`] after the start of one episode (the first, or a
/// later one while the setpoint still ramps to the raised target), and no
/// underrun after that re-buffer; from 95 s the target constant in 48.5 to
/// 50.5 ms and not capped; every block from 95 s Streaming in tracking
/// except in that window; TH-8, TH-10, TH-11 and TH-12 over the same
/// blocks.
fn consecutive_checks(
    tr: &Trace,
    cls: &[Class],
    c: &mut Vec<Check>,
    info: &mut Vec<(&'static str, String)>,
) {
    let blk = |i: usize| &tr.blocks[i];
    let n = tr.blocks.len();
    let count = |from_s: f64, to_s: f64, pred: &dyn Fn(&sim::Blk) -> bool| {
        tr.blocks
            .iter()
            .filter(|b| (ns(from_s)..ns(to_s)).contains(&b.t_ns) && pred(b))
            .count() as f64
    };
    let ur = |b: &sim::Blk| b.underrun;
    let rb = |b: &sim::Blk| b.rebuffered;
    let first = EPISODE_AT_S[0];
    let end = tr.cfg.duration_s + 1.0;
    c.push(Check::le("underruns before 65 s", count(0.0, 65.0, &ur), 2.0).no_margin());
    c.push(Check::le("rebuffers before 65 s", count(0.0, 65.0, &rb), 2.0).no_margin());
    c.push(Check::eq("underruns 65-90 s", count(65.0, first, &ur), 0.0));
    c.push(Check::eq("rebuffers 65-90 s", count(65.0, first, &rb), 0.0));
    c.push(Check::le("underruns from 90 s", count(first, end, &ur), 2.0).no_margin());
    c.push(Check::le("rebuffers from 90 s", count(first, end, &rb), 1.0).no_margin());
    // The events from 90 s, and the one episode window holding them all.
    let events: Vec<u64> = tr
        .blocks
        .iter()
        .filter(|b| b.t_ns >= ns(first) && (b.underrun || b.rebuffered))
        .map(|b| b.t_ns)
        .collect();
    let window = EPISODE_AT_S
        .iter()
        .map(|&at| (ns(at), ns(at + EPISODE_WINDOW_S)))
        .find(|w| events.iter().all(|t| (w.0..w.1).contains(t)));
    c.push(Check::yes(
        "events from 90 s within 5 s of one episode",
        events.is_empty() || window.is_some(),
    ));
    let rb_at = tr
        .blocks
        .iter()
        .find(|b| b.t_ns >= ns(first) && b.rebuffered)
        .map(|b| b.t_ns);
    c.push(Check::yes(
        "no underrun after the re-buffer",
        rb_at.is_none_or(|t| events.iter().all(|&e| e <= t)),
    ));
    let in_window = |t: u64| window.is_some_and(|w| (w.0..w.1).contains(&t));
    let from95: Vec<usize> = (0..n)
        .filter(|&i| blk(i).t_ns >= ns(EPISODE_SETTLED_S))
        .collect();
    let range: Vec<usize> = from95
        .iter()
        .copied()
        .filter(|&i| !in_window(blk(i).t_ns))
        .collect();
    c.push(Check::yes(
        "from 95 s (outside the window): every block Streaming in tracking",
        !range.is_empty()
            && range.iter().all(|&i| {
                blk(i).before == StreamState::Streaming
                    && blk(i).after == StreamState::Streaming
                    && blk(i).tracking
            }),
    ));
    let t0 = from95.first().map(|&i| blk(i).target_frames);
    c.push(Check::yes(
        "from 95 s: target_frames constant",
        t0.is_some() && from95.iter().all(|&i| Some(blk(i).target_frames) == t0),
    ));
    let (lo, hi) = from95.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), &i| {
        (lo.min(blk(i).target_ms), hi.max(blk(i).target_ms))
    });
    c.push(Check::ge("from 95 s: target_ms low", lo, 48.5));
    c.push(Check::le("from 95 s: target_ms high", hi, 50.5).no_margin());
    c.push(Check::yes(
        "from 95 s: target_capped false",
        from95.iter().all(|&i| !blk(i).target_capped),
    ));
    settled_th(tr, cls, &range, c);
    info.push((
        "event window (s)",
        window.map_or("none".into(), |w| format!("{:.0}", secs(w.0))),
    ));
    info.push(("target_ms from 95 s", format!("{lo:.2}-{hi:.2}")));
    info.push((
        "observed_burst at the end (ms)",
        format!("{:.3}", f64::from(tr.last_burst.0) / 1e6),
    ));
    let eps: Vec<String> = tr
        .episodes
        .iter()
        .map(|&(k, t)| format!("{k}@{:.3}", secs(t)))
        .collect();
    info.push(("episodes applied (s)", eps.join(" ")));
    let fs_in = f64::from(tr.cfg.fs_in);
    let dips: Vec<String> = tr
        .episode_min_raw
        .iter()
        .map(|m| format!("{:.3}", m / fs_in * 1000.0))
        .collect();
    info.push(("episode min raw above W_low (ms)", dips.join(" ")));
    c.push(Check::eq(
        "episodes applied",
        tr.episodes.len() as f64,
        EPISODE_AT_S.len() as f64,
    ));
}

/// Changes of the applied `target_frames` from the first Primed block on.
fn changes_from_primed(tr: &Trace) -> usize {
    let p = tr
        .blocks
        .iter()
        .position(|b| b.cause == Some(Cause::Primed))
        .unwrap_or(tr.blocks.len());
    tr.blocks
        .get(p..)
        .unwrap_or(&[])
        .windows(2)
        .filter(|w| w[0].target_frames != w[1].target_frames)
        .count()
}

/// The cap below the period floor (c11f29 Gate 2): the held floor keeps the
/// applied target still, so the lock hold is not restarted by the jitter of
/// the median period.
fn capped_low_checks(
    tr: &Trace,
    s: &Stats,
    c: &mut Vec<Check>,
    info: &mut Vec<(&'static str, String)>,
) {
    c.push(Check::le(
        "TH-6 lock (s)",
        s.lock_s.unwrap_or(f64::INFINITY),
        15.0,
    ));
    let n = changes_from_primed(tr);
    c.push(Check::le("target changes from the first Primed block", n as f64, 5.0).no_margin());
    let (lo, hi) = tr
        .blocks
        .iter()
        .filter(|b| b.target_frames > 0)
        .fold((f64::INFINITY, 0.0f64), |(lo, hi), b| {
            (lo.min(b.target_ms), hi.max(b.target_ms))
        });
    info.push(("lock (s)", fmt_opt(s.lock_s, 2)));
    info.push(("target changes", n.to_string()));
    info.push(("target_ms", format!("{lo:.2}-{hi:.2}")));
}

/// The reconnect run: session 2 with the seed from session 1, and session
/// 2 without it.
pub fn check_reconnect(s1: &Trace, s2: &Trace, s2_none: &Trace) -> RunResult {
    let cls = classify(s2, None);
    let (s, _) = stats(s2, &cls, None);
    let mut c = Vec::new();
    let mut info: Vec<(&'static str, String)> = Vec::new();
    whole_run(s2, &s, &mut c);
    let seed_ns = s2.cfg.burst_seed_ns;
    info.push(("seed (ms)", format!("{:.3}", f64::from(seed_ns) / 1e6)));
    c.push(Check::yes(
        "seed is session 1's last word",
        seed_ns == s1.last_burst.0 && seed_ns > 0,
    ));
    let blk = |i: usize| &s2.blocks[i];
    let n = s2.blocks.len();
    let primed = (0..n).find(|&i| blk(i).cause == Some(Cause::Primed));
    let from_primed: Vec<usize> = primed.map_or_else(Vec::new, |p| (p..n).collect());
    c.push(Check::eq(
        "session 2 underruns",
        from_primed.iter().filter(|&&i| blk(i).underrun).count() as f64,
        0.0,
    ));
    c.push(Check::eq(
        "session 2 rebuffers",
        from_primed.iter().filter(|&&i| blk(i).rebuffered).count() as f64,
        0.0,
    ));
    let targeted: Vec<usize> = (0..n).filter(|&i| blk(i).target_frames > 0).collect();
    let (lo, hi) = targeted
        .iter()
        .fold((f64::INFINITY, 0.0f64), |(lo, hi), &i| {
            (lo.min(blk(i).target_ms), hi.max(blk(i).target_ms))
        });
    c.push(Check::ge("session 2 target_ms low", lo, 46.5));
    c.push(Check::le("session 2 target_ms high", hi, 47.5).no_margin());
    info.push(("session 2 target_ms", format!("{lo:.2}-{hi:.2}")));
    let lock = s.lock_s;
    c.push(Check::le("session 2 lock (s)", lock.unwrap_or(f64::INFINITY), 30.0).prov());
    info.push(("session 2 lock (s) [TH-6 15 s]", fmt_opt(lock, 2)));
    // After the lock: the A-trace bounds.
    let locked = (0..n).find(|&i| blk(i).locked_once);
    if let Some(l) = locked {
        let range: Vec<usize> = (l + 1..n).collect();
        c.push(Check::yes(
            "after lock: every block Streaming in tracking",
            range
                .iter()
                .all(|&i| blk(i).after == StreamState::Streaming && blk(i).tracking),
        ));
        let t0 = blk(l).target_frames;
        c.push(Check::yes(
            "after lock: target_frames constant",
            range.iter().all(|&i| blk(i).target_frames == t0),
        ));
        let trim = range.iter().map(|&i| trim_err(s2, i)).fold(0.0, f64::max);
        c.push(Check::le("after lock |delta-d| (ppm)", trim, 16.0).prov());
        settled_th(s2, &cls, &range, &mut c);
    } else {
        c.push(Check::yes("session 2 locks", false));
    }
    let none_ur = s2_none.blocks.iter().filter(|b| b.underrun).count();
    c.push(Check::ge(
        "without the seed: underruns",
        none_ur as f64,
        1.0,
    ));
    info.push(("without seed: underruns", none_ur.to_string()));
    info.push((
        "without seed: rebuffers",
        s2_none
            .blocks
            .iter()
            .filter(|b| b.rebuffered)
            .count()
            .to_string(),
    ));
    let r1 = report(s1, SETTLED_S);
    info.push(("session 1 underruns (s)", list(&r1.underruns)));
    let r = report(s2, 0.0);
    push_report(&r, &mut info);
    let mut res = result(&s2.cfg, s2.cfg.name.clone(), s, c);
    res.info = info;
    res
}

/// Runs one hold run (both sessions and the unseeded variant for
/// [`HoldRun::Reconnect`]).
pub fn run_hold(run: HoldRun, drift_ppm: f64, seed: u64) -> RunResult {
    if run == HoldRun::Reconnect {
        let s1 = sim::run(&reconnect_first(drift_ppm, seed));
        let s2 = sim::run(&reconnect_second(drift_ppm, seed, s1.last_burst.0));
        let s2_none = sim::run(&reconnect_second(drift_ppm, seed, 0));
        check_reconnect(&s1, &s2, &s2_none)
    } else {
        check_hold(run, &sim::run(&hold_config(run, drift_ppm, seed)))
    }
}
