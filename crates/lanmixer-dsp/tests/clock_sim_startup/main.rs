//! Manual start-up sweeps of the closed-loop clock simulation (story
//! 139eac). The `clock_sim` modules are compiled in unchanged (`#[path]`),
//! so a run here is the same run as in `clock_sim` for the same config.
//!
//! Its own test target, so the `clock-sim` CI job (`--test clock_sim --
//! --ignored`) does not run these. Both tests are `#[ignore]`; run them in
//! release:
//!
//! * `cargo test --release --locked -p lanmixer-dsp --test
//!   clock_sim_startup -- --ignored --nocapture manual_startup_400_seeds`:
//!   the loss-free matrix over seeds 1 to 400 (32,000 runs, about 70 s on
//!   32 threads), with the Gate 1 reference runs.
//! * `... manual_render_start_sweep`: render start offsets 0 to 0.5 s ×
//!   the 80 cells × seeds 1 to 100 (56,000 runs, about 2 min).
//!
//! Each asserts that every run passes `check_matrix` (including zero
//! start-up underruns) and prints the start-up details as tables.
//!
//! * `cargo test --release --locked -p lanmixer-dsp --test
//!   clock_sim_startup -- --ignored --nocapture manual_lock_time_tail`
//!   (story 1b66e7): the loss-free matrix over seeds 1 to 2000 (160,000
//!   runs, about 6 min on 32 threads) with the TH-6 lock-time distribution
//!   per cell, then the §5.6.3 lock-criterion probe of the 10 slowest runs
//!   and of the 400-seed worst run. It asserts only TH-6 (every run locks
//!   within 15 s); other failing checks are printed.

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

mod lock_tail;
mod startup;

use scenarios::Drift;

/// Seeds of the 400-seed run.
const STARTUP_SEEDS: std::ops::RangeInclusive<u64> = 1..=400;
/// Seeds per offset of the render-start sweep.
const OFFSET_SEEDS: std::ops::RangeInclusive<u64> = 1..=100;
/// Render start offsets of the render-start sweep, s.
const OFFSETS: [f64; 7] = [0.0, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5];
/// Seeds of the lock-time tail run.
const TAIL_SEEDS: std::ops::RangeInclusive<u64> = 1..=2000;
/// TH-6 bound, s (§5.11).
const TH6_S: f64 = 15.0;

/// Panics with the failing checks of `rows`.
fn assert_passed(rows: &[startup::Row]) {
    let mut msg = String::new();
    for r in rows {
        for c in r.run.failures() {
            msg.push_str(&format!(
                "\n  {} C{} B{} seed {} offset {:.2}: {} = {:.4} (limit {:.4})",
                r.run.label,
                r.run.capture,
                r.run.render,
                r.run.seed,
                r.offset_s,
                c.th,
                c.measured,
                c.limit
            ));
        }
    }
    assert!(msg.is_empty(), "closed-loop checks failed:{msg}");
}

/// The loss-free matrix over seeds 1 to 400, with the start-up details and
/// the reference runs.
#[test]
#[ignore = "manual: 32,000 runs, release"]
fn manual_startup_400_seeds() {
    let seeds: Vec<u64> = STARTUP_SEEDS.collect();
    let rows = startup::sweep(&Drift::ALL, &seeds, &[sim::RENDER_START_S]);
    let mut out = String::new();
    startup::reference(&mut out);
    startup::summary("Loss-free matrix, seeds 1-400", &rows, 200, &mut out);
    // The pre-lock backlog bound's measures (story d0e2a9, R2).
    let runs: Vec<&scenarios::RunResult> = rows.iter().map(|r| &r.run).collect();
    report::prelock_backlog(&runs, &mut out);
    println!("{out}");
    assert_passed(&rows);
}

/// The render start offset sweep.
#[test]
#[ignore = "manual: 56,000 runs, release"]
fn manual_render_start_sweep() {
    let seeds: Vec<u64> = OFFSET_SEEDS.collect();
    let rows = startup::sweep(&Drift::ALL, &seeds, &OFFSETS);
    let mut out = String::new();
    startup::summary("Render start sweep, seeds 1-100", &rows, 100, &mut out);
    let runs: Vec<&scenarios::RunResult> = rows.iter().map(|r| &r.run).collect();
    report::prelock_backlog(&runs, &mut out);
    println!("{out}");
    assert_passed(&rows);
}

/// The TH-6 lock-time tail (story 1b66e7): seeds 1 to 2000 of the
/// loss-free matrix, and the lock-criterion probe of the slowest runs.
#[test]
#[ignore = "manual: 160,000 runs, release"]
fn manual_lock_time_tail() {
    let seeds: Vec<u64> = TAIL_SEEDS.collect();
    let rows = lock_tail::sweep(&seeds);
    let mut out = String::new();
    lock_tail::summary("Loss-free matrix, seeds 1-2000", &rows, 20, &mut out);
    let mut probe = lock_tail::slowest(&rows, 10);
    // The 400-seed worst run (139eac; Gate 1 of 1b66e7), unless already
    // among them.
    let worst400 = (Drift::Ramp, 1024, 480, 352);
    if !probe.contains(&worst400) {
        probe.push(worst400);
    }
    lock_tail::cause_report(&probe, &mut out);
    println!("{out}");
    let late: Vec<String> = rows
        .iter()
        .filter(|r| r.lock_s() > TH6_S)
        .map(|r| format!("\n  {}: lock {:.3} s", startup::cell(&r.row), r.lock_s()))
        .collect();
    assert!(
        late.is_empty(),
        "TH-6: {} runs lock later than {TH6_S} s or not at all:{}",
        late.len(),
        late.concat()
    );
}
