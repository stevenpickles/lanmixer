//! Closed-loop clock-recovery simulation (story aa635f): the production
//! clock (`clock.rs`), ingest (`ingest.rs`) and PLC (`plc.rs`) in a
//! deterministic closed loop with a modelled ASRC, validating SPEC §5.11
//! (TH-6 to TH-12, TH-15) over the §7 M1 item 5 matrix and the provisional
//! Appendix B.1 rows.
//!
//! * Default run (`cargo test`, debug): seed 1 over the 80 loss-free
//!   cells (one test per scenario), and seeds 1 and 2 of the burst-step,
//!   both pause/resume variants, the dropout and the jump.
//! * Full set (`#[ignore]`, the `clock-sim` CI job):
//!   `cargo test --release --locked -p lanmixer-dsp --test clock_sim --
//!   --ignored --nocapture`: seeds 1 to 20 over everything, plus the
//!   report-only long-outage probe.
//! * Manual start-up sweeps (400 seeds; render start offsets): the
//!   `clock_sim_startup` target (story 139eac), outside this CI job.
//! * Hold runs (story c11f29, `holds.rs`): seed 1 of each run at +21 and
//!   −21 ppm in the default run; seeds 1 to 20 in the full set
//!   (`full_holds`).
//! * Render-stall runs (story a00397, `render_stall.rs`): seed 1 of the
//!   2 s stall with overdue blocks 100 µs apart and (story 709261) seed 1
//!   of the 0.3 s frames-lost stall in the default run; seeds 1 to 20 of
//!   every catch-up and frames-lost case in the full set
//!   (`full_render_stall`), the frames-lost stalls of 0.15 to 1 s asserted
//!   with one fill-bound re-prime, the 2 s one with none.
//! * Irregular render-stall runs (story 9d75c4, `render_stall.rs`): seed 1
//!   of the 2 s stall with overdue blocks 1000 µs apart and one 6 ms pause
//!   in the default run (`render_stall_2s_irregular_catch_up`); seeds 1 to
//!   20 of the fourteen irregular cases in the full set
//!   (`full_render_stall_irregular`), four of them with a pause of
//!   `pause_len` or more (story 87c19f; render 128 at 300 µs with 5 and
//!   50 ms pauses, render 480 at 8000 µs with a 70 ms pause) and two of
//!   those with a second such pause before the first is won back (story
//!   7e8817; render 128 at 300 µs with 50 ms pauses after 200 and 210
//!   overdue blocks, render 480 at 8000 µs with 70 ms pauses after 100 and
//!   120), and two with a pause shorter than `pause_len` in a slow catch-up
//!   (story 3c5627, the drop re-base; render 480 at 8000 µs with a 30 ms
//!   pause after 100 overdue blocks, render 128 at 1500 µs with a 20 ms
//!   pause after 300).
//! * Pre-lock render-stall runs (story 9a7ea3, `prelock_stall.rs`): seed 1
//!   of the 115 ms stall 1.0 s after the first Primed block in the default
//!   run; seeds 1 to 20 of the asserted set (every run judged) and the
//!   printed-only cases in the full set (`full_prelock_render_stall`); the
//!   asserted set includes four Priming cases (story 045908: render start
//!   0.0 s, a stall between two render blocks while the slot is in
//!   Priming). The PR #74 row (stalls after network holds) is asserted
//!   with the bounds of the pre-lock hold case H2 (story dcf2fb). The
//!   frames-lost stalls (story d0e2a9) are re-primed by the pre-lock
//!   backlog bound: seed 1 of 115 ms at 1.0 s in the default run
//!   (`prelock_frames_lost_115ms`); eight cases asserted with bounds (a) to
//!   (g) and 20, 50 and 99 ms printed in the full set.
//! * Every margins report also prints the pre-lock backlog bound's
//!   measures per scenario (story d0e2a9, R2): pre-lock stretches with the
//!   PI error above 10 ms for 0.5 s of loop updates, the ring excess in
//!   them, the rule's own hold and the largest pre-lock target fall.
//! * Pre-lock hold runs (story dcf2fb, `prelock_hold.rs`): network holds
//!   before the first lock on an unseeded session, each run with and
//!   without the pre-lock refill; seed 1 of H2 (three 40 ms holds) in the
//!   default run (`prelock_hold_40ms_x3`); seeds 1 to 20 of H1 to H5 in the
//!   full set (`full_prelock_hold`).
//! * Re-buffer chain runs (story 10ae96, `rebuffer_chain.rs`): 48 kHz
//!   +100 ppm, capture 48, render 480; short render stalls caught up
//!   100 µs apart with network holds (29 cells, every one asserted with
//!   the healthy bounds: no fill-bound re-prime, at most 2 underruns in
//!   the 10 s chain window, `|Ŷ − Y|` ≤ 0.25 ms, the DLL fill within
//!   ±1 ms of the ring relative to its own 10 to 30 s mean), and two
//!   printed-only R2 cases (the 3c5627 limit G2, with and without a 16 ms
//!   hold at 20 s) that measure the underrun chain after a fill-bound
//!   re-prime on a wrong reading. Seed 1 of the 50 ms stall with the hold
//!   at its start in the default run
//!   (`rebuffer_chain_50ms_stall_16ms_hold`); seeds 1 to 20 of all cases
//!   in the full set (`full_rebuffer_chain`).
//! * Render line step runs (story 66ca91, `render_step.rs`): 48 kHz in,
//!   capture 480, the first step at 200 s, 420 s; seed 1 of S1 (render 336,
//!   +100 ppm, one −1 ms step of the render line) in the default run
//!   (`render_step_1ms`); seeds 1 to 20 of S1 to S4, the replays T1 and T2
//!   of 3e2d19's toggling steps and the 20 pulse cases in the full set
//!   (`full_render_step`). Each run asserts no underrun, re-buffer,
//!   re-acquire or overrun, TH-8, TH-9 and TH-11; the one-group cases (all
//!   but the pulses with a gap of 10 s or more) also the steady TH-7 and
//!   TH-10 limits outside the render-line-step window and the in-window
//!   bounds. The full set prints the comparison with the Mesh Card
//!   measurement and asserts its A4 bands for S1, T1 and T2.
//! * Every report ends with the pre-lock Concealing entries per scenario
//!   (story dcf2fb, R1): the deficit `target − fill` that the pre-lock
//!   refill compares with its threshold.
//!
//! Each run's seed is `seed ^ FNV-1a(scenario name)`. Results are printed
//! as fixed-width tables under `--nocapture`.

mod holds;
mod prelock_hold;
mod prelock_stall;
mod rebuffer_chain;
mod render_stall;
mod render_step;
mod report;
mod rng;
mod scenarios;
mod sim;
mod th7_windows;

use scenarios::{BLOCKS, Drift, EventRun, RunResult, check_event, check_matrix, run_all};
use sim::Config;

/// Matrix seeds of the default run.
const DEFAULT_SEEDS: [u64; 1] = [1];
/// Event-run seeds of the default run.
const EVENT_SEEDS: [u64; 2] = [1, 2];
/// Seeds of the full set.
const FULL_SEEDS: std::ops::RangeInclusive<u64> = 1..=20;

fn matrix(d: Drift, seeds: &[u64], parallel: bool) -> Vec<RunResult> {
    let mut cfgs: Vec<Config> = Vec::new();
    for &c in &BLOCKS {
        for &b in &BLOCKS {
            for &s in seeds {
                cfgs.push(scenarios::matrix_config(d, c, b, s));
            }
        }
    }
    run_all(&cfgs, parallel, |cfg| check_matrix(d, &sim::run(cfg)))
}

fn events(e: EventRun, seeds: &[u64], parallel: bool) -> Vec<RunResult> {
    let cfgs: Vec<Config> = seeds
        .iter()
        .map(|&s| scenarios::event_config(e, s))
        .collect();
    run_all(&cfgs, parallel, |cfg| check_event(e, &sim::run(cfg)))
}

fn holds_runs(run: holds::HoldRun, seeds: &[u64], parallel: bool) -> Vec<RunResult> {
    let cells: Vec<(f64, u64)> = holds::DRIFTS
        .iter()
        .flat_map(|&d| seeds.iter().map(move |&s| (d, s)))
        .collect();
    run_all(&cells, parallel, |&(d, s)| holds::run_hold(run, d, s))
}

fn holds_test(run: holds::HoldRun) {
    let rs = holds_runs(run, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    report::event_table(run.name(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

#[test]
fn holds_a_trace() {
    holds_test(holds::HoldRun::ATrace);
}

#[test]
fn holds_then_quiet() {
    holds_test(holds::HoldRun::Quiet);
}

#[test]
fn holds_random() {
    holds_test(holds::HoldRun::Random);
}

#[test]
fn holds_reconnect() {
    holds_test(holds::HoldRun::Reconnect);
}

#[test]
fn holds_capped() {
    holds_test(holds::HoldRun::Capped);
}

#[test]
fn holds_capped_below_the_floor() {
    holds_test(holds::HoldRun::CappedLow);
}

/// Story efd07a: consecutive long intervals (the case 1 episode at 90,
/// 150 and 210 s) underrun once, then are covered.
///
/// Ignored while the story is blocked: on the unchanged estimator it is
/// the reproduction and fails (see the efd07a blocker note).
#[test]
#[ignore = "efd07a: reproduction, fails until the estimator fix lands"]
fn holds_consecutive() {
    holds_test(holds::HoldRun::Consecutive);
}

/// Full hold set: 20 seeds × 2 drifts × the six hold runs.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_holds() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(holds::HoldRun, Vec<RunResult>)> = holds::HoldRun::ALL
        .iter()
        .map(|&r| (r, holds_runs(r, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (r, rs) in &all {
        report::event_table(r.name(), rs, &mut out);
    }
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

fn render_stall_runs(case: &render_stall::Case, seeds: &[u64], parallel: bool) -> Vec<RunResult> {
    run_all(seeds, parallel, |&s| {
        render_stall::check(case, &sim::run(&render_stall::config(case, s)))
    })
}

/// a00397: seed 1 of the 2 s render stall, overdue blocks 100 µs apart.
#[test]
fn render_stall_2s_catch_up_100us() {
    let case = render_stall::reference();
    let rs = render_stall_runs(&case, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    report::event_table(&case.name(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// a00397: every catch-up case (bounds (a) to (e), TH-9, TH-11) and the
/// frames-lost cases, seeds 1 to 20: within the ring (0.15, 0.3, 0.5 and
/// 1 s; 0.3 s at 44.1 kHz and render 128 and 1024) the same bounds with
/// exactly one re-buffer, the fill-bound re-prime (709261, bound (f)); the
/// 2 s stall bound (a) and no re-buffer, the rest printed.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_render_stall() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let cases: Vec<render_stall::Case> = render_stall::catch_up_cases()
        .into_iter()
        .chain(render_stall::frames_lost_cases())
        .collect();
    let all: Vec<(render_stall::Case, Vec<RunResult>)> = cases
        .iter()
        .map(|c| (*c, render_stall_runs(c, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (c, rs) in &all {
        report::event_table(&c.name(), rs, &mut out);
    }
    report::render_stall_summary(&all, &mut out);
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// 709261: seed 1 of the 0.3 s frames-lost render stall: one fill-bound
/// re-prime, then the bounds of a catch-up.
#[test]
fn render_stall_300ms_frames_lost() {
    let case = render_stall::frames_lost_reference();
    let rs = render_stall_runs(&case, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    report::event_table(&case.name(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// 9d75c4: seed 1 of the 2 s render stall, overdue blocks 1000 µs apart
/// with one 6 ms pause half-way; the catch-up ends at the true end.
#[test]
fn render_stall_2s_irregular_catch_up() {
    let case = render_stall::irregular_reference();
    let rs = render_stall_runs(&case, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    report::event_table(&case.name(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// 9d75c4: the irregular catch-up cases (bounds (a) to (e), TH-9, TH-11,
/// from the true end of the catch-up), seeds 1 to 20.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_render_stall_irregular() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(render_stall::Case, Vec<RunResult>)> = render_stall::irregular_cases()
        .iter()
        .map(|c| (*c, render_stall_runs(c, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (c, rs) in &all {
        report::event_table(&c.name(), rs, &mut out);
    }
    report::render_stall_irregular_summary(&all, &mut out);
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// 66ca91: every run of a render-step case, as `RunResult`s.
fn render_step_report(all: &[(render_step::Case, Vec<render_step::Measure>)]) -> Vec<RunResult> {
    let mut out = String::new();
    for (c, ms) in all {
        render_step::table(c, ms, &mut out);
    }
    render_step::summary(all, &mut out);
    let rs: Vec<RunResult> = all
        .iter()
        .flat_map(|(_, ms)| ms.iter().map(|m| m.r.clone()))
        .collect();
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    rs
}

/// 66ca91: seed 1 of S1, one −1 ms step of the render line (render 336,
/// +100 ppm).
#[test]
fn render_step_1ms() {
    let case = render_step::reference();
    let all = vec![(case, vec![render_step::run(&case, 1)])];
    let rs = render_step_report(&all);
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

/// 66ca91: S1 to S4, T1, T2 and the 20 pulse cases, seeds 1 to 20.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_render_step() {
    let cells: Vec<(render_step::Case, u64)> = render_step::cases()
        .into_iter()
        .flat_map(|c| FULL_SEEDS.map(move |s| (c, s)))
        .collect();
    let ms = run_all(&cells, true, |(c, s)| render_step::run(c, *s));
    let mut all: Vec<(render_step::Case, Vec<render_step::Measure>)> = Vec::new();
    for ((c, _), m) in cells.iter().zip(ms) {
        match all.last_mut() {
            Some((lc, v)) if lc == c => v.push(m),
            _ => all.push((*c, vec![m])),
        }
    }
    let rs = render_step_report(&all);
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
    // The A4 bands of the comparison with the Mesh Card measurement.
    for (c, ms) in &all {
        match c.id {
            "S1" => assert!(render_step::s1_reproduces(ms), "S1 outside the A4 bands"),
            "T1" | "T2" => assert!(
                render_step::toggle_reproduces(ms),
                "{} outside the A4 bands",
                c.id
            ),
            _ => {}
        }
    }
}

fn rebuffer_chain_runs(
    case: &rebuffer_chain::Case,
    seeds: &[u64],
    parallel: bool,
) -> Vec<rebuffer_chain::Chain> {
    run_all(seeds, parallel, |&s| {
        rebuffer_chain::measure(&sim::run_with_readings(&rebuffer_chain::config(case, s)))
    })
}

/// Panics with the healthy-bound failures (story 10ae96 R3) of `runs`.
fn assert_healthy(runs: &[(&rebuffer_chain::Case, &[rebuffer_chain::Chain])]) {
    let mut msg = String::new();
    for (case, cs) in runs {
        for c in *cs {
            for e in c.failures() {
                msg.push_str(&format!("\n  {} seed {}: {e}", case.name, c.seed));
            }
        }
    }
    assert!(msg.is_empty(), "rebuffer-chain healthy bounds failed:{msg}");
}

/// 10ae96: seed 1 of one 50 ms render stall caught up back to back with a
/// 16 ms network hold at its start (48 kHz +100 ppm, capture 48, render
/// 480): locked at 30 s, every stall caught up and every hold applied,
/// then the healthy bounds of R3 (at most 2 underruns in the chain
/// window, `|Ŷ − Y|` ≤ 0.25 ms, no fill-bound re-prime, and the reading
/// error `fill − (W − (R + φ))` within ±1 ms of the run's own mean over
/// 10 to 30 s).
#[test]
fn rebuffer_chain_50ms_stall_16ms_hold() {
    let case = rebuffer_chain::reference();
    let cs = rebuffer_chain_runs(&case, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    rebuffer_chain::table(&[(&case, &cs)], &mut out);
    println!("{out}");
    assert_healthy(&[(&case, &cs)]);
}

/// 10ae96: seeds 1 to 20 of the 29 R1 cells and of R2 (the G2 limit of
/// 3c5627). Every R1 cell asserts the healthy bounds of R3 except those in
/// [`rebuffer_chain::PRINTED`]; R2 is printed only.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_rebuffer_chain() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(rebuffer_chain::Case, Vec<rebuffer_chain::Chain>)> = rebuffer_chain::r1_cases()
        .into_iter()
        .chain(rebuffer_chain::r2_cases())
        .map(|c| {
            let cs = rebuffer_chain_runs(&c, &seeds, true);
            (c, cs)
        })
        .collect();
    let mut out = String::new();
    rebuffer_chain::summary(&all, &mut out);
    out.push('\n');
    let runs: Vec<(&rebuffer_chain::Case, &[rebuffer_chain::Chain])> =
        all.iter().map(|(c, cs)| (c, cs.as_slice())).collect();
    rebuffer_chain::table(&runs, &mut out);
    out.push('\n');
    for (c, cs) in all.iter().filter(|(c, _)| c.r2) {
        rebuffer_chain::r2_answers(&c.name, cs, &mut out);
        rebuffer_chain::r2_phases(&c.name, cs, &mut out);
    }
    println!("{out}");
    let asserted: Vec<(&rebuffer_chain::Case, &[rebuffer_chain::Chain])> = runs
        .into_iter()
        .filter(|(c, _)| !c.r2 && !rebuffer_chain::PRINTED.contains(&c.name.as_str()))
        .collect();
    assert_healthy(&asserted);
}

fn prelock_runs(
    case: &prelock_stall::Case,
    bases: &[prelock_stall::Base],
) -> Vec<prelock_stall::PreLock> {
    run_all(bases, true, |b| prelock_stall::run(case, b))
}

fn prelock_report(all: &[(prelock_stall::Case, Vec<prelock_stall::PreLock>)]) -> Vec<RunResult> {
    let mut out = String::new();
    for (c, ps) in all {
        let rs: Vec<RunResult> = ps.iter().map(|p| p.r.clone()).collect();
        report::event_table(&c.name(), &rs, &mut out);
    }
    prelock_stall::summary(all, &mut out);
    let rs: Vec<RunResult> = all
        .iter()
        .flat_map(|(_, ps)| ps.iter().map(|p| p.r.clone()))
        .collect();
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    rs
}

/// 9a7ea3: seed 1 of one 115 ms render stall 1.0 s after the first Primed
/// block, before the first lock (bounds (a) to (d)).
#[test]
fn prelock_render_stall_115ms() {
    let case = prelock_stall::reference();
    let base = prelock_stall::base(case.drift, case.render, case.render_start_s, 1);
    let all = vec![(case.clone(), vec![prelock_stall::run(&case, &base)])];
    let rs = prelock_report(&all);
    assert!(
        all[0].1[0].m.judged,
        "the reference case is a pre-lock case"
    );
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

/// d0e2a9: seed 1 of one 115 ms frames-lost render stall 1.0 s after the
/// first Primed block, before the first lock: one re-prime by the pre-lock
/// backlog bound (bounds (a) to (g)).
#[test]
fn prelock_frames_lost_115ms() {
    let case = prelock_stall::frames_lost_reference();
    let base = prelock_stall::base(case.drift, case.render, case.render_start_s, 1);
    let all = vec![(case.clone(), vec![prelock_stall::run(&case, &base)])];
    let rs = prelock_report(&all);
    assert!(
        all[0].1[0].m.judged,
        "the reference case is a pre-lock case"
    );
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

/// 9a7ea3: the pre-lock render-stall asserted set (bounds (a) to (d) on
/// judged runs) and the printed-only cases, seeds 1 to 20; d0e2a9: the
/// frames-lost cases (bounds (a) to (g); eight asserted, three printed).
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_prelock_render_stall() {
    let cases: Vec<prelock_stall::Case> = prelock_stall::asserted_cases()
        .into_iter()
        .chain(prelock_stall::printed_cases())
        .chain(prelock_stall::frames_lost_cases())
        .collect();
    // The runs without a stall, one per (scenario, render block, seed).
    let mut cells: Vec<(Drift, u32, f64, u64)> = Vec::new();
    for c in &cases {
        for s in FULL_SEEDS {
            if !cells.contains(&(c.drift, c.render, c.render_start_s, s)) {
                cells.push((c.drift, c.render, c.render_start_s, s));
            }
        }
    }
    let bases = run_all(&cells, true, |&(d, b, rs, s)| {
        prelock_stall::base(d, b, rs, s)
    });
    let all: Vec<(prelock_stall::Case, Vec<prelock_stall::PreLock>)> = cases
        .iter()
        .map(|c| {
            let bs: Vec<prelock_stall::Base> = bases
                .iter()
                .filter(|b| {
                    b.drift == c.drift
                        && b.render == c.render
                        && b.render_start_s == c.render_start_s
                })
                .copied()
                .collect();
            (c.clone(), prelock_runs(c, &bs))
        })
        .collect();
    let rs = prelock_report(&all);
    // The bounds are asserted on judged runs only: every run of an asserted
    // case must be judged, or the case asserts nothing.
    let mut unjudged = String::new();
    for (c, ps) in all.iter().filter(|(c, _)| c.asserted) {
        let seeds: Vec<String> = ps
            .iter()
            .filter(|p| !p.m.judged)
            .map(|p| p.r.seed.to_string())
            .collect();
        if !seeds.is_empty() {
            unjudged.push_str(&format!(
                "\n  {}: not judged (the run without a stall locked before the stall), seeds {}",
                c.name(),
                seeds.join(", ")
            ));
        }
    }
    assert!(
        unjudged.is_empty(),
        "unjudged runs of asserted cases:{unjudged}"
    );
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

fn prelock_hold_runs(
    case: &prelock_hold::Case,
    seeds: &[u64],
    parallel: bool,
) -> Vec<prelock_hold::HoldRun> {
    run_all(seeds, parallel, |&s| {
        prelock_hold::run(case, &prelock_hold::base(case, s))
    })
}

fn prelock_hold_report(all: &[(prelock_hold::Case, Vec<prelock_hold::HoldRun>)]) -> Vec<RunResult> {
    let mut out = String::new();
    for (c, hs) in all {
        let rs: Vec<RunResult> = hs.iter().map(|h| h.r.clone()).collect();
        report::event_table(&c.name(), &rs, &mut out);
    }
    prelock_hold::summary(all, &mut out);
    let rs: Vec<RunResult> = all
        .iter()
        .flat_map(|(_, hs)| hs.iter().map(|h| h.r.clone()))
        .collect();
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    rs
}

/// dcf2fb: seed 1 of H2, three 40 ms network holds before the first lock
/// on an unseeded session: one re-buffer, no underrun 1 s after the last
/// target rise, TH-6.
#[test]
fn prelock_hold_40ms_x3() {
    let case = prelock_hold::reference();
    let all = vec![(
        case.clone(),
        prelock_hold_runs(&case, &DEFAULT_SEEDS, false),
    )];
    let rs = prelock_hold_report(&all);
    assert!(all[0].1[0].judged, "the reference case is a pre-lock case");
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

/// dcf2fb: H1 to H5, seeds 1 to 20, each with and without the pre-lock
/// refill; the bounds asserted on H1 to H4 (every run judged), TH-9 and
/// `rebuffers <= underrun` on H5.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_prelock_hold() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(prelock_hold::Case, Vec<prelock_hold::HoldRun>)> = prelock_hold::cases()
        .into_iter()
        .map(|c| {
            let hs = prelock_hold_runs(&c, &seeds, true);
            (c, hs)
        })
        .collect();
    let rs = prelock_hold_report(&all);
    let mut unjudged = String::new();
    for (c, hs) in all.iter().filter(|(c, _)| c.asserted) {
        let seeds: Vec<String> = hs
            .iter()
            .filter(|h| !h.judged)
            .map(|h| h.r.seed.to_string())
            .collect();
        if !seeds.is_empty() {
            unjudged.push_str(&format!(
                "
  {}: not judged (the run without holds locked before the first hold), seeds {}",
                c.name(),
                seeds.join(", ")
            ));
        }
    }
    assert!(
        unjudged.is_empty(),
        "unjudged runs of asserted cases:{unjudged}"
    );
    let refs: Vec<&RunResult> = rs.iter().collect();
    assert_passed(&refs);
}

/// Panics with the failing checks of `results`.
fn assert_passed(results: &[&RunResult]) {
    let mut msg = String::new();
    for r in results {
        for c in r.failures() {
            msg.push_str(&format!(
                "\n  {} C{} B{} seed {}: {} = {:.4} (limit {}{:.4})",
                r.label,
                r.capture,
                r.render,
                r.seed,
                c.th,
                c.measured,
                if c.upper { "<= " } else { ">= " },
                c.limit
            ));
        }
        if r.th10_disagree {
            msg.push_str(&format!(
                "\n  {} C{} B{} seed {}: TH-10 measures disagree",
                r.label, r.capture, r.render, r.seed
            ));
        }
    }
    assert!(msg.is_empty(), "closed-loop checks failed:{msg}");
}

fn matrix_test(d: Drift) {
    let rs = matrix(d, &DEFAULT_SEEDS, false);
    let mut out = String::new();
    report::matrix_table(d, &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

fn event_test(e: EventRun) {
    let rs = events(e, &EVENT_SEEDS, false);
    let mut out = String::new();
    report::event_table(&e.name(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

#[test]
fn matrix_48k_plus_100ppm() {
    matrix_test(Drift::Plus100);
}

#[test]
fn matrix_48k_minus_100ppm() {
    matrix_test(Drift::Minus100);
}

#[test]
fn matrix_48k_ramp() {
    matrix_test(Drift::Ramp);
}

#[test]
fn matrix_44k1_plus_100ppm() {
    matrix_test(Drift::In44k1);
}

#[test]
fn matrix_96k_plus_100ppm() {
    matrix_test(Drift::In96k);
}

#[test]
fn burst_step() {
    event_test(EventRun::BurstStep);
}

#[test]
fn pause_resume_eos() {
    event_test(EventRun::PauseEos);
}

#[test]
fn pause_resume_reset_stream() {
    event_test(EventRun::PauseReset);
}

#[test]
fn dropout_200ms() {
    event_test(EventRun::Dropout);
}

#[test]
fn frame_index_jump() {
    event_test(EventRun::Jump);
}

/// 139eac: a late seed point used to make the arrival DLL's first loop
/// step overshoot the rate (+53,787 ppm for seed 99, +83,185 ppm for seed
/// 390), so the priming exit skipped real fill and the slot underran in
/// the warm-up. Zero underruns from the first Primed block on.
fn startup_reference(seed: u64) {
    let cfg = scenarios::matrix_config(Drift::In44k1, 128, 1024, seed);
    let r = check_matrix(Drift::In44k1, &sim::run(&cfg));
    assert_eq!(r.stats.underruns, 0, "seed {seed}: Concealing entries");
    assert_passed(&[&r]);
}

#[test]
fn startup_44k1_c128_b1024_seed_99() {
    startup_reference(99);
}

#[test]
fn startup_44k1_c128_b1024_seed_390() {
    startup_reference(390);
}

/// The one-block `δ` lag (SPEC §5.5): block `j + 1` renders with
/// `ρ = ρ_nom·(1 + δ_j)`, where `δ_j` is the trim step 7 of block `j` left
/// (`SlotClock::delta()`), and `R + φ` advances with that `ρ`. Fails if a
/// block renders with its own block's `δ`: the check discriminates because
/// `δ` moves between consecutive blocks in most blocks of the run.
#[test]
fn delta_lags_one_block() {
    let mut cfg = scenarios::matrix_config(Drift::In44k1, 480, 480, 1);
    cfg.duration_s = 20.0;
    let tr = sim::run(&cfg);
    let ratio = |fs_in: u32, delta: f64| f64::from(fs_in) / f64::from(sim::FS_OUT) * (1.0 + delta);
    let mut checked = 0usize;
    let mut discriminating = 0usize;
    for w in tr.blocks.windows(2) {
        let (prev, b) = (&w[0], &w[1]);
        assert_eq!(
            b.rho_adv.to_bits(),
            b.rho_in.to_bits(),
            "R + phi advances by the block's input rho"
        );
        assert_eq!(
            b.rho_plan.to_bits(),
            b.rho_in.to_bits(),
            "plan.rho is the input (in range)"
        );
        if b.fs_in != cfg.fs_in {
            continue;
        }
        let lagged = ratio(b.fs_in, prev.delta);
        assert_eq!(
            b.rho_in.to_bits(),
            lagged.to_bits(),
            "block renders with rho_nom * (1 + previous block's delta)"
        );
        checked += 1;
        if ratio(b.fs_in, b.delta) != lagged {
            discriminating += 1;
        }
    }
    assert!(checked > 1900, "checked {checked} blocks");
    assert!(
        discriminating > 1000,
        "same-block delta would match in all but {discriminating} blocks"
    );
}

fn digest(tr: &sim::Trace) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in &tr.blocks {
        let burst = (u64::from(b.burst.0) << 32) | u64::from(b.burst.1);
        for v in [
            b.t_ns,
            b.delta.to_bits(),
            b.rho_in.to_bits(),
            b.target_frames,
            burst,
        ] {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

fn determinism_report() -> String {
    let mut out = String::new();
    let cfg = scenarios::matrix_config(Drift::In44k1, 128, 480, 1);
    let tr = sim::run(&cfg);
    let r = check_matrix(Drift::In44k1, &tr);
    report::matrix_table(Drift::In44k1, std::slice::from_ref(&r), &mut out);
    out.push_str(&format!("digest {:016x}\n", digest(&tr)));
    let cfg = scenarios::event_config(EventRun::Dropout, 1);
    let tr = sim::run(&cfg);
    let r = check_event(EventRun::Dropout, &tr);
    report::event_table("dropout", std::slice::from_ref(&r), &mut out);
    out.push_str(&format!("digest {:016x}\n", digest(&tr)));
    out
}

/// Two runs of the same configs on one platform give byte-identical
/// report text.
#[test]
fn report_is_deterministic() {
    let a = determinism_report();
    let b = determinism_report();
    assert_eq!(a, b);
}

// ------------------------------------------------------------------ full set

/// Full loss-free matrix: 20 seeds × 5 scenarios × 16 cells.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_matrix() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(Drift, Vec<RunResult>)> = Drift::ALL
        .iter()
        .map(|&d| (d, matrix(d, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (d, rs) in &all {
        report::matrix_table(*d, rs, &mut out);
    }
    report::matrix_worst(&all, &mut out);
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// Full event set: 20 seeds × burst-step, both pause/resume variants,
/// dropout and jump.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn full_events() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(EventRun, Vec<RunResult>)> = EventRun::MAIN
        .iter()
        .map(|&e| (e, events(e, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (e, rs) in &all {
        report::event_table(&e.name(), rs, &mut out);
    }
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// Long-outage probe (report-only; asserts TH-9 and finite state): shift
/// outages of 2.9, 10, 20 and 30 s and a 30 s EOS pause, no slot release.
#[test]
#[ignore = "full set: run in release by the clock-sim CI job"]
fn long_outage_probe() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all: Vec<(EventRun, Vec<RunResult>)> = EventRun::OUTAGES
        .iter()
        .map(|&e| (e, events(e, &seeds, true)))
        .collect();
    let mut out = String::new();
    for (e, rs) in &all {
        report::event_table(&e.name(), rs, &mut out);
    }
    report::outage_summary(&all, &mut out);
    let refs: Vec<&RunResult> = all.iter().flat_map(|(_, rs)| rs.iter()).collect();
    report::ef_after_lock(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}
