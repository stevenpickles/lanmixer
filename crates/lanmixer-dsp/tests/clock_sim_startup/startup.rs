//! Start-up probes (story 139eac): the loss-free matrix over many seeds
//! and render start offsets, with the start-up quantities the matrix
//! tables do not show (Concealing entries before the warm-up ends, the
//! first arrival-DLL loop step, the peak DLL rate offsets).
//!
//! Manual only (`#[ignore]` tests in `main.rs` of this target); nothing
//! here runs in CI.

use std::fmt::Write as _;

use lanmixer_dsp::plc::Cause;

use crate::report::{Table, f};
use crate::scenarios::{BLOCKS, Drift, RunResult, check_matrix, matrix_config, run_all};
use crate::sim::{self, DllStep};

/// One loss-free run with its start-up details.
pub struct Row {
    pub d: Drift,
    pub offset_s: f64,
    pub run: RunResult,
    /// First Primed block, s.
    pub primed_s: Option<f64>,
    /// First and last Concealing entry, s.
    pub ur_first_s: Option<f64>,
    pub ur_last_s: Option<f64>,
    /// The first arrival-DLL loop step.
    pub first_step: Option<DllStep>,
    pub arr_rate_peak_ppm: f64,
    pub ren_rate_peak_ppm: f64,
    /// Last time each DLL's rate was at its bound, s.
    pub arr_at_bound_s: Option<f64>,
    pub ren_at_bound_s: Option<f64>,
}

pub fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

/// One matrix cell at render start offset `offset_s`.
pub fn probe(d: Drift, c: u32, b: u32, seed: u64, offset_s: f64) -> Row {
    probe_with(d, c, b, seed, offset_s, |_| ()).0
}

/// [`probe`], plus `g` of the run's trace (story 1b66e7).
pub fn probe_with<T>(
    d: Drift,
    c: u32,
    b: u32,
    seed: u64,
    offset_s: f64,
    g: impl FnOnce(&sim::Trace) -> T,
) -> (Row, T) {
    let mut cfg = matrix_config(d, c, b, seed);
    cfg.render_start_s = offset_s;
    let tr = sim::run(&cfg);
    let extra = g(&tr);
    let run = check_matrix(d, &tr);
    let primed_s = tr
        .blocks
        .iter()
        .find(|x| x.cause == Some(Cause::Primed))
        .map(|x| secs(x.t_ns));
    let mut ur = tr
        .blocks
        .iter()
        .filter(|x| x.underrun)
        .map(|x| secs(x.t_ns));
    let ur_first_s = ur.next();
    let ur_last_s = ur.next_back().or(ur_first_s);
    let row = Row {
        d,
        offset_s,
        run,
        primed_s,
        ur_first_s,
        ur_last_s,
        // steps[0] is the seed (n goes from 0 to 1).
        first_step: tr.steps.get(1).copied(),
        arr_rate_peak_ppm: tr.arr_rate_peak_ppm,
        ren_rate_peak_ppm: tr.ren_rate_peak_ppm,
        arr_at_bound_s: tr.arr_at_bound_ns.map(secs),
        ren_at_bound_s: tr.ren_at_bound_ns.map(secs),
    };
    (row, extra)
}

/// Every (scenario, capture, render, seed, offset), in that order, run in
/// parallel.
pub fn sweep(drifts: &[Drift], seeds: &[u64], offsets: &[f64]) -> Vec<Row> {
    let mut jobs = Vec::new();
    for &o in offsets {
        for &d in drifts {
            for &c in &BLOCKS {
                for &b in &BLOCKS {
                    for &s in seeds {
                        jobs.push((d, c, b, s, o));
                    }
                }
            }
        }
    }
    run_all(&jobs, true, |&(d, c, b, s, o)| probe(d, c, b, s, o))
}

pub fn cell(r: &Row) -> String {
    format!(
        "{} C{} B{} seed {} off {:.2}",
        r.d.name(),
        r.run.capture,
        r.run.render,
        r.run.seed,
        r.offset_s
    )
}

/// The run maximising `g`, with its value.
fn worst(rows: &[Row], g: impl Fn(&Row) -> f64) -> (f64, Option<&Row>) {
    let mut best: (f64, Option<&Row>) = (f64::NEG_INFINITY, None);
    for r in rows {
        let v = g(r);
        if v > best.0 {
            best = (v, Some(r));
        }
    }
    best
}

/// Totals, worst cases, a per (offset, capture) table of runs with
/// Concealing entries, and the first `list` runs with entries.
pub fn summary(title: &str, rows: &[Row], list: usize, out: &mut String) {
    let _ = writeln!(out, "\n## {title}\n");
    let n = rows.len();
    let ur_runs: Vec<&Row> = rows.iter().filter(|r| r.run.stats.underruns > 0).collect();
    let entries: u64 = rows.iter().map(|r| u64::from(r.run.stats.underruns)).sum();
    let warm: u64 = rows
        .iter()
        .map(|r| u64::from(r.run.stats.underruns_warm))
        .sum();
    let failing = rows.iter().filter(|r| !r.run.passed()).count();
    let rebuf: u32 = rows.iter().map(|r| r.run.stats.rebuffers).sum();
    let reacq: u64 = rows.iter().map(|r| r.run.stats.reacquires).sum();
    let _ = writeln!(
        out,
        "runs {n}; with Concealing entries {}; entries {entries} ({warm} after 10 s); \
         failing runs {failing}; rebuffers {rebuf}; reacquires {reacq}",
        ur_runs.len()
    );
    let mut t = Table::new(&["quantity", "worst", "run"]);
    let mut line = |name: &str, v: f64, p: usize, r: Option<&Row>| {
        t.row(vec![
            name.into(),
            f(v, p),
            r.map_or_else(|| "-".into(), cell),
        ]);
    };
    let (v, r) = worst(rows, |r| -r.run.stats.th11_min_ms);
    line("TH-11 min margin (ms)", -v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.lock_s.unwrap_or(f64::INFINITY));
    line("TH-6 lock (s)", v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.th7_peak);
    line("TH-7 steady peak (ppm)", v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.th7_rms);
    line("TH-7 rms (ppm)", v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.th7_settle_peak);
    line("TH-7 settle peak (ppm)", v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.th8_max);
    line("TH-8 slew (ppm/s)", v, 3, r);
    let (v, r) = worst(rows, |r| r.run.stats.th10_fill.max(r.run.stats.th10_ef));
    line("TH-10 (ms)", v, 4, r);
    let (v, r) = worst(rows, |r| r.arr_rate_peak_ppm);
    line("arrival |r/fs_in - 1| (ppm)", v, 1, r);
    let (v, r) = worst(rows, |r| r.ren_rate_peak_ppm);
    line("render |r/fs_out - 1| (ppm)", v, 1, r);
    let (v, r) = worst(rows, |r| r.first_step.map_or(0.0, |s| s.dr_ppm.abs()));
    line("first arrival step |dr| (ppm)", v, 1, r);
    let (v, r) = worst(rows, |r| r.arr_at_bound_s.unwrap_or(0.0));
    line("arrival rate last at bound (s)", v, 3, r);
    let (v, r) = worst(rows, |r| r.ren_at_bound_s.unwrap_or(0.0));
    line("render rate last at bound (s)", v, 3, r);
    t.render(out);

    let mut offsets: Vec<f64> = rows.iter().map(|r| r.offset_s).collect();
    offsets.dedup();
    offsets.sort_by(f64::total_cmp);
    offsets.dedup();
    let _ = writeln!(
        out,
        "\nRuns with Concealing entries (any time) by capture block:\n"
    );
    let mut head = vec!["offset s".to_string()];
    head.extend(BLOCKS.iter().map(|c| format!("C{c}")));
    head.push("all".into());
    let refs: Vec<&str> = head.iter().map(String::as_str).collect();
    let mut t = Table::new(&refs);
    for &o in &offsets {
        let mut row = vec![f(o, 2)];
        let mut all = (0usize, 0usize);
        for &c in &BLOCKS {
            let sel: Vec<&Row> = rows
                .iter()
                .filter(|r| r.offset_s == o && r.run.capture == c)
                .collect();
            let bad = sel.iter().filter(|r| r.run.stats.underruns > 0).count();
            all.0 += bad;
            all.1 += sel.len();
            row.push(format!("{bad}/{}", sel.len()));
        }
        row.push(format!("{}/{}", all.0, all.1));
        t.row(row);
    }
    t.render(out);

    if !ur_runs.is_empty() {
        let _ = writeln!(out, "\nRuns with Concealing entries (first {list}):\n");
        let mut t = Table::new(&[
            "run",
            "entries",
            "first s",
            "last s",
            "primed s",
            "1st step dt ms",
            "1st step dr ppm",
            "arr peak ppm",
            "TH-11 min ms",
        ]);
        for r in ur_runs.iter().take(list) {
            t.row(vec![
                cell(r),
                r.run.stats.underruns.to_string(),
                f(r.ur_first_s.unwrap_or(f64::NAN), 4),
                f(r.ur_last_s.unwrap_or(f64::NAN), 4),
                f(r.primed_s.unwrap_or(f64::NAN), 4),
                f(r.first_step.map_or(f64::NAN, |s| s.dt_s * 1e3), 3),
                f(r.first_step.map_or(f64::NAN, |s| s.dr_ppm), 0),
                f(r.arr_rate_peak_ppm, 0),
                f(r.run.stats.th11_min_ms, 3),
            ]);
        }
        t.render(out);
    }
    let fails: Vec<&Row> = rows.iter().filter(|r| !r.run.passed()).collect();
    if !fails.is_empty() {
        let _ = writeln!(out, "\nFailing checks (first {list} runs):\n");
        for r in fails.iter().take(list) {
            for c in r.run.failures() {
                let _ = writeln!(
                    out,
                    "  {}: {} = {:.4} (limit {:.4})",
                    cell(r),
                    c.th,
                    c.measured,
                    c.limit
                );
            }
        }
    }
}

/// The reference runs of the Gate 1 note, one line each.
pub fn reference(out: &mut String) {
    let _ = writeln!(out, "\n## Reference runs\n");
    let mut t = Table::new(&[
        "run",
        "1st step t s",
        "1st step dt ms",
        "1st step dr ppm",
        "primed s",
        "entries",
        "first UR s",
        "last UR s",
        "TH-11 min ms",
    ]);
    for (d, c, b, s) in [
        (Drift::In44k1, 128, 1024, 99),
        (Drift::In44k1, 128, 1024, 390),
        (Drift::In44k1, 128, 48, 384),
        (Drift::Plus100, 128, 128, 207),
    ] {
        let r = probe(d, c, b, s, sim::RENDER_START_S);
        t.row(vec![
            cell(&r),
            f(r.first_step.map_or(f64::NAN, |x| secs(x.t_ns)), 4),
            f(r.first_step.map_or(f64::NAN, |x| x.dt_s * 1e3), 3),
            f(r.first_step.map_or(f64::NAN, |x| x.dr_ppm), 0),
            f(r.primed_s.unwrap_or(f64::NAN), 4),
            r.run.stats.underruns.to_string(),
            f(r.ur_first_s.unwrap_or(f64::NAN), 4),
            f(r.ur_last_s.unwrap_or(f64::NAN), 4),
            f(r.run.stats.th11_min_ms, 3),
        ]);
    }
    t.render(out);
}
