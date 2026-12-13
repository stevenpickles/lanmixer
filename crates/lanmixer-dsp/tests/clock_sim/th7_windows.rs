//! `classify` and `stats` on a hand-built trace (story 8e90fc, PR #58
//! Gate 2): which TH-7 rule of SPEC §5.11 each block falls under. Nothing
//! else in the set tests these two functions on a known trace, so a
//! dropped recovery-window bound or a recovery window opened at the wrong
//! block would pass every simulated run.
//!
//! Render 480 at 48 kHz: 100 blocks per second, 10 ms per block. The lock
//! switch is block `J`; the settle window is the 500 blocks `J ..= J + 499`.
//! A re-buffer in Streaming at block `K` is Priming for `K + 1 ..= K + 4`
//! and Primed at `K + 5`; the recovery window is the 1500 blocks
//! `K + 5 ..= K + 1504`.

use lanmixer_dsp::plc::{Cause, StreamState};

use crate::scenarios::{self, Check, Drift, Stats};
use crate::sim::Trace;
use crate::sim::{self, Blk};

/// The lock-switch block.
const J: usize = 10;
/// The re-buffer block, well after the settle window.
const K: usize = J + 800;
/// Blocks of a trace without a re-buffer, and with one.
const N_PLAIN: usize = J + 1200;
const N_REBUF: usize = K + 5 + 1500 + 20;
/// Tolerance on a peak, ppm.
const TOL: f64 = 1e-6;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Streaming, not tracking, not yet locked.
    Acquiring,
    /// Streaming in tracking.
    Tracking,
    /// The re-buffer block: Streaming to Priming, still tracking.
    Rebuffer,
    /// Priming after the re-buffer.
    Priming,
    /// The Primed block: Priming to Streaming, tracking.
    Primed,
}

/// Every field of a [`Blk`] filled; `setpoint_frames == target_frames` so
/// that no setpoint-ramp window opens.
fn blk(i: usize, phase: Phase, drift_ppm: f64, err_ppm: f64) -> Blk {
    let t_ns = i as u64 * 10_000_000;
    let (before, after, cause, rebuffered) = match phase {
        Phase::Acquiring | Phase::Tracking => {
            (StreamState::Streaming, StreamState::Streaming, None, false)
        }
        Phase::Rebuffer => (
            StreamState::Streaming,
            StreamState::Priming,
            Some(Cause::Rebuffer),
            true,
        ),
        Phase::Priming => (StreamState::Priming, StreamState::Priming, None, false),
        Phase::Primed => (
            StreamState::Priming,
            StreamState::Streaming,
            Some(Cause::Primed),
            false,
        ),
    };
    Blk {
        t_ns,
        before,
        after,
        cause,
        underrun: false,
        rebuffered,
        delta: (drift_ppm + err_ppm) * 1e-6,
        tracking: phase != Phase::Acquiring,
        locked_once: phase != Phase::Acquiring,
        fill_err_ms: None,
        e_f_ms: 0.0,
        target_frames: 480,
        target_ms: 10.0,
        setpoint_frames: 480.0,
        setpoint_ms: 10.0,
        target_capped: false,
        pi_updated: false,
        raw_margin: None,
        raw_above_wlow: None,
        reacquires: 0,
        rho_in: 1.0,
        rho_plan: 1.0,
        rho_adv: 1.0,
        fs_in: 48_000,
        burst: (0, 0),
        yhat_err: None,
        ren_rate_ppm: 0.0,
        pi_hold_s: 0.0,
        pi_t_mode_s: 0.0,
        pi_e_avg_ms: None,
        lock_sigma: 0.0,
        d_hat: 0.0,
        ring_excess_ms: 0.0,
        hold_s: 0.0,
        rebuffer_rule: None,
        prime_skip: None,
    }
}

/// A trace of `n` blocks: acquiring before `J`, tracking from `J`, and with
/// `rebuffer` the re-buffer at `K`. `errs` lists `(block, ppm)` of the
/// trim error `δ − d`; every other block has 0.
fn trace(n: usize, rebuffer: bool, errs: &[(usize, f64)]) -> Trace {
    let mut cfg = scenarios::matrix_config(Drift::Plus100, 480, 480, 1);
    cfg.duration_s = 1.0;
    let mut tr = sim::run(&cfg);
    let drift = |i: usize| cfg.drift_at(i as f64 * 0.01);
    tr.blocks = (0..n)
        .map(|i| {
            let phase = match i {
                _ if i < J => Phase::Acquiring,
                _ if !rebuffer => Phase::Tracking,
                _ if i == K => Phase::Rebuffer,
                _ if i > K && i < K + 5 => Phase::Priming,
                _ if i == K + 5 => Phase::Primed,
                _ => Phase::Tracking,
            };
            let err = errs.iter().find(|e| e.0 == i).map_or(0.0, |e| e.1);
            blk(i, phase, drift(i), err)
        })
        .collect();
    tr
}

fn run(tr: &Trace) -> (Vec<scenarios::Class>, Stats) {
    let cls = scenarios::classify(tr, None);
    let (s, _) = scenarios::stats(tr, &cls, None);
    (cls, s)
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < TOL, "{what}: {a} vs {b}");
}

/// The "TH-7 settle peak" check of `s`.
fn settle_check(s: &Stats) -> Check {
    let mut c = Vec::new();
    scenarios::th7_checks(s, false, &mut c);
    c.into_iter()
        .find(|c| c.th == "TH-7 settle peak")
        .expect("the check exists")
}

#[test]
fn th7_windows_synthetic() {
    // The lock switch is block J and nothing else is one.
    let (cls, _) = run(&trace(N_PLAIN, false, &[]));
    let switches: Vec<usize> = (0..N_PLAIN).filter(|&i| cls[i].lock_switch).collect();
    assert_eq!(switches, [J]);
    assert!(cls.iter().all(|c| !c.refill));

    // Settle window: J and J + 499 are in it, J + 500 is steady.
    let (_, s) = run(&trace(N_PLAIN, false, &[(J, 12.0), (J + 499, 13.0)]));
    near(s.th7_settle_peak, 13.0, "settle window start and end");
    near(s.th7_peak, 0.0, "settle blocks are not steady");
    assert_eq!(s.th7_n, N_PLAIN - (J + 500));
    let (_, s) = run(&trace(N_PLAIN, false, &[(J + 500, 12.0)]));
    near(
        s.th7_settle_peak,
        0.0,
        "J + 500 is not in the settle window",
    );
    near(s.th7_peak, 12.0, "J + 500 is steady");
    assert_eq!(s.th7_n, N_PLAIN - (J + 500));

    // Settle bound: 16 ppm.
    let (_, s) = run(&trace(N_PLAIN, false, &[(J + 10, 17.0)]));
    near(s.th7_settle_peak, 17.0, "settle peak");
    near(s.th7_peak, 0.0, "17 ppm in the settle window is not steady");
    assert!(!settle_check(&s).pass(), "17 ppm fails TH-7 settle peak");
    let (_, s) = run(&trace(N_PLAIN, false, &[(J + 10, 15.0)]));
    near(s.th7_settle_peak, 15.0, "settle peak");
    assert!(settle_check(&s).pass(), "15 ppm passes TH-7 settle peak");

    // Recovery window: opened by the first Streaming block in tracking
    // after the re-buffer, not by the re-buffer block.
    let (cls, s) = run(&trace(N_REBUF, true, &[]));
    let refills: Vec<usize> = (0..N_REBUF).filter(|&i| cls[i].refill).collect();
    assert_eq!(refills, [K + 5]);
    for (i, c) in cls.iter().enumerate().skip(J) {
        let want = !(K..=K + 4).contains(&i);
        assert_eq!(c.after_lock, want, "after_lock of block {i}");
    }
    let steady = (K - (J + 500)) + (N_REBUF - (K + 5 + 1500));
    assert_eq!(s.th7_n, steady);
    let r = K + 5;
    let (_, s) = run(&trace(N_REBUF, true, &[(r + 1499, 12.0)]));
    near(s.th7_settle_peak, 12.0, "last block of the recovery window");
    near(s.th7_peak, 0.0, "recovery blocks are not steady");
    let (_, s) = run(&trace(N_REBUF, true, &[(r + 1500, 12.0)]));
    near(
        s.th7_settle_peak,
        0.0,
        "first block after the recovery window",
    );
    near(s.th7_peak, 12.0, "first steady block after the recovery");
    assert_eq!(s.th7_n, steady);

    // Recovery bound: 16 ppm, outside every settle window.
    let (_, s) = run(&trace(N_REBUF, true, &[(r + 700, 17.0)]));
    near(s.th7_settle_peak, 17.0, "recovery peak");
    near(
        s.th7_peak,
        0.0,
        "17 ppm in the recovery window is not steady",
    );
    near(s.th7_rms, 0.0, "nor in the rms");
    assert!(!settle_check(&s).pass(), "17 ppm fails TH-7 settle peak");

    // Excluded blocks: the re-buffer and its Priming blocks.
    let errs: Vec<(usize, f64)> = (K..=K + 4).map(|i| (i, 500.0)).collect();
    let (_, s) = run(&trace(N_REBUF, true, &errs));
    near(s.th7_settle_peak, 0.0, "excluded: settle peak");
    near(s.th7_peak, 0.0, "excluded: peak");
    near(s.th7_rms, 0.0, "excluded: rms");
    near(s.th7_ramp_peak, 0.0, "excluded: ramp peak");
    assert_eq!(s.th7_n, steady);
}
