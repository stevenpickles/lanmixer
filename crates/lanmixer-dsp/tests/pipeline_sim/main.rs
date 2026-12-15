//! End-to-end pipeline simulation (story 2bacdb): encoded datagrams →
//! the real `SlotIngest` + `ArrivalClock` → the real `Mixer` (slot
//! renderer, PLC, clock loop, ASRC, strip, master bus and limiter), in a
//! deterministic, single-threaded, in-process loop driven by the
//! `clock_sim` timing generator at the SPEC §5.11 jitter budget. It
//! validates the §7 M1 item 5 loss-free, loss and injection runs and the
//! loop-driven parts of TH-1 and TH-2 on the real server audio path.
//!
//! The `clock_sim` modules are compiled in here unchanged in behaviour
//! (`#[path]`): the RNG, the timing generator, the scenario names (which
//! seed the runs), the checkers and masks, and the report tables.
//!
//! * Default run (`cargo test`, debug): seed 1 of the loss-free control
//!   (48 kHz +100 ppm, 480/480), one run of each impairment kind and one
//!   tone run, plus the determinism check, and seed 1 of the c11f29
//!   "no output gap" run (the "A trace" holds at +21 ppm, 600 s, a
//!   997 Hz tone), and (story efd07a) seed 1 of the "consecutive holds"
//!   run the same way (`holds_consecutive_no_output_gap`), and (story dcf2fb) the pre-lock chain
//!   (`prelock_chain_is_bounded`: a sender in 17 ms bursts with pauses of
//!   30 to 45 ms, unseeded, seeds 1 to 3, asserted; pauses of 30 to 70 ms
//!   printed with every Priming entry and its cause).
//! * Release set (`#[ignore]`, the `pipeline-sim` CI job):
//!   `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim --
//!   --ignored --nocapture release_set`: the control over seeds 1 to 3 and
//!   the three impairment kinds over seeds 1 to 20, for the five
//!   scenarios and six cells, plus the tone runs over seeds 1 to 20, and
//!   the a00397 render stall (2 s, overdue blocks 100 µs apart) over
//!   seeds 1 to 3, and the 709261 frames-lost render stall (0.3 s, one
//!   fill-bound re-prime) over seeds 1 to 3, and (story d0e2a9) the same
//!   stall 1.0 s after the first Primed block, before the first lock (one
//!   re-prime by the pre-lock backlog bound) over seeds 1 to 3.
//! * Manual (`#[ignore]`, `-- --ignored --nocapture manual_`): the full
//!   16-cell set, a 1 h run (TH-16), and the tone isolation (the ASRC
//!   alone under a tone run's own `ρ` sequence and under a fixed `ρ`).
//!
//! Each run's timing seed is `seed ^ FNV-1a(cell name)`, the `clock_sim`
//! seed of the same cell; impairments use `seed ^ FNV-1a(cell name +
//! " impairment")`. Results are printed as fixed-width tables under
//! `--nocapture`.

#[allow(dead_code)]
#[path = "../clock_sim/holds.rs"]
mod holds;
#[allow(dead_code)]
#[path = "../clock_sim/render_stall.rs"]
mod render_stall;
#[allow(dead_code)]
#[path = "../clock_sim/report.rs"]
mod report;
#[path = "../clock_sim/rng.rs"]
mod rng;
#[allow(dead_code)]
#[path = "../clock_sim/scenarios.rs"]
mod scenarios;
#[allow(dead_code)]
#[path = "../clock_sim/sim.rs"]
mod sim;

mod checks;
mod harness;
mod prelock_chain;
mod restart_gap;
mod tables;

use checks::{ControlResult, ImpairResult, ToneResult};
use harness::{Impair, PipeConfig};
use scenarios::{BLOCKS, Check, Drift, RunResult, run_all};

/// The six cells of the CI set: (capture, render).
const CI_CELLS: [(u32, u32); 6] = [
    (48, 48),
    (128, 128),
    (480, 480),
    (1024, 1024),
    (48, 1024),
    (1024, 48),
];
/// Seeds of the loss-free control in the release set.
const CONTROL_SEEDS: std::ops::RangeInclusive<u64> = 1..=3;
/// Seeds of the impairment and tone runs in the release set.
const FULL_SEEDS: std::ops::RangeInclusive<u64> = 1..=20;
/// The two tone conversions: 48 kHz + 100 ppm → 48 kHz and 44.1 kHz
/// (+100 ppm) → 48 kHz.
const TONE_DRIFTS: [Drift; 2] = [Drift::Plus100, Drift::In44k1];

fn all_cells() -> Vec<(u32, u32)> {
    BLOCKS
        .iter()
        .flat_map(|&c| BLOCKS.iter().map(move |&b| (c, b)))
        .collect()
}

fn controls(
    drifts: &[Drift],
    cells: &[(u32, u32)],
    seeds: &[u64],
    parallel: bool,
) -> Vec<(Drift, Vec<ControlResult>)> {
    drifts
        .iter()
        .map(|&d| {
            let cfgs: Vec<sim::Config> = cells
                .iter()
                .flat_map(|&(c, b)| {
                    seeds
                        .iter()
                        .map(move |&s| checks::cell(d, c, b, s, Impair::None).sim)
                })
                .collect();
            let rs = run_all(&cfgs, parallel, |cfg| {
                let pc = PipeConfig {
                    sim: cfg.clone(),
                    ..checks::cell(d, cfg.capture, cfg.render, cfg.seed, Impair::None)
                };
                checks::check_control(d, &harness::run(&pc))
            });
            (d, rs)
        })
        .collect()
}

fn impairs(
    kind: Impair,
    drifts: &[Drift],
    cells: &[(u32, u32)],
    seeds: &[u64],
    parallel: bool,
) -> Vec<(Drift, Vec<ImpairResult>)> {
    drifts
        .iter()
        .map(|&d| {
            let cfgs: Vec<sim::Config> = cells
                .iter()
                .flat_map(|&(c, b)| {
                    seeds
                        .iter()
                        .map(move |&s| checks::cell(d, c, b, s, kind).sim)
                })
                .collect();
            let rs = run_all(&cfgs, parallel, |cfg| {
                let pc = PipeConfig {
                    sim: cfg.clone(),
                    ..checks::cell(d, cfg.capture, cfg.render, cfg.seed, kind)
                };
                checks::check_impair(kind, d, &harness::run(&pc))
            });
            (d, rs)
        })
        .collect()
}

fn tones(drifts: &[Drift], seeds: &[u64], parallel: bool) -> Vec<ToneResult> {
    let mut out = Vec::new();
    for &d in drifts {
        let cfgs: Vec<sim::Config> = seeds.iter().map(|&s| checks::tone_cell(d, s).sim).collect();
        out.extend(run_all(&cfgs, parallel, |cfg| {
            let pc = PipeConfig {
                sim: cfg.clone(),
                ..checks::tone_cell(d, cfg.seed)
            };
            checks::check_tones(d, &harness::run(&pc))
        }));
    }
    out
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
        // A small limit prints as `0.0000` in the tables and here: assert
        // it in a unit that prints (e.g. ppm) instead.
        for c in &r.checks {
            if c.limit.is_finite() && c.limit != 0.0 && report::f(c.limit.abs(), 4) == "0.0000" {
                msg.push_str(&format!(
                    "
  {} C{} B{} seed {}: {}: limit {:e} prints as 0.0000; rescale the check",
                    r.label, r.capture, r.render, r.seed, c.th, c.limit
                ));
            }
        }
    }
    assert!(msg.is_empty(), "pipeline checks failed:{msg}");
}

#[test]
#[should_panic(expected = "unreadable limit check")]
fn a_limit_that_prints_as_zero_is_rejected() {
    let r = RunResult {
        label: "guard".into(),
        capture: 0,
        render: 0,
        seed: 0,
        checks: vec![Check::le("unreadable limit check", 0.0, 1e-6)],
        stats: Default::default(),
        info: Vec::new(),
        th10_disagree: false,
        window_fail: false,
    };
    assert_passed(&[&r]);
}

fn control_report(all: &[(Drift, Vec<ControlResult>)]) -> (String, Vec<&RunResult>) {
    let mut out = String::new();
    for (d, rs) in all {
        let runs: Vec<RunResult> = rs.iter().map(|r| r.run.clone()).collect();
        report::matrix_table(*d, &runs, &mut out);
    }
    tables::control_table(all, &mut out);
    let refs: Vec<&RunResult> = all
        .iter()
        .flat_map(|(_, rs)| rs.iter().map(|r| &r.run))
        .collect();
    report::failures_and_margins(&refs, &mut out);
    (out, refs)
}

fn impair_report(kind: Impair, all: &[(Drift, Vec<ImpairResult>)]) -> (String, Vec<&RunResult>) {
    let mut out = String::new();
    tables::impair_table(kind, all, &mut out);
    let refs: Vec<&RunResult> = all
        .iter()
        .flat_map(|(_, rs)| rs.iter().map(|r| &r.run))
        .collect();
    report::failures_and_margins(&refs, &mut out);
    (out, refs)
}

fn tone_report(rs: &[ToneResult]) -> (String, Vec<&RunResult>) {
    let mut out = String::new();
    tables::tone_table(rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().map(|r| &r.run).collect();
    report::failures_and_margins(&refs, &mut out);
    (out, refs)
}

fn control_test(drifts: &[Drift], cells: &[(u32, u32)], seeds: &[u64], parallel: bool) {
    let all = controls(drifts, cells, seeds, parallel);
    let (out, refs) = control_report(&all);
    println!("{out}");
    assert_passed(&refs);
}

fn impair_test(
    kind: Impair,
    drifts: &[Drift],
    cells: &[(u32, u32)],
    seeds: &[u64],
    parallel: bool,
) {
    let all = impairs(kind, drifts, cells, seeds, parallel);
    let (out, refs) = impair_report(kind, &all);
    println!("{out}");
    assert_passed(&refs);
}

fn tone_test(drifts: &[Drift], seeds: &[u64], parallel: bool) {
    let rs = tones(drifts, seeds, parallel);
    let (out, refs) = tone_report(&rs);
    println!("{out}");
    assert_passed(&refs);
}

// ------------------------------------------------------------ default run

#[test]
fn control_default() {
    control_test(&[Drift::Plus100], &[(480, 480)], &[1], false);
}

#[test]
fn random_loss_default() {
    impair_test(
        Impair::Random,
        &[Drift::Plus100],
        &[(480, 480)],
        &[1],
        false,
    );
}

#[test]
fn burst_loss_default() {
    impair_test(Impair::Burst, &[Drift::Plus100], &[(480, 480)], &[1], false);
}

#[test]
fn injection_default() {
    impair_test(
        Impair::Inject,
        &[Drift::Plus100],
        &[(480, 480)],
        &[1],
        false,
    );
}

#[test]
fn tones_default() {
    tone_test(&[Drift::Plus100], &[1], false);
}

/// c11f29: the "A trace" holds at +21 ppm through the real pipeline: no
/// concealment gap from t = 35 s on, at most one before.
#[test]
fn holds_no_output_gap() {
    let pt = harness::run(&checks::no_gap_cell(1));
    let r = checks::check_no_gap(&pt);
    let mut out = String::new();
    report::event_table(
        "no output gap (A trace +21ppm, 997 Hz)",
        std::slice::from_ref(&r),
        &mut out,
    );
    report::failures_and_margins(&[&r], &mut out);
    println!("{out}");
    assert_passed(&[&r]);
}

/// efd07a: the "consecutive holds" run at +21 ppm through the real
/// pipeline: no concealment gap and no zero run from t = 95 s on.
#[test]
fn holds_consecutive_no_output_gap() {
    let pt = harness::run(&checks::consecutive_no_gap_cell(1));
    let r = checks::check_consecutive_no_gap(&pt);
    let mut out = String::new();
    report::event_table(
        "no output gap (consecutive holds +21ppm, 997 Hz)",
        std::slice::from_ref(&r),
        &mut out,
    );
    report::failures_and_margins(&[&r], &mut out);
    println!("{out}");
    assert_passed(&[&r]);
}

/// Story 7fd335: the silence of each hold case (and of 95a11c's drop
/// case) is within the tone test's
/// priming bound for its own `n`, `T`, `U` and hold length, and gains
/// exactly the case's `underrun`, `restarts` and `rebuffers`.
#[test]
fn restart_gap_is_within_the_priming_bound() {
    let ms = restart_gap::run_cases();
    let mut out = String::new();
    restart_gap::table(&ms, &mut out);
    println!("{out}");
    for (m, c) in ms.iter().zip(&restart_gap::CASES) {
        assert!(m.locked, "{}: no lock before the hold", m.name);
        assert!(
            m.silence_ms <= m.bound_ms,
            "{}: {} ms of silence over the bound of {:.1} ms{out}",
            m.name,
            m.silence_ms,
            m.bound_ms
        );
        let gained = (
            m.after.underrun - m.before.underrun,
            m.after.restarts - m.before.restarts,
            m.after.rebuffers - m.before.rebuffers,
        );
        assert_eq!(
            gained, c.gained,
            "{}: (underrun, restarts, rebuffers) gained{out}",
            m.name
        );
    }
}

/// Story 95a11c: `restart_gap::bound_ms` agrees with `tone_gap_limit`
/// (`crates/lanmixer/tests/server_runtime.rs`) on the vectors of
/// `tone_gap_limit_needs_a_stall`, so the two copies of the formula cannot
/// drift apart.
#[test]
fn bound_ms_matches_the_tone_gap_limit_vectors() {
    // (cause, n, T, U, bound), ms.
    let vectors: [(f64, u64, f64, f64, f64); 5] = [
        (50.0, 0, 73.0, 50.0, 80.0),
        (930.0, 0, 73.0, 50.0, 960.0),
        (50.0, 1, 22.0, 3.0, 115.0),
        (69.7, 1, 71.7, 48.0, 229.4),
        (50.0, 2, 22.0, 3.0, 230.0),
    ];
    for (cause, n, t, u, want) in vectors {
        let got = restart_gap::bound_ms(cause, n, t, u);
        assert!(
            (got - want).abs() < 1e-9,
            "bound_ms({cause}, {n}, {t}, {u}) = {got}, want {want}"
        );
    }
}

/// Story dcf2fb: an unseeded session whose sender delivers in 17 ms
/// bursts with a pause of 30 to 45 ms every 100 to 300 ms: with the
/// pre-lock refill, no underrun later than 1 s after the last rise of the
/// applied target, `rebuffers <= underrun`, TH-13, TH-14 and
/// `render_faults == 0` (seeds 1 to 3). Then the R6 cadence, pauses of 30
/// to 70 ms, printed: every Priming entry with its cause and counters.
#[test]
fn prelock_chain_is_bounded() {
    let mut out = String::new();
    let mut asserted: Vec<RunResult> = Vec::new();
    for cad in [prelock_chain::ASSERTED, prelock_chain::R6] {
        let runs = prelock_chain::run(&cad);
        let rs: Vec<RunResult> = runs.iter().map(|c| c.r.clone()).collect();
        report::event_table(&format!("pre-lock chain: {}", cad.name), &rs, &mut out);
        prelock_chain::entry_table(&cad, &runs, &mut out);
        let refs: Vec<&RunResult> = rs.iter().collect();
        report::failures_and_margins(&refs, &mut out);
        if cad.asserted {
            asserted = rs;
        }
    }
    println!("{out}");
    let refs: Vec<&RunResult> = asserted.iter().collect();
    assert_passed(&refs);
}

fn determinism_report() -> String {
    let mut pc = checks::cell(Drift::In44k1, 128, 480, 1, Impair::Random);
    pc.sim.duration_s = 20.0;
    let pt = harness::run(&pc);
    let r = checks::check_impair(Impair::Random, Drift::In44k1, &pt);
    let (mut out, _) = impair_report(Impair::Random, &[(Drift::In44k1, vec![r])]);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in &pt.tr.blocks {
        for v in [
            b.t_ns,
            b.delta.to_bits(),
            b.rho_in.to_bits(),
            b.target_frames,
        ] {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    out.push_str(&format!(
        "block digest {h:016x}\noutput digest {:016x}\n",
        pt.out_digest
    ));
    out
}

/// Two runs of the same config on one platform give byte-identical
/// report text (with digests of the blocks and of every output sample).
#[test]
fn report_is_deterministic() {
    let a = determinism_report();
    let b = determinism_report();
    assert_eq!(a, b);
}

// ------------------------------------------------------------ release set

#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_control() {
    let seeds: Vec<u64> = CONTROL_SEEDS.collect();
    control_test(&Drift::ALL, &CI_CELLS, &seeds, true);
}

#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_random_loss() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    impair_test(Impair::Random, &Drift::ALL, &CI_CELLS, &seeds, true);
}

#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_burst_loss() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    impair_test(Impair::Burst, &Drift::ALL, &CI_CELLS, &seeds, true);
}

#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_injection() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    impair_test(Impair::Inject, &Drift::ALL, &CI_CELLS, &seeds, true);
}

#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_tones() {
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    tone_test(&TONE_DRIFTS, &seeds, true);
}

/// a00397: the 2 s render stall with overdue blocks 100 µs apart, 48 kHz
/// +100 ppm, 480/480, seeds 1 to 3, on the real ingest and `Mixer` path.
#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_render_stall() {
    let case = render_stall::reference();
    let seeds: Vec<u64> = CONTROL_SEEDS.collect();
    let rs = run_all(&seeds, true, |&s| {
        checks::check_render_stall(&case, &harness::run(&checks::render_stall_cell(&case, s)))
    });
    let mut out = String::new();
    report::event_table(&format!("pipeline {}", case.name()), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// 709261: the 0.3 s frames-lost render stall, 48 kHz +100 ppm, 480/480,
/// seeds 1 to 3, on the real ingest and `Mixer` path: one fill-bound
/// re-prime, and the output below full gain only around it.
#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_render_stall_frames_lost() {
    let case = render_stall::frames_lost_reference();
    let seeds: Vec<u64> = CONTROL_SEEDS.collect();
    let rs = run_all(&seeds, true, |&s| {
        checks::check_render_stall_frames_lost(
            &case,
            &harness::run(&checks::render_stall_cell(&case, s)),
        )
    });
    let mut out = String::new();
    report::event_table(&format!("pipeline {}", case.name()), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

/// d0e2a9: a 0.3 s frames-lost render stall 1.0 s after the first Primed
/// block, before the first lock, 48 kHz +100 ppm, 480/480, seeds 1 to 3,
/// on the real ingest and `Mixer` path: one re-prime by the pre-lock
/// backlog bound, the output below full gain only around it, TH-6.
#[test]
#[ignore = "release set: run in release by the pipeline-sim CI job"]
fn release_set_prelock_render_stall_frames_lost() {
    let seeds: Vec<u64> = CONTROL_SEEDS.collect();
    let rs = run_all(&seeds, true, |&s| {
        let (pc, primed, lock) = checks::prelock_frames_lost_cell(s);
        checks::check_prelock_frames_lost(&harness::run(&pc), primed, lock)
    });
    let mut out = String::new();
    report::event_table(&rs[0].label.clone(), &rs, &mut out);
    let refs: Vec<&RunResult> = rs.iter().collect();
    report::failures_and_margins(&refs, &mut out);
    println!("{out}");
    assert_passed(&refs);
}

// ------------------------------------------------------------ manual

/// The full 16-cell set: the control over seeds 1 to 3 and every
/// impairment over seeds 1 to 20, five scenarios, every (capture, render)
/// pair of {48, 128, 480, 1024}.
#[test]
#[ignore = "manual: the full 16-cell set, run once in release per OS"]
fn manual_full_16_cells() {
    let cells = all_cells();
    let cseeds: Vec<u64> = CONTROL_SEEDS.collect();
    let seeds: Vec<u64> = FULL_SEEDS.collect();
    let all = controls(&Drift::ALL, &cells, &cseeds, true);
    let (mut out, mut refs) = control_report(&all);
    type KindResults = (Impair, Vec<(Drift, Vec<ImpairResult>)>);
    let imps: Vec<KindResults> = Impair::KINDS
        .iter()
        .map(|&k| (k, impairs(k, &Drift::ALL, &cells, &seeds, true)))
        .collect();
    for (k, a) in &imps {
        let (o, r) = impair_report(*k, a);
        out.push_str(&o);
        refs.extend(r);
    }
    println!("{out}");
    assert_passed(&refs);
}

/// TH-16: a 1 h loss-free run (48 kHz +100 ppm, 480/480, seed 1) judged
/// by the `clock_sim` loss-free checker.
#[test]
#[ignore = "manual: 1 h simulated run (TH-16), release"]
fn manual_one_hour() {
    let mut pc = checks::cell(Drift::Plus100, 480, 480, 1, Impair::None);
    pc.sim.duration_s = 3600.0;
    let r = checks::check_control(Drift::Plus100, &harness::run(&pc));
    let all = vec![(Drift::Plus100, vec![r])];
    let (out, refs) = control_report(&all);
    println!("1 h run\n{out}");
    assert_passed(&refs);
}

/// Isolates the worst tone runs: the ASRC alone under the run's own `ρ`
/// sequence (must equal the pipeline's output bit for bit) and under a
/// fixed `ρ`, on the same analysis window. Report-only besides the
/// bit-identity check.
#[test]
#[ignore = "manual: tone isolation of the worst TH-1/TH-2 seeds, release"]
fn manual_tone_isolation() {
    let mut out = String::from("\n## Tone isolation: pipeline vs ASRC alone\n\n");
    let mut t = report::Table::new(&[
        "scenario",
        "seed",
        "bit-identical",
        "TH-1 dB driven/fixed",
        "TH-1 close-in dBc driven/fixed",
        "TH-2 dB driven/fixed",
        "TH-2 close-in dBc driven/fixed",
    ]);
    let mut ok = true;
    for (d, s) in [(Drift::In44k1, 10u64), (Drift::Plus100, 10)] {
        let pc = checks::tone_cell(d, s);
        let pt = harness::run(&pc);
        let iso = checks::tone_isolation(&pc, &pt);
        ok &= iso.bit_identical;
        let pair = |i: usize| {
            format!(
                "{}/{}",
                report::f(iso.driven[i], 2),
                report::f(iso.fixed[i], 2)
            )
        };
        t.row(vec![
            d.name().into(),
            s.to_string(),
            format!("{} ({:e})", iso.bit_identical, iso.max_diff),
            pair(0),
            pair(1),
            pair(2),
            pair(3),
        ]);
    }
    t.render(&mut out);
    println!("{out}");
    assert!(ok, "the ASRC alone reproduces the pipeline output");
}
