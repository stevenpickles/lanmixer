//! Spike S4: clock recovery and ASRC simulation (Skald story f5826f).
//!
//! ```text
//! cargo run --release -- all      # everything, writes results/*.md and *.csv
//! cargo run --release -- asrc     # ASRC tables only
//! cargo run --release -- clock    # clock tables only
//! cargo run --release -- one <fs_in> <C> <B> <drift> <ramp> <ja> <jr> [loss_ms]
//! cargo run --release -- locked   # loop-driven TH-1 table only
//! cargo run --release -- rhos     # rho sequence (ppm) of a locked run
//! ```
//!
//! Exploration overrides (leave unset for the committed tables): S4_DLL,
//! S4_ELP, S4_ZT, S4_FT, S4_FF; S4_TRACE=1 makes `one` print a trace.
//!
//! Output goes to `results/` next to Cargo.toml (override with S4_OUT).
//! All randomness comes from fixed seeds, so the tables are reproducible.

mod alloc_count;
mod analyzer;
mod asrc;
mod asrc_exp;
mod clock;
mod clock_exp;
mod report;
mod resamplers;
mod rng;
mod sim;

use std::path::PathBuf;
use std::time::Instant;

use analyzer::Analyzer;
use asrc_exp::{CONV_44, CONV_48P, Conv, Kind};
use report::{Table, f, pass, write_all};

#[global_allocator]
static GLOBAL: alloc_count::Counting = alloc_count::Counting;

fn out_dir() -> PathBuf {
    std::env::var_os("S4_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("results"))
}

fn run_asrc() -> Vec<Table> {
    let mut an = Analyzer::new(asrc_exp::FFT_N);
    let mut kinds = vec![asrc_exp::custom_default()];
    kinds.extend(asrc_exp::rubato_kinds());
    let mut alias_kinds = kinds.clone();
    alias_kinds.insert(
        1,
        Kind::Custom {
            taps: 64,
            phases: 256,
            rule: asrc::StopRule::StrictNyquist,
        },
    );
    alias_kinds.insert(
        2,
        Kind::Custom {
            taps: 80,
            phases: 256,
            rule: asrc::StopRule::StrictNyquist,
        },
    );
    let step_kinds = vec![kinds[0], kinds[1]];
    vec![
        asrc_exp::selftest(&mut an),
        asrc_exp::design_table(),
        asrc_exp::thdn_table(&kinds, &mut an),
        asrc_exp::ripple_table(&kinds),
        asrc_exp::alias_table(&alias_kinds, &mut an),
        asrc_exp::step_table(&step_kinds),
        asrc_exp::delay_table(&kinds),
        asrc_exp::alloc_table(&kinds),
        asrc_exp::sweep_table(&mut an),
    ]
}

fn locked_table(cfg: &sim::LoopCfg) -> Table {
    let mut an = Analyzer::new(asrc_exp::FFT_N);
    let mut t = Table::new(
        "asrc_locked",
        "TH-1 with rho driven by the locked clock loop (sim, C 480, B 480, baseline jitter; N = 2^20 over the last 22 s of a 90 s run)",
        &[
            "Resampler",
            "Conversion",
            "Lock (s)",
            "rho spread after lock (ppm p-p)",
            "997 Hz THD+N, +-12 bins = +-0.55 Hz notch (dB)",
            "TH-1",
            "997 Hz THD+N, +-2 Hz notch (dB)",
            "TH-1 (+-2 Hz)",
        ],
    );
    let kinds = [asrc_exp::custom_default(), asrc_exp::rubato_kinds()[0]];
    for (fs_in, drift, conv) in [
        (
            48_000u32,
            100.0,
            Conv {
                label: "48k+100ppm->48k (loop)",
                ..CONV_48P
            },
        ),
        (
            44_100,
            -100.0,
            Conv {
                label: "44.1k-100ppm->48k (loop)",
                ..CONV_44
            },
        ),
    ] {
        let (rhos, lock) = clock_exp::locked_rhos(fs_in, drift, cfg);
        let lo = rhos.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = rhos.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let nominal = f64::from(fs_in) / 48_000.0;
        for k in &kinds {
            let (db, db2) = asrc_exp::locked_thdn(k, &conv, &rhos, &mut an);
            t.row(vec![
                k.label(),
                conv.label.into(),
                lock.map_or("none".into(), |l| f(l, 1)),
                f((hi - lo) / nominal * 1e6, 2),
                f(db, 1),
                pass(db <= -100.0),
                f(db2, 1),
                pass(db2 <= -100.0),
            ]);
        }
    }
    t
}

fn run_clock() -> Vec<Table> {
    let cfg = clock_exp::default_cfg();
    let rows = clock_exp::matrix_rows(&cfg);
    let mut summary = clock_exp::summary_table(
        &rows,
        "Scenario matrix summary (96 scenarios: 2 pairs x 2 B x 4 C x 6 drifts)",
        "clock_summary",
    );
    let (l, p, s) = clock_exp::revised_counts(&rows);
    let n = rows.len();
    summary.note(&format!(
        "With the proposed revised limits: lock <= 20 s in {l}/{n}; peak |delta - d| <= 20 ppm in {p}/{n}; rms <= 10 ppm in {s}/{n}."
    ));
    let jrows = clock_exp::jitter_rows(&cfg);
    vec![
        clock_exp::design_table(&cfg),
        clock_exp::th5_table(&cfg),
        clock_exp::w_low_table(),
        summary,
        clock_exp::matrix_table(&rows),
        clock_exp::jitter_table(&jrows),
        clock_exp::render_tolerance_table(&cfg),
        clock_exp::target_policy_table(&cfg),
        clock_exp::loss_table(&cfg),
        locked_table(&cfg),
    ]
}

fn one(a: &[String]) {
    let p = |i: usize, d: f64| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let loss = if p(9, 0.0) > 0.0 {
        Some((30.0, p(9, 0.0)))
    } else {
        None
    };
    let sc = clock_exp::scenario(
        p(2, 48_000.0) as u32,
        p(3, 480.0) as usize,
        p(4, 480.0) as usize,
        p(5, 100.0),
        p(6, 0.0),
        p(7, clock_exp::JIT_ARR_MS),
        p(8, clock_exp::JIT_REN_MS),
        loss,
        clock_exp::default_cfg(),
    );
    let mut sc = sc;
    sc.record = std::env::var_os("S4_TRACE").is_some();
    let mut m = sim::run(&sc);
    let mut nt = 0.0;
    for r in &m.trace.rows {
        if r.0 >= nt {
            println!(
                "{:6.2} d={:8.2} true={:7.2} fill={:7.3} tgt={:7.3} raw={:7.3} mode={} arr={:6.2} ren={:6.2}",
                r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8
            );
            nt += 0.5;
        }
    }
    m.trace = Default::default();
    println!("{m:#?}");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map_or("all", String::as_str);
    let t0 = Instant::now();
    let dir = out_dir();
    let header = |what: &str| {
        format!(
            "# Spike S4 results: {what}\n\nGenerated by `cargo run --release -- {cmd}` in `spikes/s4-clock-asrc`. Seeds are fixed; rerunning reproduces these tables.\n"
        )
    };
    match cmd {
        "asrc" => write_all(&dir, "asrc", &header("ASRC"), &run_asrc()),
        "clock" => write_all(&dir, "clock", &header("clock recovery"), &run_clock()),
        "all" => {
            write_all(&dir, "asrc", &header("ASRC"), &run_asrc());
            write_all(&dir, "clock", &header("clock recovery"), &run_clock());
        }
        "one" => one(&args),
        "rhos" => {
            let (r, _) = clock_exp::locked_rhos(48_000, 100.0, &clock_exp::default_cfg());
            for v in r {
                println!("{:.6}", (v - 1.0) * 1e6);
            }
        }
        "locked" => println!("{}", locked_table(&clock_exp::default_cfg()).markdown()),
        _ => {
            eprintln!("usage: s4-clock-asrc [all|asrc|clock|one ...]");
            std::process::exit(2);
        }
    }
    eprintln!("done in {:.1} s", t0.elapsed().as_secs_f64());
}
