//! TH-6 lock-time tail (story 1b66e7): the loss-free matrix over many
//! seeds with the lock-time distribution per cell, and a probe that
//! follows the §5.6.3 lock criterion block by block to say what held the
//! lock back.
//!
//! Manual only (`#[ignore]` test in `main.rs` of this target); nothing
//! here runs in CI.

use std::fmt::Write as _;

use lanmixer_dsp::clock::{LOCK_ERR_MS, LOCK_MIN_S, LOCK_SIGMA};
use lanmixer_dsp::plc::Cause;

use crate::report::{Table, f};
use crate::scenarios::{BLOCKS, Drift, run_all};
use crate::sim::{self, Trace};
use crate::startup::{Row, cell, probe_with, secs};

/// The §5.6.3 lock conditions, in the order of the SPEC.
pub const CONDS: [&str; 3] = ["0.5 s in acq", "|ē| ≤ 0.01 ms", "σ ≤ 2.5 ppm, d̂ finite"];
/// Short names of the conditions, and of a target change, for tables.
const SHORT: [&str; 4] = ["t_acq", "ē", "σ", "target"];

/// A restart of the lock hold before the lock.
#[derive(Debug, Clone, Copy)]
pub struct Restart {
    /// Block time, s from the first Primed block.
    pub t_s: f64,
    /// The hold it threw away, s.
    pub held_s: f64,
    /// `target_frames` changed in this block.
    pub target: bool,
    /// The conditions false at this block's loop update.
    pub false_conds: [bool; 3],
}

/// A `target_ms` change before the lock.
#[derive(Debug, Clone, Copy)]
pub struct TargetChange {
    /// Block time, s from the first Primed block.
    pub t_s: f64,
    pub old_ms: f64,
    pub new_ms: f64,
}

/// The lock criterion of one run, from the first Primed block up to the
/// lock (times in s from the first Primed block).
#[derive(Debug, Clone, Default)]
pub struct LockCause {
    pub lock_s: Option<f64>,
    /// The last loop update before the lock block at which each of
    /// [`CONDS`] was false.
    pub last_false_s: [Option<f64>; 3],
    /// The last `target_frames` change before the lock block.
    pub last_target_s: Option<f64>,
    pub restarts: Vec<Restart>,
    pub targets: Vec<TargetChange>,
    /// `target_ms` at the first Primed block.
    pub target0_ms: f64,
    /// `|ē|` at the last loop update with `ē` out of bounds, ms.
    pub e_avg_last_ms: Option<f64>,
    /// The lock statistic at the last loop update with it out of bounds,
    /// ppm.
    pub sigma_last_ppm: Option<f64>,
    /// The final episode: the last stretch of blocks before the final
    /// 0.5 s hold in which the hold did not grow (a target change, or a
    /// loop update with a condition false; blocks without an update are
    /// part of it). Its first such block is the last time the hold was
    /// broken; it is the run's start if the hold never grew before.
    pub episode_from_s: Option<f64>,
    /// What started the final episode: `target` (a `target_frames`
    /// change), `σ`, `t_acq` or `ē` (the condition false at its first
    /// block, in that order of precedence); or, when it began at the first
    /// Primed block, `start/` and the same names for its last block (what
    /// was out of bounds last).
    pub trigger: &'static str,
    /// Which of [`SHORT`] occurred in the final episode.
    pub episode_has: [bool; 4],
}

impl LockCause {
    /// The final episode's trigger, with the other reasons seen in it,
    /// e.g. `target (ē)`.
    pub fn reason(&self) -> String {
        let others: Vec<&str> = SHORT
            .iter()
            .zip(self.episode_has)
            .filter(|(n, x)| *x && **n != self.trigger)
            .map(|(n, _)| *n)
            .collect();
        if others.is_empty() {
            self.trigger.to_string()
        } else {
            format!("{} ({})", self.trigger, others.join(","))
        }
    }
}

/// Follows the lock criterion of `tr` block by block (the values
/// `post_block` left, which are the ones its loop update checked).
pub fn lock_cause(tr: &Trace) -> LockCause {
    let mut out = LockCause::default();
    let Some(p) = tr
        .blocks
        .iter()
        .position(|b| b.cause == Some(Cause::Primed))
    else {
        return out;
    };
    let tb = tr.cfg.tb_s();
    let t0 = secs(tr.blocks[p].t_ns);
    let lock = tr.blocks.iter().position(|b| b.locked_once);
    let end = lock.unwrap_or(tr.blocks.len());
    out.lock_s = lock.map(|l| secs(tr.blocks[l].t_ns) - t0);
    out.target0_ms = tr.blocks[p].target_ms;
    let mut prev_hold = 0.0;
    // Per block from the first Primed one: (t, updated, moved, false).
    let mut recs: Vec<(f64, bool, bool, [bool; 3])> = Vec::new();
    let mut prev_target = (tr.blocks[p].target_frames, tr.blocks[p].target_ms);
    for (i, b) in tr.blocks.iter().enumerate().take(end).skip(p) {
        let t = secs(b.t_ns) - t0;
        let moved = i > p && b.target_frames != prev_target.0;
        if moved {
            out.targets.push(TargetChange {
                t_s: t,
                old_ms: prev_target.1,
                new_ms: b.target_ms,
            });
            out.last_target_s = Some(t);
        }
        let mut fl = [false; 3];
        if b.pi_updated {
            fl = [
                b.pi_t_mode_s < LOCK_MIN_S,
                !b.pi_e_avg_ms.is_some_and(|e| e.abs() <= LOCK_ERR_MS),
                !(b.lock_sigma <= LOCK_SIGMA && b.d_hat.is_finite()),
            ];
            for (k, &x) in fl.iter().enumerate() {
                if x {
                    out.last_false_s[k] = Some(t);
                }
            }
            if fl[1] {
                out.e_avg_last_ms = b.pi_e_avg_ms.map(f64::abs);
            }
            if fl[2] {
                out.sigma_last_ppm = Some(b.lock_sigma * 1e6);
            }
        }
        let expect = prev_hold + if b.pi_updated { tb } else { 0.0 };
        if prev_hold > 0.0 && b.pi_hold_s < expect - 1e-9 {
            out.restarts.push(Restart {
                t_s: t,
                held_s: prev_hold,
                target: moved,
                false_conds: fl,
            });
        }
        prev_hold = b.pi_hold_s;
        prev_target = (b.target_frames, b.target_ms);
        recs.push((t, b.pi_updated, moved, fl));
    }
    let bad = |r: &(f64, bool, bool, [bool; 3])| r.2 || r.3.iter().any(|&x| x);
    if let Some(k) = recs.iter().rposition(bad) {
        let mut k0 = k;
        while k0 > 0 && !(recs[k0 - 1].1 && !bad(&recs[k0 - 1])) {
            k0 -= 1;
        }
        let j = (k0..=k).find(|&j| bad(&recs[j])).unwrap_or(k);
        let (t, _, moved, fl) = recs[j];
        out.episode_from_s = Some(t);
        let (_, _, last_moved, last_fl) = recs[k];
        out.trigger = if k0 == 0 {
            // The hold never grew before the final one: name what was out
            // of bounds last.
            if last_moved {
                "start/target"
            } else if last_fl[2] {
                "start/σ"
            } else if last_fl[1] {
                "start/ē"
            } else {
                "start/t_acq"
            }
        } else if moved {
            "target"
        } else if fl[2] {
            "σ"
        } else if fl[0] {
            "t_acq"
        } else {
            "ē"
        };
        for r in &recs[k0..=k] {
            for (h, x) in out
                .episode_has
                .iter_mut()
                .zip([r.3[0], r.3[1], r.3[2], r.2])
            {
                *h |= x;
            }
        }
    }
    out
}

/// What the tail keeps of each run's lock criterion.
#[derive(Debug, Clone)]
pub struct CauseSummary {
    /// [`LockCause::episode_from_s`] and [`LockCause::reason`].
    pub binding_s: Option<f64>,
    pub binding: String,
    /// [`LockCause::trigger`].
    pub trigger: &'static str,
    /// The final episode had a target change.
    pub target_in_episode: bool,
    pub last_target_s: Option<f64>,
    pub restarts: usize,
    pub last_false_s: [Option<f64>; 3],
}

/// One tail run.
pub struct TailRow {
    pub row: Row,
    pub cause: CauseSummary,
}

impl TailRow {
    pub fn lock_s(&self) -> f64 {
        self.row.run.stats.lock_s.unwrap_or(f64::INFINITY)
    }
}

/// Every (scenario, capture, render, seed) at the default render start
/// offset, in that order, run in parallel.
pub fn sweep(seeds: &[u64]) -> Vec<TailRow> {
    let mut jobs = Vec::new();
    for &d in &Drift::ALL {
        for &c in &BLOCKS {
            for &b in &BLOCKS {
                for &s in seeds {
                    jobs.push((d, c, b, s));
                }
            }
        }
    }
    run_all(&jobs, true, |&(d, c, b, s)| {
        let (row, lc) = probe_with(d, c, b, s, sim::RENDER_START_S, lock_cause);
        TailRow {
            row,
            cause: CauseSummary {
                binding_s: lc.episode_from_s,
                binding: lc.reason(),
                trigger: lc.trigger,
                target_in_episode: lc.episode_has[3],
                last_target_s: lc.last_target_s,
                restarts: lc.restarts.len(),
                last_false_s: lc.last_false_s,
            },
        }
    })
}

/// Nearest-rank percentile `q` (0 to 1) of sorted `v`.
fn pct(v: &[f64], q: f64) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    let k = ((q * v.len() as f64).ceil() as usize).clamp(1, v.len());
    v[k - 1]
}

fn sorted(it: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut v: Vec<f64> = it.collect();
    v.sort_by(f64::total_cmp);
    v
}

/// Lock-time thresholds counted by [`summary`], s.
pub const OVER_S: [f64; 4] = [10.0, 12.0, 13.5, 15.0];

/// The per-drift lock-time tables, the counts over [`OVER_S`], the
/// binding reasons, the `slow` slowest runs and the failing checks other
/// than TH-6.
pub fn summary(title: &str, rows: &[TailRow], slow: usize, out: &mut String) {
    let _ = writeln!(out, "\n## {title}\n");
    let all = sorted(rows.iter().map(TailRow::lock_s));
    let nolock = rows
        .iter()
        .filter(|r| r.row.run.stats.lock_s.is_none())
        .count();
    let _ = writeln!(
        out,
        "runs {}; lock median {} s, p99 {} s, p99.9 {} s, max {} s; no lock {nolock}",
        rows.len(),
        f(pct(&all, 0.5), 3),
        f(pct(&all, 0.99), 3),
        f(pct(&all, 0.999), 3),
        f(all.last().copied().unwrap_or(f64::NAN), 3),
    );
    let counts: Vec<String> = OVER_S
        .iter()
        .map(|&x| {
            format!(
                "> {x} s: {}",
                rows.iter().filter(|r| r.lock_s() > x).count()
            )
        })
        .collect();
    let _ = writeln!(out, "lock time {}", counts.join("; "));

    for &d in &Drift::ALL {
        let _ = writeln!(out, "\n### Lock time (s): {}\n", d.name());
        let mut t = Table::new(&[
            "C", "B", "median", "p99", "p99.9", "max", "> 10 s", "max seed",
        ]);
        for &c in &BLOCKS {
            for &b in &BLOCKS {
                let sel: Vec<&TailRow> = rows
                    .iter()
                    .filter(|r| r.row.d == d && r.row.run.capture == c && r.row.run.render == b)
                    .collect();
                let v = sorted(sel.iter().map(|r| r.lock_s()));
                let worst = sel.iter().max_by(|a, b| a.lock_s().total_cmp(&b.lock_s()));
                t.row(vec![
                    c.to_string(),
                    b.to_string(),
                    f(pct(&v, 0.5), 3),
                    f(pct(&v, 0.99), 3),
                    f(pct(&v, 0.999), 3),
                    f(v.last().copied().unwrap_or(f64::NAN), 3),
                    sel.iter().filter(|r| r.lock_s() > 10.0).count().to_string(),
                    worst.map_or_else(|| "-".into(), |r| r.row.run.seed.to_string()),
                ]);
            }
        }
        t.render(out);
    }

    let _ = writeln!(
        out,
        "\n### What started the final episode (the last break of the hold)\n"
    );
    let mut t = Table::new(&[
        "trigger",
        "runs",
        "median lock s",
        "> 10 s",
        "> 12 s",
        "target in episode (> 10 s)",
        "median lock − episode s (> 10 s)",
        "median lock − last target s (> 10 s)",
        "median restarts (> 10 s)",
    ]);
    for n in [
        "start/t_acq",
        "start/ē",
        "start/σ",
        "start/target",
        "target",
        "σ",
        "t_acq",
        "ē",
    ] {
        let sel: Vec<&TailRow> = rows.iter().filter(|r| r.cause.trigger == n).collect();
        let slow: Vec<&&TailRow> = sel.iter().filter(|r| r.lock_s() > 10.0).collect();
        let v = sorted(sel.iter().map(|r| r.lock_s()));
        let ep = sorted(
            slow.iter()
                .filter_map(|r| r.cause.binding_s.map(|e| r.lock_s() - e)),
        );
        let lt = sorted(
            slow.iter()
                .filter_map(|r| r.cause.last_target_s.map(|e| r.lock_s() - e)),
        );
        let rs = sorted(slow.iter().map(|r| r.cause.restarts as f64));
        t.row(vec![
            n.to_string(),
            sel.len().to_string(),
            f(pct(&v, 0.5), 3),
            slow.len().to_string(),
            sel.iter().filter(|r| r.lock_s() > 12.0).count().to_string(),
            slow.iter()
                .filter(|r| r.cause.target_in_episode)
                .count()
                .to_string(),
            f(pct(&ep, 0.5), 3),
            f(pct(&lt, 0.5), 3),
            f(pct(&rs, 0.5), 0),
        ]);
    }
    t.render(out);

    let _ = writeln!(
        out,
        "\n### Last loop update before the lock with each condition false (s from Primed)\n"
    );
    let mut t = Table::new(&[
        "condition",
        "all: median",
        "all: p99",
        "all: max",
        "> 10 s: median",
        "> 10 s: max",
    ]);
    for (k, name) in CONDS.iter().enumerate() {
        let all = sorted(rows.iter().filter_map(|r| r.cause.last_false_s[k]));
        let v = sorted(
            rows.iter()
                .filter(|r| r.lock_s() > 10.0)
                .filter_map(|r| r.cause.last_false_s[k]),
        );
        t.row(vec![
            (*name).to_string(),
            f(pct(&all, 0.5), 3),
            f(pct(&all, 0.99), 3),
            f(all.last().copied().unwrap_or(f64::NAN), 3),
            f(pct(&v, 0.5), 3),
            f(v.last().copied().unwrap_or(f64::NAN), 3),
        ]);
    }
    t.render(out);

    let _ = writeln!(out, "\n### The {slow} slowest runs\n");
    let mut idx: Vec<&TailRow> = rows.iter().collect();
    idx.sort_by(|a, b| b.lock_s().total_cmp(&a.lock_s()));
    let mut t = Table::new(&[
        "scenario",
        "C",
        "B",
        "seed",
        "lock s",
        "reason",
        "episode from s",
        "restarts",
    ]);
    for r in idx.iter().take(slow) {
        t.row(vec![
            r.row.d.name().to_string(),
            r.row.run.capture.to_string(),
            r.row.run.render.to_string(),
            r.row.run.seed.to_string(),
            f(r.lock_s(), 3),
            r.cause.binding.clone(),
            opt(r.cause.binding_s),
            r.cause.restarts.to_string(),
        ]);
    }
    t.render(out);

    let other: Vec<(&TailRow, String)> = rows
        .iter()
        .flat_map(|r| {
            r.row
                .run
                .failures()
                .filter(|c| !c.th.starts_with("TH-6"))
                .map(move |c| {
                    (
                        r,
                        format!("{} = {:.4} (limit {:.4})", c.th, c.measured, c.limit),
                    )
                })
        })
        .collect();
    let runs = {
        let mut v: Vec<String> = other.iter().map(|(r, _)| cell(&r.row)).collect();
        v.dedup();
        v.len()
    };
    let _ = writeln!(
        out,
        "\nFailing checks other than TH-6: {} in {runs} runs",
        other.len()
    );
    for (r, msg) in other.iter().take(20) {
        let _ = writeln!(out, "  {}: {msg}", cell(&r.row));
    }
}

/// The slowest `n` runs, as (scenario, capture, render, seed).
pub fn slowest(rows: &[TailRow], n: usize) -> Vec<(Drift, u32, u32, u64)> {
    let mut idx: Vec<&TailRow> = rows.iter().collect();
    idx.sort_by(|a, b| b.lock_s().total_cmp(&a.lock_s()));
    idx.iter()
        .take(n)
        .map(|r| (r.row.d, r.row.run.capture, r.row.run.render, r.row.run.seed))
        .collect()
}

fn opt(x: Option<f64>) -> String {
    x.map_or_else(|| "-".into(), |v| f(v, 3))
}

/// The lock-criterion probe of each run in `runs` (default render start
/// offset): a one-line summary each, then per run the hold restarts and
/// the `target_ms` changes before the lock.
pub fn cause_report(runs: &[(Drift, u32, u32, u64)], out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Lock criterion probe (times in s from the first Primed block)\n"
    );
    let probes: Vec<(String, LockCause)> = run_all(runs, true, |&(d, c, b, s)| {
        let (row, lc) = probe_with(d, c, b, s, sim::RENDER_START_S, lock_cause);
        (cell(&row), lc)
    });
    let mut t = Table::new(&[
        "run",
        "lock s",
        "last false: t_acq",
        "ē",
        "σ",
        "last target change",
        "restarts",
        "final episode from",
        "reason",
        "|ē| there ms",
        "σ there ppm",
    ]);
    for (name, lc) in &probes {
        t.row(vec![
            name.clone(),
            opt(lc.lock_s),
            opt(lc.last_false_s[0]),
            opt(lc.last_false_s[1]),
            opt(lc.last_false_s[2]),
            opt(lc.last_target_s),
            lc.restarts.len().to_string(),
            opt(lc.episode_from_s),
            lc.reason(),
            lc.e_avg_last_ms.map_or_else(|| "-".into(), |v| f(v, 4)),
            lc.sigma_last_ppm.map_or_else(|| "-".into(), |v| f(v, 2)),
        ]);
    }
    t.render(out);
    for (name, lc) in &probes {
        let _ = writeln!(
            out,
            "\n### {name}: lock {} s, target at Primed {} ms\n",
            opt(lc.lock_s),
            f(lc.target0_ms, 3)
        );
        if lc.restarts.is_empty() {
            let _ = writeln!(out, "hold restarts: none");
        } else {
            let mut t = Table::new(&["restart t s", "held s", "cause"]);
            for r in &lc.restarts {
                let conds: Vec<&str> = CONDS
                    .iter()
                    .zip(r.false_conds)
                    .filter(|(_, x)| *x)
                    .map(|(n, _)| *n)
                    .collect();
                let mut why: Vec<String> = Vec::new();
                if r.target {
                    why.push("target_frames change".into());
                }
                if !conds.is_empty() {
                    why.push(format!("{} false", conds.join(", ")));
                }
                t.row(vec![f(r.t_s, 3), f(r.held_s, 3), why.join("; ")]);
            }
            t.render(out);
        }
        if lc.targets.is_empty() {
            let _ = writeln!(out, "target_ms changes before the lock: none");
        } else {
            let _ = writeln!(out);
            let mut t = Table::new(&["target change t s", "old ms", "new ms"]);
            for c in &lc.targets {
                t.row(vec![f(c.t_s, 3), f(c.old_ms, 3), f(c.new_ms, 3)]);
            }
            t.render(out);
        }
    }
}
