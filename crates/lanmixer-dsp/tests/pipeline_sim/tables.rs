//! Fixed-width report tables for the pipeline runs, in `clock_sim`'s
//! format (its `Table`): fixed decimals and a deterministic row order.

use std::fmt::Write as _;

use crate::checks::{ControlResult, ImpairResult, ToneResult};
use crate::harness::Impair;
use crate::report::{Table, f};
use crate::scenarios::{Drift, RunResult};

/// Results grouped by `(capture, render)` in first-seen order.
fn by_cell<T>(rs: &[T], cell: impl Fn(&T) -> &RunResult) -> Vec<((u32, u32), Vec<&T>)> {
    let mut out: Vec<((u32, u32), Vec<&T>)> = Vec::new();
    for r in rs {
        let k = (cell(r).capture, cell(r).render);
        match out.iter_mut().find(|(c, _)| *c == k) {
            Some((_, v)) => v.push(r),
            None => out.push((k, vec![r])),
        }
    }
    out
}

fn max_of<T>(v: &[&T], g: impl Fn(&T) -> f64) -> f64 {
    v.iter().map(|x| g(x)).fold(f64::NEG_INFINITY, f64::max)
}

/// The loss-free control against `clock_sim`, per cell.
pub fn control_table(all: &[(Drift, Vec<ControlResult>)], out: &mut String) {
    let _ = writeln!(out, "\n## Loss-free control: pipeline vs clock_sim\n");
    let mut t = Table::new(&[
        "scenario",
        "C",
        "B",
        "pass",
        "timing = clock_sim",
        "max |d delta| ppm",
        "level step",
    ]);
    for (d, rs) in all {
        for ((c, b), v) in by_cell(rs, |r| &r.run) {
            let pass = v.iter().filter(|r| r.run.passed()).count();
            let eq = v.iter().filter(|r| r.timing_equal).count();
            t.row(vec![
                d.name().into(),
                c.to_string(),
                b.to_string(),
                format!("{pass}/{}", v.len()),
                format!("{eq}/{}", v.len()),
                f(max_of(&v, |r| r.d_delta_ppm), 4),
                f(max_of(&v, |r| f64::from(r.level_step)), 0),
            ]);
        }
    }
    t.render(out);
}

/// One impairment kind, per scenario and cell (worst over seeds).
pub fn impair_table(kind: Impair, all: &[(Drift, Vec<ImpairResult>)], out: &mut String) {
    let _ = writeln!(out, "\n## {}\n", kind.name());
    let loss = kind != Impair::Inject;
    let mut head = vec![
        "scenario",
        "C",
        "B",
        "pass",
        "TH-9 max",
        "|out|/ceil",
        "level step",
    ];
    if loss {
        head.extend([
            "TH-14 step-DC/F",
            "bound-DC/F",
            "straddled",
            "gap peak",
            "zeroed peak/DC",
            "zeroed/(DC lvl/F)",
            "align/limit ppm",
            "align frames min",
            "str. peak",
            "losses",
            "UR min-max",
            "UR warm-up",
            "unattr. warm-up/after",
            "attr. delay/bound ms",
            "TH-15 rec. s",
            "TH-15 |delta|/clamp",
            "lost ok",
            "rebuf/reacq",
        ]);
    } else {
        head.extend([
            "injected",
            "GR pub. min dB",
            "UR warm-up/after",
            "rebuf/reacq",
            "faults",
        ]);
    }
    let mut t = Table::new(&head);
    for (d, rs) in all {
        for ((c, b), v) in by_cell(rs, |r| &r.run) {
            let pass = v.iter().filter(|r| r.run.passed()).count();
            let mut row = vec![
                d.name().to_string(),
                c.to_string(),
                b.to_string(),
                format!("{pass}/{}", v.len()),
                f(max_of(&v, |r| r.m.th9_ratio), 3),
                f(max_of(&v, |r| r.m.peak_over_ceiling), 4),
                f(max_of(&v, |r| f64::from(r.m.level_step)), 0),
            ];
            if loss {
                let ur_min = v.iter().map(|r| r.m.underruns).min().unwrap_or(0);
                let ur_max = v.iter().map(|r| r.m.underruns).max().unwrap_or(0);
                let losses_min = v.iter().map(|r| r.m.losses).min().unwrap_or(0);
                let losses_max = v.iter().map(|r| r.m.losses).max().unwrap_or(0);
                let unattr: u64 = v.iter().map(|r| r.m.unattributed).sum();
                let unattr_wu: u64 = v.iter().map(|r| r.m.unattributed_warm_up).sum();
                let ur_wu: u64 = v.iter().map(|r| r.m.underruns_warm_up).sum();
                let worst_attr = v
                    .iter()
                    .max_by(|a, b| a.m.attr_delay_ms.total_cmp(&b.m.attr_delay_ms));
                let not_settled = v.iter().filter(|r| r.m.th15_rec_s.is_none()).count();
                let rec = v
                    .iter()
                    .filter_map(|r| r.m.th15_rec_s)
                    .fold(f64::NEG_INFINITY, f64::max);
                let lost_ok = v
                    .iter()
                    .filter(|r| {
                        r.m.timeline_reset == 0 && r.m.lost_counter == r.m.losses && r.m.gap_fill_ok
                    })
                    .count();
                let rb: u64 = v.iter().map(|r| r.m.rebuffers).sum();
                let rq: u64 = v.iter().map(|r| r.m.reacquires).sum();
                row.extend([
                    format!("{:.2e}", max_of(&v, |r| r.m.th14_step - r.m.th14_ramp)),
                    format!("{:.2e}", max_of(&v, |r| r.m.th14_bound - r.m.th14_ramp)),
                    f(max_of(&v, |r| r.m.straddled as f64), 0),
                    format!("{:.1e}", max_of(&v, |r| r.m.gap_peak)),
                    f(
                        max_of(&v, |r| r.m.zero_peak / f64::from(crate::checks::DC)),
                        4,
                    ),
                    f(max_of(&v, |r| r.m.zero_ratio), 4),
                    format!(
                        "{}/{}",
                        f(max_of(&v, |r| r.m.align_ppm), 4),
                        f(max_of(&v, |r| r.m.align_limit_ppm), 4)
                    ),
                    v.iter()
                        .map(|r| r.m.align_frames)
                        .min()
                        .unwrap_or(0)
                        .to_string(),
                    f(max_of(&v, |r| r.m.straddled_peak), 4),
                    format!("{losses_min}-{losses_max}"),
                    format!("{ur_min}-{ur_max}"),
                    ur_wu.to_string(),
                    format!("{unattr_wu}/{unattr}"),
                    worst_attr.map_or_else(
                        || "-".into(),
                        |r| format!("{}/{}", f(r.m.attr_delay_ms, 2), f(r.m.attr_bound_ms, 2)),
                    ),
                    if not_settled > 0 {
                        format!("{} ({not_settled} unsettled)", f(rec, 2))
                    } else {
                        f(rec, 2)
                    },
                    f(max_of(&v, |r| r.m.th15_clamp), 3),
                    format!("{lost_ok}/{}", v.len()),
                    format!("{rb}/{rq}"),
                ]);
            } else {
                let inj_min = v.iter().map(|r| r.m.injected).min().unwrap_or(0);
                let gr_min = v
                    .iter()
                    .map(|r| f64::from(r.m.gr_published))
                    .fold(f64::INFINITY, f64::min);
                let ur: u64 = v.iter().map(|r| r.m.underruns).sum();
                let ur_wu: u64 = v.iter().map(|r| r.m.underruns_warm_up).sum();
                let rb: u64 = v.iter().map(|r| r.m.rebuffers).sum();
                let rq: u64 = v.iter().map(|r| r.m.reacquires).sum();
                let faults: u64 = v.iter().map(|r| r.m.render_faults).sum();
                row.extend([
                    format!(">= {inj_min}"),
                    f(gr_min, 2),
                    format!("{ur_wu}/{}", ur - ur_wu),
                    format!("{rb}/{rq}"),
                    faults.to_string(),
                ]);
            }
            t.row(row);
        }
    }
    t.render(out);
}

/// The loop-driven TH-1/TH-2 runs, a row per run.
pub fn tone_table(rs: &[ToneResult], out: &mut String) {
    let _ = writeln!(
        out,
        "\n## Loop-driven TH-1 (997 Hz) / TH-2 (19 kHz), -1 dBFS, strip -6 dB, 480/480\n"
    );
    let mut t = Table::new(&[
        "scenario",
        "seed",
        "pass",
        "TH-1 THD+N dB",
        "TH-1 close-in dBc",
        "TH-2 THD+N dB",
        "TH-2 close-in dBc",
        "window after lock s",
        "GR dB",
        "delta p-p ppm",
        "rho = clock_sim",
        "level step",
    ]);
    for r in rs {
        t.row(vec![
            r.run.label.clone(),
            r.run.seed.to_string(),
            if r.run.passed() { "pass" } else { "FAIL" }.into(),
            f(r.thd1, 2),
            f(r.ci1, 2),
            f(r.thd2, 2),
            f(r.ci2, 2),
            f(r.after_lock_s, 2),
            f(f64::from(r.gr_window), 2),
            f(r.delta_pp_ppm, 3),
            if r.rho_equal { "yes" } else { "NO" }.into(),
            r.level_step.to_string(),
        ]);
    }
    t.render(out);
}
