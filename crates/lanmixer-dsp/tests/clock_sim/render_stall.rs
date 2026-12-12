//! Render-side stalls (story a00397): the "render stall" run and its
//! checks.
//!
//! Model ([`sim::RenderStall`]): the render side stops at the first block
//! due at or after `at_s` (30 s, after the first lock) for `len_s`. In the
//! *catch-up* pattern (the wall-clock WAV sink, SPEC §3.6) every overdue
//! block then fires `spacing` apart, stamped with its wake time, with `Y`
//! continuous; in the *frames-lost* pattern (a WASAPI-style loop) one block
//! comes at the end of the stall and the period follows from there, so the
//! device line moves by the stalled frames. The render-gap rule of SPEC
//! §5.6.2 must keep `Ŷ` on the device line; the run is judged like a loss
//! (§5.11): TH-15 from the first Streaming block after the catch-up. A
//! frames-lost stall within the ring leaves a backlog of about its length,
//! which the fill bound of §5.6.3 (story 709261) re-primes away once; one
//! that overruns the ring restarts the timeline and must not re-prime.
//!
//! The *irregular* cases (story 9d75c4) are catch-ups that are slow or
//! pause (`StallPattern::CatchUpPause`), at 48 kHz +100 ppm, 480/480, and
//! (story 87c19f) two catch-ups with a pause of `pause_len` or more: render
//! 128 at 300 µs with pauses of 5 and 50 ms, render 480 at 8000 µs with a
//! 70 ms pause; and (story 7e8817) two with a second such pause before the
//! first is won back: render 128 at 300 µs with 50 ms pauses after 200 and
//! 210 overdue blocks, render 480 at 8000 µs with 70 ms pauses after 100
//! and 120; and (story 3c5627) two with a pause shorter than `pause_len`
//! in a slow catch-up (the drop re-base): render 480 at 8000 µs with a
//! 30 ms pause after 100 overdue blocks, render 128 at 1500 µs with a
//! 20 ms pause after 300. Seed 1 of the 2 s stall at 1000 µs with a 6 ms
//! pause runs in the default run (`render_stall_2s_irregular_catch_up`),
//! seeds 1 to 20 of all fourteen cases in `full_render_stall_irregular`. Their checks measure
//! "the catch-up ends" from the true end the sim records (the first block
//! not held back by the backlog), not from the first interval of half a
//! period.

use lanmixer_dsp::clock::{ACQ_CLAMP, RENDER_GAP_NS, TRK_CLAMP};
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::ringbuf::SLOT_RING_FRAMES;

use crate::scenarios::{
    Check, Drift, RunResult, classify, common_checks, fmt_opt, matrix_config, result, stats,
};
use crate::sim::{FS_OUT, RenderStall, StallPattern, Trace};

/// When the render side stops, s (after the first lock in every seed).
pub const STALL_AT_S: f64 = 30.0;
/// Length of a render-stall run, s.
pub const DURATION_S: f64 = 60.0;
/// Capture block of every render-stall run.
pub const CAPTURE: u32 = 480;
/// Bound (a): `|Ŷ − Y|` from the block in which the render DLL has a point
/// again, ms of output frames.
pub const YHAT_BOUND_MS: f64 = 0.25;
/// Bound (a): the render DLL has a point again at most this long after the
/// catch-up ends, s.
pub const POINT_AGAIN_S: f64 = 0.25;
/// Bound (b): `e_f` within ±0.5 ms from this long after the first
/// Streaming block that follows the catch-up, s (TH-15).
pub const EF_FROM_S: f64 = 5.0;
/// Bound (c): `|δ − d|` within ±16 ppm from this long after that block, s.
pub const TRIM_FROM_S: f64 = 15.0;
/// Bound (e): no entry into Concealing later than this after the catch-up
/// ends, s.
pub const CONCEAL_BY_S: f64 = 1.0;

/// The slot ring at 48 kHz, s (`SLOT_RING_FRAMES`, 1.2 s).
pub const RING_S: f64 = 1.2;

/// One render-stall case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub drift: Drift,
    pub render: u32,
    pub len_s: f64,
    pub pattern: StallPattern,
    /// An irregular case (9d75c4): the catch-up ends at the true end the
    /// sim records.
    pub irregular: bool,
}

impl Case {
    pub fn name(&self) -> String {
        let p = match self.pattern {
            StallPattern::CatchUp { spacing_ns } => format!("catch-up {}us", spacing_ns / 1000),
            StallPattern::CatchUpPause {
                spacing_ns,
                pause_ns,
                after_blocks,
                second,
            } => {
                let mut p = format!(
                    "catch-up {}us, {}ms pause after {after_blocks}",
                    spacing_ns / 1000,
                    pause_ns / 1_000_000
                );
                if let Some((a, ns)) = second {
                    p.push_str(&format!(", {}ms pause after {a}", ns / 1_000_000));
                }
                p
            }
            StallPattern::FramesLost => "frames lost".into(),
        };
        format!(
            "render stall {:.2}s {p} {} C{CAPTURE} B{}",
            self.len_s,
            self.drift.name(),
            self.render
        )
    }

    pub fn catch_up(&self) -> bool {
        matches!(
            self.pattern,
            StallPattern::CatchUp { .. } | StallPattern::CatchUpPause { .. }
        )
    }
}

fn catch_up(drift: Drift, render: u32, len_s: f64, spacing_us: u64) -> Case {
    Case {
        drift,
        render,
        len_s,
        pattern: StallPattern::CatchUp {
            spacing_ns: spacing_us * 1000,
        },
        irregular: false,
    }
}

/// An irregular case (9d75c4), 48 kHz +100 ppm, 480/480: overdue blocks
/// `spacing_us` apart; with `pause_ms`, one pause of that length after
/// half of the blocks that were overdue at the end of the stall.
fn irregular(len_s: f64, spacing_us: u64, pause_ms: Option<u64>) -> Case {
    let spacing_ns = spacing_us * 1000;
    let pattern = match pause_ms {
        None => StallPattern::CatchUp { spacing_ns },
        Some(p) => StallPattern::CatchUpPause {
            spacing_ns,
            pause_ns: p * 1_000_000,
            // 480 frames at 48 kHz: 10 ms blocks.
            after_blocks: (len_s * 100.0 / 2.0).round() as u64,
            second: None,
        },
    };
    Case {
        drift: Drift::Plus100,
        render: 480,
        len_s,
        pattern,
        irregular: true,
    }
}

/// An irregular case with pauses (87c19f), 48 kHz +100 ppm, capture 480,
/// render `render`, a 2 s stall: overdue blocks `spacing_us` apart, a
/// pause of `ms` ms after `after` overdue blocks for each `(after, ms)` of
/// `pauses` (one or two).
fn paused(render: u32, spacing_us: u64, pauses: &[(u64, u64)]) -> Case {
    let (after_blocks, ms) = pauses[0];
    Case {
        drift: Drift::Plus100,
        render,
        len_s: 2.0,
        pattern: StallPattern::CatchUpPause {
            spacing_ns: spacing_us * 1000,
            pause_ns: ms * 1_000_000,
            after_blocks,
            second: pauses.get(1).map(|&(a, ms)| (a, ms * 1_000_000)),
        },
        irregular: true,
    }
}

/// The irregular reference (9d75c4): the 2 s stall at 1000 µs with a 6 ms
/// pause, the default-set case.
pub fn irregular_reference() -> Case {
    irregular(2.0, 1000, Some(6))
}

/// The irregular cases (9d75c4): the four Gate 2 probe rows (2 s at 1000
/// and 2000 µs with a 6 ms pause, 3 s at 1000 µs with a 6 ms pause, 2 s
/// uniform at 5000 µs), the controls (2 s uniform at 4900 µs; 2 s at
/// 300 µs with a 6 ms pause), a 30 ms pause at 1000 µs and a slow uniform
/// catch-up at 8000 µs; and two cases with a pause of `pause_len` or more
/// (87c19f): render 128 at 300 µs with a 5 ms pause after 200 overdue
/// blocks and a 50 ms pause after 400 (Gate 2 probe P3 of PR #118), and
/// render 480 at 8000 µs with one 70 ms pause after 100; and two cases with
/// a second such pause before the first is won back (7e8817): render 128
/// at 300 µs with 50 ms pauses after 200 and 210 overdue blocks, render 480
/// at 8000 µs with 70 ms pauses after 100 and 120; and two cases with a
/// pause shorter than `pause_len` in a slow catch-up (3c5627, the drop
/// re-base): render 480 at 8000 µs with a 30 ms pause after 100 overdue
/// blocks (at 9000 µs the catch-up ends near 50 s, too late for bound (c)),
/// and render 128 at 1500 µs with a 20 ms pause after 300 (the next block
/// comes 0.56·S after the drop point, the thin side of the `S/2` bound).
pub fn irregular_cases() -> Vec<Case> {
    vec![
        irregular(2.0, 1000, Some(6)),
        irregular(2.0, 2000, Some(6)),
        irregular(3.0, 1000, Some(6)),
        irregular(2.0, 5000, None),
        irregular(2.0, 4900, None),
        irregular(2.0, 300, Some(6)),
        irregular(2.0, 1000, Some(30)),
        irregular(2.0, 8000, None),
        paused(128, 300, &[(200, 5), (400, 50)]),
        paused(480, 8000, &[(100, 70)]),
        paused(128, 300, &[(200, 50), (210, 50)]),
        paused(480, 8000, &[(100, 70), (120, 70)]),
        paused(480, 8000, &[(100, 30)]),
        paused(128, 1500, &[(300, 20)]),
    ]
}

/// The 2 s stall with overdue blocks 100 µs apart, 48 kHz +100 ppm,
/// 480/480: the default-set case and the `pipeline_sim` case.
pub fn reference() -> Case {
    catch_up(Drift::Plus100, 480, 2.0, 100)
}

/// The catch-up cases: lengths 0.15, 0.5, 1, 2 and 3 s at 20, 100 and
/// 300 µs (and 1000 µs for 2 s), 48 kHz +100 ppm 480/480; and the 2 s /
/// 100 µs case for 44.1 kHz and for render blocks 128 and 1024.
pub fn catch_up_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for len in [0.15, 0.5, 1.0, 2.0, 3.0] {
        for sp in [20, 100, 300] {
            out.push(catch_up(Drift::Plus100, 480, len, sp));
        }
        if len == 2.0 {
            out.push(catch_up(Drift::Plus100, 480, len, 1000));
        }
    }
    out.push(catch_up(Drift::In44k1, 480, 2.0, 100));
    out.push(catch_up(Drift::Plus100, 128, 2.0, 100));
    out.push(catch_up(Drift::Plus100, 1024, 2.0, 100));
    out
}

fn frames_lost(drift: Drift, render: u32, len_s: f64) -> Case {
    Case {
        drift,
        render,
        len_s,
        pattern: StallPattern::FramesLost,
        irregular: false,
    }
}

/// The 0.3 s frames-lost stall, 48 kHz +100 ppm, 480/480: the default-set
/// case and the `pipeline_sim` case of the fill bound (story 709261).
pub fn frames_lost_reference() -> Case {
    frames_lost(Drift::Plus100, 480, 0.3)
}

/// The frames-lost cases: 0.15, 0.3, 0.5, 1 and 2 s, 48 kHz +100 ppm,
/// 480/480; and the 0.3 s case for 44.1 kHz and for render blocks 128 and
/// 1024 (story 709261).
pub fn frames_lost_cases() -> Vec<Case> {
    let mut out: Vec<Case> = [0.15, 0.3, 0.5, 1.0, 2.0]
        .iter()
        .map(|&len_s| frames_lost(Drift::Plus100, 480, len_s))
        .collect();
    out.push(frames_lost(Drift::In44k1, 480, 0.3));
    out.push(frames_lost(Drift::Plus100, 128, 0.3));
    out.push(frames_lost(Drift::Plus100, 1024, 0.3));
    out
}

/// The config of `case` for `seed` (its name seeds the RNG).
pub fn config(case: &Case, seed: u64) -> crate::sim::Config {
    let mut cfg = matrix_config(case.drift, CAPTURE, case.render, seed);
    cfg.name = case.name();
    cfg.duration_s = DURATION_S;
    cfg.render_stalls = vec![RenderStall {
        at_s: STALL_AT_S,
        len_s: case.len_s,
        pattern: case.pattern,
    }];
    cfg
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

fn ns(s: f64) -> u64 {
    (s * 1e9).round() as u64
}

/// Where the stall shows in a run's blocks.
#[derive(Debug, Clone, Copy)]
pub struct Marks {
    /// The first block after the stall (the render gap): the first block at
    /// or after the stall's start that follows its predecessor by
    /// `RENDER_GAP` or more.
    pub gap: usize,
    /// The end of the catch-up: the first block after `gap` that follows
    /// its predecessor by half a render period or more (SPEC §5.6.2); for
    /// an irregular case, the true end the sim recorded (9d75c4).
    pub catch_up_end: usize,
    /// The first block from `gap` on in which the render DLL has a point.
    pub point_again: Option<usize>,
    /// The first Streaming block from `catch_up_end` on.
    pub streaming: Option<usize>,
}

pub fn marks(tr: &Trace, irregular: bool) -> Option<Marks> {
    let at = ns(STALL_AT_S);
    // The gap block follows its predecessor by `RENDER_GAP` or more: with
    // the sim's exponential wake jitter the block due just before the stall
    // can itself wake at or after `at` (7e8817).
    let gap = (1..tr.blocks.len()).find(|&i| {
        tr.blocks[i].t_ns >= at && tr.blocks[i].t_ns - tr.blocks[i - 1].t_ns >= RENDER_GAP_NS
    })?;
    let half = ns(tr.cfg.tb_s() / 2.0);
    let catch_up_end = if irregular {
        let end = usize::try_from(*tr.catch_up_ends.first()?).ok()?;
        (end > gap && end < tr.blocks.len()).then_some(end)?
    } else {
        (gap + 1..tr.blocks.len()).find(|&i| tr.blocks[i].t_ns - tr.blocks[i - 1].t_ns >= half)?
    };
    let point_again = (gap..tr.blocks.len()).find(|&i| tr.blocks[i].yhat_err.is_some());
    let streaming =
        (catch_up_end..tr.blocks.len()).find(|&i| tr.blocks[i].after == StreamState::Streaming);
    Some(Marks {
        gap,
        catch_up_end,
        point_again,
        streaming,
    })
}

/// The true fill minus the setpoint, ms: the reported fill corrected by the
/// render DLL's error (`fill` uses `Ŷ`; the device line is the truth).
pub fn true_fill_err_ms(tr: &Trace, i: usize) -> Option<f64> {
    let b = &tr.blocks[i];
    let rho = f64::from(b.fs_in) / f64::from(FS_OUT) * (1.0 + b.delta);
    let f = b.fill_err_ms?;
    let y = b.yhat_err?;
    Some(f + rho * y / f64::from(b.fs_in) * 1000.0)
}

/// The largest `|Ŷ − Y|` over blocks `from..`, ms of output.
fn yhat_max_ms(tr: &Trace, from: usize) -> f64 {
    tr.blocks[from..]
        .iter()
        .map(|b| b.yhat_err.map_or(f64::INFINITY, f64::abs))
        .fold(0.0, f64::max)
        / f64::from(FS_OUT)
        * 1000.0
}

/// `Ŷ − Y` at the first block at or after `t_ns`, ms of output.
fn yhat_at_ms(tr: &Trace, t_ns: u64) -> Option<f64> {
    let b = tr.blocks.iter().find(|b| b.t_ns >= t_ns)?;
    b.yhat_err.map(|y| y / f64::from(FS_OUT) * 1000.0)
}

/// Seconds from `t0_ns` until the Streaming blocks' `|e_f|` stays within
/// 0.5 ms to the end of the run; `None` if it never does.
fn ef_back(tr: &Trace, t0_ns: u64) -> Option<f64> {
    let blocks: Vec<usize> = (0..tr.blocks.len())
        .filter(|&i| tr.blocks[i].t_ns >= t0_ns && tr.blocks[i].after == StreamState::Streaming)
        .collect();
    let last_bad = blocks
        .iter()
        .rposition(|&i| tr.blocks[i].e_f_ms.abs() > 0.5);
    let from = last_bad.map_or(0, |k| k + 1);
    blocks
        .get(from)
        .map(|&i| secs(tr.blocks[i].t_ns) - secs(t0_ns))
}

fn trim_err(tr: &Trace, i: usize) -> f64 {
    let b = &tr.blocks[i];
    (b.delta * 1e6 - tr.cfg.drift_at(secs(b.t_ns))).abs()
}

fn clamp_of(b: &crate::sim::Blk) -> f64 {
    if b.tracking { TRK_CLAMP } else { ACQ_CLAMP }
}

/// Bound (f), a frames-lost stall within the ring (story 709261): the one
/// fill-bound re-prime is applied at most this long after the catch-up
/// ends, s.
pub const REPRIME_BY_S: f64 = 1.5;

/// Checks one render-stall run. A catch-up case asserts (a) to (e), TH-9
/// and TH-11. A frames-lost case within the ring (story 709261) asserts
/// the same with exactly one re-buffer (the fill-bound re-prime, (f)) and
/// no underrun; one that overruns the ring asserts (a) and no re-buffer,
/// and reports the rest.
#[allow(clippy::too_many_lines)]
pub fn check(case: &Case, tr: &Trace) -> RunResult {
    let cls = classify(tr, None);
    let (s, _) = stats(tr, &cls, None);
    let mut c = Vec::new();
    let mut info: Vec<(&'static str, String)> = Vec::new();
    let fs_in = f64::from(tr.cfg.fs_in);
    let Some(m) = marks(tr, case.irregular) else {
        c.push(Check::yes("stall seen in the blocks", false));
        return result(&tr.cfg, case.name(), s, c);
    };
    let t_gap = tr.blocks[m.gap].t_ns;
    let t_end = tr.blocks[m.catch_up_end].t_ns;
    let t_stream = m.streaming.map(|i| tr.blocks[i].t_ns);

    // (a) The estimator bound.
    let again_s = m.point_again.map(|i| secs(tr.blocks[i].t_ns) - secs(t_end));
    c.push(Check::le(
        "(a) point again after catch-up end (s)",
        again_s.unwrap_or(f64::INFINITY),
        POINT_AGAIN_S,
    ));
    let yhat = m.point_again.map_or(f64::INFINITY, |i| yhat_max_ms(tr, i));
    c.push(Check::le("(a) |Yhat - Y| (ms)", yhat, YHAT_BOUND_MS));
    let pre = tr.blocks[..m.gap]
        .iter()
        .filter(|b| b.t_ns >= ns(crate::sim::WARMUP_S))
        .map(|b| b.yhat_err.map_or(f64::INFINITY, f64::abs))
        .fold(0.0, f64::max)
        / f64::from(FS_OUT)
        * 1000.0;

    // (b) e_f, (c) δ, (d) counts, (e) Concealing.
    let ef_bad = t_stream.map_or(usize::MAX, |t0| {
        tr.blocks
            .iter()
            .filter(|b| b.t_ns >= t0 + ns(EF_FROM_S))
            .filter(|b| b.after != StreamState::Streaming || b.e_f_ms.abs() > 0.5)
            .count()
    });
    let ef_max = t_stream.map_or(f64::INFINITY, |t0| {
        tr.blocks
            .iter()
            .filter(|b| b.t_ns >= t0 + ns(EF_FROM_S))
            .map(|b| b.e_f_ms.abs())
            .fold(0.0, f64::max)
    });
    let clamp = tr.blocks[m.gap..]
        .iter()
        .map(|b| b.delta.abs() / clamp_of(b))
        .fold(0.0, f64::max);
    let trim_after = t_stream.map_or(f64::INFINITY, |t0| {
        (0..tr.blocks.len())
            .filter(|&i| tr.blocks[i].t_ns >= t0 + ns(TRIM_FROM_S))
            .map(|i| trim_err(tr, i))
            .fold(0.0, f64::max)
    });
    let late_conceal: Vec<f64> = tr
        .blocks
        .iter()
        .filter(|b| {
            b.t_ns > t_end + ns(CONCEAL_BY_S)
                && b.before != StreamState::Concealing
                && b.after == StreamState::Concealing
        })
        .map(|b| secs(b.t_ns))
        .collect();
    // TH-11 is asserted over the whole run, except when the stall overran
    // the ring (an overrun was counted): then from the same instant as (e),
    // 1 s after the catch-up ends (the stall itself fills the ring, and the
    // catch-up may underrun, which (e) allows).
    let overran = !tr.overruns.is_empty();
    let th11_from = if overran { t_end + ns(CONCEAL_BY_S) } else { 0 };
    let th11 = tr
        .blocks
        .iter()
        .filter(|b| b.t_ns >= th11_from)
        .filter_map(|b| b.raw_margin)
        .fold(f64::INFINITY, f64::min)
        / fs_in
        * 1000.0;
    let occ_from = (th11_from / 1_000_000_000) as usize;
    // 87c19f (Gate 2 finding 4 of PR #118): an irregular case measures the
    // peak of the whole seconds after the one that holds the instant.
    let occ_label = if case.irregular {
        "TH-11 occupancy (whole s after the instant, or full)"
    } else {
        "TH-11 occupancy"
    };
    let occ = if case.irregular {
        // Not the second that holds the instant (9d75c4): a slow catch-up
        // keeps the ring full until it ends, which can be in the same whole
        // second as `th11_from`. The peak of the whole seconds after that
        // one, and capacity if a write at or after the instant left the
        // ring full (`occ_label`).
        let after = tr
            .occupancy_by_s
            .iter()
            .skip(occ_from + 1)
            .copied()
            .max()
            .unwrap_or(0);
        if tr.last_full_ns.is_some_and(|t| t >= th11_from) {
            SLOT_RING_FRAMES
        } else {
            after
        }
    } else {
        tr.occupancy_by_s
            .iter()
            .skip(occ_from)
            .copied()
            .max()
            .unwrap_or(0)
    };
    let th11_all = tr
        .blocks
        .iter()
        .filter_map(|b| b.raw_margin)
        .fold(f64::INFINITY, f64::min)
        / fs_in
        * 1000.0;
    let peak_delta = tr.blocks[m.gap..]
        .iter()
        .map(|b| b.delta.abs() * 1e6)
        .fold(0.0, f64::max);
    let at_clamp_s = tr.blocks[m.gap..]
        .iter()
        .filter(|b| b.delta.abs() >= clamp_of(b) * 0.999_999)
        .count() as f64
        * tr.cfg.tb_s();
    let deficit = m.streaming.and_then(|i| true_fill_err_ms(tr, i));
    let true_5s = (0..tr.blocks.len())
        .find(|&i| tr.blocks[i].t_ns >= t_end + ns(EF_FROM_S))
        .and_then(|i| true_fill_err_ms(tr, i));
    let true_end = (0..tr.blocks.len())
        .rev()
        .find_map(|i| true_fill_err_ms(tr, i));
    let ef_s = t_stream.and_then(|t0| ef_back(tr, t0));
    // The first re-buffer after the gap (a fill-bound re-prime, 709261).
    let rebuf_s = (m.gap..tr.blocks.len())
        .find(|&i| tr.blocks[i].rebuffered)
        .map(|i| secs(tr.blocks[i].t_ns) - secs(t_end));
    // The restarts after the gap: Primed blocks (the aligned exit).
    let primed: Vec<usize> = (m.gap..tr.blocks.len())
        .filter(|&i| tr.blocks[i].cause == Some(lanmixer_dsp::plc::Cause::Primed))
        .collect();
    let first_restart = primed.first().and_then(|&i| true_fill_err_ms(tr, i));
    let restart = primed.last().map(|&i| {
        (
            secs(tr.blocks[i].t_ns) - secs(t_end),
            true_fill_err_ms(tr, i),
        )
    });

    // A frames-lost stall within the ring leaves a backlog of about its
    // length: the fill bound re-primes once (709261).
    let fill_bound = !case.catch_up() && !overran;
    if case.catch_up() || fill_bound {
        c.push(Check::eq(
            "(b) e_f out of 0.5 ms or not Streaming",
            ef_bad as f64,
            0.0,
        ));
        c.push(Check::le("(b) |e_f| (ms)", ef_max, 0.5));
        c.push(Check::le("(c) |delta|/clamp", clamp, 0.999_999).no_margin());
        c.push(Check::le(
            "(c) |delta-d| after 15 s (ppm)",
            trim_after,
            16.0,
        ));
        let rebuffers = if fill_bound { 1.0 } else { 0.0 };
        c.push(Check::eq(
            "(d) rebuffers",
            f64::from(s.rebuffers),
            rebuffers,
        ));
        c.push(Check::eq("(d) reacquires", s.reacquires as f64, 0.0));
        c.push(Check::eq(
            "(e) late Concealing entries",
            late_conceal.len() as f64,
            0.0,
        ));
        common_checks(&s, &mut c);
        c.push(Check::ge("TH-11 raw - rho*B (ms)", th11, 0.0));
        c.push(Check::le(
            occ_label,
            occ as f64,
            (SLOT_RING_FRAMES - 1) as f64,
        ));
        c.push(Check::yes("finite state", tr.finite));
    }
    if fill_bound {
        c.push(Check::le(
            "(f) re-prime after catch-up end (s)",
            rebuf_s.unwrap_or(f64::INFINITY),
            REPRIME_BY_S,
        ));
        c.push(Check::eq("(f) underruns", f64::from(s.underruns), 0.0));
    } else if !case.catch_up() {
        c.push(Check::eq("(d) rebuffers", f64::from(s.rebuffers), 0.0));
    }
    // The TH-11 window follows the observed overrun; it must be the stall's
    // length that decides it (Gate 2 of a00397).
    c.push(Check::yes(
        "overran iff stall > ring",
        overran == (case.len_s > RING_S),
    ));

    info.push((
        "gap / catch-up end (s)",
        format!("{:.3} / {:.3}", secs(t_gap), secs(t_end)),
    ));
    info.push(("point again after end (s)", fmt_opt(again_s, 3)));
    info.push((
        "Yhat-Y +1 s (ms)",
        fmt_opt(yhat_at_ms(tr, t_end + ns(1.0)), 3),
    ));
    info.push(("max |Yhat-Y| (ms)", format!("{yhat:.4}")));
    info.push(("pre-stall max |Yhat-Y| (ms)", format!("{pre:.4}")));
    info.push((
        "first Streaming after (s)",
        fmt_opt(t_stream.map(|t| secs(t) - secs(t_end)), 3),
    ));
    info.push(("true fill err there (ms)", fmt_opt(deficit, 2)));
    info.push(("restarts", primed.len().to_string()));
    info.push(("true fill err at first (ms)", fmt_opt(first_restart, 2)));
    info.push((
        "last restart after end (s)",
        fmt_opt(restart.map(|r| r.0), 3),
    ));
    info.push((
        "true fill err at it (ms)",
        fmt_opt(restart.and_then(|r| r.1), 2),
    ));
    info.push(("true fill err +5 s (ms)", fmt_opt(true_5s, 3)));
    info.push(("true fill err at end (ms)", fmt_opt(true_end, 3)));
    info.push(("e_f back within 0.5 ms (s)", fmt_opt(ef_s, 2)));
    info.push(("max |e_f| from +5 s (ms)", format!("{ef_max:.4}")));
    info.push(("max |delta| after (ppm)", format!("{peak_delta:.1}")));
    info.push(("at clamp (s)", format!("{at_clamp_s:.2}")));
    info.push(("|delta-d| from +15 s (ppm)", format!("{trim_after:.2}")));
    info.push(("late Concealing", late_conceal.len().to_string()));
    info.push(("re-buffer after end (s)", fmt_opt(rebuf_s, 3)));
    info.push((
        "UR/rebuf/reacq",
        format!("{}/{}/{}", s.underruns, s.rebuffers, s.reacquires),
    ));
    info.push(("overran", overran.to_string()));
    info.push(("TH-11 min (ms)", format!("{th11:.3}")));
    info.push((occ_label, occ.to_string()));
    info.push(("TH-11 min run (ms)", format!("{th11_all:.3}")));
    info.push(("occupancy run", s.max_occupancy.to_string()));
    let mut r = result(&tr.cfg, case.name(), s, c);
    r.info = info;
    r
}
