//! Fixed-width text tables (aa635f decision 9): fixed decimals and a
//! deterministic row order, printed to stdout under `--nocapture`.

use std::fmt::Write as _;

use crate::render_stall::Case;
use crate::scenarios::{BLOCKS, Check, Drift, EventRun, RunResult};

/// A text table with right-aligned columns.
pub struct Table {
    head: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(head: &[&str]) -> Self {
        Self {
            head: head.iter().map(|s| (*s).to_string()).collect(),
            rows: Vec::new(),
        }
    }

    pub fn row(&mut self, r: Vec<String>) {
        self.rows.push(r);
    }

    pub fn render(&self, out: &mut String) {
        let n = self.head.len();
        let mut w = vec![0usize; n];
        for r in std::iter::once(&self.head).chain(&self.rows) {
            for (i, c) in r.iter().enumerate().take(n) {
                w[i] = w[i].max(c.chars().count());
            }
        }
        let line = |out: &mut String, r: &[String]| {
            let cells: Vec<String> = (0..n)
                .map(|i| {
                    let c = r.get(i).map_or("", String::as_str);
                    format!("{c:>width$}", width = w[i])
                })
                .collect();
            let _ = writeln!(out, "| {} |", cells.join(" | "));
        };
        line(out, &self.head);
        let _ = writeln!(
            out,
            "|{}|",
            w.iter()
                .map(|x| "-".repeat(x + 2))
                .collect::<Vec<_>>()
                .join("|")
        );
        for r in &self.rows {
            line(out, r);
        }
    }
}

/// `x` with `p` decimals; `nan`, `inf` and `-inf` spelled out.
pub fn f(x: f64, p: usize) -> String {
    if x.is_finite() {
        format!("{x:.p$}")
    } else if x.is_nan() {
        "nan".into()
    } else if x > 0.0 {
        "inf".into()
    } else {
        "-inf".into()
    }
}

/// One matrix scenario: a row per (capture, render) over all seeds.
pub fn matrix_table(d: Drift, results: &[RunResult], out: &mut String) {
    let _ = writeln!(out, "\n## Loss-free matrix: {}\n", d.name());
    let mut t = Table::new(&[
        "C",
        "B",
        "pass",
        "lock max s",
        "TH-7 settle",
        "TH-7 peak",
        "TH-7 rms",
        "TH-8 ppm/s",
        "TH-10 fill ms",
        "TH-10 e_f ms",
        "TH-11 min ms",
        "occ max",
        "UR/OR",
        "rebuf/reacq",
    ]);
    for &c in &BLOCKS {
        for &b in &BLOCKS {
            let rs: Vec<&RunResult> = results
                .iter()
                .filter(|r| r.capture == c && r.render == b)
                .collect();
            if rs.is_empty() {
                continue;
            }
            let max = |g: &dyn Fn(&RunResult) -> f64| {
                rs.iter().map(|r| g(r)).fold(f64::NEG_INFINITY, f64::max)
            };
            let min = |g: &dyn Fn(&RunResult) -> f64| {
                rs.iter().map(|r| g(r)).fold(f64::INFINITY, f64::min)
            };
            let pass = rs.iter().filter(|r| r.passed()).count();
            let ur: u32 = rs.iter().map(|r| r.stats.underruns_warm).sum();
            let or: u32 = rs.iter().map(|r| r.stats.overruns_warm).sum();
            let rb: u32 = rs.iter().map(|r| r.stats.rebuffers).sum();
            let rq: u64 = rs.iter().map(|r| r.stats.reacquires).sum();
            t.row(vec![
                c.to_string(),
                b.to_string(),
                format!("{pass}/{}", rs.len()),
                f(max(&|r| r.stats.lock_s.unwrap_or(f64::INFINITY)), 2),
                f(max(&|r| r.stats.th7_settle_peak), 2),
                f(max(&|r| r.stats.th7_peak), 2),
                f(max(&|r| r.stats.th7_rms), 2),
                f(max(&|r| r.stats.th8_max), 2),
                f(max(&|r| r.stats.th10_fill), 4),
                f(max(&|r| r.stats.th10_ef), 4),
                f(min(&|r| r.stats.th11_min_ms), 3),
                f(max(&|r| r.stats.max_occupancy as f64), 0),
                format!("{ur}/{or}"),
                format!("{rb}/{rq}"),
            ]);
        }
    }
    t.render(out);
}

/// Worst values over a whole matrix run set.
pub fn matrix_worst(all: &[(Drift, Vec<RunResult>)], out: &mut String) {
    let _ = writeln!(out, "\n## Matrix worst cases\n");
    let mut t = Table::new(&[
        "scenario",
        "lock s",
        "TH-7 settle",
        "TH-7 peak",
        "TH-7 rms",
        "TH-10 fill ms",
        "TH-10 e_f ms",
    ]);
    for (d, rs) in all {
        let max =
            |g: &dyn Fn(&RunResult) -> f64| rs.iter().map(g).fold(f64::NEG_INFINITY, f64::max);
        t.row(vec![
            d.name().into(),
            f(max(&|r| r.stats.lock_s.unwrap_or(f64::INFINITY)), 2),
            f(max(&|r| r.stats.th7_settle_peak), 2),
            f(max(&|r| r.stats.th7_peak), 2),
            f(max(&|r| r.stats.th7_rms), 2),
            f(max(&|r| r.stats.th10_fill), 4),
            f(max(&|r| r.stats.th10_ef), 4),
        ]);
    }
    t.render(out);
}

fn check_row(r: &RunResult, c: &Check) -> Vec<String> {
    vec![
        r.label.clone(),
        r.capture.to_string(),
        r.render.to_string(),
        r.seed.to_string(),
        format!("{}{}", c.th, if c.provisional { " (prov.)" } else { "" }),
        f(c.measured, 4),
        format!("{}{}", if c.upper { "<= " } else { ">= " }, f(c.limit, 4)),
    ]
}

/// The largest `|e_f|` after the first lock (blocks with a loop update),
/// per scenario label in the order of first appearance, with the run that
/// holds it (story 709261).
pub fn ef_after_lock(results: &[&RunResult], out: &mut String) {
    let _ = writeln!(out, "\n## Largest |e_f| after the first lock\n");
    let mut labels: Vec<&str> = Vec::new();
    for r in results {
        if !labels.contains(&r.label.as_str()) {
            labels.push(&r.label);
        }
    }
    let mut t = Table::new(&["scenario", "runs", "max |e_f| ms", "C", "B", "seed"]);
    for l in labels {
        let rs: Vec<&&RunResult> = results.iter().filter(|r| r.label == l).collect();
        let worst = rs
            .iter()
            .filter_map(|r| r.stats.ef_lock_max.map(|e| (e, r)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let mut row = vec![l.to_string(), rs.len().to_string()];
        match worst {
            Some((e, r)) => row.extend([
                f(e, 4),
                r.capture.to_string(),
                r.render.to_string(),
                r.seed.to_string(),
            ]),
            None => row.extend(["none".into(), "-".into(), "-".into(), "-".into()]),
        }
        t.row(row);
    }
    t.render(out);
}

/// Pre-lock Concealing entries (story dcf2fb, R1): per scenario label in
/// the order of first appearance, the runs, the runs with an entry, the
/// entries, those whose deficit (`target − fill_last`, see
/// `Stats::prelock_deficits_ms`) is at least 5 ms, the largest deficit
/// with its run, and the largest time with `δ` at the acquisition clamp;
/// then every run with an entry and its deficits in time order.
pub fn prelock_entries(results: &[&RunResult], out: &mut String) {
    const BOUND_MS: f64 = 5.0;
    const LISTED: usize = 8;
    let _ = writeln!(
        out,
        "
## Pre-lock Concealing entries
"
    );
    let mut labels: Vec<&str> = Vec::new();
    for r in results {
        if !labels.contains(&r.label.as_str()) {
            labels.push(&r.label);
        }
    }
    let mut t = Table::new(&[
        "scenario",
        "runs",
        "runs with entries",
        "entries",
        "entries >= 5 ms",
        "max deficit ms",
        "C",
        "B",
        "seed",
        "max at acq clamp s",
    ]);
    for l in labels {
        let rs: Vec<&&RunResult> = results.iter().filter(|r| r.label == l).collect();
        let entries: usize = rs.iter().map(|r| r.stats.prelock_deficits_ms.len()).sum();
        let over = rs
            .iter()
            .flat_map(|r| r.stats.prelock_deficits_ms.iter())
            .filter(|d| **d >= BOUND_MS)
            .count();
        let worst = rs
            .iter()
            .flat_map(|r| {
                r.stats
                    .prelock_deficits_ms
                    .iter()
                    .filter(|d| !d.is_nan())
                    .map(move |d| (*d, r))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let clamp = rs.iter().map(|r| r.stats.acq_clamp_s).fold(0.0, f64::max);
        let mut row = vec![
            l.to_string(),
            rs.len().to_string(),
            rs.iter()
                .filter(|r| !r.stats.prelock_deficits_ms.is_empty())
                .count()
                .to_string(),
            entries.to_string(),
            over.to_string(),
        ];
        match worst {
            Some((d, r)) => row.extend([
                f(d, 3),
                r.capture.to_string(),
                r.render.to_string(),
                r.seed.to_string(),
            ]),
            None => row.extend(["none".into(), "-".into(), "-".into(), "-".into()]),
        }
        row.push(f(clamp, 2));
        t.row(row);
    }
    t.render(out);
    let with: Vec<&&RunResult> = results
        .iter()
        .filter(|r| !r.stats.prelock_deficits_ms.is_empty())
        .collect();
    if with.is_empty() {
        return;
    }
    let _ = writeln!(out);
    let mut t = Table::new(&["scenario", "C", "B", "seed", "entries", "deficits ms"]);
    for r in with {
        let ds = &r.stats.prelock_deficits_ms;
        let mut list: Vec<String> = ds.iter().take(LISTED).map(|d| f(*d, 2)).collect();
        if ds.len() > LISTED {
            list.push("...".into());
        }
        t.row(vec![
            r.label.clone(),
            r.capture.to_string(),
            r.render.to_string(),
            r.seed.to_string(),
            ds.len().to_string(),
            list.join(" "),
        ]);
    }
    t.render(out);
}

/// Pre-lock backlog bound (story d0e2a9, R2): per scenario label in the
/// order of first appearance, the runs; the runs in which the pre-lock PI
/// error `e` stayed above `FILL_BOUND_MS` for `FILL_BOUND_HOLD_S` of loop
/// updates (the ring not checked), with the largest `e` and ring excess in
/// those blocks; the runs whose backlog-bound hold (`e` and the ring)
/// reached the hold, and its largest value; the re-buffers that rule
/// applied; and the largest pre-lock fall of the target in one block. Then
/// the runs with such a stretch (at most 10 per scenario).
pub fn prelock_backlog(results: &[&RunResult], out: &mut String) {
    use lanmixer_dsp::clock::FILL_BOUND_HOLD_S;
    const LISTED: usize = 10;
    let held = |r: &RunResult| r.stats.prelock_e_held_ms.is_some();
    let rule = |r: &RunResult| r.stats.prelock_hold_max_s >= FILL_BOUND_HOLD_S - 1e-9;
    let _ = writeln!(
        out,
        "
## Pre-lock backlog bound (d0e2a9)
"
    );
    let mut labels: Vec<&str> = Vec::new();
    for r in results {
        if !labels.contains(&r.label.as_str()) {
            labels.push(&r.label);
        }
    }
    let opt_max = |v: Vec<Option<f64>>| {
        v.into_iter()
            .flatten()
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
            .map_or("-".to_string(), |x| f(x, 3))
    };
    let mut t = Table::new(&[
        "scenario",
        "runs",
        "e>10ms held 0.5s",
        "max e held ms",
        "max ring held ms",
        "rule hold 0.5s",
        "max rule hold s",
        "backlog rebuf",
        "max target fall ms",
    ]);
    for l in &labels {
        let rs: Vec<&&RunResult> = results.iter().filter(|r| r.label == *l).collect();
        t.row(vec![
            (*l).to_string(),
            rs.len().to_string(),
            rs.iter().filter(|r| held(r)).count().to_string(),
            opt_max(rs.iter().map(|r| r.stats.prelock_e_held_ms).collect()),
            opt_max(rs.iter().map(|r| r.stats.prelock_ring_held_ms).collect()),
            rs.iter().filter(|r| rule(r)).count().to_string(),
            f(
                rs.iter()
                    .map(|r| r.stats.prelock_hold_max_s)
                    .fold(0.0, f64::max),
                2,
            ),
            rs.iter()
                .map(|r| r.stats.prelock_backlog_rebuffers)
                .sum::<u32>()
                .to_string(),
            f(
                rs.iter()
                    .map(|r| r.stats.prelock_target_fall_ms)
                    .fold(0.0, f64::max),
                3,
            ),
        ]);
    }
    t.render(out);
    let mut t = Table::new(&[
        "scenario",
        "C",
        "B",
        "seed",
        "e run s",
        "max e held ms",
        "max ring held ms",
        "rule hold s",
        "backlog rebuf",
    ]);
    let mut any = false;
    for l in &labels {
        for r in results
            .iter()
            .filter(|r| r.label == *l && (held(r) || rule(r)))
            .take(LISTED)
        {
            any = true;
            let s = &r.stats;
            t.row(vec![
                r.label.clone(),
                r.capture.to_string(),
                r.render.to_string(),
                r.seed.to_string(),
                f(s.prelock_e_run_s, 2),
                s.prelock_e_held_ms.map_or("-".into(), |x| f(x, 3)),
                s.prelock_ring_held_ms.map_or("-".into(), |x| f(x, 3)),
                f(s.prelock_hold_max_s, 2),
                s.prelock_backlog_rebuffers.to_string(),
            ]);
        }
    }
    if any {
        let _ = writeln!(out);
        t.render(out);
    }
}

/// Every failing check, then the five thinnest passing margins, then the
/// largest `|e_f|` after the first lock ([`ef_after_lock`]), the pre-lock
/// Concealing entries ([`prelock_entries`]) and the pre-lock backlog bound
/// ([`prelock_backlog`]).
pub fn failures_and_margins(results: &[&RunResult], out: &mut String) {
    let _ = writeln!(out, "\n## Failures\n");
    let mut t = Table::new(&["scenario", "C", "B", "seed", "TH", "measured", "limit"]);
    let mut any = false;
    for r in results {
        for c in r.failures() {
            any = true;
            t.row(check_row(r, c));
        }
        if r.th10_disagree {
            any = true;
            t.row(vec![
                r.label.clone(),
                r.capture.to_string(),
                r.render.to_string(),
                r.seed.to_string(),
                "TH-10 measures disagree".into(),
                "-".into(),
                "-".into(),
            ]);
        }
    }
    if any {
        t.render(out);
    } else {
        let _ = writeln!(out, "none");
    }
    let _ = writeln!(out, "\n## Five thinnest passing margins\n");
    let mut m: Vec<(f64, &RunResult, &Check)> = results
        .iter()
        .flat_map(|r| {
            r.checks
                .iter()
                .filter(|c| c.pass())
                .filter_map(move |c| c.margin().map(|x| (x, *r, c)))
        })
        .collect();
    m.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut t = Table::new(&[
        "scenario", "C", "B", "seed", "TH", "measured", "limit", "margin",
    ]);
    for (x, r, c) in m.iter().take(5) {
        let mut row = check_row(r, c);
        row.push(format!("{:.1} %", x * 100.0));
        t.row(row);
    }
    t.render(out);
    ef_after_lock(results, out);
    prelock_entries(results, out);
    prelock_backlog(results, out);
}

/// One event run kind: a row per seed with its report values.
pub fn event_table(title: &str, results: &[RunResult], out: &mut String) {
    let _ = writeln!(out, "\n## {title}\n");
    let Some(first) = results.first() else {
        let _ = writeln!(out, "no runs");
        return;
    };
    let mut head: Vec<&str> = vec!["seed", "pass"];
    head.extend(first.info.iter().map(|(k, _)| *k));
    let mut t = Table::new(&head);
    for r in results {
        let mut row = vec![
            r.seed.to_string(),
            if r.passed() { "pass" } else { "FAIL" }.to_string(),
        ];
        row.extend(r.info.iter().map(|(_, v)| v.clone()));
        t.row(row);
    }
    t.render(out);
}

fn info_num(r: &RunResult, key: &str) -> f64 {
    r.info
        .iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

/// Long-outage probe summary over seeds: worst values per case.
pub fn outage_summary(all: &[(EventRun, Vec<RunResult>)], out: &mut String) {
    let _ = writeln!(out, "\n## Long-outage probe summary (worst over seeds)\n");
    let mut t = Table::new(&[
        "case",
        "seeds",
        "actions",
        "max |dr| ppm",
        "dt s",
        "peak |delta-d| ppm",
        "TH-15 rec. worst s",
        "TH-15 not settled",
        "max |delta|/clamp",
        "reacq",
    ]);
    for (e, rs) in all {
        let mut actions: Vec<String> = rs
            .iter()
            .filter_map(|r| {
                r.info
                    .iter()
                    .find(|(k, _)| *k == "action")
                    .map(|(_, v)| v.clone())
            })
            .map(|a| {
                if a.starts_with("Shift") {
                    "Shift".to_string()
                } else {
                    a
                }
            })
            .collect();
        actions.sort();
        actions.dedup();
        let dr = rs
            .iter()
            .map(|r| {
                (
                    info_num(r, "max |dr| step (ppm)"),
                    info_num(r, "its dt (s)"),
                )
            })
            .filter(|(x, _)| x.is_finite())
            .max_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        let peak = rs
            .iter()
            .map(|r| info_num(r, "peak delta-d after (ppm)").abs())
            .fold(0.0, f64::max);
        let recs: Vec<f64> = rs
            .iter()
            .map(|r| info_num(r, "TH-15 recovery (s)"))
            .collect();
        let worst = recs
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(0.0, f64::max);
        let unsettled = recs.iter().filter(|x| !x.is_finite()).count();
        let clamp = rs
            .iter()
            .map(|r| info_num(r, "max |delta| after / clamp"))
            .fold(0.0, f64::max);
        let rq: u64 = rs.iter().map(|r| r.stats.reacquires).sum();
        t.row(vec![
            e.name(),
            rs.len().to_string(),
            actions.join(","),
            dr.map_or_else(|| "none".into(), |d| f(d.0, 1)),
            dr.map_or_else(|| "none".into(), |d| f(d.1, 3)),
            f(peak, 1),
            f(worst, 2),
            unsettled.to_string(),
            f(clamp, 3),
            rq.to_string(),
        ]);
    }
    t.render(out);
}

/// Render-stall summary (a00397): worst values over seeds, per case.
pub fn render_stall_summary(all: &[(Case, Vec<RunResult>)], out: &mut String) {
    let _ = writeln!(
        out,
        "
## Render-stall summary (worst over seeds)
"
    );
    let mut t = Table::new(&[
        "case",
        "pass",
        "point again s",
        "max |Yhat-Y| ms",
        "e_f back s",
        "max |e_f| +5 s ms",
        "max |delta| ppm",
        "at clamp s",
        "|delta-d| +15 s ppm",
        "late conceal",
        "true fill err end ms",
    ]);
    for (c, rs) in all {
        let worst = |key: &str, abs: bool| {
            rs.iter()
                .map(|r| {
                    let v = info_num(r, key);
                    if abs { v.abs() } else { v }
                })
                .fold(f64::NEG_INFINITY, |m, v| {
                    if v.is_nan() || m.is_nan() {
                        f64::NAN
                    } else {
                        m.max(v)
                    }
                })
        };
        let pass = rs.iter().filter(|r| r.passed()).count();
        t.row(vec![
            c.name(),
            format!("{pass}/{}", rs.len()),
            f(worst("point again after end (s)", false), 3),
            f(worst("max |Yhat-Y| (ms)", false), 4),
            f(worst("e_f back within 0.5 ms (s)", false), 2),
            f(worst("max |e_f| from +5 s (ms)", false), 4),
            f(worst("max |delta| after (ppm)", false), 1),
            f(worst("at clamp (s)", false), 2),
            f(worst("|delta-d| from +15 s (ppm)", false), 2),
            f(worst("late Concealing", false), 0),
            f(worst("true fill err at end (ms)", true), 3),
        ]);
    }
    t.render(out);
}

/// Irregular render-stall summary (9d75c4): per case, the range of "point
/// again after the true end" and the worst values over seeds.
pub fn render_stall_irregular_summary(all: &[(Case, Vec<RunResult>)], out: &mut String) {
    let _ = writeln!(
        out,
        "
## Irregular render-stall summary (from the true end; worst over seeds)
"
    );
    let mut t = Table::new(&[
        "case",
        "pass",
        "point again s (min..max)",
        "max |Yhat-Y| ms",
        "|Yhat-Y| +1 s ms",
        "e_f back s",
        "max |e_f| +5 s ms",
        "at clamp s",
        "late conceal",
        "UR",
    ]);
    for (c, rs) in all {
        let worst = |key: &str, abs: bool| {
            rs.iter()
                .map(|r| info_num(r, key))
                .map(|v| if abs { v.abs() } else { v })
                .fold(f64::NEG_INFINITY, |m, v| {
                    if v.is_nan() || m.is_nan() {
                        f64::NAN
                    } else {
                        m.max(v)
                    }
                })
        };
        let again_min = rs
            .iter()
            .map(|r| info_num(r, "point again after end (s)"))
            .fold(f64::INFINITY, f64::min);
        let ur = rs.iter().map(|r| r.stats.underruns).max().unwrap_or(0);
        let pass = rs.iter().filter(|r| r.passed()).count();
        t.row(vec![
            c.name(),
            format!("{pass}/{}", rs.len()),
            format!(
                "{}..{}",
                f(again_min, 3),
                f(worst("point again after end (s)", false), 3)
            ),
            f(worst("max |Yhat-Y| (ms)", false), 4),
            f(worst("Yhat-Y +1 s (ms)", true), 4),
            f(worst("e_f back within 0.5 ms (s)", false), 2),
            f(worst("max |e_f| from +5 s (ms)", false), 4),
            f(worst("at clamp (s)", false), 2),
            f(worst("late Concealing", false), 0),
            ur.to_string(),
        ]);
    }
    t.render(out);
}
