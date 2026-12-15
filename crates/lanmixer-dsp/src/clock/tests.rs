//! Unit tests for clock recovery (a24577 acceptance items 1-7 and 9).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;

const MS: u64 = 1_000_000;
const US: u64 = 1_000;
/// Audio time for the `BurstEstimator` tests that predate the carried
/// lateness (efd07a): at least every interval, so the lateness stays 0 and
/// they record their raw intervals as before.
const NO_CARRY: u64 = u64::MAX;

#[track_caller]
fn close(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "{a} vs {b} (tol {tol})");
}

// ---- DLL ------------------------------------------------------------------

#[test]
fn dll_gain_constants() {
    let (k1, k2) = dll_gains();
    close(k1, 0.2147, 5e-5);
    close(k2, 0.02351, 5e-6);
    close(kappa(0.7), 2.048_95, 1e-5);
}

#[test]
fn seed_then_least_squares_start_up() {
    // True rate 48048 frames/s, nominal 48000: the n = 2 least-squares
    // step (k1 = 1, k2 = 1/T) lands on the point and the true rate.
    let mut d = Dll::render(48_000);
    d.measure(0, 0.0);
    assert!(d.has_point());
    assert_eq!(d.points(), 1);
    assert_eq!(d.rate(), 48_000.0);
    assert_eq!(d.eval(0), Some(0.0));
    assert!(d.sigma_r().is_infinite());
    for j in 1..=10u64 {
        d.measure(j * 10 * MS, 480.48 * j as f64);
    }
    // The window (min(16·10 ms, 0.1 s)) closed at j = 10 and stepped its
    // best point (the latest: the true rate is above r).
    assert_eq!(d.points(), 2);
    assert!(d.last_step_least_squares());
    assert_eq!(d.t_p, 90 * MS);
    close(d.p, 480.48 * 9.0, 1e-9);
    close(d.rate(), 48_048.0, 1e-6);
    close(d.age_s(), 0.09, 1e-12);
    assert!(d.sigma_r().is_infinite(), "n < 3");
}

#[test]
fn late_seed_first_step_stays_within_the_rate_bound() {
    // 139eac: the seed point arrives 0.6 ms late (the p99 of the jitter
    // budget), the later points are on time, one spacing apart (all but the
    // first 1 µs late, so the window's best point is the first one after
    // the seed, as in the 139eac reference runs). The first loop step
    // (n = 2: k1 = 1, k2 = 1/T) sees an error of 0.6 ms over one spacing.
    // Unbounded, that moves the rate by 0.6 ms / spacing (6 % to 60 %).
    // The next four loop steps (the following windows) are held to the same
    // two checks. A clamp that covered only the first step is not caught
    // here; `rate_bound_holds_for_any_error` kills it.
    let fs = 48_000.0;
    let lim = fs * DLL_RATE_BOUND * (1.0 + 1e-12);
    let mut bad = Vec::new();
    for spacing in [MS, 2_667 * US, 10 * MS] {
        let truth = |t: u64| fs * t as f64 / 1e9;
        let burst = fs * spacing as f64 / 1e9;
        let mut d = Dll::arrival(48_000);
        // Seed: the frames the line had 0.6 ms before it arrived.
        d.measure(0, truth(0) - fs * 0.0006);
        let mut k = 1u64;
        while d.points() < 6 {
            assert!(k < 1000, "spacing {spacing} ns: fewer than five loop steps");
            let t = k * spacing + if k > 1 { US } else { 0 };
            d.measure(t, truth(k * spacing));
            if d.points() >= 2 {
                let dr = d.rate() - fs;
                let err = d.eval(t).expect("point") - truth(t);
                if dr.abs() > lim || err.abs() > burst {
                    bad.push(format!(
                        "spacing {spacing} ns, step {}: rate {:+.0} ppm, W-hat error {err:.2} frames (burst {burst})",
                        d.points() - 1,
                        dr / fs * 1e6
                    ));
                    break;
                }
            }
            k += 1;
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn rate_bound_holds_for_any_error() {
    // A wild point cannot push either DLL's rate past nominal ± bound.
    for (mut d, nominal) in [
        (Dll::arrival(44_100), 44_100.0),
        (Dll::render(48_000), 48_000.0),
    ] {
        let lim = nominal * DLL_RATE_BOUND * (1.0 + 1e-12);
        d.measure(0, 0.0);
        for j in 1..40u64 {
            let x = if j % 2 == 0 { 1e6 } else { -1e6 } * j as f64;
            d.measure(j * 10 * MS, x);
            assert!((d.rate() - nominal).abs() <= lim, "rate {}", d.rate());
        }
        assert!(d.points() >= 3);
    }
}

#[test]
fn least_squares_hands_over_near_18_6_s() {
    // Points every 10 ms; the first point of each 0.1 s window is the
    // earliest (the others are 1-9 µs late), so the loop steps every 0.1 s.
    let mut d = Dll::render(48_000);
    let mut handover = None;
    for j in 0..3000u64 {
        let n_before = d.points();
        d.measure(j * 10 * MS + (j % 10) * US, 480.0 * j as f64);
        if d.points() > n_before && d.points() >= 2 && !d.last_step_least_squares() {
            handover = Some((d.points(), d.age_s()));
            break;
        }
    }
    let (n, age) = handover.expect("hand-over");
    assert!(
        (18.0..19.2).contains(&age),
        "hand-over at {age} s (n = {n})"
    );
    assert!((180..=190).contains(&n), "n = {n}");
    close(4.0 / dll_gains().0, 18.63, 0.01);
}

#[test]
fn burst_merge_keeps_the_last_measurement() {
    let mut d = Dll::arrival(48_000);
    d.measure(0, 48.0);
    d.measure(200 * US, 96.0);
    d.measure(400 * US, 144.0);
    assert!(!d.has_point(), "the burst is emitted when the next starts");
    // 0.4999 ms after the previous: same burst.
    d.measure(899_900, 192.0);
    assert!(!d.has_point());
    // 0.5 ms after the previous: a new burst; the last one is the point.
    d.measure(1_399_900, 240.0);
    assert!(d.has_point());
    assert_eq!((d.t_p, d.p), (899_900, 192.0));
    assert_eq!(d.last_measurement(), Some(1_399_900));
}

#[test]
fn min_delay_window_steps_the_earliest_point() {
    let mut d = Dll::render(48_000);
    d.measure(0, 0.0);
    // Points 1-9 with one-sided delays; point 4 is the earliest relative
    // to the rate.
    let delays_us = [0, 30, 10, 40, 2, 50, 20, 25, 35, 45];
    for j in 1..10u64 {
        d.measure(j * 10 * MS + delays_us[j as usize] * US, 480.0 * j as f64);
    }
    assert_eq!(d.points(), 1);
    assert_eq!(d.best.map(|b| b.t), Some(40 * MS + 2 * US));
    d.measure(100 * MS, 4800.0);
    assert_eq!(d.points(), 2);
    assert_eq!(d.t_p, 40 * MS + 2 * US);
    // The closing point opened the next window and is its first candidate.
    assert_eq!(d.win_start, 100 * MS);
    assert_eq!(d.best.map(|b| b.t), Some(100 * MS));
    // S: first interval sets it, later ones average with gain 0.05.
    let s = d.spacing_s().expect("S");
    assert!(s > 0.0095 && s < 0.0105, "S = {s}");
}

#[test]
fn sigma_r_formula_and_infinite_until_three_points() {
    // Points every 100 ms: the window is min(16·S, 0.1 s) = 0.1 s, so each
    // point closes the window and steps the previous one.
    //   seed (0, 0): n = 1, r = 48000.
    //   step (0.1 s, 4801), stepped at 0.2 s: e = 4801 − 4800 = 1, n = 2,
    //     T = 0.1, least squares k1 = 1, k2 = 6/(2·3·0.1) = 10, so
    //     p = 4801, r = 48010, σ_e² = 0.05·1 = 0.05.
    //   step (0.2 s, 9604), stepped at 0.3 s: e = 9604 − (4801 + 4801) = 2,
    //     n = 3, T = 0.2, k2 = 6/(3·4·0.1) = 5, so r = 48020,
    //     σ_e² = 0.05 + 0.05·(4 − 0.05) = 0.2475.
    //   σ_r = √0.2475 · √(12/(3·0.2²)) / 48020 = √0.2475 · 10 / 48020
    //       = 1.036013574663286e-4.
    let mut d = Dll::render(48_000);
    for (t, x) in [(0, 0.0), (100 * MS, 4801.0), (200 * MS, 9604.0)] {
        d.measure(t, x);
        assert!(d.sigma_r().is_infinite(), "n < 3");
    }
    assert_eq!(d.points(), 2);
    close(d.rate(), 48_010.0, 1e-9);
    d.measure(300 * MS, 14_406.0);
    assert_eq!(d.points(), 3);
    close(d.rate(), 48_020.0, 1e-9);
    close(d.age_s(), 0.2, 1e-15);
    close(d.var, 0.2475, 1e-15);
    close(d.sigma_r(), 1.036_013_574_663_286e-4, 1e-18);
    assert_eq!(d.snapshot().sigma_r, d.sigma_r());
}

// ---- render gap (a00397) ------------------------------------------------------

/// Device rate of the render-gap tests: 48 kHz +30 ppm, so `r` differs
/// from the nominal rate.
const GAP_FS: f64 = 48_000.0 * (1.0 + 30e-6);
/// Render block of the render-gap tests, frames (10 ms).
const GAP_B: u64 = 480;
/// The render side stops at the first block due at or after this, ns.
const GAP_AT: u64 = 30_000 * MS;
/// Length of a render-gap test run, ns.
const GAP_RUN: u64 = 60_000 * MS;

/// How the render side comes back from a stall.
#[derive(Debug, Clone, Copy)]
enum Comeback {
    /// Every overdue block fires `spacing` ns apart, stamped with its wake
    /// time; `Y` is continuous (the wall-clock WAV sink).
    CatchUp(u64),
    /// As [`Comeback::CatchUp`], but after `after` overdue blocks the next
    /// one comes `pause` ns after its predecessor (9d75c4).
    CatchUpPause {
        spacing: u64,
        pause: u64,
        after: u64,
    },
    /// As [`Comeback::CatchUpPause`] with up to three pauses (87c19f,
    /// 7e8817): after `pauses[k].0` overdue blocks the next one comes
    /// `pauses[k].1` ns after its predecessor. An unused entry is
    /// `(u64::MAX, 0)`.
    CatchUpPauses {
        spacing: u64,
        pauses: [(u64, u64); 3],
    },
    /// One block at the end of the stall, then the period; `Y` carries on,
    /// so the device line moves by the stalled frames (WASAPI).
    FramesLost,
}

/// One render block: wake time, `Y` before the block, the device line at
/// the wake time (frames the device had played by then), and whether the
/// backlog held it back (it fired later than its own wake time).
#[derive(Debug, Clone, Copy)]
struct GapBlock {
    t: u64,
    y: u64,
    line: f64,
    held: bool,
}

/// 10 ms blocks with one-sided wake jitter below 0.2 ms (a fixed LCG), one
/// stall of `stall` ns from [`GAP_AT`], then `comeback`. Also returns the
/// index of the first block after the stall.
fn gap_blocks(stall: u64, comeback: Comeback) -> (Vec<GapBlock>, usize) {
    gap_blocks_at(GAP_FS, stall, comeback)
}

/// [`gap_blocks`] for a device rate of `fs` frames per second.
fn gap_blocks_at(fs: f64, stall: u64, comeback: Comeback) -> (Vec<GapBlock>, usize) {
    gap_blocks_with(fs, GAP_B, stall, comeback)
}

/// [`gap_blocks_at`] with render blocks of `block` frames (87c19f).
fn gap_blocks_with(fs: f64, block: u64, stall: u64, comeback: Comeback) -> (Vec<GapBlock>, usize) {
    let period = block as f64 / fs;
    let mut lcg: u64 = 0x2545_f491_4f6c_dd1d;
    let mut jitter = || {
        lcg = lcg
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (lcg >> 33) % (200 * US)
    };
    let end = GAP_AT + stall;
    let mut out = Vec::new();
    let mut first_after = None;
    let mut shift = 0.0f64;
    let mut last = 0u64;
    let mut j = 0u64;
    let mut overdue = 0u64;
    let mut draining = true;
    loop {
        let due = (j as f64 * period + shift) * 1e9;
        if due as u64 >= GAP_RUN {
            break;
        }
        let normal = due as u64 + jitter();
        let mut held = false;
        let t = if (due as u64) < GAP_AT {
            normal
        } else {
            match comeback {
                Comeback::CatchUp(spacing) => {
                    let slot = if first_after.is_none() {
                        end
                    } else {
                        last + spacing
                    };
                    if normal < slot {
                        held = true;
                        slot
                    } else {
                        normal.max(last)
                    }
                }
                Comeback::CatchUpPause { spacing, .. }
                | Comeback::CatchUpPauses { spacing, .. } => {
                    let pauses = match comeback {
                        Comeback::CatchUpPause { pause, after, .. } => {
                            [(after, pause), (u64::MAX, 0), (u64::MAX, 0)]
                        }
                        Comeback::CatchUpPauses { pauses, .. } => pauses,
                        _ => unreachable!(),
                    };
                    let slot = if first_after.is_none() {
                        end
                    } else if let Some(&(_, pause)) =
                        pauses.iter().find(|&&(after, _)| overdue == after)
                    {
                        last + pause
                    } else {
                        last + spacing
                    };
                    if draining && normal < slot {
                        held = true;
                        overdue += 1;
                        slot
                    } else {
                        draining = false;
                        normal.max(last)
                    }
                }
                Comeback::FramesLost => {
                    if first_after.is_none() {
                        shift += (end - due as u64) as f64 / 1e9;
                        end
                    } else {
                        normal
                    }
                }
            }
        };
        if t >= GAP_AT && first_after.is_none() {
            first_after = Some(out.len());
        }
        let y = j * block;
        let line = (t as f64 / 1e9 - if t >= GAP_AT { shift } else { 0.0 }) * fs;
        out.push(GapBlock { t, y, line, held });
        last = t;
        j += 1;
    }
    (out, first_after.expect("a block after the stall"))
}

/// The end of the catch-up: the first block after `gap` that follows its
/// predecessor by half a period or more.
fn catch_up_end(blocks: &[GapBlock], gap: usize) -> usize {
    (gap + 1..blocks.len())
        .find(|&i| blocks[i].t - blocks[i - 1].t >= 5 * MS)
        .expect("the catch-up ends")
}

/// Runs a [`RenderDll`] over `blocks`; returns, per block, `Ŷ − line` after
/// the block's point (`None` without a point) and `n` after it.
fn run_gap(blocks: &[GapBlock]) -> Vec<(Option<f64>, u64)> {
    let mut d = RenderDll::new(48_000);
    blocks
        .iter()
        .map(|b| {
            d.on_block(b.t, b.y);
            (d.eval(b.t).map(|v| v - b.line), d.dll().points())
        })
        .collect()
}

/// `|Ŷ − Y|` bound from the block with a point again: 0.25 ms of frames.
const GAP_BOUND: f64 = 0.25e-3 * 48_000.0;

/// Checks the render-gap bounds of one run: no loop step from the gap
/// until the DLL has a point again, a point again at most 0.25 s after the
/// catch-up ends, and `|Ŷ − Y|` within [`GAP_BOUND`] from there to the end.
/// Returns `Ŷ − Y` 1 s after the stall, ms.
fn check_gap_run(blocks: &[GapBlock], gap: usize, what: &str) -> f64 {
    let res = run_gap(blocks);
    let end = catch_up_end(blocks, gap);
    let again = (gap..blocks.len())
        .find(|&i| res[i].0.is_some())
        .unwrap_or_else(|| panic!("{what}: never a point again"));
    assert!(again > gap, "{what}: no point at the gap block");
    let after = (blocks[again].t - blocks[end].t) as f64 / 1e9;
    assert!(
        blocks[again].t >= blocks[end].t && after <= 0.25,
        "{what}: point again {after} s after the catch-up end"
    );
    let n_gap = res[gap - 1].1;
    assert!(
        res[gap..again].iter().all(|r| r.1 == n_gap),
        "{what}: a loop step before the phase was set"
    );
    assert_eq!(res[again].1, n_gap, "{what}: setting the phase is no step");
    let worst = res[again..]
        .iter()
        .map(|r| r.0.expect("a point").abs())
        .fold(0.0, f64::max);
    assert!(
        worst <= GAP_BOUND,
        "{what}: |Yhat - Y| {worst} frames from the point again"
    );
    let plus1 = blocks[gap].t + 1000 * MS;
    let k = blocks.iter().position(|b| b.t >= plus1).expect("a block");
    res[k].0.expect("a point 1 s after the stall") / 48.0
}

#[test]
fn render_gap_keeps_rate_and_has_no_point() {
    let (blocks, gap) = gap_blocks(2000 * MS, Comeback::CatchUp(100 * US));
    let mut d = RenderDll::new(48_000);
    for b in &blocks[..gap] {
        d.on_block(b.t, b.y);
    }
    assert!(d.has_point());
    let before = d.dll().clone();
    assert!((before.rate() / GAP_FS - 1.0).abs() < 5e-6, "r has locked");
    let b = blocks[gap];
    d.on_block(b.t, b.y);
    let dll = d.dll();
    assert_eq!(dll.phase(), DllPhase::CatchUp);
    assert!(!d.has_point());
    assert_eq!(d.eval(b.t), None);
    assert!(!dll.snapshot().has_point);
    // r, n, T, σ_e² and S are kept; the window's best point is dropped.
    assert_eq!(dll.rate().to_bits(), before.rate().to_bits());
    assert_eq!(dll.points(), before.points());
    assert_eq!(dll.age_s().to_bits(), before.age_s().to_bits());
    assert_eq!(dll.var.to_bits(), before.var.to_bits());
    assert_eq!(dll.spacing_s(), before.spacing_s());
    assert_eq!(dll.sigma_r().to_bits(), before.sigma_r().to_bits());
    assert_eq!(
        dll.best.map(|p| p.t),
        Some(b.t),
        "the gap point is collected"
    );

    // With fewer than two points (no S), a gap re-initialises: the gap
    // block seeds the DLL.
    let mut d = RenderDll::new(48_000);
    d.on_block(0, 0);
    assert_eq!(d.dll().spacing_s(), None);
    d.on_block(500 * MS, 480);
    assert_eq!(d.dll().phase(), DllPhase::Live);
    assert_eq!(d.dll().points(), 1);
    assert_eq!(d.eval(500 * MS), Some(480.0));
    assert_eq!(d.dll().spacing_s(), None);

    // A new gap during the catch-up starts it over.
    let mut d = RenderDll::new(48_000);
    for b in &blocks[..gap] {
        d.on_block(b.t, b.y);
    }
    d.on_block(b.t, b.y);
    d.on_block(b.t + 100 * US, b.y + GAP_B);
    d.on_block(b.t + 300 * MS, b.y + 2 * GAP_B);
    assert_eq!(d.dll().phase(), DllPhase::CatchUp);
    assert_eq!(d.dll().best.map(|p| p.t), Some(b.t + 300 * MS));
    assert_eq!(d.dll().catch_up_win, None);
}

/// The 8e80f2 scratch table as a regression: `RenderDll` alone, 10 ms
/// blocks, one stall, overdue blocks 20, 100, 300 and 1000 µs apart. On
/// `dev` before a00397 `Ŷ − Y` 1 s after a 2 s stall was −320 to −532 ms
/// (−1102 to −1413 ms for 3 s).
#[test]
fn render_catch_up_burst_does_not_step_the_loop() {
    let mut table = String::new();
    for stall in [1000, 1500, 2000, 3000] {
        for spacing in [20, 100, 300, 1000] {
            let what = format!("stall {stall} ms, overdue blocks {spacing} us apart");
            let (blocks, gap) = gap_blocks(stall * MS, Comeback::CatchUp(spacing * US));
            let plus1 = check_gap_run(&blocks, gap, &what);
            assert!(plus1.abs() <= 0.25, "{what}: Yhat - Y {plus1} ms at +1 s");
            table.push_str(&format!("{what}: Yhat - Y at +1 s {plus1:+.4} ms\n"));
        }
    }
    println!("{table}");
}

#[test]
fn render_gap_with_lost_frames_follows_the_new_line() {
    for stall in [500, 1000, 1500, 2000, 3000] {
        let what = format!("stall {stall} ms, frames lost");
        let (blocks, gap) = gap_blocks(stall * MS, Comeback::FramesLost);
        let plus1 = check_gap_run(&blocks, gap, &what);
        assert!(plus1.abs() <= 0.25, "{what}: Yhat - Y {plus1} ms at +1 s");
    }
}

#[test]
fn render_interval_below_the_gap_bound_is_unchanged() {
    // A 99 ms interval takes the old path: the render DLL's state equals
    // that of the plain DLL (the `dev` code path) after every block.
    let (blocks, _) = gap_blocks(99 * MS, Comeback::CatchUp(100 * US));
    let mut r = RenderDll::new(48_000);
    let mut d = Dll::render(48_000);
    let mut longest = 0;
    let mut prev = None;
    for b in &blocks {
        r.on_block(b.t, b.y);
        d.measure(b.t, b.y as f64);
        assert_eq!(format!("{:?}", r.dll()), format!("{d:?}"), "at {}", b.t);
        if let Some(p) = prev {
            longest = longest.max(b.t - p);
        }
        prev = Some(b.t);
    }
    assert!((99 * MS..RENDER_GAP_NS).contains(&longest), "{longest}");
    assert_eq!(r.dll().phase(), DllPhase::Live);
}

// ---- irregular catch-ups (9d75c4) --------------------------------------------

/// The true end of the catch-up: the first block after `gap` that the
/// backlog did not hold back.
fn true_end(blocks: &[GapBlock], gap: usize) -> usize {
    (gap + 1..blocks.len())
        .find(|&i| !blocks[i].held)
        .expect("the catch-up ends")
}

/// One run measured from the true end `end`: the block with a point again
/// and its distance from `end`, s; the largest `|Ŷ − Y|` from that block to
/// the end of the run, frames; `Ŷ − Y` 1 s after `end`, ms; whether the
/// loop stepped before the phase was set.
struct Outcome {
    again_s: f64,
    worst: f64,
    plus1_ms: f64,
    stepped: bool,
}

fn outcome(blocks: &[GapBlock], gap: usize, end: usize) -> Outcome {
    let res = run_gap(blocks);
    let again = (gap..blocks.len()).find(|&i| res[i].0.is_some());
    let Some(again) = again else {
        return Outcome {
            again_s: f64::INFINITY,
            worst: f64::INFINITY,
            plus1_ms: f64::NAN,
            stepped: false,
        };
    };
    let n_gap = res[gap - 1].1;
    let plus1 = blocks[end].t + 1000 * MS;
    let k = blocks.iter().position(|b| b.t >= plus1).expect("a block");
    Outcome {
        again_s: (blocks[again].t as f64 - blocks[end].t as f64) / 1e9,
        worst: res[again..]
            .iter()
            .map(|r| r.0.map_or(f64::INFINITY, f64::abs))
            .fold(0.0, f64::max),
        plus1_ms: res[k].0.map_or(f64::NAN, |v| v / 48.0),
        stepped: res[gap..=again].iter().any(|r| r.1 != n_gap),
    }
}

/// The Gate 2 probe of PR #109 as a regression, with two controls:
/// `RenderDll` alone, 10 ms blocks at exactly 48 kHz, one stall, then a
/// catch-up that pauses once (after half of the blocks overdue at the end
/// of the stall) or is uniform at or just below `S/2`. With the end test of
/// ddaf13b (a window opened by the first interval of `S/2` or more)
/// `Ŷ − Y` 1 s after the true end was −176, −637, −597 and −1263 ms in the
/// four probe rows. A point again at most
/// 0.25 s after the true end (none before it), and `|Ŷ − Y|` within
/// [`GAP_BOUND`] from there to the end of the run (1 s later included).
#[test]
fn irregular_catch_up_keeps_the_device_line() {
    let pause = |stall: u64, spacing: u64| Comeback::CatchUpPause {
        spacing: spacing * US,
        pause: 6 * MS,
        after: stall / 20,
    };
    // `S/2` at the gap, rounded up to whole ns: with the wake jitter `S`
    // is within a few µs of the period, and the old end test opened the
    // window at the first catch-up interval only when it was `S/2` or more.
    let (pre, gap) = gap_blocks_at(48_000.0, 2000 * MS, Comeback::CatchUp(5000 * US));
    let mut d = RenderDll::new(48_000);
    for b in &pre[..gap] {
        d.on_block(b.t, b.y);
    }
    let half_s = (d.dll().spacing_s().expect("S") * 1e9 / 2.0).ceil() as u64;
    assert!(half_s.abs_diff(5000 * US) < 10 * US, "S/2 = {half_s} ns");
    let rows = [
        ("2 s, 1000 us + 6 ms pause", 2000, pause(2000, 1000)),
        ("2 s, 2000 us + 6 ms pause", 2000, pause(2000, 2000)),
        ("3 s, 1000 us + 6 ms pause", 3000, pause(3000, 1000)),
        (
            "2 s, uniform S/2 (5000 us)",
            2000,
            Comeback::CatchUp(half_s),
        ),
        ("2 s, uniform 4900 us", 2000, Comeback::CatchUp(4900 * US)),
        ("2 s, 300 us + 6 ms pause", 2000, pause(2000, 300)),
    ];
    let mut table = String::new();
    let mut failed = Vec::new();
    for (what, stall, comeback) in rows {
        let (blocks, gap) = gap_blocks_at(48_000.0, stall * MS, comeback);
        let end = true_end(&blocks, gap);
        let o = outcome(&blocks, gap, end);
        table.push_str(&format!(
            "{what}: point again {:+.3} s after the true end, max |Yhat - Y| {:.4} ms, \
             Yhat - Y at +1 s {:+.4} ms\n",
            o.again_s,
            o.worst / 48.0,
            o.plus1_ms
        ));
        if !(0.0..=0.25).contains(&o.again_s) || o.worst > GAP_BOUND || o.stepped {
            failed.push(what);
        }
    }
    println!("{table}");
    assert!(failed.is_empty(), "failed: {failed:?}\n{table}");
}

/// A device that delivers its callbacks in pairs (intervals alternating
/// near 0 and two periods) after a frames-lost gap: the pair partner of
/// the point that opens the window is not a draining backlog, so the DLL
/// has a point again within 0.25 s of the gap block.
#[test]
fn paired_callbacks_leave_the_catch_up() {
    let period = GAP_B as f64 / GAP_FS;
    let stall = 500 * MS;
    let mut d = RenderDll::new(48_000);
    let mut shift = 0.0f64;
    let mut gap_t = None;
    let mut again = None;
    let mut j = 0u64;
    loop {
        // Pairs: the first callback at the pair's due time, the second
        // 50 µs later; frames lost from the first pair due in the stall.
        let pair = j / 2;
        let mut due = (pair as f64 * 2.0 * period + shift) * 1e9;
        if gap_t.is_none() && due as u64 >= GAP_AT {
            shift += (GAP_AT + stall) as f64 / 1e9 - due / 1e9;
            due = (pair as f64 * 2.0 * period + shift) * 1e9;
        }
        let t = due as u64 + (j % 2) * 50 * US + (j * 7919 % 13) * US;
        if t >= GAP_RUN {
            break;
        }
        let win = d.dll.catch_up_win;
        d.on_block(t, j * GAP_B);
        // 87c19f: once open, the window is never restarted.
        if let (Some(w), Some(now)) = (win, d.dll.catch_up_win) {
            assert_eq!(now, w, "the open window restarted at {t}");
        }
        if t >= GAP_AT && gap_t.is_none() {
            gap_t = Some(t);
            assert_eq!(d.dll().phase(), DllPhase::CatchUp, "the gap is seen");
        }
        if gap_t.is_some() && again.is_none() && d.has_point() {
            again = Some(t);
        }
        j += 1;
    }
    let (g, a) = (gap_t.expect("a gap"), again.expect("a point again"));
    let after = (a - g) as f64 / 1e9;
    assert!(after <= 0.25, "point again {after} s after the gap block");
}

/// A new gap during a restarted window starts the catch-up over, and a
/// re-phase, a re-initialisation and a device (re)open clear the restart
/// reference.
#[test]
fn gap_during_a_restarted_window_starts_over() {
    let (blocks, gap) = gap_blocks(
        2000 * MS,
        Comeback::CatchUpPause {
            spacing: 1000 * US,
            pause: 6 * MS,
            after: 100,
        },
    );
    let mut d = RenderDll::new(48_000);
    let mut restarted = None;
    for (i, b) in blocks.iter().enumerate() {
        let before = d.dll.catch_up_win;
        d.on_block(b.t, b.y);
        if before.is_some() && d.dll.catch_up_win.is_some_and(|w| Some(w) != before) {
            restarted = Some(i);
            break;
        }
    }
    let i = restarted.expect("the window restarts");
    assert!(i > gap);
    assert_eq!(d.dll.phase(), DllPhase::CatchUp);
    assert_eq!(d.dll.catch_up_win, Some(blocks[i].t));
    assert_eq!(d.dll.catch_up_ref.map(|p| p.t), Some(blocks[i].t));

    // A new gap: the catch-up starts over from the new gap point.
    let mut g = d.clone();
    let t = blocks[i].t + 300 * MS;
    g.on_block(t, blocks[i].y + GAP_B);
    assert_eq!(g.dll.phase(), DllPhase::CatchUp);
    assert_eq!(g.dll.catch_up_win, None);
    assert_eq!(g.dll.catch_up_ref, None);
    assert_eq!(g.dll.best.map(|p| p.t), Some(t));

    let mut r = d.clone();
    r.dll.rephase();
    assert_eq!(r.dll.phase(), DllPhase::Rephased);
    assert_eq!(r.dll.catch_up_win, None);
    assert_eq!(r.dll.catch_up_ref, None);

    let mut r = d.clone();
    r.dll.reinit(48_000.0);
    assert_eq!(r.dll.phase(), DllPhase::Empty);
    assert_eq!(r.dll.catch_up_ref, None);

    let mut r = d.clone();
    r.on_device_open(48_000);
    assert_eq!(r.dll.phase(), DllPhase::Empty);
    assert_eq!(r.dll.catch_up_win, None);
    assert_eq!(r.dll.catch_up_ref, None);
}

// ---- a second pause in the catch-up (87c19f) ---------------------------------

/// Judges `rows` as [`irregular_catch_up_keeps_the_device_line`] judges its
/// rows (exact 48 kHz line, 2 s stall, from the true end); returns the
/// printed table and the rows that fail.
fn judge_irregular(rows: &[(&'static str, u64, Comeback)]) -> (String, Vec<&'static str>) {
    judge_irregular_stall(rows, 2000)
}

/// [`judge_irregular`] after a stall of `stall_ms` ms (3c5627: a catch-up
/// near the period needs a short stall to end within the run).
fn judge_irregular_stall(
    rows: &[(&'static str, u64, Comeback)],
    stall_ms: u64,
) -> (String, Vec<&'static str>) {
    let mut table = String::new();
    let mut failed = Vec::new();
    for &(what, block, comeback) in rows {
        let (blocks, gap) = gap_blocks_with(48_000.0, block, stall_ms * MS, comeback);
        let end = true_end(&blocks, gap);
        let o = outcome(&blocks, gap, end);
        table.push_str(&format!(
            "{what}: point again {:+.3} s after the true end, max |Yhat - Y| {:.4} ms, \
             Yhat - Y at +1 s {:+.4} ms\n",
            o.again_s,
            o.worst / 48.0,
            o.plus1_ms
        ));
        if !(0.0..=0.25).contains(&o.again_s) || o.worst > GAP_BOUND || o.stepped {
            failed.push(what);
        }
    }
    (table, failed)
}

/// A catch-up with pauses of `ms` ms after `after` overdue blocks each.
fn pauses(spacing_us: u64, p: &[(u64, u64)]) -> Comeback {
    let mut pauses = [(u64::MAX, 0); 3];
    for (k, &(after, ms)) in p.iter().enumerate() {
        pauses[k] = (after, ms * MS);
    }
    Comeback::CatchUpPauses {
        spacing: spacing_us * US,
        pauses,
    }
}

/// The Gate 2 probe of PR #118 (P1 to P5), the rows Gate 1 predicted (P6,
/// P7) and three controls: `RenderDll` alone, exact 48 kHz line, 2 s stall,
/// a catch-up with a pause of `pause_len` or more. Before 87c19f the window
/// closed on a point late by the backlog left: `Ŷ − Y` 1 s after the true
/// end −407, −1011, −790, −1068 and −754 ms in P1 to P5 with this
/// generator (the PR #118 probe, a different generator, had −362 to
/// −527 ms). Judged as
/// [`irregular_catch_up_keeps_the_device_line`]; also two pauses of
/// `pause_len` or more where the second comes after the first is won back.
/// Since 7e8817 also a second pause of `pause_len` or more before the first
/// is won back (the pause re-base on credit). Since 3c5627 also a pause
/// shorter than `pause_len` in a slow catch-up (the drop re-base). The
/// residual rows (three pauses before the first is won back; a second
/// pause on the block where the first is won back exactly, with the next
/// block closer than `S/2`; and the 3c5627 gaps G1 to G3) are printed, not
/// asserted (SPEC §5.6.2, the *Limit* bullets).
#[test]
fn second_pause_keeps_the_device_line() {
    let rows = [
        (
            "P1 480, 9000 us, 70 ms after 100",
            480,
            pauses(9000, &[(100, 70)]),
        ),
        (
            "P2 480, 6000 us, 96 ms after 100",
            480,
            pauses(6000, &[(100, 96)]),
        ),
        (
            "P3 128, 300 us, 5 ms after 200, 50 ms after 400",
            128,
            pauses(300, &[(200, 5), (400, 50)]),
        ),
        (
            "P4 128, 1500 us, 50 ms after 300",
            128,
            pauses(1500, &[(300, 50)]),
        ),
        (
            "P5 256, 300 us, 5 ms after 100, 90 ms after 200",
            256,
            pauses(300, &[(100, 5), (200, 90)]),
        ),
        (
            "P6 128, 1000 us, 90 ms after 300",
            128,
            pauses(1000, &[(300, 90)]),
        ),
        (
            "P7 480, 9000 us, 70 ms after 102",
            480,
            pauses(9000, &[(102, 70)]),
        ),
        (
            "P7 480, 8000 us, 70 ms after 100",
            480,
            pauses(8000, &[(100, 70)]),
        ),
        (
            "control 128, 300 us, 50 ms after 300",
            128,
            pauses(300, &[(300, 50)]),
        ),
        (
            "control 480, 1000 us, 6 ms after 50, 30 ms after 100",
            480,
            pauses(1000, &[(50, 6), (100, 30)]),
        ),
        (
            "control 480, uniform 9000 us",
            480,
            Comeback::CatchUp(9000 * US),
        ),
        // Two pauses of `pause_len` or more, the second after the first
        // has been won back (Gate 2 round 2 of PR #123).
        (
            "two 128, 300 us, 50 ms after 200 and 225",
            128,
            pauses(300, &[(200, 50), (225, 50)]),
        ),
        (
            "two 128, 300 us, 50 ms after 200 and 400",
            128,
            pauses(300, &[(200, 50), (400, 50)]),
        ),
        // These two also pass with every second pause refused (checked in
        // 7e8817): the pause is shorter than the window and the 1000 µs
        // blocks win the pause back within it, so draining restarts carry
        // them. The rows above and the one below need the re-base.
        (
            "two 480, 1000 us, 70 ms after 50 and 53",
            480,
            pauses(1000, &[(50, 70), (53, 70)]),
        ),
        (
            "two 480, 1000 us, 70 ms after 50 and 60",
            480,
            pauses(1000, &[(50, 70), (60, 70)]),
        ),
        (
            "two 480, 9000 us, 70 ms after 100 and 170",
            480,
            pauses(9000, &[(100, 70), (170, 70)]),
        ),
        // A second pause of `pause_len` or more before the first is won
        // back (7e8817): the gain test refuses it, the pause re-base on
        // credit takes it. Before 7e8817 these closed the window on a late
        // point (`Ŷ − Y` at +1 s −1108, −1107, −1176 and −400 ms).
        (
            "close 128, 300 us, 50 ms after 200 and 210",
            128,
            pauses(300, &[(200, 50), (210, 50)]),
        ),
        (
            "close 256, 300 us, 90 ms after 100 and 110",
            256,
            pauses(300, &[(100, 90), (110, 90)]),
        ),
        (
            "close 480, 5000 us, 60 ms after 50 and 55",
            480,
            pauses(5000, &[(50, 60), (55, 60)]),
        ),
        (
            "close 480, 9000 us, 70 ms after 100 and 130",
            480,
            pauses(9000, &[(100, 70), (130, 70)]),
        ),
        // The second pause moved (7e8817), from the block after the first
        // to after it is won back (the backlog of the first is won back at
        // 221 and 161); and the unit form of the slow sim case.
        (
            "align 128, 300 us, 50 ms after 200 and 201",
            128,
            pauses(300, &[(200, 50), (201, 50)]),
        ),
        (
            "align 128, 300 us, 50 ms after 200 and 205",
            128,
            pauses(300, &[(200, 50), (205, 50)]),
        ),
        (
            "align 128, 300 us, 50 ms after 200 and 215",
            128,
            pauses(300, &[(200, 50), (215, 50)]),
        ),
        (
            "align 128, 300 us, 50 ms after 200 and 220",
            128,
            pauses(300, &[(200, 50), (220, 50)]),
        ),
        (
            "align 480, 9000 us, 70 ms after 100 and 101",
            480,
            pauses(9000, &[(100, 70), (101, 70)]),
        ),
        (
            "align 480, 9000 us, 70 ms after 100 and 150",
            480,
            pauses(9000, &[(100, 70), (150, 70)]),
        ),
        (
            "align 480, 9000 us, 70 ms after 100 and 160",
            480,
            pauses(9000, &[(100, 70), (160, 70)]),
        ),
        (
            "align 480, 8000 us, 70 ms after 100 and 120",
            480,
            pauses(8000, &[(100, 70), (120, 70)]),
        ),
        // A pause shorter than `pause_len` in a slow catch-up (3c5627): the
        // point after the pause is a drop point, and the next block, about
        // a spacing later, re-bases the window (the drop re-base). Before
        // 3c5627 these closed the window on a late point (`Ŷ − Y` at +1 s
        // −399.9, −402.0, −403.0, −734.3, −746.4 and −1058.1 ms; the 10 ms
        // row passed). Then the pause one to four blocks later, two short
        // pauses, a short and a long pause in both orders, and the second
        // pause on the block where the first is won back exactly (a refused
        // pause point is a drop point too).
        (
            "short 480, 9000 us, 20 ms after 100",
            480,
            pauses(9000, &[(100, 20)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 100",
            480,
            pauses(9000, &[(100, 30)]),
        ),
        (
            "short 480, 9000 us, 45 ms after 100",
            480,
            pauses(9000, &[(100, 45)]),
        ),
        (
            "short 480, 8000 us, 30 ms after 100",
            480,
            pauses(8000, &[(100, 30)]),
        ),
        (
            "short 480, 8000 us, 45 ms after 100",
            480,
            pauses(8000, &[(100, 45)]),
        ),
        (
            "short 128, 1500 us, 10 ms after 300",
            128,
            pauses(1500, &[(300, 10)]),
        ),
        (
            "short 128, 1500 us, 20 ms after 300",
            128,
            pauses(1500, &[(300, 20)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 101",
            480,
            pauses(9000, &[(101, 30)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 102",
            480,
            pauses(9000, &[(102, 30)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 103",
            480,
            pauses(9000, &[(103, 30)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 104",
            480,
            pauses(9000, &[(104, 30)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 100 and 110",
            480,
            pauses(9000, &[(100, 30), (110, 30)]),
        ),
        (
            "short 128, 1500 us, 20 ms after 300 and 310",
            128,
            pauses(1500, &[(300, 20), (310, 20)]),
        ),
        (
            "short 480, 9000 us, 30 ms after 100, 70 ms after 110",
            480,
            pauses(9000, &[(100, 30), (110, 70)]),
        ),
        (
            "short 480, 9000 us, 70 ms after 100, 30 ms after 110",
            480,
            pauses(9000, &[(100, 70), (110, 30)]),
        ),
        (
            "short 480, 9000 us, 70 ms after 100 and 161",
            480,
            pauses(9000, &[(100, 70), (161, 70)]),
        ),
    ];
    let residual = [
        // Three pauses of `pause_len` or more before the first is won back
        // (7e8817): the credit is spent at the second, the third is
        // refused the re-base (no gain yet) and is not draining.
        (
            "residual 128, 300 us, 50 ms after 200, 205 and 210",
            128,
            pauses(300, &[(200, 50), (205, 50), (210, 50)]),
        ),
        (
            "residual 480, 9000 us, 70 ms after 100, 120 and 140",
            480,
            pauses(9000, &[(100, 70), (120, 70), (140, 70)]),
        ),
        // A second pause whose predecessor is on the best point of the
        // first re-base, the block where the backlog of the first pause is
        // won back exactly (7e8817), and the next block closer than `S/2`
        // (no drop re-base): the same points as a uniform burst.
        (
            "residual 128, 300 us, 50 ms after 200 and 221",
            128,
            pauses(300, &[(200, 50), (221, 50)]),
        ),
        // G3 (3c5627): a third short pause before the best point has gained
        // half a period on the best point at the first (the credit is
        // spent at the second).
        (
            "residual G3 480, 9000 us, 20 ms after 100, 102 and 104",
            480,
            pauses(9000, &[(100, 20), (102, 20), (104, 20)]),
        ),
    ];
    // G1 and G2 (3c5627), after a 400 ms stall so that a catch-up near the
    // period ends within the run. G1: a pause below
    // `CATCH_UP_DROP_SPACINGS·S` in a catch-up slower than about 0.91·S per
    // block is no drop point. G2: near the *Limit* speed the window is due
    // at the drop point itself and closes there.
    let residual_short = [
        (
            "residual G1 480, 9300 us, 14 ms after 30 (400 ms stall)",
            480,
            pauses(9300, &[(30, 14)]),
        ),
        (
            "residual G1 480, 9100 us, 14 ms after 30 (400 ms stall)",
            480,
            pauses(9100, &[(30, 14)]),
        ),
        (
            "residual G2 480, 9400 us, 45 ms after 26 (400 ms stall)",
            480,
            pauses(9400, &[(26, 45)]),
        ),
        (
            "residual G2 480, 9300 us, 45 ms after 24 (400 ms stall)",
            480,
            pauses(9300, &[(24, 45)]),
        ),
    ];
    let (table, failed) = judge_irregular(&rows);
    let (res_table, mut res_failed) = judge_irregular(&residual);
    let (short_table, short_failed) = judge_irregular_stall(&residual_short, 400);
    res_failed.extend(short_failed);
    println!("{table}{res_table}{short_table}residual rows outside the bounds: {res_failed:?}");
    assert!(failed.is_empty(), "failed: {failed:?}\n{table}");
}

/// Every position of a second pause of `pause_len` or more, from the block
/// after the first pause to well after the first is won back (7e8817): at
/// most one position fails per row, the block where the backlog of the
/// first pause is won back exactly (its predecessor is on the best point of
/// the first re-base, as on a uniform burst device). With the predecessor
/// test of Gate 1 (half a period behind the best point) 1 to 11 positions
/// failed per row, about one period of backlog around that block; before
/// 7e8817 every position up to it failed. Since 3c5627 the 480 frame rows
/// at 8000 and 9000 µs fail nowhere (they failed at 131 and 161): the
/// refused pause point is a drop point and the next block, a spacing
/// later, re-bases on credit.
#[test]
fn second_pause_fails_only_where_the_first_is_won_back() {
    let cfgs: [(u64, u64, u64, u64, u64); 6] = [
        (128, 300, 200, 50, 60),
        (256, 300, 100, 90, 60),
        (480, 5000, 50, 60, 40),
        (480, 8000, 100, 70, 60),
        (480, 9000, 100, 70, 90),
        (128, 1000, 300, 90, 60),
    ];
    let mut table = String::new();
    let mut over = Vec::new();
    for (block, spacing, first, ms, span) in cfgs {
        let failed: Vec<u64> = (first + 1..=first + span)
            .filter(|&k| {
                let (blocks, gap) = gap_blocks_with(
                    48_000.0,
                    block,
                    2000 * MS,
                    pauses(spacing, &[(first, ms), (k, ms)]),
                );
                let o = outcome(&blocks, gap, true_end(&blocks, gap));
                !(0.0..=0.25).contains(&o.again_s) || o.worst > GAP_BOUND || o.stepped
            })
            .collect();
        table.push_str(&format!(
            "{block}, {spacing} us, {ms} ms after {first}, second after {}..={}: fails at {failed:?}
",
            first + 1,
            first + span
        ));
        if failed.len() > 1 {
            over.push((block, spacing));
        }
    }
    println!("{table}");
    assert!(
        over.is_empty(),
        "more than one position fails: {over:?}
{table}"
    );
}

/// Moves the blocks from `i0` on as a device that pauses: block `i0` comes
/// `pause` after its predecessor, then every block that is overdue fires
/// 100 µs after the previous one; the device line follows the wake times.
fn pause_at(blocks: &mut [GapBlock], fs: f64, i0: usize, pause: u64) {
    let mut cursor = blocks[i0 - 1].t + pause;
    for b in &mut blocks[i0..] {
        if b.t >= cursor {
            break;
        }
        b.line += (cursor - b.t) as f64 / 1e9 * fs;
        b.t = cursor;
        cursor += 100 * US;
    }
}

/// A device back on its period (after a frames-lost gap, and after a
/// catch-up that has caught up) that pauses once for 60 ms while the window
/// after the catch-up is open, then fires the overdue blocks 100 µs apart:
/// the pause restarts the window (one more window), and the DLL has a
/// point again within 0.25 s of the true end, on the device line.
#[test]
fn pause_on_period_costs_at_most_a_window() {
    for (what, comeback) in [
        ("frames lost", Comeback::FramesLost),
        ("caught-up catch-up", Comeback::CatchUp(100 * US)),
    ] {
        let (mut blocks, gap) = gap_blocks(2000 * MS, comeback);
        let end = true_end(&blocks, gap);
        // The window opens at the first block that is not held back (or
        // at the block after the frames-lost gap block); pause 3 blocks on.
        let i0 = end + 3;
        let mut d = RenderDll::new(48_000);
        for b in &blocks[..i0] {
            d.on_block(b.t, b.y);
        }
        assert!(d.dll.catch_up_win.is_some(), "{what}: the window is open");
        pause_at(&mut blocks, GAP_FS, i0, 60 * MS);
        let o = outcome(&blocks, gap, end);
        println!(
            "{what}: point again {:+.3} s after the true end, max |Yhat - Y| {:.4} ms",
            o.again_s,
            o.worst / 48.0
        );
        assert!(
            (0.0..=0.25).contains(&o.again_s),
            "{what}: point again {} s",
            o.again_s
        );
        assert!(
            o.worst <= GAP_BOUND,
            "{what}: |Yhat - Y| {} frames",
            o.worst
        );
        assert!(!o.stepped, "{what}: a loop step before the phase was set");
    }
}

/// Bursts longer than 4: a point again at most this long after the gap
/// block, s. Measured 0.053 to 0.300 s; the rule before 87c19f took 0.03
/// to 0.27 s (Gate 2 probe of PR #123).
const BURST_AGAIN_S: f64 = 0.35;

/// [`paired_callbacks_leave_the_catch_up`] with bursts of `n` callbacks
/// (`n − 1` intervals of 50 µs, then `n` periods) of `block` frames at
/// 48 kHz +30 ppm; returns the time from the gap block to the point
/// again, s (`None` if there is none by the end of the run), and how often
/// the open window restarted.
fn burst_run(n: u64, block: u64) -> (Option<f64>, u32) {
    let period = block as f64 / GAP_FS;
    let stall = 500 * MS;
    let mut d = RenderDll::new(48_000);
    let mut shift = 0.0f64;
    let mut gap_t = None;
    let mut again = None;
    let mut j = 0u64;
    let mut restarts = 0;
    loop {
        let burst = j / n;
        let mut due = (burst as f64 * n as f64 * period + shift) * 1e9;
        if gap_t.is_none() && due as u64 >= GAP_AT {
            shift += (GAP_AT + stall) as f64 / 1e9 - due / 1e9;
            due = (burst as f64 * n as f64 * period + shift) * 1e9;
        }
        let t = due as u64 + (j % n) * 50 * US + (j * 7919 % 13) * US;
        if t >= GAP_RUN {
            break;
        }
        let win = d.dll.catch_up_win;
        d.on_block(t, j * block);
        if let (Some(w), Some(now)) = (win, d.dll.catch_up_win) {
            restarts += u32::from(now != w);
        }
        if t >= GAP_AT && gap_t.is_none() {
            gap_t = Some(t);
            assert_eq!(d.dll().phase(), DllPhase::CatchUp, "the gap is seen");
        }
        if gap_t.is_some() && again.is_none() && d.has_point() {
            again = Some(t);
        }
        j += 1;
    }
    let g = gap_t.expect("a gap");
    (again.map(|a| (a - g) as f64 / 1e9), restarts)
}

/// A device that delivers its callbacks in bursts after a frames-lost gap
/// (87c19f). Bursts of 4 at 480, 128 and 960 frames stay below `pause_len`:
/// the window, once open, never restarts and the DLL has a point again
/// within 0.25 s of the gap block. Longer bursts (5, 6, 8, 9 and 16 at
/// 128, 256 and 480 frames, 5 at 960) start with a pause point, which
/// re-bases the window once; the next burst's first point is a pause point
/// too, but the best point has not gained on the burst before, so it does
/// not re-base and the window closes. Without that gate (Gate 2 of PR
/// #123) the window restarted at every burst and the DLL never had a point
/// again. Bursts of 16 at 480 frames are left out: each burst interval
/// (160 ms) is itself a render gap.
#[test]
fn burst_callbacks_leave_the_catch_up() {
    let mut table = String::new();
    for block in [480, 128, 960] {
        let (after, restarts) = burst_run(4, block);
        table.push_str(&format!(
            "bursts of 4, B{block}: point again {after:?} s, {restarts} restarts\n"
        ));
        assert_eq!(
            restarts, 0,
            "bursts of 4, B{block}: the open window restarted"
        );
        assert!(
            after.is_some_and(|a| a <= 0.25),
            "bursts of 4, B{block}: point again {after:?} s after the gap block"
        );
    }
    let mut rows: Vec<(u64, u64)> = Vec::new();
    for block in [128, 256, 480] {
        for n in [5, 6, 8, 9, 16] {
            if n * block < 16 * 480 {
                rows.push((n, block));
            }
        }
    }
    rows.push((5, 960));
    let mut failed = Vec::new();
    for (n, block) in rows {
        let (after, restarts) = burst_run(n, block);
        table.push_str(&format!(
            "bursts of {n}, B{block}: point again {after:?} s, {restarts} restarts\n"
        ));
        if !after.is_some_and(|a| a <= BURST_AGAIN_S) {
            failed.push((n, block));
        }
    }
    println!("{table}");
    assert!(
        failed.is_empty(),
        "no point within {BURST_AGAIN_S} s: {failed:?}\n{table}"
    );
}

/// Mixed bursts: a point again at most this long after the gap block, s
/// (7e8817). Before 7e8817 0.056 to 0.31 s at 0 and 300 µs start jitter.
/// The bound holds for the 40 rows of [`mixed_bursts_leave_the_catch_up`]
/// only: two patterns of the Gate 2 probes at 5 ms start jitter, printed
/// there as margin rows, are at 0.5939 s (`[16, 13, 8]` at 256 frames,
/// 0.2697 s before 7e8817) and 0.6335 s (`[21, 7, 16, 17]` at 128 frames,
/// the same before). Story 3c5627 (the drop re-base) re-checked them:
/// unchanged, 0.5939 s and 0.6335 s. It moved five of the 40 rows, a burst
/// followed by single callbacks (a drop point, then a callback a spacing
/// later): `[8, 1, 1, 1]` at 128 frames 0.0560, 0.0560 and 0.0562 s to
/// 0.1147, 0.1148 and 0.1156 s (0, 300 and 3000 µs), `[6, 1, 1]` at 480
/// frames 0.2200 and 0.2200 s to 0.3000 and 0.3002 s (0 and 300 µs).
const MIXED_BURST_AGAIN_S: f64 = 0.6;

/// A device that delivers its callbacks in bursts whose sizes cycle
/// through `sizes` (50 µs apart within a burst; the next burst starts the
/// burst's frames later), `block` frames at exactly 48 kHz, after a 500 ms
/// frames-lost gap from [`GAP_AT`]. Burst `k` starts up to `jitter` ns late
/// (an arithmetic sequence, `(7919·k mod 13)/13` of it). Returns the time
/// from the gap block to the point again, s (`None` if there is none by
/// the end of the run). From the Gate 2 probe of PR #123 (87c19f).
fn mixed_burst_run(sizes: &[u64], block: u64, jitter: u64) -> Option<f64> {
    let period = block as f64 / 48_000.0;
    let mut d = RenderDll::new(48_000);
    let (mut gap_t, mut again) = (None, None);
    let (mut j, mut k, mut start, mut gapped, mut last) = (0u64, 0u64, 0.0f64, false, 0u64);
    loop {
        let n = sizes[k as usize % sizes.len()];
        if !gapped && start * 1e9 >= GAP_AT as f64 {
            start += 0.5;
            gapped = true;
        }
        let base = (start * 1e9) as u64 + (k * 7919 % 13) * jitter / 13;
        for i in 0..n {
            let t = (base + i * 50 * US).max(last + 20 * US);
            if t >= GAP_RUN {
                let g = gap_t.expect("a gap");
                return again.map(|a: u64| (a - g) as f64 / 1e9);
            }
            d.on_block(t, j * block);
            last = t;
            if gapped && gap_t.is_none() {
                gap_t = Some(t);
                assert_eq!(d.dll().phase(), DllPhase::CatchUp, "the gap is seen");
            }
            if gap_t.is_some() && again.is_none() && d.has_point() {
                again = Some(t);
            }
            j += 1;
        }
        start += n as f64 * period;
        k += 1;
    }
}

/// Bursts of mixed size after a frames-lost gap (7e8817): a short burst
/// ends behind the best point of a long one, like a pause not yet won
/// back, so a pause point after it may re-base on credit; the credit comes
/// back only with a re-base the gain test allows, which a burst device
/// never earns. A point again within [`MIXED_BURST_AGAIN_S`] of the gap
/// block in every row (option (a) of 87c19f, re-basing on the predecessor
/// test alone, never had one again for [6, 9] at 480 frames). Uniform
/// bursts are controls: without start jitter each ends on the best point,
/// so no credit is used (the 3 ms rows, and [32] at 64 frames with 300 µs,
/// use it).
/// 5 at 960 frames runs without jitter only: with jitter some of its 100 ms
/// burst intervals are render gaps (SPEC §5.6.2).
/// Two margin rows follow the 40, printed and not asserted (2dab45):
/// `[16, 13, 8]` at 256 frames and `[21, 7, 16, 17]` at 128 frames, both at
/// 5 ms start jitter, measured 0.5939 s and 0.6335 s (the second is over
/// [`MIXED_BURST_AGAIN_S`] and was the same before 7e8817). Story 3c5627
/// re-checked them (unchanged); its drop re-base moved the five rows named
/// at [`MIXED_BURST_AGAIN_S`] (`[8, 1, 1, 1]` at 128 frames, `[6, 1, 1]` at
/// 480 frames with 0 and 300 µs), all still within the bound.
#[test]
fn mixed_bursts_leave_the_catch_up() {
    let patterns: [(&[u64], u64); 14] = [
        (&[5, 8], 480),
        (&[6, 9], 480),
        (&[8, 12], 128),
        (&[7, 16, 9], 128),
        (&[4, 8], 256),
        (&[8, 1, 1, 1], 128),
        (&[6, 1, 1], 480),
        (&[9, 2], 256),
        (&[8], 128),
        (&[16], 128),
        (&[6], 480),
        (&[9], 480),
        (&[5], 960),
        (&[32], 64),
    ];
    let mut table = String::new();
    let mut failed = Vec::new();
    let mut rows = 0;
    for (sizes, block) in patterns {
        for jitter in [0, 300 * US, 3 * MS] {
            if block == 960 && jitter > 0 {
                continue;
            }
            rows += 1;
            let after = mixed_burst_run(sizes, block, jitter);
            table.push_str(&format!(
                "bursts {sizes:?}, B{block}, start jitter {} us: point again {} s\n",
                jitter / US,
                after.map_or("never".to_string(), |a| format!("{a:.4}"))
            ));
            if !after.is_some_and(|a| a <= MIXED_BURST_AGAIN_S) {
                failed.push((sizes, block, jitter / US));
            }
        }
    }
    // Margin rows (2dab45): the two latest patterns of the Gate 2 probes of
    // 7e8817, printed, not asserted, not counted in `rows`.
    for (sizes, block) in [(&[16u64, 13, 8][..], 256u64), (&[21, 7, 16, 17][..], 128)] {
        let after = mixed_burst_run(sizes, block, 5 * MS);
        table.push_str(&format!(
            "margin bursts {sizes:?}, B{block}, start jitter 5000 us: point again {} s\n",
            after.map_or("never".to_string(), |a| format!("{a:.4}"))
        ));
    }
    println!("{table}");
    assert_eq!(rows, 40);
    assert!(
        failed.is_empty(),
        "no point within {MIXED_BURST_AGAIN_S} s: {failed:?}\n{table}"
    );
}

/// `Dll::shift` moves the catch-up reference, the pause re-base point and
/// the stored predecessor (7e8817) with the best point (87c19f).
#[test]
fn shift_moves_the_catch_up_reference() {
    let (blocks, gap) = gap_blocks(2000 * MS, Comeback::CatchUp(100 * US));
    let end = true_end(&blocks, gap);
    let mut d = RenderDll::new(48_000);
    for b in &blocks[..=end] {
        d.on_block(b.t, b.y);
    }
    let (rf, best) = (
        d.dll.catch_up_ref.expect("a reference"),
        d.dll.best.expect("a best"),
    );
    d.dll.catch_up_pause_best = Some(rf);
    let prev = d.dll.catch_up_prev.expect("a predecessor");
    d.dll.shift(96.0);
    assert_eq!(
        d.dll.catch_up_pause_best.map(|p| (p.t, p.x)),
        Some((rf.t, rf.x - 96.0))
    );
    assert_eq!(
        d.dll.catch_up_prev.map(|p| (p.t, p.x)),
        Some((prev.t, prev.x - 96.0))
    );
    assert_eq!(
        d.dll.catch_up_ref.map(|p| (p.t, p.x)),
        Some((rf.t, rf.x - 96.0))
    );
    assert_eq!(
        d.dll.best.map(|p| (p.t, p.x)),
        Some((best.t, best.x - 96.0))
    );
}

/// The pause credit state (7e8817), the stored predecessor and the count
/// of re-bases on credit, is cleared at a render gap, a re-phase, a
/// re-initialisation, a device (re)open and the window close.
#[test]
fn pause_credit_state_is_cleared() {
    let (blocks, gap) = gap_blocks_with(
        48_000.0,
        128,
        2000 * MS,
        pauses(300, &[(200, 50), (210, 50)]),
    );
    let mut d = RenderDll::new(48_000);
    let mut used = None;
    for (i, b) in blocks.iter().enumerate() {
        d.on_block(b.t, b.y);
        if d.dll.catch_up_credit_used > 0 {
            used = Some(i);
            break;
        }
    }
    let i = used.expect("a re-base on credit");
    assert!(i > gap);
    assert_eq!(d.dll.catch_up_credit_used, 1);
    assert_eq!(d.dll.catch_up_prev.map(|p| p.t), Some(blocks[i].t));
    assert_eq!(d.dll.catch_up_ref.map(|p| p.t), Some(blocks[i].t));

    let mut g = d.clone();
    let t = blocks[i].t + 300 * MS;
    g.on_block(t, blocks[i].y + 128);
    assert_eq!(g.dll.phase(), DllPhase::CatchUp);
    assert_eq!(g.dll.catch_up_credit_used, 0);
    assert_eq!(g.dll.catch_up_prev.map(|p| p.t), Some(t), "the gap point");

    let mut r = d.clone();
    r.dll.rephase();
    assert_eq!((r.dll.catch_up_prev, r.dll.catch_up_credit_used), (None, 0));
    let mut r = d.clone();
    r.dll.reinit(48_000.0);
    assert_eq!((r.dll.catch_up_prev, r.dll.catch_up_credit_used), (None, 0));
    let mut r = d.clone();
    r.on_device_open(48_000);
    assert_eq!((r.dll.catch_up_prev, r.dll.catch_up_credit_used), (None, 0));

    for b in &blocks[i + 1..] {
        d.on_block(b.t, b.y);
        if d.has_point() {
            break;
        }
    }
    assert!(d.has_point(), "the window closes");
    assert_eq!((d.dll.catch_up_prev, d.dll.catch_up_credit_used), (None, 0));
}

/// The drop flag (3c5627) is cleared at a render gap, a re-phase, a
/// re-initialisation and a device (re)open, as the other catch-up state is.
#[test]
fn drop_flag_is_cleared() {
    let (blocks, gap) = gap_blocks_with(48_000.0, 480, 2000 * MS, pauses(9000, &[(100, 20)]));
    let mut d = RenderDll::new(48_000);
    let mut at = None;
    for (i, b) in blocks.iter().enumerate() {
        d.on_block(b.t, b.y);
        if d.dll.catch_up_drop {
            at = Some(i);
            break;
        }
    }
    let i = at.expect("a drop point");
    assert!(i > gap);
    assert_eq!(d.dll.phase(), DllPhase::CatchUp);

    // This `on_block` case cannot see a missing clear in `render_gap`: the
    // gap block's own offer clears the flag at the top of `offer_catch_up`
    // and cannot set it while the window is closed. The direct call below
    // can.
    let mut g = d.clone();
    g.on_block(blocks[i].t + 300 * MS, blocks[i].y + 480);
    assert_eq!(g.dll.phase(), DllPhase::CatchUp);
    assert!(!g.dll.catch_up_drop, "a new gap clears the flag");
    let mut g = d.clone();
    g.dll.render_gap();
    assert!(!g.dll.catch_up_drop, "a render gap clears the flag");
    let mut r = d.clone();
    r.dll.rephase();
    assert!(!r.dll.catch_up_drop, "a re-phase clears the flag");
    let mut r = d.clone();
    r.dll.reinit(48_000.0);
    assert!(!r.dll.catch_up_drop, "a re-initialisation clears the flag");
    let mut r = d.clone();
    r.on_device_open(48_000);
    assert!(!r.dll.catch_up_drop, "a device open clears the flag");
}

/// A hand-fed render DLL on an exact 48 kHz line: 480-frame blocks every
/// 10 ms (`S` = 10 ms, `pause_len` 50 ms, `CATCH_UP_DROP_SPACINGS·S`
/// 15 ms) for 3 s. Returns it with the time and frame count of the last
/// block.
fn exact_line() -> (RenderDll, u64, u64) {
    let mut d = RenderDll::new(48_000);
    let (mut t, mut y) = (0, 0);
    for _ in 0..300 {
        d.on_block(t, y);
        t += 10 * MS;
        y += 480;
    }
    (d, t - 10 * MS, y - 480)
}

/// Feeds one 480-frame block `dt` after the last one.
fn feed(d: &mut RenderDll, t: &mut u64, y: &mut u64, dt: u64) {
    *t += dt;
    *y += 480;
    d.on_block(*t, *y);
}

/// A drop point is a re-base only for the next point inside
/// `[S/2, CATCH_UP_DROP_SPACINGS·S)` (3c5627): a point 20 ms after a drop
/// point is a drop point itself, not a re-base (mutant: the upper bound
/// of `drop_rebase` deleted).
#[test]
fn drop_point_then_a_long_interval_does_not_re_base() {
    let (mut d, mut t, mut y) = exact_line();
    // A frames-lost gap: one block 300 ms after its predecessor.
    feed(&mut d, &mut t, &mut y, 300 * MS);
    feed(&mut d, &mut t, &mut y, 10 * MS);
    let open = d.dll.catch_up_win;
    let rf = d.dll.catch_up_ref.map(|p| (p.t, p.x));
    assert_eq!(open, Some(t), "the window opens");
    feed(&mut d, &mut t, &mut y, 10 * MS);
    feed(&mut d, &mut t, &mut y, 16 * MS);
    assert!(d.dll.catch_up_drop, "16 ms is a drop point");
    feed(&mut d, &mut t, &mut y, 20 * MS);
    assert_eq!(d.dll.catch_up_win, open, "no re-base: the window");
    assert_eq!(
        d.dll.catch_up_ref.map(|p| (p.t, p.x)),
        rf,
        "no re-base: the reference"
    );
    assert!(d.dll.catch_up_pause_best.is_none(), "no pause best point");
    assert_eq!(d.dll.catch_up_credit_used, 0);
    assert!(d.dll.catch_up_drop, "the 20 ms block is a drop point");
}

/// The block that opens the window sets the drop flag when it is a drop
/// point and not a pause point (mutant: the `else` arm of the opening
/// branch removed), so the next block re-bases.
#[test]
fn window_opening_drop_point_re_bases() {
    let (mut d, mut t, mut y) = exact_line();
    // A 400 ms stall with continuous `Y`, then overdue blocks 300 µs apart:
    // the window stays closed.
    feed(&mut d, &mut t, &mut y, 400 * MS);
    for _ in 0..5 {
        feed(&mut d, &mut t, &mut y, 300 * US);
    }
    assert!(d.dll.catch_up_win.is_none(), "the window is closed");
    // 20 ms later: opens the window; not a pause point, a drop point.
    feed(&mut d, &mut t, &mut y, 20 * MS);
    assert_eq!(d.dll.catch_up_win, Some(t), "the window opens");
    assert!(d.dll.catch_up_drop, "the opening block is a drop point");
    // 10 ms later: the drop re-base.
    feed(&mut d, &mut t, &mut y, 10 * MS);
    assert_eq!(d.dll.catch_up_win, Some(t), "re-based: the window");
    assert_eq!(
        d.dll.catch_up_ref.map(|p| p.t),
        Some(t),
        "re-based: the ref"
    );
    assert_eq!(
        d.dll.catch_up_pause_best.map(|p| (p.t, p.x)),
        d.dll.best.map(|p| (p.t, p.x)),
        "re-based by the gain test"
    );
    assert_eq!(d.dll.catch_up_credit_used, 0);
    assert!(!d.dll.catch_up_drop, "a re-base point is no drop point");
}

/// `CATCH_UP_DROP_SPACINGS` is above 1.4 (14 ms is no drop point) and at
/// most 1.6 (16 ms is one), mutants 1.1 and 2.0.
#[test]
fn drop_point_needs_one_and_a_half_spacings() {
    let (mut d, mut t, mut y) = exact_line();
    feed(&mut d, &mut t, &mut y, 300 * MS);
    feed(&mut d, &mut t, &mut y, 10 * MS);
    let open = d.dll.catch_up_win;
    feed(&mut d, &mut t, &mut y, 10 * MS);
    feed(&mut d, &mut t, &mut y, 14 * MS);
    assert!(!d.dll.catch_up_drop, "14 ms is no drop point");
    feed(&mut d, &mut t, &mut y, 10 * MS);
    assert_eq!(d.dll.catch_up_win, open, "no re-base after 14 ms");
    feed(&mut d, &mut t, &mut y, 16 * MS);
    assert!(d.dll.catch_up_drop, "16 ms is a drop point");
}

/// The drop re-base (3c5627) shares the pause credit (the lesson of 2dab45:
/// behaviour rows do not pin the credit). 480 frames, 9000 µs, 20 ms pauses
/// (below `pause_len`, `CATCH_UP_DROP_SPACINGS·S` or more) after 100, 102
/// and 104 overdue blocks: at the block after each pause point, the first
/// re-bases by the gain test (the reference is its point, the pause best
/// point is the best point, no credit used), the second on credit (the
/// reference is its point, one credit used, the pause best point
/// unchanged), the third is refused (the reference is not its point, still
/// one credit used). A second row (pauses after 100, 114 and 128) pins the
/// renewal: the third re-bases by the gain test because the re-base on
/// credit left the pause best point where it was. The flag is false after a
/// back-to-back successor (a
/// burst of 4 callbacks at 480 frames after a frames-lost gap: its first
/// callback is a drop point) and after the window closes.
#[test]
fn drop_re_base_shares_the_pause_credit() {
    let (blocks, gap) = gap_blocks_with(
        48_000.0,
        480,
        2000 * MS,
        pauses(9000, &[(100, 20), (102, 20), (104, 20)]),
    );
    let mut d = RenderDll::new(48_000);
    let mut seen = 0;
    let mut pb_first = None;
    let mut closed = false;
    for i in 0..blocks.len() {
        let b = blocks[i];
        let pb_before = d.dll.catch_up_pause_best.map(|p| (p.t, p.x));
        d.on_block(b.t, b.y);
        if i <= gap + 1 {
            continue;
        }
        if d.dll.phase() != DllPhase::CatchUp {
            assert!(!d.dll.catch_up_drop, "the close clears the flag");
            closed = true;
            break;
        }
        // The block after a pause point (an interval of 15 ms or more).
        if blocks[i - 1].t - blocks[i - 2].t < 15 * MS {
            continue;
        }
        let rf = d.dll.catch_up_ref.map(|p| p.t);
        let pb = d.dll.catch_up_pause_best.map(|p| (p.t, p.x));
        let used = d.dll.catch_up_credit_used;
        seen += 1;
        match seen {
            1 => {
                assert_eq!(rf, Some(b.t), "first: a re-base");
                assert_eq!(
                    pb,
                    d.dll.best.map(|p| (p.t, p.x)),
                    "first: by the gain test"
                );
                assert_eq!(used, 0, "first: no credit");
                pb_first = pb;
            }
            2 => {
                assert_eq!(rf, Some(b.t), "second: a re-base");
                assert_eq!(used, 1, "second: on credit");
                assert_eq!(pb, pb_before, "second: the pause best point is unchanged");
                assert_eq!(pb, pb_first, "second: still the first one's");
            }
            3 => {
                assert_ne!(rf, Some(b.t), "third: no re-base");
                assert_eq!(used, 1, "third: no second credit");
                assert_eq!(pb, pb_first, "third: the pause best point is unchanged");
            }
            _ => {}
        }
    }
    assert!(seen >= 3, "three pause points seen: {seen}");
    assert!(closed, "the window closes");

    // Renewal: pauses after 100, 114 and 128. The second comes when the
    // best point has gained less than half a period on the first's pause
    // best point (on credit, which leaves that point where it is); the third
    // when it has gained more, so it re-bases by the gain test and renews
    // the credit. A re-base on credit that also moved the pause best point
    // would refuse the third (seen as `(false, 1, false)`).
    let (blocks, gap) = gap_blocks_with(
        48_000.0,
        480,
        2000 * MS,
        pauses(9000, &[(100, 20), (114, 20), (128, 20)]),
    );
    let mut d = RenderDll::new(48_000);
    let mut events = Vec::new();
    for (i, &b) in blocks.iter().enumerate() {
        let pb_before = d.dll.catch_up_pause_best.map(|p| (p.t, p.x));
        d.on_block(b.t, b.y);
        if i <= gap + 1 {
            continue;
        }
        if d.dll.phase() != DllPhase::CatchUp {
            break;
        }
        if blocks[i - 1].t - blocks[i - 2].t >= 15 * MS {
            events.push((
                d.dll.catch_up_ref.map(|p| p.t) == Some(b.t),
                d.dll.catch_up_credit_used,
                d.dll.catch_up_pause_best.map(|p| (p.t, p.x)) != pb_before,
            ));
        }
    }
    assert_eq!(
        events,
        [(true, 0, true), (true, 1, false), (true, 0, true)],
        "(re-base, credits used, pause best point moved) after each pause point"
    );

    // Bursts of 4 callbacks (50 µs apart) at 480 frames after a 500 ms
    // frames-lost gap: the first callback of a burst is a drop point once
    // the window is open; its back-to-back successor clears the flag.
    let period = 480.0 / 48_000.0;
    let mut d = RenderDll::new(48_000);
    let (mut start, mut gapped, mut j) = (0.0f64, false, 0u64);
    let (mut drops, mut cleared, mut seen_gap) = (0, 0, false);
    'run: loop {
        if !gapped && start * 1e9 >= GAP_AT as f64 {
            start += 0.5;
            gapped = true;
        }
        for k in 0..4u64 {
            let t = (start * 1e9) as u64 + k * 50 * US;
            if t >= GAP_RUN || (d.dll.phase() == DllPhase::Live && seen_gap) {
                break 'run;
            }
            let was = d.dll.catch_up_drop;
            let win = d.dll.catch_up_win;
            d.on_block(t, j * 480);
            seen_gap |= d.dll.phase() == DllPhase::CatchUp;
            if d.dll.catch_up_drop {
                assert_eq!(k, 0, "only the first callback of a burst is a drop point");
                drops += 1;
            }
            if was && k == 1 {
                assert!(!d.dll.catch_up_drop, "a back-to-back successor clears it");
                assert_eq!(d.dll.catch_up_win, win, "and does not restart the window");
                cleared += 1;
            }
            j += 1;
        }
        start += 4.0 * period;
    }
    assert!(
        drops > 0 && cleared == drops,
        "drops {drops}, cleared {cleared}"
    );
}

/// Credit renewal (7e8817, 2dab45): the pause credit is spent by a second
/// close pause (a re-base on credit leaves the pause best point where it
/// was) and comes back only with a gain-test re-base, which moves the pause
/// best point. Two mutations are pinned that no behavioural row tells
/// apart: a re-base on credit that also moves the pause best point
/// (assertion 2), and a gain-test re-base that does not renew the credit
/// (assertion 3); a draining restart that renews it fails here too. 128
/// frames, 300 µs, 70 ms after 200, 230 and 270 overdue blocks (each
/// 70 ms pause costs about 30 overdue blocks at 300 µs, so the second
/// comes just before the first is won back, when the best point has moved
/// by less than half a period (the
/// 50 ms, 210 form of the residual rows leaves it on the pause best point
/// and cannot tell the mutation apart), and the third after both are won
/// back).
#[test]
fn pause_credit_is_renewed_only_by_a_gain_re_base() {
    let (blocks, _) = gap_blocks_with(
        48_000.0,
        128,
        2000 * MS,
        pauses(300, &[(200, 70), (230, 70), (270, 70)]),
    );
    let mut d = RenderDll::new(48_000);
    let mut pb0: Option<(u64, f64)> = None;
    let mut second: Option<usize> = None;
    let mut third: Option<usize> = None;
    let mut seen = std::collections::BTreeSet::new();
    for (i, b) in blocks.iter().enumerate() {
        let before = d.dll.catch_up_pause_best.map(|p| (p.t, p.x));
        d.on_block(b.t, b.y);
        let after = d.dll.catch_up_pause_best.map(|p| (p.t, p.x));
        let used = d.dll.catch_up_credit_used;
        if d.dll.phase() != DllPhase::CatchUp {
            assert!(pb0.is_none(), "the window stays open");
            continue;
        }
        match (pb0, second, third) {
            (None, _, _) => {
                if after.is_some() {
                    // 1. The first gain-test re-base.
                    assert_eq!(used, 0);
                    pb0 = after;
                    seen.insert(1);
                }
            }
            (Some(pb), None, _) => {
                if used == 1 {
                    // 2. The second pause, on credit: the pause best point
                    // stays and the reference is this block's point.
                    let best = d.dll.best.map(|p| (p.t, p.x));
                    assert_ne!(best, Some(pb), "the best point has moved a little");
                    assert_eq!(after, Some(pb), "a re-base on credit keeps the point");
                    assert_eq!(d.dll.catch_up_ref.map(|p| p.t), Some(b.t));
                    second = Some(i);
                    seen.insert(2);
                } else {
                    assert_eq!(after, before, "no re-base before the second pause");
                }
            }
            (Some(pb), Some(_), None) => {
                if after != before {
                    // 3. The third pause: a gain-test re-base.
                    let a = after.expect("a point");
                    assert!(a.0 > pb.0, "the pause best point moved later");
                    assert_eq!(used, 0, "the credit is renewed");
                    assert_eq!(d.dll.catch_up_ref.map(|p| p.t), Some(b.t));
                    third = Some(i);
                    seen.insert(3);
                } else {
                    assert_eq!(used, 1, "the credit stays spent until then");
                }
            }
            _ => {}
        }
        if third.is_some() {
            break;
        }
    }
    assert_eq!(seen.len(), 3, "all three pause points seen: {seen:?}");
}

/// The limit of one credit (SPEC §5.6.2 *Limit (third pause)*, 2dab45): a
/// third close pause, before the best point has gained half a period on
/// that of the first, gets no second credit: the count is the literal 1
/// before the pause and the pause is not a re-base (the reference is not
/// its point, the count does not reach 2). The 128 frame row then closes
/// the window on a late point, which clears the count; in the 480 frame
/// row the window stays open with the count at 1. With a second credit the
/// count would be 2. The two three-pause residual rows
/// of [`second_pause_keeps_the_device_line`] (printed there, not asserted).
/// Whoever changes the credit on purpose changes this test with it.
#[test]
fn third_close_pause_gets_no_second_credit() {
    let rows: [(&str, u64, Comeback); 2] = [
        (
            "128, 300 us, 50 ms after 200, 205 and 210",
            128,
            pauses(300, &[(200, 50), (205, 50), (210, 50)]),
        ),
        (
            "480, 9000 us, 70 ms after 100, 120 and 140",
            480,
            pauses(9000, &[(100, 70), (120, 70), (140, 70)]),
        ),
    ];
    for (name, block, comeback) in rows {
        let (blocks, _) = gap_blocks_with(48_000.0, block, 2000 * MS, comeback);
        let mut d = RenderDll::new(48_000);
        let mut credit_at = None;
        let mut third = None;
        for (i, b) in blocks.iter().enumerate() {
            let before = d.dll.catch_up_credit_used;
            d.on_block(b.t, b.y);
            let Some(c) = credit_at else {
                if d.dll.phase() == DllPhase::CatchUp && d.dll.catch_up_credit_used == 1 {
                    credit_at = Some(i);
                }
                continue;
            };
            // The first pause point after the second pause, on credit.
            if i > c && b.t - blocks[i - 1].t >= 20 * MS {
                assert_eq!(before, 1, "{name}: the count is the literal 1");
                assert_ne!(
                    d.dll.catch_up_ref.map(|p| p.t),
                    Some(b.t),
                    "{name}: no re-base"
                );
                // Refused: the count stays 1, or the window closes on a
                // late point and clears it (the 128 frame row).
                if d.dll.phase() == DllPhase::CatchUp {
                    assert_eq!(d.dll.catch_up_credit_used, 1, "{name}: no second credit");
                } else {
                    assert_eq!(d.dll.catch_up_credit_used, 0, "{name}: closed");
                }
                third = Some(i);
                break;
            }
        }
        assert!(credit_at.is_some(), "{name}: a re-base on credit");
        assert!(third.is_some(), "{name}: a third pause point");
    }
}

#[test]
fn reinit_never_yields_nan() {
    let mut d = Dll::arrival(48_000);
    for j in 0..50u64 {
        d.measure(j * MS, 48.0 * j as f64);
    }
    d.reinit(44_100.0);
    let s = d.snapshot();
    assert!(!s.has_point && !s.p.is_nan() && !s.r.is_nan() && !s.sigma_r.is_nan());
    assert_eq!(d.phase(), DllPhase::Empty);
    assert_eq!(
        (d.points(), d.spacing_s(), d.last_measurement()),
        (0, None, None)
    );
    // Rate 0 (unbound) is not NaN either.
    let z = Dll::arrival(0);
    assert!(z.sigma_r().is_infinite());
    assert_eq!(z.snapshot().eval(5), None);
}

// ---- Arrival clock: timeline starts ------------------------------------------

/// One accepted datagram for the arrival clock.
#[derive(Debug, Clone, Copy)]
struct D {
    t: u64,
    start: bool,
    idle: bool,
    reset: bool,
    baseline: bool,
    fd: i32,
    iv: bool,
    writes: bool,
}

impl D {
    fn at(t: u64) -> Self {
        Self {
            t,
            start: false,
            idle: false,
            reset: false,
            baseline: false,
            fd: 0,
            iv: true,
            writes: true,
        }
    }

    fn start(t: u64, fd: i32) -> Self {
        Self {
            start: true,
            iv: false,
            fd,
            ..Self::at(t)
        }
    }
}

#[derive(Clone)]
struct Arr {
    c: ArrivalClock,
    sh: Arc<ClockShared>,
    w: u64,
    generation: u32,
    epoch: u8,
}

impl Arr {
    fn new() -> Self {
        let mut c = ArrivalClock::new();
        c.set_capture_block_frames(48);
        Self {
            c,
            sh: Arc::new(ClockShared::new()),
            w: 0,
            generation: 1,
            epoch: 0,
        }
    }

    fn send(&mut self, d: D) {
        let pre = ArrivalPre {
            t_ns: d.t,
            generation: self.generation,
            epoch: self.epoch,
            fs_in: 48_000,
            reset_stream: d.reset,
            idle: d.idle,
            resync_baseline: d.baseline,
            timeline_start: d.start && d.writes,
            writes: d.writes,
            fd: d.fd,
            frame_count: 48,
            interval_valid: d.iv,
        };
        let sh = Arc::clone(&self.sh);
        let mut hook = self.c.hook(&sh);
        hook.pre(&pre);
        let written = if d.writes { 48 } else { 0 };
        self.w += written;
        hook.post(&Arrival {
            t_ns: d.t,
            w_after: self.w,
            frames_written: written,
            interval_valid: d.iv,
        });
    }

    /// The first datagram of the binding.
    fn first(&mut self, t: u64) {
        self.send(D {
            idle: true,
            baseline: true,
            ..D::start(t, 0)
        });
    }

    /// `n` contiguous datagrams, 1 ms apart, from `t0`.
    fn run(&mut self, t0: u64, n: u64) {
        for k in 0..n {
            self.send(D::at(t0 + k * MS));
        }
    }

    fn dll(&self) -> &Dll {
        self.c.dll()
    }

    fn published(&self) -> DllSnapshot {
        self.sh.read_dll().expect("no writer running")
    }

    fn action(&self) -> Option<TimelineAction> {
        self.c.last_timeline_action()
    }
}

/// Seeded with two datagrams (t = 0 and 1 ms): `n = 1`, `r = 48000`,
/// last measurement at 1 ms, observed burst 1 ms.
fn seeded() -> Arr {
    let mut a = Arr::new();
    a.first(0);
    a.send(D::at(MS));
    assert!(a.dll().has_point());
    assert_eq!(a.dll().rate(), 48_000.0);
    assert_eq!(a.c.observed_burst_ns(), 1_000_000);
    a
}

#[test]
fn shift_when_the_jump_is_plausible() {
    let mut a = seeded();
    let before = a.published();
    // 100 ms later, the sender kept capturing: fd_exp = 4800 - 48 = 4752.
    a.send(D::start(101 * MS, 4752));
    assert_eq!(a.action(), Some(TimelineAction::Shift(4752)));
    let after = a.published();
    assert!(after.has_point);
    // The line still meets the new write index at the new arrival.
    assert_eq!(after.r, before.r);
    assert_eq!(a.dll().points(), 1);
    close(a.dll().eval(101 * MS).unwrap(), a.w as f64, 1e-9);
    // The pending burst point (1 ms, 96) was shifted too and was offered
    // when the start datagram's burst began.
    assert_eq!(a.dll().best.map(|b| (b.t, b.x)), Some((MS, 96.0 - 4752.0)));
}

#[test]
fn shift_plausibility_bound_at_both_edges() {
    let base = seeded();
    // fd_exp = 4752, tolerance = 48000 · (1 ms + 10 ms) = 528 frames.
    for (fd, shift) in [
        (4224, true),
        (5280, true),
        (4223, false),
        (5281, false),
        (4752, true),
    ] {
        let mut a = base.clone();
        a.send(D::start(101 * MS, fd));
        let want = if shift {
            TimelineAction::Shift(fd)
        } else {
            TimelineAction::Reinit
        };
        assert_eq!(a.action(), Some(want), "fd = {fd}");
    }
    // fd ≥ 0: at t_k = 2 ms the expected jump is 0.
    for (fd, want) in [(0, TimelineAction::Shift(0)), (-1, TimelineAction::Reinit)] {
        let mut a = base.clone();
        a.send(D::start(2 * MS, fd));
        assert_eq!(a.action(), Some(want), "fd = {fd}");
    }
}

#[test]
fn rephase_with_provisional_phase_then_overwrite_without_a_loop_step() {
    let mut a = Arr::new();
    a.first(0);
    a.run(MS, 2000);
    let d0 = a.dll().clone();
    assert!(d0.points() > 3 && d0.spacing_s().is_some());
    let t_end = 2000 * MS;

    // RESET_STREAM, 0.3 ms late: re-phase.
    let t_s = t_end + MS + 300 * US;
    a.send(D {
        reset: true,
        ..D::start(t_s, -1_000_000)
    });
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
    assert_eq!(a.dll().phase(), DllPhase::Rephased);
    let d1 = a.dll().clone();
    assert!(!a.published().has_point, "has_point = false published");
    assert_eq!(
        (d1.r, d1.n, d1.age, d1.var, d1.spacing),
        (d0.r, d0.n, d0.age, d0.var, d0.spacing)
    );
    let w_s = a.w;

    // Next datagram (on time): the start's point becomes the provisional
    // phase, with no loop step and no S update.
    let mut offered = vec![(t_s, w_s as f64)];
    a.send(D::at(t_end + 2 * MS));
    offered.push((t_end + 2 * MS, a.w as f64));
    let d2 = a.dll().clone();
    assert!(d2.has_point() && d2.is_provisional());
    assert_eq!((d2.t_p, d2.p), (t_s, w_s as f64));
    assert_eq!((d2.n, d2.age, d2.spacing), (d0.n, d0.age, d0.spacing));
    assert!(a.published().has_point);

    // Run until the first window closes: its best point overwrites the
    // phase, still without a loop step.
    let mut k = 3;
    while a.dll().is_provisional() {
        let t = t_end + k * MS;
        a.send(D::at(t));
        offered.push((t, a.w as f64));
        k += 1;
        assert!(k < 100);
    }
    let d3 = a.dll().clone();
    assert_eq!((d3.n, d3.age), (d0.n, d0.age));
    assert_ne!(d3.t_p, t_s, "the late provisional point was not the best");
    assert!(offered.contains(&(d3.t_p, d3.p)));
    assert_eq!(d3.r, d0.r);
    // The next window close steps the loop.
    while a.dll().points() == d0.n {
        a.send(D::at(t_end + k * MS));
        k += 1;
        assert!(k < 200);
    }
    assert_eq!(a.dll().points(), d0.n + 1);
}

#[test]
fn idle_start_rephases_and_waiting_dll_is_rephased_again() {
    let mut a = Arr::new();
    a.first(0);
    a.run(MS, 300);
    let r0 = a.dll().rate();
    // First timeline after a pause (Idle), frames unknown.
    a.send(D {
        idle: true,
        ..D::start(5000 * MS, 7)
    });
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
    // A shift-type start (stall) while still waiting for the phase point:
    // re-phased again, rate kept.
    a.send(D::start(5100 * MS, 4752));
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
    assert_eq!(a.dll().phase(), DllPhase::Rephased);
    assert_eq!(a.dll().rate(), r0);
}

#[test]
fn reinit_on_new_epoch_resync_or_generation() {
    for case in 0..3 {
        let mut a = Arr::new();
        a.first(0);
        a.run(MS, 300);
        let mut d = D::start(400 * MS, 0);
        match case {
            0 => a.epoch = 1,
            1 => d.baseline = true,
            _ => a.generation = 2,
        }
        a.send(d);
        assert_eq!(a.action(), Some(TimelineAction::Reinit), "case {case}");
        let dll = a.dll();
        assert_eq!(dll.phase(), DllPhase::Empty);
        assert_eq!((dll.points(), dll.spacing_s()), (0, None));
        assert!(!a.published().has_point);
        // The next point seeds at the nominal rate.
        a.send(D::at(401 * MS));
        assert!(a.dll().has_point());
        assert_eq!((a.dll().points(), a.dll().rate()), (1, 48_000.0));
        assert_eq!(a.dll().t_p, 400 * MS);
        // The burst window: cleared only by the new generation.
        let cleared = a.c.burst().active_ns() == MS;
        assert_eq!(cleared, case == 2, "case {case}");
    }
}

#[test]
fn rephase_of_an_unseeded_dll_stays_reinitialised() {
    let mut a = Arr::new();
    a.first(0);
    a.run(MS, 300);
    a.epoch = 1;
    a.send(D::start(400 * MS, 0)); // re-initialised; its point is pending
    a.send(D {
        reset: true,
        ..D::start(401 * MS, 0)
    });
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
    assert_eq!(a.dll().phase(), DllPhase::Empty);
    a.send(D::at(402 * MS));
    // Seeded (not a provisional phase) from the RESET datagram's point.
    assert!(a.dll().has_point() && !a.dll().is_provisional());
    assert_eq!((a.dll().points(), a.dll().t_p), (1, 401 * MS));
    assert_eq!(a.dll().rate(), 48_000.0);
}

#[test]
fn negative_or_unknown_jump_reinitialises() {
    let mut a = seeded();
    a.send(D::start(101 * MS, -48));
    assert_eq!(a.action(), Some(TimelineAction::Reinit));
    // No point (re-initialised, not seeded yet): a shift cannot be computed.
    a.send(D::start(102 * MS, 0));
    assert_eq!(a.action(), Some(TimelineAction::Reinit));
}

#[test]
fn dropped_rephase_start_is_remembered() {
    let mut a = seeded();
    a.run(2 * MS, 100);
    a.send(D {
        reset: true,
        writes: false,
        ..D::start(200 * MS, 0)
    });
    assert_eq!(a.dll().phase(), DllPhase::Live, "nothing started");
    // Ingest keeps the start pending; the next datagram has no flag and
    // is not idle any more.
    a.send(D::start(201 * MS, 48));
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
}

// ---- Burst estimator ------------------------------------------------------

#[test]
fn hint_is_rounded_and_capped_at_50_ms() {
    assert_eq!(hint_ns(441, 44_100), 10_000_000);
    assert_eq!(hint_ns(128, 48_000), 2_666_667);
    assert_eq!(hint_ns(48_000, 48_000), 50_000_000);
    assert_eq!(hint_ns(u32::MAX, 44_100), 50_000_000);
    assert_eq!(hint_ns(1, 192_000), 5_208);
    assert_eq!((hint_ns(0, 48_000), hint_ns(48, 0)), (0, 0));
}

#[test]
fn burst_word_packs_two_u32_ns() {
    let w = pack_burst(50_000_000, 2_666_667);
    assert_eq!(unpack_burst(w), (50_000_000, 2_666_667));
    assert_eq!(unpack_burst(pack_burst(u32::MAX, 0)), (u32::MAX, 0));
    assert_eq!(unpack_burst(pack_burst(0, u32::MAX)), (0, u32::MAX));
    let sh = ClockShared::new();
    sh.publish_burst(10_000_000, 9_999_000);
    assert_eq!(sh.load_burst(), (10_000_000, 9_999_000));
}

#[test]
fn burst_window_is_600_s_of_active_time() {
    assert_eq!(
        (BURST_WINDOW_NS, BURST_BUCKET_NS),
        (600_000 * MS, 6_000 * MS)
    );
    // A 20 ms interval recorded at `at` (active time) is in the window
    // until the active time reaches the end of its 6 s bucket plus 594 s:
    // between 594 s and 600 s after it was recorded.
    for at in [1_020 * MS, 5_990 * MS, 6_010 * MS] {
        let mut b = BurstEstimator::new();
        let mut t = 0;
        b.on_arrival(t, true, false, NO_CARRY);
        while b.active_ns() + 20 * MS < at {
            t += 10 * MS;
            b.on_arrival(t, false, true, NO_CARRY);
        }
        t += 20 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
        let recorded = b.active_ns();
        assert_eq!(b.observed_ns(0), 20_000_000);
        // Before 10 s of active time the hint counts.
        if recorded < HINT_ACTIVE_NS {
            assert_eq!(b.observed_ns(30_000_000), 30_000_000);
        }
        let leaves = (recorded / BURST_BUCKET_NS + 100) * BURST_BUCKET_NS;
        let kept = leaves - recorded;
        assert!((594_000 * MS..=600_000 * MS).contains(&kept), "{kept}");
        while b.active_ns() + 10 * MS < leaves {
            t += 10 * MS;
            b.on_arrival(t, false, true, NO_CARRY);
        }
        assert_eq!(
            b.observed_ns(30_000_000),
            20_000_000,
            "kept, and the hint is gone after 10 s"
        );
        t += 10 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
        assert!(b.active_ns() >= leaves);
        assert_eq!(b.observed_ns(30_000_000), 10_000_000, "20 ms aged out");
    }
}

#[test]
fn burst_window_freezes_while_idle() {
    let mut b = BurstEstimator::new();
    b.on_arrival(0, true, false, NO_CARRY);
    for k in 1..=100 {
        b.on_arrival(k * 10 * MS, false, true, NO_CARRY);
    }
    assert_eq!(b.active_ns(), 1_000 * MS);
    // A pause of 60 s: the first arrival after it was idle, its interval
    // spans a Reset (invalid). Active time does not advance.
    b.on_arrival(61_000 * MS, true, false, NO_CARRY);
    assert_eq!(b.active_ns(), 1_000 * MS);
    assert_eq!(b.observed_ns(0), 10_000_000);
    b.on_arrival(61_010 * MS, false, true, NO_CARRY);
    assert_eq!(b.active_ns(), 1_010 * MS);

    // A maximum is not aged by Idle time: 590 s of activity, a 1000 s
    // pause, and the 20 ms interval recorded at 1.02 s is still there.
    let mut b = BurstEstimator::new();
    let mut t = 0;
    b.on_arrival(t, true, false, NO_CARRY);
    while t < 1_000 * MS {
        t += 10 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
    }
    t += 20 * MS;
    b.on_arrival(t, false, true, NO_CARRY);
    while b.active_ns() < 590_000 * MS {
        t += 10 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
    }
    t += 1_000_000 * MS;
    b.on_arrival(t, true, false, NO_CARRY);
    for _ in 0..100 {
        t += 10 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
    }
    assert!(b.active_ns() < 600_000 * MS);
    assert_eq!(b.observed_ns(0), 20_000_000);
}

#[test]
fn burst_seed_counts_as_one_window_interval_only() {
    let seed = 23_500_000;
    // The seed alone: observed = max(seed, hint) from the first datagram,
    // no interval for the median.
    let mut a = BurstEstimator::new();
    a.seed(seed);
    let mut b = BurstEstimator::new();
    let (mut ta, mut tb) = (0, 0);
    a.on_arrival(ta, true, false, NO_CARRY);
    b.on_arrival(tb, true, false, NO_CARRY);
    tb += u64::from(seed);
    b.on_arrival(tb, false, true, NO_CARRY);
    assert_eq!(
        (a.observed_ns(1_000_000), b.observed_ns(1_000_000)),
        (seed, seed)
    );
    for _ in 0..6 {
        ta += 10 * MS;
        tb += 10 * MS;
        a.on_arrival(ta, false, true, NO_CARRY);
        b.on_arrival(tb, false, true, NO_CARRY);
    }
    // a has 6 intervals, b has 7: both below 8, so the hint.
    assert_eq!(a.period_ns(1_000_000), 1_000_000);
    ta += 10 * MS;
    a.on_arrival(ta, false, true, NO_CARRY);
    assert_eq!(
        a.period_ns(1_000_000),
        1_000_000,
        "7 intervals: the seed is not one"
    );
    ta += 10 * MS;
    a.on_arrival(ta, false, true, NO_CARRY);
    assert_eq!(a.period_ns(1_000_000), 10_000_000);
    // A 0 seed records nothing; a seed above 50 ms is capped.
    let mut z = BurstEstimator::new();
    z.seed(0);
    assert_eq!(z.observed_ns(0), 0);
    z.seed(80_000_000);
    assert_eq!(z.observed_ns(0), BURST_MAX_NS);
    // It expires like an interval recorded at active time 0: after 600 s.
    while a.active_ns() + 10 * MS < BURST_WINDOW_NS {
        ta += 10 * MS;
        a.on_arrival(ta, false, true, NO_CARRY);
    }
    assert_eq!(a.observed_ns(0), seed);
    ta += 10 * MS;
    a.on_arrival(ta, false, true, NO_CARRY);
    assert_eq!(a.observed_ns(0), 10_000_000);
}

#[test]
fn burst_seed_gives_the_pre_lock_target_of_a_recorded_interval() {
    // ArrivalClock with a 23.5 ms seed, against one whose first interval
    // is 23.5 ms: the same published word, so the same pre-lock target.
    let seed = 23_500_000u32;
    let mut a = Arr::new();
    a.c.set_burst_seed(seed);
    a.first(0);
    let seeded = a.sh.load_burst();
    let mut b = Arr::new();
    b.first(0);
    b.send(D::at(u64::from(seed)));
    let recorded = b.sh.load_burst();
    assert_eq!(seeded, (seed, 1_000_000));
    assert_eq!(seeded, recorded);
    let target = |(o, p): (u32, u32)| {
        let mut t = Target::default();
        t.update(
            required_frames(o, 48_000, 48_000, 336, 32, None),
            fresh_head(o, p, 48_000),
            false,
            336,
            48_000,
        );
        t.frames()
    };
    // 23.5 ms: required 1642 (34.21 ms), head 10 ms: 44.21 ms at B = 336.
    assert_eq!(target(seeded), 1642 + 480);
    assert_eq!(target(seeded), target(recorded));
    // The seed applies to the generation it was set for; a new generation
    // without one starts from the hint.
    a.c.set_burst_seed(0);
    a.generation = 2;
    a.first(5_000 * MS);
    assert_eq!(a.sh.load_burst(), (1_000_000, 1_000_000));
}

#[test]
fn period_is_a_median_with_hint_fallback() {
    let mut b = BurstEstimator::new();
    let hint = 3_000_000;
    let mut t = 0;
    b.on_arrival(t, true, false, NO_CARRY);
    // Intervals below 0.5 ms do not count.
    t += 400 * US;
    b.on_arrival(t, false, true, NO_CARRY);
    for ms in [8, 1, 7, 2, 6, 3, 5] {
        t += ms * MS;
        b.on_arrival(t, false, true, NO_CARRY);
    }
    assert_eq!(b.period_ns(hint), hint, "n = 7 < 8");
    t += 4 * MS;
    b.on_arrival(t, false, true, NO_CARRY);
    // Sorted 1..=8 ms; element floor(8/2) = 4 is 5 ms.
    assert_eq!(b.period_ns(hint), 5_000_000);
    // Only the last 32 intervals count.
    for _ in 0..32 {
        t += 10 * MS;
        b.on_arrival(t, false, true, NO_CARRY);
    }
    assert_eq!(b.period_ns(hint), 10_000_000);
}

// ---- carried lateness (efd07a) ---------------------------------------------

/// Spacing of the datagrams of one burst, ns.
const DG_SPACING: u64 = 2 * US;
/// Audio time of one 48-frame datagram at 48 kHz, ns.
const DG_AUDIO: u64 = MS;

/// Feeds one burst of 10 datagrams of 48 frames, the first at `t`; the
/// first datagram of the run is idle with no valid interval. Returns the
/// arrival of the last datagram and the burst's first interval (0 for the
/// first burst).
fn burst10(b: &mut BurstEstimator, t: u64, first: bool, last: u64) -> (u64, u64) {
    for k in 0..10 {
        let start = first && k == 0;
        b.on_arrival(t + k * DG_SPACING, start, !start, DG_AUDIO);
    }
    (t + 9 * DG_SPACING, if first { 0 } else { t - last })
}

/// 10 s of on-time 10-datagram bursts every 10 ms; returns the last
/// datagram's arrival and the largest raw interval.
fn on_time_10s(b: &mut BurstEstimator) -> (u64, u64) {
    let (mut last, mut max_iv) = burst10(b, 0, true, 0);
    for k in 1..1_000 {
        let (l, iv) = burst10(b, k * 10 * MS, false, last);
        last = l;
        max_iv = max_iv.max(iv);
    }
    (last, max_iv)
}

#[test]
fn carried_lateness_records_the_episode_depth() {
    // (a) The efd07a case 1 vector after 10 s of on-time bursts: the third
    // burst records its interval plus the lateness carried past the 2 ms
    // dead-band, about 14.37 + 14.38 ms.
    let mut b = BurstEstimator::new();
    let (mut last, max_iv) = on_time_10s(&mut b);
    assert_eq!(b.observed_ns(0), u32::try_from(max_iv).unwrap());
    let episode_us = [
        15_250, 21_130, 14_370, 1_250, 60, 13_340, 4_640, 12_040, 7_870,
    ];
    for us in episode_us {
        last = burst10(&mut b, last + us * US, false, last).0;
    }
    let o = b.observed_ns(0);
    assert!((28_300_000..=29_300_000).contains(&o), "{o}");
    // The period median keeps the raw intervals.
    assert!(b.period_ns(0) < 10 * MS as u32);
}

#[test]
fn carried_lateness_leaves_on_time_streams_exact() {
    // (b) On-time bursts of 10 x 48 frames every 10 ms.
    let mut b = BurstEstimator::new();
    let (_, max_iv) = on_time_10s(&mut b);
    assert_eq!(u64::from(b.observed_ns(0)), max_iv);
    // Single 128-frame datagrams at 48 kHz (2.667 ms each), the audio time
    // as `ArrivalClock::on_post` computes it.
    let mut b = BurstEstimator::new();
    let audio = 128 * 1_000_000_000 / 48_000;
    let (mut prev, mut max_iv) = (0, 0);
    for k in 0..6_000u64 {
        let t = (k * 128 * 1_000_000_000 + 24_000) / 48_000;
        b.on_arrival(t, k == 0, k > 0, audio);
        if k > 0 {
            max_iv = max_iv.max(t - prev);
        }
        prev = t;
    }
    assert_eq!(u64::from(b.observed_ns(0)), max_iv);
    assert_eq!(b.late_ns(), 0);
}

#[test]
fn carried_lateness_keeps_a_released_hold_exact() {
    // (c) One hold of 23.5 ms released at once (the `sim::Hold` shape):
    // every datagram due within the hold arrives at its end, in order.
    let mut b = BurstEstimator::new();
    let (last, _) = on_time_10s(&mut b);
    let end = last + 23_500 * US;
    let mut t_next = 10_000 * MS;
    while t_next < end {
        for k in 0..10 {
            let due = t_next + k * DG_SPACING;
            b.on_arrival(due.max(end), false, true, DG_AUDIO);
        }
        t_next += 10 * MS;
    }
    let mut last = t_next - 10 * MS + 9 * DG_SPACING;
    last = last.max(end);
    for _ in 0..100 {
        last = burst10(&mut b, t_next, false, last).0;
        t_next += 10 * MS;
    }
    assert_eq!(b.observed_ns(0), 23_500_000);
}

#[test]
fn carried_lateness_leaks_a_slow_sender() {
    // (d) A sender 900 ppm slow for 600 s of active time: each 10 ms burst
    // takes 10.009 ms. The 1000 ppm leak keeps the lateness from growing.
    let mut b = BurstEstimator::new();
    let period = 10 * MS + 9 * US;
    let (mut last, mut max_iv) = burst10(&mut b, 0, true, 0);
    let mut k = 1;
    while b.active_ns() < 600_000 * MS {
        let (l, iv) = burst10(&mut b, k * period, false, last);
        last = l;
        max_iv = max_iv.max(iv);
        k += 1;
    }
    let o = u64::from(b.observed_ns(0));
    assert!(o <= max_iv + 50 * US, "{o} vs {max_iv}");
}

#[test]
fn carried_lateness_resets() {
    // (e) An invalid interval, an idle arrival and `clear` each reset the
    // carry. Each case first builds lateness with one 30 ms interval.
    let late = |b: &mut BurstEstimator| {
        let (last, _) = burst10(b, 0, true, 0);
        burst10(b, last + 30 * MS, false, last).0
    };
    let mut b = BurstEstimator::new();
    let t = late(&mut b);
    assert!(b.late_ns() > 2 * MS);
    b.on_arrival(t + 10 * MS, false, false, DG_AUDIO);
    assert_eq!(b.late_ns(), 0, "invalid interval");
    // The next interval records with no carry.
    b.on_arrival(t + 50 * MS, false, true, DG_AUDIO);
    assert_eq!(b.observed_ns(0), 40_000_000);

    let mut b = BurstEstimator::new();
    let t = late(&mut b);
    b.on_arrival(t + 10 * MS, true, true, DG_AUDIO);
    assert_eq!(b.late_ns(), 0, "idle arrival");

    let mut b = BurstEstimator::new();
    let _ = late(&mut b);
    b.clear();
    assert_eq!(b.late_ns(), 0, "clear");
}

#[test]
fn carried_lateness_is_capped_at_50_ms() {
    // (f) Ten 30 ms intervals between 10 ms bursts: 20 ms more lateness
    // each, the recorded value capped at 50 ms.
    let mut b = BurstEstimator::new();
    let (mut last, _) = on_time_10s(&mut b);
    for _ in 0..10 {
        last = burst10(&mut b, last + 30 * MS, false, last).0;
        assert!(b.observed_ns(0) <= BURST_MAX_NS);
        assert!(b.late_ns() <= u64::from(BURST_MAX_NS));
    }
    assert_eq!(b.observed_ns(0), BURST_MAX_NS);
}

#[test]
fn arrival_clock_publishes_hint_until_eight_intervals() {
    let mut a = Arr::new();
    a.first(0);
    assert_eq!(a.sh.load_burst(), (1_000_000, 1_000_000));
    a.run(2 * MS, 7);
    // 7 intervals (2 ms, then 1 ms): the period is still the hint.
    assert_eq!(a.sh.load_burst(), (2_000_000, 1_000_000));
    a.c.set_capture_block_frames(96);
    a.run(20 * MS, 1);
    // 8 intervals (2, 1 x 6, 12 ms): median 1 ms; observed is
    // max(window 12 ms, hint 2 ms).
    assert_eq!(a.sh.load_burst(), (12_000_000, 1_000_000));
}

// ---- PI loop --------------------------------------------------------------

#[test]
fn pi_gains_match_the_table() {
    let a = pi_gains(Mode::Acquisition);
    close(a.kp * 1e6, 4603.0, 0.5);
    close(a.ki * 1e6, 8277.0, 0.5);
    assert_eq!((a.clamp, a.slew, a.err_tau_s), (2000e-6, 20_000e-6, 0.0));
    let t = pi_gains(Mode::Tracking);
    close(t.kp * 1e6, 349.0, 0.05);
    close(t.ki * 1e6, 21.15, 0.005);
    assert_eq!((t.clamp, t.slew, t.err_tau_s), (500e-6, 8e-6, 1.0));
}

#[test]
fn pi_update_order_and_anti_windup() {
    let g = pi_gains(Mode::Acquisition);
    // Unlimited: I' = I + Ki·e·T, δ = Kp·e + I'.
    let mut l = PiLoop::new();
    l.update(0.01, 0.01, 0.0, f64::INFINITY);
    let i = g.ki * 0.01 * 0.01;
    assert_eq!(l.integrator(), i);
    assert_eq!(l.delta(), g.kp * 0.01 + i);
    // Slew-limited (20000 ppm/s · 10 ms = 200 ppm): I does not accumulate.
    let mut l = PiLoop::new();
    l.update(0.1, 0.01, 0.0, f64::INFINITY);
    assert_eq!(l.delta(), 200e-6);
    assert_eq!(l.integrator(), 0.0);
    // Clamped (2000 ppm): I does not accumulate.
    let mut l = PiLoop::new();
    l.start(Mode::Acquisition, 1990e-6);
    l.update(10.0, 0.01, 0.0, f64::INFINITY);
    assert_eq!(l.delta(), 2000e-6);
    assert_eq!(l.integrator(), 1990e-6);
    // Tracking: first-order error low-pass, τ = 1 s, from 0.
    let mut l = PiLoop::new();
    l.start(Mode::Tracking, 0.0);
    l.update(1.0, 0.01, 0.0, f64::INFINITY);
    assert_eq!(l.filtered_error(), 0.01 / 1.01);
    // Non-finite error: nothing changes.
    let before = l.clone();
    assert!(!l.update(f64::NAN, 0.01, 0.0, 0.0));
    assert_eq!(
        (l.delta(), l.integrator()),
        (before.delta(), before.integrator())
    );
}

/// Runs `blocks` of zero error; returns the block index of the lock.
fn run_to_lock(l: &mut PiLoop, d_hat: f64, sigma: f64, blocks: u32) -> Option<u32> {
    (0..blocks).find(|_| l.update(0.0, 0.01, d_hat, sigma))
}

#[test]
fn lock_criterion_hold_and_switch() {
    let mut l = PiLoop::new();
    l.start(Mode::Acquisition, 0.0);
    let k = run_to_lock(&mut l, 100e-6, 0.0, 500).expect("locks");
    // 0.5 s minimum, then a 0.5 s hold: the lock is at the 100th block.
    assert!((98..=100).contains(&k), "lock at block {k}");
    assert_eq!(l.mode(), Mode::Tracking);
    assert_eq!((l.delta(), l.integrator()), (100e-6, 100e-6));
    assert_eq!(l.filtered_error(), 0.0);

    // d̂ is clamped to ±500 ppm at the switch.
    let mut l = PiLoop::new();
    run_to_lock(&mut l, -800e-6, 0.0, 500).expect("locks");
    assert_eq!(l.delta(), -500e-6);

    // The lock statistic must be ≤ 2.5 ppm.
    let mut l = PiLoop::new();
    assert_eq!(run_to_lock(&mut l, 0.0, 2.6e-6, 1000), None);
    let mut l = PiLoop::new();
    assert!(run_to_lock(&mut l, 0.0, 2.5e-6, 1000).is_some());

    // An error average above 0.01 ms never locks.
    let mut l = PiLoop::new();
    assert!(!(0..1000).any(|_| l.update(0.02, 0.01, 0.0, 0.0)));
}

#[test]
fn target_move_restarts_hold_and_average_but_not_the_minimum() {
    let mut l = PiLoop::new();
    for _ in 0..80 {
        assert!(!l.update(0.0, 0.01, 0.0, 0.0));
    }
    let t_mode = l.time_in_mode_s();
    assert!(l.hold_s() > 0.25);
    l.target_moved();
    assert_eq!((l.hold_s(), l.error_average()), (0.0, None));
    assert_eq!(l.time_in_mode_s(), t_mode);
    l.update(0.004, 0.01, 0.0, 0.0);
    assert_eq!(l.error_average(), Some(0.004), "restarts from the next e");
    let k = (0..200)
        .find(|_| l.update(0.0, 0.01, 0.0, 0.0))
        .expect("locks");
    // The hold restarted at block 81; it needs 0.5 s more.
    assert!((47..=50).contains(&k), "lock {k} blocks after the move");
}

#[test]
fn reacquire_keeps_the_integrator() {
    let mut l = PiLoop::new();
    run_to_lock(&mut l, 50e-6, 0.0, 500).expect("locks");
    l.update(0.5, 0.01, 50e-6, 0.0);
    let (d, i) = (l.delta(), l.integrator());
    l.reacquire();
    assert_eq!(l.mode(), Mode::Acquisition);
    assert_eq!((l.delta(), l.integrator()), (d, i));
    assert_eq!((l.time_in_mode_s(), l.hold_s()), (0.0, 0.0));
}

// ---- Target ---------------------------------------------------------------

#[test]
fn required_frames_worked_examples() {
    // 44.1 kHz in, 48 kHz out, 10 ms bursts, B = 480.
    assert_eq!(
        required_frames(10_000_000, 44_100, 48_000, 480, 32, None),
        1050
    );
    // 48 kHz in and out, 10 ms bursts, B = 480.
    assert_eq!(
        required_frames(10_000_000, 48_000, 48_000, 480, 32, None),
        1139
    );
    // 128-frame bursts (2.666 ms, as u32 ns), B = 128.
    assert_eq!(
        required_frames(2_666_666, 48_000, 48_000, 128, 32, None),
        434
    );
    // Same, with target_latency_ms = 10.0.
    assert_eq!(
        required_frames(2_666_666, 48_000, 48_000, 128, 32, Some(10_000_000)),
        480
    );
    // SPEC follow-up: a burst rounded *up* to whole ns (2_666_667) gives
    // one frame more in burst_frames and plan_frames.
    assert_eq!(
        required_frames(2_666_667, 48_000, 48_000, 128, 32, None),
        435
    );
    // A 200 ms latency floor is capped at 100 ms (4800 frames), which is
    // above the floor (2400 + 611 + 48).
    assert_eq!(
        required_frames(50_000_000, 48_000, 48_000, 480, 32, Some(200_000_000)),
        4800
    );
}

#[test]
fn fresh_head_examples_and_10_ms_bound() {
    assert_eq!(fresh_head(10_000_000, 10_000_000, 48_000), 96);
    assert_eq!(fresh_head(10_100_000, 10_000_000, 48_000), 96);
    assert_eq!(fresh_head(12_000_000, 10_000_000, 48_000), 144);
    // 1.5 × 1.1 ms excess = 1.65 ms is under the 2 ms floor;
    // 1.5 × 1.4 = 2.1 → 2.25 ms.
    assert_eq!(fresh_head(11_100_000, 10_000_000, 48_000), 96);
    assert_eq!(fresh_head(11_400_000, 10_000_000, 48_000), 108);
    // No burst-size-change rule (c11f29 D1): one long interval gives the
    // head of its excess, up to 10 ms.
    assert_eq!(fresh_head(15_000_000, 10_000_000, 48_000), 360);
    assert_eq!(fresh_head(25_000_000, 10_000_000, 48_000), 480);
    // Excess 0, 1.33, 1.34, 6.66, 6.67 and 40 ms (c11f29 acceptance).
    let head = |excess_us: u32| fresh_head(10_000_000 + excess_us * 1000, 10_000_000, 48_000);
    assert_eq!(head(0), 96, "2 ms");
    assert_eq!(head(1_330), 96, "1.995 ms → 2 ms");
    assert_eq!(head(1_340), 108, "2.01 ms → 2.25 ms");
    assert_eq!(head(6_660), 480, "9.99 ms → 10 ms");
    assert_eq!(head(6_670), 480, "10.005 ms → 10 ms cap");
    assert_eq!(head(40_000), 480, "60 ms → 10 ms cap");
    // At 1 MHz, frames are µs: 2 ms ≤ head ≤ 10 ms for every pair ≤ 50 ms.
    let (mut best, mut worst) = (u64::MAX, 0);
    for o in (0..=50_000_000u32).step_by(125_000) {
        for p in (0..=50_000_000u32).step_by(125_000) {
            let h = fresh_head(o, p, 1_000_000);
            best = best.min(h);
            worst = worst.max(h);
        }
    }
    assert_eq!((best, worst), (2_000, 10_000));
    assert_eq!(MAX_HEAD_NS, 10_000_000);
}

#[test]
fn fresh_head_minimum_is_2_ms() {
    // 64caf1: the minimum head is 2 ms (was 1 ms), at every rate.
    assert_eq!(MIN_HEAD_NS, 2_000_000);
    for (fs, frames) in [(44_100, 89), (48_000, 96), (96_000, 192), (192_000, 384)] {
        assert_eq!(fresh_head(0, 0, fs), frames, "{fs}");
        assert_eq!(fresh_head(10_000_000, 10_000_000, fs), frames, "{fs}");
    }
    // The floor holds up to excess = 4/3 ms (1.5 × excess = 2 ms) and the
    // next quarter starts one ns later.
    assert_eq!(fresh_head(11_333_333, 10_000_000, 48_000), 96);
    assert_eq!(fresh_head(11_333_334, 10_000_000, 48_000), 108);
}

#[test]
fn worked_example_targets_with_the_2_ms_head() {
    // §5.6.4 worked examples with a steady burst (observed = period, so
    // excess = 0 and the head is the 2 ms minimum): the pre-lock target is
    // required_frames + fresh.
    let target = |burst: u32, fs_in: u32, b: u32, tl: Option<u64>| {
        let req = required_frames(burst, fs_in, 48_000, b, 32, tl);
        let fresh = fresh_head(burst, burst, fs_in);
        let mut t = Target::default();
        t.update(req, fresh, false, b, 48_000);
        (fresh, t.frames())
    };
    assert_eq!(target(10_000_000, 44_100, 480, None), (89, 1050 + 89));
    assert_eq!(target(10_000_000, 48_000, 480, None), (96, 1139 + 96));
    assert_eq!(target(2_666_666, 48_000, 128, None), (96, 434 + 96));
    assert_eq!(target(2_666_667, 48_000, 128, None), (96, 435 + 96));
    assert_eq!(
        target(2_666_666, 48_000, 128, Some(10_000_000)),
        (96, 480 + 96)
    );
}

#[test]
fn target_before_lock_follows_required_and_only_grows_the_head() {
    let mut t = Target::default();
    let c = t.update(1000, 48, false, 480, 48_000);
    assert_eq!(
        (t.frames(), c),
        (
            1048,
            TargetChange {
                changed: true,
                rose: false
            }
        )
    );
    t.update(1000, 96, false, 480, 48_000);
    assert_eq!((t.frames(), t.held()), (1096, 96));
    let c = t.update(1000, 48, false, 480, 48_000);
    assert_eq!((t.frames(), c.changed), (1096, false));
    t.update(900, 48, false, 480, 48_000);
    assert_eq!((t.frames(), t.fall_frames()), (996, 0));
}

#[test]
fn target_rise_after_lock() {
    let mut t = Target::default();
    t.update(1000, 96, false, 480, 48_000);
    let mut u = t;
    let c = t.update(1200, 48, true, 480, 48_000);
    assert_eq!(
        c,
        TargetChange {
            changed: true,
            rose: true
        }
    );
    assert_eq!((t.frames(), t.held()), (1296, 96));
    // No burst-size-change rule (c11f29 D1): a rise always keeps the larger
    // of the held and the fresh head.
    u.update(1200, 480, true, 480, 48_000);
    assert_eq!((u.frames(), u.held()), (1680, 480));
}

#[test]
fn target_falls_after_20_s() {
    let mut t = Target::default();
    t.update(1200, 96, false, 480, 48_000); // 1296, held 96
    let mut blocks = 0;
    loop {
        blocks += 1;
        let c = t.update(1000, 48, true, 480, 48_000);
        if c.changed {
            assert!(!c.rose);
            break;
        }
        assert!(blocks < 5000);
    }
    assert_eq!(blocks, 2000, "20 s of 10 ms blocks");
    assert_eq!((t.frames(), t.held(), t.fall_frames()), (1048, 48, 0));
    // The band is 2 × fresh (c11f29 D3), not 2 × max(held, fresh): with
    // held 96 and fresh 48, a gap of 186 frames runs the timer, one of 96
    // restarts it.
    let mut t = Target::default();
    t.update(1200, 96, false, 480, 48_000);
    t.update(1000, 48, true, 480, 48_000);
    assert_eq!(t.fall_frames(), 480);
    t.update(1110, 48, true, 480, 48_000);
    assert_eq!((t.fall_frames(), t.frames()), (960, 1296));
    t.update(1200, 48, true, 480, 48_000);
    assert_eq!((t.fall_frames(), t.frames()), (0, 1296));
}

// ---- Slot clock -----------------------------------------------------------

/// Render-side harness: 48 kHz in and out, B = 480 (10 ms), H = 32, burst
/// word 10 ms / 10 ms. The arrival line is published each block so that
/// `fill = target_frames (previous block) + off` at the block instant.
/// `fs_in` and `b` may be changed; the arrival rate follows `fs_in`.
struct Rig {
    shared: ClockShared,
    render: RenderDll,
    clock: SlotClock,
    r: u64,
    phi: f64,
    state: StreamState,
    generation: Option<u32>,
    fs_in: u32,
    fs_out: u32,
    b: u32,
    /// Frames the consumer skipped after the block's step 4 (the
    /// start-of-Streaming skip), reported to `post_block`.
    skip: u64,
    t_ns: u64,
    y: u64,
    drift: f64,
    off: f64,
    arrival_point: bool,
    last_pre: Option<PreBlock>,
    /// Closed loop (709261): after each block `off` moves by the frames
    /// the drift brought in less the extra frames the trim consumed,
    /// `(fs_in / fs_out)·B·(drift − δ_used)`, so the loop works a fill
    /// error off as it would on a real stream.
    closed: bool,
    /// The ring `W − R` less the fill the arrival line gives (d0e2a9): 0
    /// puts the ring on the reading (`W = R + target + off`); `−off` keeps
    /// the ring on the target while the reading is `off` above it.
    ring_dev: f64,
}

const B: u32 = 480;

impl Rig {
    fn new() -> Self {
        let shared = ClockShared::new();
        shared.publish_burst(10_000_000, 10_000_000);
        Self {
            shared,
            render: RenderDll::new(48_000),
            clock: SlotClock::new(48_000, None),
            r: 100_000,
            phi: 0.0,
            state: StreamState::Priming,
            generation: Some(1),
            fs_in: 48_000,
            fs_out: 48_000,
            b: B,
            skip: 0,
            t_ns: 0,
            y: 0,
            drift: 0.0,
            off: 0.0,
            arrival_point: true,
            last_pre: None,
            closed: false,
            ring_dev: 0.0,
        }
    }

    fn t(&self) -> u64 {
        self.t_ns
    }

    fn input(&self) -> PreBlockInput {
        PreBlockInput {
            t_ns: self.t_ns,
            y: self.y,
            state: self.state,
            generation: self.generation,
            fs_in: self.fs_in,
            b: self.b,
            h: 32,
            r: self.r,
            phi: self.phi,
            w: (self.r as f64 + self.clock.target_frames() as f64 + self.off + self.ring_dev)
                .max(0.0)
                .round() as u64,
        }
    }

    fn block(
        &mut self,
        after: StreamState,
        cause: Option<Cause>,
        rebuffered: bool,
        final_pending: bool,
    ) {
        let (t, y) = (self.t_ns, self.y);
        self.render.on_block(t, y);
        let target = self.clock.target_frames() as f64;
        self.shared.publish_dll(&DllSnapshot {
            has_point: self.arrival_point,
            p: self.r as f64 + target + self.off,
            r: f64::from(self.fs_in) * (1.0 + self.drift),
            t_p_ns: t,
            sigma_r: 0.0,
        });
        let inp = self.input();
        let pre = self.clock.pre_block(&self.shared, &self.render, &inp);
        self.last_pre = Some(pre);
        self.clock.post_block(&PostBlockInput {
            after,
            cause,
            rebuffered,
            r: self.r + self.skip,
            phi: self.phi,
            final_segment_pending: final_pending,
        });
        if self.closed {
            let nominal = f64::from(self.fs_in) / f64::from(self.fs_out);
            let used = pre.rho / nominal - 1.0;
            self.off += nominal * f64::from(self.b) * (self.drift - used);
        }
        self.state = after;
        self.r += self.skip + u64::from(self.b);
        self.skip = 0;
        self.t_ns += u64::from(self.b) * 1_000_000_000 / u64::from(self.fs_out);
        self.y += u64::from(self.b);
    }

    fn stream(&mut self, n: u32) {
        for _ in 0..n {
            self.block(StreamState::Streaming, None, false, false);
        }
    }

    /// A Priming block (target computed), then the Priming exit.
    fn prime(&mut self) {
        self.state = StreamState::Priming;
        self.block(StreamState::Priming, None, false, false);
        self.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    }

    fn lock(&mut self) {
        self.prime();
        for _ in 0..3000 {
            if self.clock.locked_once() {
                return;
            }
            self.stream(1);
        }
        panic!("no lock");
    }

    fn pre(&self) -> PreBlock {
        self.last_pre.expect("a block ran")
    }

    /// Raises the burst estimate so the target rises (10 → 15 ms).
    fn raise_burst(&self) {
        self.shared.publish_burst(15_000_000, 10_000_000);
    }

    /// `target_frames − setpoint_frames`.
    fn gap(&self) -> f64 {
        self.clock.target_frames() as f64 - self.clock.setpoint_frames()
    }
}

/// The setpoint step of one 10 ms block at 48 kHz: 0.05 ms/s × 10 ms.
const SP_STEP: f64 = 48_000.0 * SETPOINT_RATE * 0.01;

#[test]
fn first_streaming_starts_in_acquisition_and_locks_to_d_hat() {
    let mut g = Rig::new();
    g.drift = 100e-6;
    g.prime();
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert_eq!(g.clock.target_frames(), 1139 + 96);
    assert!(g.pre().clocks_ready);
    let mut blocks = 0;
    while !g.clock.locked_once() {
        g.stream(1);
        blocks += 1;
        assert!(blocks < 300);
    }
    assert!((95..=105).contains(&blocks), "lock after {blocks} blocks");
    assert_eq!(g.clock.mode(), Mode::Tracking);
    close(g.clock.delta_ppm(), 100.0, 1e-6);
    // The lock block's δ is the next block's ratio (one-block δ lag).
    let d = g.clock.delta();
    g.stream(1);
    assert_eq!(g.pre().rho, 1.0 + d);
    assert_eq!(g.clock.rho(), g.pre().rho);
    assert_eq!(g.clock.reacquires(), 0);
    close(g.clock.fill_ms().unwrap(), g.clock.target_ms(), 1e-9);
}

#[test]
fn lock_switch_clamps_to_500_ppm() {
    let mut g = Rig::new();
    g.drift = 800e-6;
    g.lock();
    close(g.clock.delta_ppm(), 500.0, 1e-9);
}

#[test]
fn frozen_with_a_final_segment_or_without_a_point() {
    let mut g = Rig::new();
    g.off = 0.3;
    g.prime();
    g.stream(60);
    let before = g.clock.pi().clone();
    g.block(StreamState::Streaming, None, false, true);
    let after = g.clock.pi();
    assert_eq!(
        (
            after.delta(),
            after.integrator(),
            after.hold_s(),
            after.time_in_mode_s()
        ),
        (
            before.delta(),
            before.integrator(),
            before.hold_s(),
            before.time_in_mode_s()
        )
    );
    assert_eq!(
        (after.error_average(), after.filtered_error(), after.mode()),
        (
            before.error_average(),
            before.filtered_error(),
            before.mode()
        )
    );
    // No arrival point: frozen, no fill, not ready.
    g.arrival_point = false;
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!(g.pre().rho, 1.0 + before.delta(), "ρ from the held δ");
    assert_eq!(g.clock.pi().delta(), before.delta());
    assert_eq!(g.clock.pi().time_in_mode_s(), before.time_in_mode_s());
    assert!(!g.pre().clocks_ready && g.pre().fill_frames.is_none());
    // Concealing: frozen.
    g.arrival_point = true;
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert_eq!(g.clock.pi().time_in_mode_s(), before.time_in_mode_s());
    // Back in Streaming the loop updates again.
    g.block(StreamState::Streaming, Some(Cause::Resumed), false, false);
    assert!(g.clock.pi().time_in_mode_s() > before.time_in_mode_s());
}

#[test]
fn clocks_ready_needs_both_points() {
    let mut g = Rig::new();
    g.arrival_point = false;
    g.block(StreamState::Priming, None, false, false);
    assert!(!g.pre().clocks_ready);
    g.arrival_point = true;
    g.block(StreamState::Priming, None, false, false);
    assert!(g.pre().clocks_ready);
    // Render DLL without a point (device reopened, no block yet).
    let mut g = Rig::new();
    let p = g.clock.pre_block(
        &g.shared,
        &g.render,
        &PreBlockInput {
            t_ns: 0,
            y: 0,
            state: StreamState::Priming,
            generation: Some(1),
            fs_in: 48_000,
            b: B,
            h: 32,
            r: 0,
            phi: 0.0,
            w: 0,
        },
    );
    assert!(!p.clocks_ready && p.fill_frames.is_none());
    g.render.on_device_open(48_000);
    assert!(!g.render.has_point());
}

#[test]
fn reprime_after_lock_resumes_tracking_with_last_locked_trim() {
    let mut g = Rig::new();
    g.drift = 40e-6;
    g.lock();
    g.off = 2.0;
    g.stream(50);
    let i = g.clock.pi().integrator();
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    g.off = 0.0;
    g.prime();
    assert_eq!(g.clock.mode(), Mode::Tracking);
    // δ = I = last locked trim, then this block's update ran.
    let pi = g.clock.pi();
    assert!((pi.integrator() - i).abs() < 1e-9);
    assert_eq!(g.clock.reacquires(), 0);
}

#[test]
fn reprime_before_lock_resumes_acquisition_with_last_trim() {
    let mut g = Rig::new();
    g.off = 3.0;
    g.prime();
    g.stream(20);
    let d = g.clock.pi().delta();
    assert!(d != 0.0);
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    // Zero error in the Primed block: its update leaves δ = I = last trim.
    g.off = 0.0;
    g.block(StreamState::Priming, None, false, false);
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    close(g.clock.pi().delta(), d, 1e-9);
    close(g.clock.pi().integrator(), d, 1e-9);
}

#[test]
fn one_long_interval_in_streaming_raises_the_target_without_reacquire() {
    // c11f29: one 23.5 ms interval after lock, in Streaming, raises
    // `target_frames` at once (required 1787 + the 10 ms head), requests no
    // re-buffer, does not re-acquire, and the setpoint moves towards the
    // target by at most 0.05 ms/s per block with a PI update.
    let mut g = Rig::new();
    g.lock();
    g.stream(10);
    assert_eq!(g.clock.target_frames(), 1235);
    close(g.clock.setpoint_frames(), 1235.0, 0.0);
    g.shared.publish_burst(23_500_000, 10_000_000);
    // A short fill: the old Streaming predicate (fill − burst < W_low)
    // would have re-buffered.
    g.off = -600.0;
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!(g.clock.target_frames(), 1787 + 480);
    assert!(!g.pre().rebuffer, "never a re-buffer in Streaming");
    assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    close(g.clock.setpoint_frames(), 1235.0 + SP_STEP, 1e-9);
    let mut prev = g.clock.setpoint_frames();
    for _ in 0..200 {
        g.block(StreamState::Streaming, None, false, false);
        let sp = g.clock.setpoint_frames();
        assert!(sp > prev && sp - prev <= SP_STEP + 1e-9, "{prev} -> {sp}");
        prev = sp;
        assert!(!g.pre().rebuffer);
        assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    }
    close(g.clock.setpoint_ms(), 1235.0 / 48.0 + 201.0 * 0.0005, 1e-6);
    // The PI error is against the setpoint: fill on the setpoint is e = 0.
    g.off = g.clock.setpoint_frames() - g.clock.target_frames() as f64;
    g.block(StreamState::Streaming, None, false, false);
    close(
        g.clock.fill_ms().unwrap(),
        g.clock.setpoint_ms() - SP_STEP / 48.0,
        1e-9,
    );
}

#[test]
fn concealing_requests_a_rebuffer_while_the_setpoint_lags_by_1_ms() {
    // Not by this rule before the first lock: there the setpoint is the
    // target. A rise of the target in Concealing is the pre-lock refill's
    // (dcf2fb): 1 ms is not enough for it, the 10.5 ms of `raise_burst`
    // is.
    let mut g = Rig::new();
    g.prime();
    g.stream(5);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.shared.publish_burst(11_000_000, 10_000_000);
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.clock.target_frames() >= 1235 + 48);
    assert_eq!(g.gap(), 0.0, "the setpoint follows the target");
    assert!(!g.pre().rebuffer, "no re-buffer for a 1 ms rise");
    g.raise_burst();
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.pre().rebuffer, "the pre-lock refill");

    // After lock: the target rises in Concealing, the setpoint (frozen)
    // is far below: a re-buffer request.
    let mut g = Rig::new();
    g.lock();
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    assert!(!g.pre().rebuffer, "a Streaming block never requests");
    g.raise_burst();
    g.off = 600.0;
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    assert!(g.pre().rebuffer);
    assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    // Resumes in tracking with the setpoint on the target.
    g.off = 0.0;
    g.prime();
    assert_eq!(g.clock.mode(), Mode::Tracking);
    close(g.gap(), 0.0, 0.0);

    // A rise seen in Streaming: the setpoint lags; an underrun while it
    // still lags by 1 ms or more re-buffers; once the lag is under 1 ms a
    // Concealing block does not request one.
    let mut g = Rig::new();
    g.lock();
    g.shared.publish_burst(12_100_000, 10_000_000);
    g.stream(1);
    assert_eq!(g.clock.target_frames(), 1240 + 156);
    assert!(g.gap() >= 48.0);
    let mut c = g.clock.clone();
    let snap = (g.t_ns, g.y, g.r);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.pre().rebuffer, "lag {} frames", g.gap());
    std::mem::swap(&mut g.clock, &mut c);
    (g.t_ns, g.y, g.r) = snap;
    g.state = StreamState::Streaming;
    while g.gap() >= 48.0 {
        g.stream(1);
    }
    assert!(g.gap() > 48.0 - SP_STEP);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    // The setpoint holds while Concealing (frozen).
    let held = g.clock.setpoint_frames();
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer, "lag {} frames < 48", g.gap());
    assert_eq!(g.clock.setpoint_frames(), held);
}

#[test]
fn frozen_blocks_hold_the_setpoint() {
    let mut g = Rig::new();
    g.lock();
    g.raise_burst();
    g.stream(1);
    let sp = g.clock.setpoint_frames();
    // A final segment pending, no arrival point: frozen, setpoint kept.
    g.block(StreamState::Streaming, None, false, true);
    assert_eq!(g.clock.setpoint_frames(), sp);
    g.arrival_point = false;
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!(g.clock.setpoint_frames(), sp);
    g.arrival_point = true;
    g.block(StreamState::Streaming, None, false, false);
    close(g.clock.setpoint_frames(), sp + SP_STEP, 1e-9);
    assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
}

#[test]
fn start_of_streaming_sets_the_setpoint_to_the_target() {
    for cause in [Cause::Reset, Cause::EndOfStream] {
        let mut g = Rig::new();
        g.lock();
        g.raise_burst();
        g.stream(5);
        assert!(g.gap() > 200.0);
        let after = if cause == Cause::Reset {
            StreamState::Priming
        } else {
            StreamState::Idle
        };
        g.block(after, Some(cause), false, false);
        assert!(g.gap() > 200.0, "kept until the Start of Streaming");
        g.prime();
        close(g.gap(), 0.0, 0.0);
        assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    }
}

#[test]
fn a_fall_ramps_the_setpoint_down_in_tracking() {
    let mut g = Rig::new();
    g.shared.publish_burst(23_500_000, 10_000_000);
    g.lock();
    assert_eq!(g.clock.target_frames(), 2267);
    close(g.gap(), 0.0, 0.0);
    // The long interval leaves the window: required 1139, fresh 96; the
    // gap 1128 > 2 × 96 runs the 20 s fall timer.
    g.shared.publish_burst(10_000_000, 10_000_000);
    let mut blocks = 0;
    while g.clock.target_frames() == 2267 {
        g.stream(1);
        blocks += 1;
        assert!(blocks <= 2000);
    }
    assert_eq!(blocks, 2000, "20 s of 10 ms blocks");
    assert_eq!(g.clock.target_frames(), 1235);
    let mut prev = g.clock.setpoint_frames();
    assert!(prev > 2266.0);
    while g.clock.setpoint_frames() > 1235.0 {
        // The fill follows the setpoint, as the loop keeps it (with the
        // fill on the target it would be 21.5 ms off: a fill-bound
        // re-prime, 709261).
        g.off = g.clock.setpoint_frames() - g.clock.target_frames() as f64;
        g.stream(1);
        let sp = g.clock.setpoint_frames();
        assert!(sp < prev && prev - sp <= SP_STEP + 1e-9, "{prev} -> {sp}");
        prev = sp;
        assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
        assert!(!g.pre().rebuffer);
    }
    // 1032 frames at 0.024 frames per block: about 43,000 blocks (7.2 min).
    assert_eq!(g.clock.setpoint_frames(), 1235.0);
}

#[test]
fn the_cap_floor_is_held_against_period_jitter() {
    // Up at once; down only past 1 ms (48 frames at 48 kHz); 0 restarts.
    assert_eq!(hold_cap_floor(0, 1000, 48_000), 1000);
    assert_eq!(hold_cap_floor(1000, 1001, 48_000), 1001);
    assert_eq!(hold_cap_floor(1000, 952, 48_000), 1000);
    assert_eq!(hold_cap_floor(1000, 951, 48_000), 951);
    // A cap below the period floor with a median period that jitters by
    // a frame every block: the applied target holds.
    let mut g = Rig::new();
    g.clock = SlotClock::new(48_000, None).with_max_target_ms(Some(10.0));
    g.prime();
    let t0 = g.clock.target_frames();
    for k in 0..400u32 {
        let p = 10_000_000 - 100_000 * (k % 2);
        g.shared.publish_burst(10_000_000, p);
        g.stream(1);
        assert_eq!(g.clock.target_frames(), t0, "block {k}");
    }
    assert!(g.clock.locked_once(), "the hold is not restarted");
}

#[test]
fn the_cap_bounds_the_applied_target() {
    let capped = |ms: f64| {
        let mut g = Rig::new();
        g.clock = SlotClock::new(48_000, None).with_max_target_ms(Some(ms));
        g
    };
    // 30 ms = 1440 frames; the period floor at 10 ms bursts is 1139 + 96.
    let mut g = capped(30.0);
    g.prime();
    assert_eq!(
        (g.clock.target_frames(), g.clock.target_capped()),
        (1235, false)
    );
    g.stream(150);
    assert!(g.clock.locked_once());
    g.shared.publish_burst(23_500_000, 10_000_000);
    g.stream(1);
    assert_eq!(g.clock.target().frames(), 2267, "uncapped");
    assert_eq!(
        (g.clock.target_frames(), g.clock.target_capped()),
        (1440, true)
    );
    close(g.clock.target_ms(), 30.0, 1e-12);
    // A longer interval: still at the cap, never above.
    g.shared.publish_burst(40_000_000, 10_000_000);
    g.stream(1);
    assert_eq!(
        (g.clock.target_frames(), g.clock.target_capped()),
        (1440, true)
    );
    // Concealing at the cap with the setpoint on it: no re-buffer.
    g.prime();
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer);

    // A cap below the period floor: the floor wins, and with a steady
    // period there is nothing to cap.
    let mut g = capped(10.0);
    g.shared.publish_burst(23_500_000, 23_500_000);
    g.prime();
    // required(23.5) = 1787, + 96: the uncapped target is the floor.
    assert_eq!(
        (g.clock.target_frames(), g.clock.target_capped()),
        (1883, false)
    );
    g.shared.publish_burst(30_000_000, 23_500_000);
    g.stream(1);
    assert!(g.clock.target().frames() > 1883);
    assert_eq!(
        (g.clock.target_frames(), g.clock.target_capped()),
        (1883, true)
    );
    // No cap: target_capped stays false.
    let mut g = Rig::new();
    g.shared.publish_burst(40_000_000, 10_000_000);
    g.prime();
    assert!(!g.clock.target_capped());
    assert_eq!(g.clock.target_frames(), g.clock.target().frames());
}

#[test]
fn target_is_not_updated_while_idle() {
    let mut g = Rig::new();
    g.lock();
    // Target falls only after 20 s; start the fall timer, then pause.
    g.shared.publish_burst(3_000_000, 3_000_000);
    g.stream(10);
    let t = *g.clock.target();
    assert!(t.fall_frames() > 0);
    g.block(StreamState::Idle, Some(Cause::EndOfStream), false, false);
    // The Idle block itself was still Streaming at step 3.
    let t = *g.clock.target();
    g.raise_burst();
    for _ in 0..3000 {
        g.block(StreamState::Idle, None, false, false);
    }
    assert_eq!(*g.clock.target(), t, "target, held and fall timer kept");
}

#[test]
fn new_generation_clears_target_and_lock() {
    let mut g = Rig::new();
    g.drift = 60e-6;
    g.lock();
    g.raise_burst();
    g.stream(1);
    assert!(g.clock.locked_once());
    assert!(g.clock.delta() != 0.0);
    g.generation = Some(2);
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(g.pre().rho, 1.0, "δ = 0 for a new generation");
    assert!(!g.clock.locked_once());
    assert_eq!(g.clock.target().held(), 360, "held restarted from 0");
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert_eq!(g.clock.pi().integrator(), 0.0);
}

#[test]
fn device_open_restarts_the_loop_as_first_streaming() {
    // While Streaming: the loop restarts (acquisition, δ = I = 0, not
    // locked), ρ = ρ_nom at once, and the next Start of Streaming is a
    // first one even though the slot was streaming (§5.6.2).
    let mut g = Rig::new();
    g.drift = 60e-6;
    g.lock();
    g.stream(5);
    let target = g.clock.target_frames();
    g.clock.on_device_open(48_000);
    g.render.on_device_open(48_000);
    assert_eq!((g.clock.mode(), g.clock.delta()), (Mode::Acquisition, 0.0));
    assert_eq!(g.clock.rho(), 1.0);
    assert!(!g.clock.locked_once());
    assert_eq!(g.clock.target_frames(), target, "target kept");
    // A consumer that kept streaming (no re-prime) moves δ; the next
    // Start of Streaming still starts from δ = I = 0.
    g.off = 2.0;
    g.stream(3);
    assert!(g.clock.delta() != 0.0);
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    g.off = 0.0;
    g.prime();
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert_eq!((g.clock.delta(), g.clock.pi().integrator()), (0.0, 0.0));

    // While Priming: the next Start of Streaming is a first one.
    let mut g = Rig::new();
    g.drift = 60e-6;
    g.lock();
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    g.clock.on_device_open(48_000);
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(g.pre().rho, 1.0, "δ = 0 after the reopen");
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert!(g.clock.pi().delta().abs() < 300e-6, "started from 0");
    assert!(g.clock.pi().integrator().abs() < 1e-6);
}

#[test]
fn device_open_at_a_new_fs_out() {
    // 48 kHz in; the device reopens at 96 kHz out while Streaming. The
    // consumer re-primes the slot (PlcCore::on_device_open).
    let mut g = Rig::new();
    g.drift = 60e-6;
    g.lock();
    g.stream(5);
    assert!(g.clock.delta() != 0.0);
    let held = g.clock.target().held();
    g.fs_out = 96_000;
    g.render.on_device_open(96_000);
    g.clock.on_device_open(96_000);
    assert_eq!(g.clock.rho(), 0.5, "ρ_nom of the new rates, δ = 0");
    g.state = StreamState::Priming;
    g.block(StreamState::Priming, None, false, false);
    // ρ_nom, δ = 0; the pre-lock target uses the new fs_out (render
    // period 5 ms, W_low at 96 kHz out).
    assert_eq!(g.pre().rho, 0.5);
    let fresh = fresh_head(10_000_000, 10_000_000, 48_000);
    assert_eq!(
        g.clock.target_frames(),
        required_frames(10_000_000, 48_000, 96_000, B, 32, None) + held.max(fresh)
    );
    assert_ne!(
        required_frames(10_000_000, 48_000, 96_000, B, 32, None),
        required_frames(10_000_000, 48_000, 48_000, B, 32, None)
    );
    // The Primed block: first Start of Streaming, T_block = 480/96000.
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert_eq!(g.clock.pi().time_in_mode_s(), 0.005);
    // ρ follows the new ρ_nom with the trim of the Primed block.
    let d = g.clock.delta();
    g.stream(1);
    assert_eq!(g.pre().rho, 0.5 * (1.0 + d));
}
#[test]
fn non_finite_inputs_leave_rho_nominal() {
    let mut g = Rig::new();
    g.phi = f64::NAN;
    g.prime();
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!(g.pre().rho, 1.0);
    assert!(g.pre().fill_frames.is_none());
    assert_eq!(g.clock.pi().delta(), 0.0);
    // A non-finite published line counts as no point.
    let mut g = Rig::new();
    g.prime();
    g.shared.publish_dll(&DllSnapshot {
        has_point: true,
        p: f64::NAN,
        r: 48_000.0,
        t_p_ns: 0,
        sigma_r: 0.0,
    });
    let p = g.clock.pre_block(
        &g.shared,
        &g.render,
        &PreBlockInput {
            t_ns: g.t(),
            y: g.y,
            state: StreamState::Streaming,
            generation: Some(1),
            fs_in: 48_000,
            b: B,
            h: 32,
            r: g.r,
            phi: 0.0,
            w: g.r,
        },
    );
    assert!(!p.clocks_ready);
    // Unusable rates never give a NaN ratio.
    assert_eq!(ratio(0, 48_000, 0.0), 1.0);
    assert_eq!(ratio(48_000, 0, 0.0), 1.0);
    assert_eq!(ratio(44_100, 48_000, f64::NAN), 44_100.0 / 48_000.0);
    assert_eq!(ratio(48_000, 48_000, -2.0), 1.0);
}

#[test]
fn idle_rephase_does_not_feed_the_pause_to_s() {
    // 1 ms spacing, then a 5 s pause and an Idle start: the provisional
    // phase point resets the spacing reference, so S never sees the pause.
    let mut a = Arr::new();
    a.first(0);
    a.run(MS, 300);
    let s0 = a.dll().spacing_s().expect("S");
    close(s0, 0.001, 1e-4);
    a.send(D {
        idle: true,
        ..D::start(5300 * MS, 7)
    });
    assert_eq!(a.action(), Some(TimelineAction::Rephase));
    a.run(5301 * MS, 50);
    assert!(a.dll().has_point());
    let s = a.dll().spacing_s().expect("S");
    close(s, 0.001, 1e-4);
}

#[test]
fn slot_clock_rho_before_and_at_the_first_block() {
    let c = SlotClock::new(48_000, None);
    assert_eq!((c.rho(), c.delta()), (1.0, 0.0));
    let mut g = Rig::new();
    g.fs_in = 44_100;
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(g.pre().rho, 44_100.0 / 48_000.0);
}

#[test]
fn primed_block_errs_at_the_post_skip_position() {
    // Fill 500 frames above the target at step 4; the consumer skips them
    // (prime_skip), so the Primed block's PI error is 0.
    let mut g = Rig::new();
    g.block(StreamState::Priming, None, false, false);
    g.off = 500.0;
    g.skip = 500;
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    close(
        g.pre().fill_frames.unwrap(),
        g.clock.target_frames() as f64 + 500.0,
        0.0,
    );
    assert_eq!(g.clock.fill_ms(), Some(g.clock.target_ms()));
    assert_eq!(g.clock.pi().error_average(), Some(0.0));
    assert_eq!((g.clock.delta(), g.clock.pi().integrator()), (0.0, 0.0));
}

#[test]
fn target_change_restarts_hold_and_reacquire_restarts_the_average() {
    // Before lock: a change restarts the hold (the same block's update
    // then adds one T_block).
    let mut g = Rig::new();
    g.prime();
    g.stream(80);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    assert!(g.clock.pi().hold_s() > 0.25);
    g.raise_burst();
    // Fill on the new target (1379 + 360), so the criterion still holds.
    g.off = (1379 + 360 - 1235) as f64;
    g.stream(1);
    assert_eq!(g.clock.target_frames(), 1379 + 360);
    assert_eq!(g.clock.pi().hold_s(), 0.01);

    // After lock a change has no loop effect (c11f29 D5): no re-acquire,
    // the error average is not restarted, and e is against the setpoint.
    let mut g = Rig::new();
    g.lock();
    g.stream(10);
    let avg = g.clock.pi().error_average().expect("average");
    g.raise_burst();
    g.off = 600.0;
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    let e = g.clock.fill_ms().unwrap() - g.clock.setpoint_ms();
    // fill = 1235 + 600, setpoint 1235 + one step.
    close(e, (600.0 - SP_STEP) / 48.0, 1e-9);
    let a = (0.01f64 / ERR_AVG_S).min(1.0);
    close(
        g.clock.pi().error_average().unwrap(),
        avg + a * (e - avg),
        1e-12,
    );
}

#[test]
fn fs_in_rebind_exit_block_uses_the_new_rho_nom() {
    // Locked at 48 kHz in and out; a Reset rebinds to 96 kHz while
    // Streaming (fade, then Priming in that block). The Priming exit is
    // the next block, which renders at 2·(1 + δ).
    let mut g = Rig::new();
    g.drift = 60e-6;
    g.lock();
    g.stream(5);
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    let d = g.clock.delta();
    assert!(d != 0.0);
    g.fs_in = 96_000;
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert_eq!(g.pre().rho, 2.0 * (1.0 + d));
    assert_eq!(g.clock.rho(), 2.0 * (1.0 + d));
    assert!(g.clock.locked_once(), "lock kept");
}

#[test]
fn fs_in_change_clears_the_target_at_the_first_update_at_the_new_rate() {
    // Locked at 48 kHz with 12/10 ms bursts (held 144). EndOfStream, then
    // in Idle a Reset at 96 kHz and another EndOfStream: Idle blocks at
    // 96 kHz skip the update. The next Reset primes at 96 kHz; that
    // block's update clears the target state and rebuilds it with the
    // after-lock rise rule, with no loop effect.
    let mut g = Rig::new();
    g.shared.publish_burst(12_000_000, 10_000_000);
    g.lock();
    g.stream(5);
    assert_eq!(g.clock.target().held(), 144);
    g.block(StreamState::Idle, Some(Cause::EndOfStream), false, false);
    g.block(StreamState::Idle, Some(Cause::EndOfStream), false, false);
    g.fs_in = 96_000;
    g.shared.publish_burst(10_000_000, 10_000_000);
    for _ in 0..5 {
        g.block(StreamState::Idle, None, false, false);
    }
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    let before = *g.clock.target();
    assert_eq!(before.held(), 144, "not updated while Idle");
    g.block(StreamState::Priming, None, false, false);
    let fresh = fresh_head(10_000_000, 10_000_000, 96_000);
    assert_eq!(fresh, 192);
    let t = *g.clock.target();
    assert_eq!(t.held(), fresh);
    assert_eq!(
        t.frames(),
        required_frames(10_000_000, 96_000, 48_000, B, 32, None) + fresh
    );
    assert_eq!(t.fall_frames(), 0);
    assert!(g.clock.locked_once(), "lock kept");
    assert!(!g.pre().rebuffer);
    assert_eq!((g.clock.reacquires(), g.clock.mode()), (0, Mode::Tracking));
    // Later updates at the same fs_in do not clear it again.
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(*g.clock.target(), t);
}

// ---- Publication ------------------------------------------------------------

#[test]
fn seqlock_two_threads_never_tear() {
    let sh = Arc::new(ClockShared::new());
    let done = Arc::new(AtomicBool::new(false));
    let writer = {
        let sh = Arc::clone(&sh);
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            for k in 1..=300_000u64 {
                let x = k as f64;
                sh.publish_dll(&DllSnapshot {
                    has_point: k % 2 == 1,
                    p: x,
                    r: x + 0.5,
                    t_p_ns: k,
                    sigma_r: -x,
                });
            }
            done.store(true, Ordering::Release);
        })
    };
    let (mut ok, mut misses, mut last) = (0u64, 0u64, 0u64);
    loop {
        let finished = done.load(Ordering::Acquire);
        match sh.read_dll() {
            Some(s) => {
                let k = s.t_p_ns;
                if k != 0 {
                    let x = k as f64;
                    assert_eq!((s.p, s.r, s.sigma_r), (x, x + 0.5, -x), "torn at {k}");
                    assert_eq!(s.has_point, k % 2 == 1, "torn at {k}");
                }
                assert!(k >= last, "went backwards");
                last = k;
                ok += 1;
            }
            None => misses += 1,
        }
        if finished {
            break;
        }
    }
    writer.join().unwrap();
    assert_eq!(sh.read_dll().map(|s| s.t_p_ns), Some(300_000));
    assert!(ok > 0, "reads: {ok}, misses: {misses}");
}

#[test]
fn seqlock_reader_is_bounded_and_keeps_the_previous_snapshot() {
    let mut g = Rig::new();
    g.prime();
    assert!(g.pre().clocks_ready);
    let snap = g.clock.arrival_snapshot();
    // A writer stuck mid-write (odd sequence): the reader gives up after
    // 1 + SEQLOCK_RETRIES attempts.
    g.shared.seq.store(101, Ordering::Relaxed);
    assert_eq!(g.shared.read_dll(), None);
    let p = g.clock.pre_block(
        &g.shared,
        &g.render,
        &PreBlockInput {
            t_ns: g.t(),
            y: g.y,
            state: StreamState::Streaming,
            generation: Some(1),
            fs_in: 48_000,
            b: B,
            h: 32,
            r: g.r,
            phi: 0.0,
            w: g.r,
        },
    );
    assert!(p.clocks_ready);
    assert_eq!(g.clock.arrival_snapshot(), snap);
}

#[test]
fn w_low_delta_margin_uses_the_acquisition_clamp() {
    // SPEC §5.5.1: the W_low margin is sized for the largest trim, the
    // acquisition clamp (tracking's 500 ppm is smaller).
    let ppm = (ACQ_CLAMP.max(TRK_CLAMP) * 1e6).round() as u32;
    assert_eq!(ppm, crate::plc::W_LOW_DELTA_MAX_PPM);
}

// ---- Fill bound (709261) ----------------------------------------------------

/// Frames of `ms` at 48 kHz.
fn ms48(ms: f64) -> f64 {
    ms * 48.0
}

/// A locked closed-loop rig at +100 ppm (the Gate 1 model's drift).
fn locked_closed() -> Rig {
    let mut g = Rig::new();
    g.drift = 100e-6;
    g.lock();
    g.stream(100);
    g.closed = true;
    g
}

/// Streams until the clock requests a re-buffer or `max_s` passes; the
/// requesting block ran as a Streaming block (not yet applied). Returns
/// the request's time after `t0`, s.
fn stream_until_request(g: &mut Rig, t0: u64, max_s: f64) -> Option<f64> {
    let n = (max_s * 100.0).round() as u32;
    for _ in 0..n {
        g.stream(1);
        if g.pre().rebuffer {
            return Some((g.t() - 10 * MS - t0) as f64 / 1e9);
        }
    }
    None
}

#[test]
fn fill_bound_small_steps_are_left_to_the_loop() {
    for d in [0.93, -0.93, 5.0, -5.0, 9.0, -9.0] {
        let mut g = locked_closed();
        g.off += ms48(d);
        let t0 = g.t();
        let mut peak: f64 = 0.0;
        for _ in 0..6000 {
            g.stream(1);
            assert!(!g.pre().rebuffer, "step {d} ms: request");
            assert!(g.clock.fill_bound_hold_s() == 0.0, "step {d} ms: held");
            peak = peak.max(g.clock.pi().filtered_error().abs());
        }
        assert_eq!(g.t() - t0, 60_000 * MS);
        assert!(peak > 0.5 * d.abs(), "step {d} ms: peak e_f {peak}");
        assert_eq!(g.clock.mode(), Mode::Tracking);
    }
}

#[test]
fn fill_bound_large_steps_request_a_reprime() {
    for d in [
        12.0, -12.0, 20.0, -20.0, 50.0, 150.0, -150.0, 300.0, -300.0, 1000.0,
    ] {
        let mut g = locked_closed();
        g.off += ms48(d);
        let t0 = g.t();
        let t = stream_until_request(&mut g, t0, 5.0).unwrap_or(f64::INFINITY);
        let max = if d.abs() >= 50.0 { 1.0 } else { 3.0 };
        assert!(t >= 0.5 && t <= max, "step {d} ms: first request at {t} s");
        assert!(g.clock.fill_bound_hold_s() >= FILL_BOUND_HOLD_S);
        // Repeated until applied: the PLC applies it in the next block.
        g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
        assert!(g.pre().rebuffer, "step {d} ms: request repeated");
        let trim = g.clock.pi().integrator();
        // Priming: no request; then the aligned exit (the skip, or the
        // ring refilled to the target) puts the fill on the target, with
        // the loop's own effect left out from here.
        g.closed = false;
        g.off = 0.0;
        g.block(StreamState::Priming, None, false, false);
        assert!(!g.pre().rebuffer, "step {d} ms: request in Priming");
        g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
        assert!(!g.pre().rebuffer);
        assert_eq!(
            g.clock.setpoint_frames(),
            g.clock.target_frames() as f64,
            "step {d} ms"
        );
        assert_eq!(g.clock.mode(), Mode::Tracking, "step {d} ms");
        close(g.clock.delta(), trim, 1e-9);
        close(g.clock.pi().integrator(), trim, 1e-9);
        close(g.clock.pi().filtered_error(), 0.0, 1e-6);
        assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "step {d} ms");
        // And no further request: the fill is back on the setpoint.
        for _ in 0..1500 {
            g.stream(1);
            assert!(!g.pre().rebuffer, "step {d} ms: second request");
        }
    }
}

#[test]
fn fill_bound_never_requests_before_the_first_lock() {
    // The reading 300 ms above the target with the ring on the target, so
    // the pre-lock backlog bound (d0e2a9) does not request either.
    let mut g = Rig::new();
    g.drift = 100e-6;
    g.off = ms48(300.0);
    g.ring_dev = -g.off;
    g.prime();
    for k in 0..3000 {
        g.stream(1);
        assert!(!g.pre().rebuffer, "block {k}");
        assert_eq!(g.clock.fill_bound_hold_s(), 0.0);
    }
    assert!(!g.clock.locked_once());
    assert!(g.clock.pi().filtered_error() > 250.0);
    // Concealing before the lock: no request either.
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer);
}

#[test]
fn fill_bound_ramp_and_frozen_blocks_do_not_count() {
    // A 30 ms target rise and fall after the lock, the fill on the
    // setpoint (ramped at 0.05 ms/s): no request although the fill is up
    // to 30 ms from the target.
    let mut g = Rig::new();
    g.lock();
    g.shared.publish_burst(32_000_000, 10_000_000);
    let follow = |g: &mut Rig, n: u32| {
        for _ in 0..n {
            g.off = g.clock.setpoint_frames() - g.clock.target_frames() as f64;
            g.stream(1);
            assert!(!g.pre().rebuffer);
            assert_eq!(g.clock.fill_bound_hold_s(), 0.0);
        }
    };
    follow(&mut g, 1);
    assert_eq!(g.clock.target_frames(), 1235 + 1440, "30 ms rise");
    let mut widest: f64 = 0.0;
    while g.gap() > 0.0 {
        follow(&mut g, 1);
        widest = widest.max(g.gap());
    }
    assert!(widest > ms48(29.0), "gap {widest}");
    g.shared.publish_burst(10_000_000, 10_000_000);
    while g.clock.target_frames() != 1235 {
        follow(&mut g, 1);
    }
    while g.gap() < 0.0 {
        follow(&mut g, 1);
        widest = widest.max(-g.gap());
    }
    assert_eq!(g.clock.setpoint_frames(), 1235.0);

    // Frozen blocks neither add to nor clear the hold.
    let mut g = Rig::new();
    g.lock();
    g.off = ms48(20.0);
    while g.clock.fill_bound_hold_s() < 0.1 {
        g.stream(1);
    }
    let held = g.clock.fill_bound_hold_s();
    assert!(held < FILL_BOUND_HOLD_S);
    // With the fill on the setpoint these blocks would clear it.
    g.off = 0.0;
    g.block(StreamState::Streaming, None, false, true);
    assert_eq!(g.clock.fill_bound_hold_s(), held, "final segment pending");
    g.arrival_point = false;
    g.block(StreamState::Streaming, None, false, false);
    assert_eq!(g.clock.fill_bound_hold_s(), held, "no arrival point");
    g.arrival_point = true;
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert_eq!(g.clock.fill_bound_hold_s(), held, "Concealing");
    g.off = ms48(20.0);
    g.block(StreamState::Streaming, Some(Cause::Resumed), false, false);
    close(g.clock.fill_bound_hold_s(), held + 0.01, 1e-12);
    while g.clock.fill_bound_hold_s() < FILL_BOUND_HOLD_S {
        assert!(!g.pre().rebuffer);
        g.stream(1);
    }
    // Requested in Streaming and in Concealing (the setpoint is on the
    // target: not the c11f29 refill request), not in Priming or Idle.
    let c = g.clock.clone();
    let snap = (g.t_ns, g.y, g.r);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    assert!(g.pre().rebuffer, "Streaming");
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.pre().rebuffer, "Concealing");
    assert_eq!(g.gap(), 0.0);
    for state in [StreamState::Priming, StreamState::Idle] {
        g.clock = c.clone();
        (g.t_ns, g.y, g.r) = snap;
        g.state = state;
        g.block(state, None, false, false);
        assert!(!g.pre().rebuffer, "{state:?}");
        assert!(g.clock.fill_bound_hold_s() >= FILL_BOUND_HOLD_S);
    }
    // A device reopen and a new generation clear the hold.
    g.clock = c.clone();
    g.clock.on_device_open(48_000);
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "device reopen");
    g.clock = c;
    (g.t_ns, g.y, g.r) = snap;
    g.generation = Some(2);
    g.state = StreamState::Priming;
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "new generation");
}

#[test]
fn fill_bound_requests_are_spaced() {
    let mut g = Rig::new();
    g.lock();
    g.off = ms48(50.0);
    let t0 = g.t();
    let first = stream_until_request(&mut g, t0, 2.0).expect("first request");
    assert!(first <= 1.0, "first request at {first} s");
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    assert!(g.pre().rebuffer);
    let applied = g.t() - 10 * MS;
    // The error is held across the Primed block (no skip applied).
    g.prime();
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0);
    let t = stream_until_request(&mut g, applied, 12.0).unwrap_or(f64::INFINITY);
    assert!(
        (FILL_REPRIME_SPACING_S..=11.0).contains(&t),
        "second request {t} s after the block that applied the first"
    );
    // The hold itself was long reached: only the spacing held it back.
    assert!(g.clock.fill_bound_hold_s() > 9.0);
    // A request made in Concealing counts as well: applied there, it
    // restarts the spacing.
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    assert!(g.pre().rebuffer);
    let applied = g.t() - 10 * MS;
    g.prime();
    let t = stream_until_request(&mut g, applied, 12.0).unwrap_or(f64::INFINITY);
    assert!(
        (FILL_REPRIME_SPACING_S..=11.0).contains(&t),
        "third at {t} s"
    );
}

#[test]
fn fill_bound_spacing_survives_a_device_open() {
    // The spacing is per generation (SPEC §5.6.3): an output device
    // (re)open resets `over` but does not restart it, so the re-prime
    // after the reopen waits for the spacing of the one before.
    let mut g = Rig::new();
    g.lock();
    g.off = ms48(50.0);
    let t0 = g.t();
    stream_until_request(&mut g, t0, 2.0).expect("first request");
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    assert!(g.pre().rebuffer);
    let applied = g.t() - 10 * MS;
    g.clock.on_device_open(48_000);
    g.render.on_device_open(48_000);
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "right after the open");
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    g.prime();
    // Not locked, `off` still +50 ms and the ring on the reading: the
    // pre-lock backlog bound's hold runs, and only the spacing holds it.
    let t = stream_until_request(&mut g, applied, 12.0).unwrap_or(f64::INFINITY);
    assert!(
        (FILL_REPRIME_SPACING_S..=FILL_REPRIME_SPACING_S + 0.02).contains(&t),
        "request {t} s after the block that applied the first"
    );
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::PrelockBacklog));
    assert!(
        g.clock.fill_bound_hold_s() > 5.0,
        "the hold was long reached"
    );
}

// ---- Pre-lock refill (dcf2fb) ------------------------------------------------

/// A primed, not yet locked rig whose loop has updated (with a non-zero
/// trim from a 3-frame error), and whose last Streaming block saw the fill
/// `deficit` frames below the target. Returns the trim that block left.
fn prelock_short(deficit: f64) -> (Rig, f64) {
    let mut g = Rig::new();
    g.off = 3.0;
    g.prime();
    g.stream(20);
    g.off = -deficit;
    g.stream(1);
    assert!(!g.clock.locked_once());
    let trim = g.clock.delta();
    assert!(trim != 0.0);
    (g, trim)
}

/// The fill of the last loop update is the fill the request compares with.
fn fill_last_deficit(g: &Rig) -> f64 {
    g.clock.target_frames() as f64 - g.clock.fill_last.expect("a loop update")
}

#[test]
fn prelock_refill_requests_in_concealing_below_the_target() {
    // 5 ms is the threshold itself (with a 1e-6 frame margin for the
    // render DLL's rounding of the fill).
    for d in [5.0, 20.0, 40.0] {
        let (mut g, trim) = prelock_short(ms48(d) + 1e-6);
        close(fill_last_deficit(&g), ms48(d), 1e-5);
        // The underrun block starts in Streaming: no request.
        g.block(
            StreamState::Concealing,
            Some(Cause::LowWatermark),
            false,
            false,
        );
        assert!(!g.pre().rebuffer, "{d} ms: Streaming");
        // The first block that starts in Concealing requests; the PLC
        // applies it there (Concealing → Priming, R kept).
        g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
        assert!(g.pre().rebuffer, "{d} ms: first Concealing block");
        // Frozen since the Streaming block: the trim is the last one.
        assert_eq!(g.clock.delta(), trim);
        // Priming: no request. The aligned exit puts the fill on the
        // target: the same-session re-prime before a lock (§5.6.3).
        g.off = 0.0;
        g.block(StreamState::Priming, None, false, false);
        assert!(!g.pre().rebuffer, "{d} ms: Priming");
        g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
        assert!(!g.pre().rebuffer, "{d} ms: Primed block");
        assert_eq!(
            g.clock.setpoint_frames(),
            g.clock.target_frames() as f64,
            "{d} ms"
        );
        assert_eq!(g.clock.mode(), Mode::Acquisition, "{d} ms");
        assert!(!g.clock.locked_once());
        // δ = I = the last trim; the Primed block's update has zero error.
        close(g.clock.delta(), trim, 1e-9);
        close(g.clock.pi().integrator(), trim, 1e-9);
        // The old fill is gone: the reference is now the Primed block's
        // own fill, on the target.
        close(fill_last_deficit(&g), 0.0, 1e-6);
        // A later underrun at the same target does not request again.
        g.block(
            StreamState::Concealing,
            Some(Cause::LowWatermark),
            false,
            false,
        );
        g.block(StreamState::Concealing, None, false, false);
        assert!(!g.pre().rebuffer, "{d} ms: second underrun at the target");
    }
}

#[test]
fn prelock_refill_leaves_small_deficits_and_other_states() {
    // Below the threshold: the loop makes it up.
    for d in [0.0, 2.0, 4.9] {
        let (mut g, _) = prelock_short(ms48(d));
        g.block(
            StreamState::Concealing,
            Some(Cause::LowWatermark),
            false,
            false,
        );
        for k in 0..20 {
            g.block(StreamState::Concealing, None, false, false);
            assert!(!g.pre().rebuffer, "{d} ms, block {k}");
        }
    }
    // 40 ms below the target, but the block does not start in Concealing.
    for state in [
        StreamState::Streaming,
        StreamState::Priming,
        StreamState::Stalled,
        StreamState::Idle,
    ] {
        let (mut g, _) = prelock_short(ms48(40.0));
        g.state = state;
        g.block(state, None, false, false);
        assert!(!g.pre().rebuffer, "{state:?}");
    }
    // No loop update since the last Start of Streaming: a re-prime whose
    // Primed block is frozen (a final segment pending) clears the 40 ms
    // reference, and the underrun after it does not request.
    let (mut g, _) = prelock_short(ms48(40.0));
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    g.block(StreamState::Priming, None, false, false);
    g.block(StreamState::Streaming, Some(Cause::Primed), false, true);
    assert_eq!(g.clock.fill_last, None);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        true,
    );
    g.raise_burst();
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.clock.target_frames() as f64 >= 1235.0 + ms48(10.0));
    assert!(!g.pre().rebuffer, "no update since the Start of Streaming");
    // The fill 40 ms above the target: no request.
    let (mut g, _) = prelock_short(-ms48(40.0));
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer, "fill above the target");
}

#[test]
fn prelock_refill_ends_at_the_first_lock() {
    let locked = || {
        let mut g = Rig::new();
        g.drift = 60e-6;
        g.lock();
        g.stream(5);
        g
    };
    // Locked, the last update 40 ms below the setpoint (= the target):
    // neither c11f29 D4 (the setpoint is on the target) nor the fill bound
    // (one block) requests, and the pre-lock refill no longer does.
    let mut g = locked();
    g.off = -ms48(40.0);
    g.stream(1);
    close(fill_last_deficit(&g), ms48(40.0), 1e-5);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer, "after the first lock");
    // D4 still requests on a rise of the target in Concealing.
    g.raise_burst();
    g.block(StreamState::Concealing, None, false, false);
    assert!(g.pre().rebuffer, "c11f29 D4");

    // An output device reopen, or a new generation, arms the pre-lock
    // rule again: the next session's first underrun 40 ms below the
    // target requests.
    let rearmed = |g: &mut Rig, what: &str| {
        g.prime();
        g.stream(5);
        assert!(!g.clock.locked_once(), "{what}");
        g.off = -ms48(40.0);
        g.stream(1);
        g.block(
            StreamState::Concealing,
            Some(Cause::LowWatermark),
            false,
            false,
        );
        g.block(StreamState::Concealing, None, false, false);
        assert!(g.pre().rebuffer, "{what}");
    };
    let mut g = locked();
    g.clock.on_device_open(48_000);
    g.render.on_device_open(48_000);
    assert_eq!(g.clock.fill_last, None, "device reopen");
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    rearmed(&mut g, "device reopen");
    let mut g = locked();
    g.state = StreamState::Priming;
    g.generation = Some(2);
    g.block(StreamState::Priming, None, false, false);
    assert_eq!(g.clock.fill_last, None, "new generation");
    rearmed(&mut g, "new generation");
    // A change of `fs_in` (a block that starts in Streaming and ends in
    // Priming) forgets the last update's fill too.
    let mut g = locked();
    assert!(g.clock.fill_last.is_some(), "a loop update");
    g.fs_in = 96_000;
    g.block(StreamState::Priming, Some(Cause::Reset), false, false);
    assert_eq!(g.clock.fill_last, None, "fs_in change");
}

#[test]
fn prelock_refill_can_be_turned_off() {
    let (mut g, _) = prelock_short(ms48(40.0));
    g.clock = g.clock.clone().with_prelock_refill(false);
    g.block(
        StreamState::Concealing,
        Some(Cause::LowWatermark),
        false,
        false,
    );
    g.block(StreamState::Concealing, None, false, false);
    assert!(!g.pre().rebuffer);
}

// ---- Pre-lock backlog bound (d0e2a9) -----------------------------------------

/// A primed rig at +100 ppm whose loop has updated 20 times and not locked.
fn prelock_rig() -> Rig {
    let mut g = Rig::new();
    g.drift = 100e-6;
    g.prime();
    g.stream(20);
    assert!(!g.clock.locked_once());
    g
}

/// Streams `secs` of blocks and asserts that none requests a re-buffer and
/// the hold stays 0.
fn no_prelock_request(g: &mut Rig, secs: u32, what: &str) {
    for k in 0..secs * 100 {
        g.stream(1);
        assert!(!g.pre().rebuffer, "{what}: request in block {k}");
        assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "{what}: held, block {k}");
    }
}

#[test]
fn prelock_backlog_requests_after_the_hold() {
    let mut g = prelock_rig();
    g.closed = true;
    // +50 ms in the reading and in the ring (a frames-lost backlog).
    g.off += ms48(50.0);
    let t0 = g.t();
    let t = stream_until_request(&mut g, t0, 5.0).expect("a request");
    assert!(
        (FILL_BOUND_HOLD_S - 0.02..=FILL_BOUND_HOLD_S + 0.02).contains(&t),
        "first request {t} s after the step"
    );
    assert_eq!(g.state, StreamState::Streaming);
    assert!(!g.clock.locked_once());
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::PrelockBacklog));
    close(g.clock.ring_excess_ms(), 49.0, 1.5);
    // Repeated until the PLC applies it (Streaming → Priming, R kept).
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    assert!(g.pre().rebuffer);
    let trim = g.clock.pi().delta();
    assert!(trim > 0.9 * ACQ_CLAMP, "trim {trim}");
    // The aligned exit skips the backlog to the target; the stream resumes
    // in acquisition with δ = I = the last trim (unchanged rules). The
    // loop's own effect is left out until the Primed block.
    g.closed = false;
    g.off = 0.0;
    g.block(StreamState::Priming, None, false, false);
    assert!(!g.pre().rebuffer);
    g.block(StreamState::Streaming, Some(Cause::Primed), false, false);
    assert!(!g.pre().rebuffer);
    assert_eq!(g.clock.mode(), Mode::Acquisition);
    close(g.clock.delta(), trim, 1e-9);
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0);
    g.closed = true;
    // No second request, and the loop locks.
    no_prelock_request(&mut g, 10, "after the re-prime");
    assert!(g.clock.locked_once());
}

#[test]
fn prelock_backlog_needs_the_ring() {
    // A reading 50 ms above the target with the ring on the target (the
    // reading error of 21ec31 and 10ae96): the clamp follows it, no request.
    let mut g = prelock_rig();
    g.off += ms48(50.0);
    g.ring_dev = -g.off;
    for k in 0..1000 {
        g.stream(1);
        assert!(!g.pre().rebuffer, "block {k}");
        assert_eq!(g.clock.fill_bound_hold_s(), 0.0, "block {k}");
        assert!(g.clock.ring_excess_ms().abs() <= 1.0);
        assert!(g.clock.pi().filtered_error() > FILL_BOUND_MS);
    }
    assert!(!g.clock.locked_once());
}

#[test]
fn prelock_backlog_ignores_a_deficit() {
    // −50 ms in the reading and the ring.
    let mut g = prelock_rig();
    g.closed = true;
    g.off -= ms48(50.0);
    no_prelock_request(&mut g, 10, "-50 ms");
    // A 40 ms target rise in Streaming, the fill left where it was.
    let mut g = prelock_rig();
    g.closed = true;
    let before = g.clock.target_frames();
    g.shared.publish_burst(50_000_000, 10_000_000);
    g.stream(1);
    let rise = g.clock.target_frames() as f64 - before as f64;
    assert!(rise >= ms48(40.0), "rise {rise}");
    assert!(g.clock.ring_excess_ms() < -39.0);
    g.off -= rise;
    no_prelock_request(&mut g, 10, "target rise");
}

#[test]
fn prelock_backlog_below_the_bound() {
    // +9 ms in the reading and the ring, held there (open loop).
    let mut g = prelock_rig();
    g.off += ms48(9.0);
    no_prelock_request(&mut g, 10, "+9 ms");
    close(g.clock.ring_excess_ms(), 9.0, 0.1);
}

/// A pre-lock rig whose hold has just reached [`FILL_BOUND_HOLD_S`] on a
/// +50 ms backlog; the next block that starts in Streaming requests.
fn prelock_held() -> Rig {
    let mut g = prelock_rig();
    g.off += ms48(50.0);
    while g.clock.fill_bound_hold_s() < FILL_BOUND_HOLD_S {
        g.stream(1);
        assert!(!g.pre().rebuffer);
    }
    g
}

#[test]
fn prelock_backlog_not_in_concealing() {
    let g0 = prelock_held();
    let held = g0.clock.fill_bound_hold_s();
    // Starts in Concealing, Priming, Stalled or Idle: no request, and the
    // frozen block leaves the hold.
    for state in [
        StreamState::Concealing,
        StreamState::Priming,
        StreamState::Stalled,
        StreamState::Idle,
    ] {
        let mut g = clone_rig(&g0);
        g.state = state;
        g.block(state, None, false, false);
        assert!(!g.pre().rebuffer, "{state:?}");
        assert_eq!(g.clock.fill_bound_hold_s(), held, "{state:?}");
    }
    // Concealing, then resumed: the resume block starts in Concealing (no
    // request), the next one in Streaming requests.
    let mut g = clone_rig(&g0);
    g.state = StreamState::Concealing;
    g.block(StreamState::Streaming, Some(Cause::Resumed), false, false);
    assert!(!g.pre().rebuffer);
    g.stream(1);
    assert!(g.pre().rebuffer);
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::PrelockBacklog));
    // And straight from the held state in Streaming.
    let mut g = clone_rig(&g0);
    g.stream(1);
    assert!(g.pre().rebuffer);
}

/// A copy of the rig with its own shared words (same DLL and burst).
fn clone_rig(g: &Rig) -> Rig {
    let shared = ClockShared::new();
    let (o, p) = g.shared.load_burst();
    shared.publish_burst(o, p);
    Rig {
        shared,
        render: g.render.clone(),
        clock: g.clock.clone(),
        r: g.r,
        phi: g.phi,
        state: g.state,
        generation: g.generation,
        fs_in: g.fs_in,
        fs_out: g.fs_out,
        b: g.b,
        skip: g.skip,
        t_ns: g.t_ns,
        y: g.y,
        drift: g.drift,
        off: g.off,
        arrival_point: g.arrival_point,
        last_pre: g.last_pre,
        closed: g.closed,
        ring_dev: g.ring_dev,
    }
}

#[test]
fn prelock_backlog_shares_the_spacing() {
    // A pre-lock request applied, the backlog still there after the
    // re-prime (no skip, open loop): the next request 10 s of render time
    // after the block that applied the first.
    let mut g = prelock_held();
    g.stream(1);
    assert!(g.pre().rebuffer);
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    let applied = g.t() - 10 * MS;
    g.prime();
    // Cleared at the Start of Streaming; the Primed block's own update
    // (still 50 ms above) counts again.
    close(g.clock.fill_bound_hold_s(), 0.01, 1e-12);
    let t = stream_until_request(&mut g, applied, 12.0).unwrap_or(f64::INFINITY);
    assert!(
        (FILL_REPRIME_SPACING_S..=FILL_REPRIME_SPACING_S + 0.02).contains(&t),
        "second request {t} s after the block that applied the first"
    );
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::PrelockBacklog));
    assert!(g.clock.fill_bound_hold_s() > 9.0);

    // The loop locks in between: the post-lock fill bound waits for the
    // same spacing.
    let mut g = prelock_held();
    g.stream(1);
    g.block(StreamState::Priming, Some(Cause::Rebuffer), true, false);
    let applied = g.t() - 10 * MS;
    g.off = 0.0;
    g.prime();
    while !g.clock.locked_once() {
        g.stream(1);
        assert!(!g.pre().rebuffer);
        assert!(g.t() - applied < 8_000 * MS, "no lock within 8 s");
    }
    g.off = ms48(50.0);
    let t = stream_until_request(&mut g, applied, 12.0).unwrap_or(f64::INFINITY);
    assert!(
        (FILL_REPRIME_SPACING_S..=FILL_REPRIME_SPACING_S + 0.02).contains(&t),
        "post-lock request {t} s after the block that applied the pre-lock one"
    );
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::FillBound));
}

#[test]
fn prelock_backlog_hold_resets_at_the_lock() {
    // The block in which the loop locks sets the hold to 0 even if it was
    // running (the lock needs |ē| < 0.01 ms, so a real run reaches it with
    // the hold already 0; the reset is pinned by setting it by hand).
    let mut g = Rig::new();
    g.drift = 100e-6;
    g.prime();
    loop {
        let mut next = clone_rig(&g);
        next.stream(1);
        if next.clock.locked_once() {
            break;
        }
        g = next;
    }
    g.clock.over_s = 0.3;
    g.stream(1);
    assert!(g.clock.locked_once());
    assert_eq!(g.clock.fill_bound_hold_s(), 0.0);
    // The post-lock rule then holds from 0 on e_f: a +50 ms step requests
    // after its own hold, not 0.2 s later.
    g.stream(100);
    g.off = ms48(50.0);
    let t0 = g.t();
    let t = stream_until_request(&mut g, t0, 2.0).expect("a request");
    assert!(
        (FILL_BOUND_HOLD_S..=1.0).contains(&t),
        "request {t} s after the step"
    );
    assert_eq!(g.clock.rebuffer_rule(), Some(RebufferRule::FillBound));
}
