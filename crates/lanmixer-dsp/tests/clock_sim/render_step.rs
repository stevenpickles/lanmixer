//! Render line steps (story 66ca91): the Mesh Card's 1 ms step of the
//! render line (3e2d19) in the closed loop, and its comparison with the
//! measurement.
//!
//! Model ([`sim::RenderStep`]): from the first render block whose device
//! time is at or after the step, every wake moves by the step's shift with
//! `Y` carrying on, so the device line moves too (−1 ms: one wake 1 ms
//! early, as the wake log recorded). All cases are 48 kHz in, capture 480,
//! jitter at the §5.11 budget, the first step at 200 s, 420 s long, one
//! slot: S1 to S4 (one step), T1 and T2 (replays of the two toggling steps
//! of 3e2d19's R1, from the Gate 1 data note) and the pulse sweep
//! P(a, g) (−1 ms at 0, +1 ms at `a`, −1 ms at `a + g`).
//!
//! Every run asserts the never-excused items (no underrun, re-buffer,
//! re-acquire or overrun, finite state, TH-8, TH-9, TH-11). A case whose
//! off-period wakes form one group of SPEC §5.11 (each within
//! [`GROUP_HOLD_S`] of the one before: S1 to S4, T1, T2 and the pulses with
//! both gaps under 10 s) also asserts the steady TH-7 and TH-10 limits
//! outside the render-line-step window (from 2 s before the first
//! off-period wake to [`W_S`] after the last one) with the existing §5.11
//! windows, and inside it `|fill_err_ms|` at most [`IN_WINDOW_FILL_MS`]
//! and the trim deviation at most [`IN_WINDOW_TRIM_PPM`]. A pulse of two
//! or three groups is steps closer together than the window, which the
//! §5.11 rule reports instead of excusing (human decision 2026-12-13):
//! its figures are printed only (for story `677d6e`). Everything else is
//! measured and printed (times from the first early wake; 1 s means start
//! at it).

use std::fmt::Write as _;

use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::ringbuf::SLOT_RING_FRAMES;

use crate::render_stall::true_fill_err_ms;
use crate::report::{Table, f};
use crate::scenarios::{
    Check, Drift, RunResult, classify, common_checks, matrix_config, result, stats, th7_checks,
};
use crate::sim::{self, Config, FS_OUT, RenderStep, Trace};

/// First step (first early wake), s.
pub const STEP_AT_S: f64 = 200.0;
/// Length of a run, s.
pub const DURATION_S: f64 = 420.0;
/// Capture block of every run.
pub const CAPTURE: u32 = 480;
/// The window after the last off-period wake, s (SPEC §5.11; human
/// decision 2026-12-13, option (b)).
pub const W_S: f64 = 100.0;
/// The window starts this long before the first off-period wake, s.
pub const W_PRE_S: f64 = 2.0;
/// The in-window bound on `|fill_ms − setpoint_ms|`, ms (SPEC §5.11).
pub const IN_WINDOW_FILL_MS: f64 = 1.2;
/// The in-window bound on the trim deviation, ppm (SPEC §5.11).
pub const IN_WINDOW_TRIM_PPM: f64 = 150.0;
/// Off-period wakes less than this apart belong to one group (SPEC
/// §5.11), s.
pub const GROUP_HOLD_S: f64 = 10.0;
/// The trim deviation's baseline: its median over this long before the
/// window (SPEC §5.11), s.
const BASELINE_S: f64 = 60.0;
/// Hysteresis of the extremum search: a new lobe starts when the 1 s mean
/// passes this on the other side of zero (ms; ppm).
const FILL_LOBE_MS: f64 = 0.1;
const TRIM_LOBE_PPM: f64 = 5.0;

/// T1: the 15:02:10Z step of 3e2d19's R1 (Gate 1 data note), ms after the
/// first early wake; `E` early (−1 ms), `L` late (+1 ms).
const T1: &str = "E0 L2836 E5586 L5594 E5712 L5762 E6223 L6238 E6993 L7064 E7147 L7281 E7301 L7554 E7630 L7764 E7784 L8751 E8820 L8961 E8981 L15121 E15141 L15597 E15631 L15681 E15708 L16003 E16023 L16157 E16191 L16234 E16268 L16325 E16345 L16717 E16751 L16801 E16821 L16885 E16905 L17200 E17227 L17284 E17304 L17361 E17381 L17445 E17465 L17837 E17871 L17921 E17948 L18320 E18340 L18404 E18431 L18642 E18662 L18880 E18900 L19041 E19061 L19125 E19145 L19363 E19383 L19517 E19551 L19594 E19628 L19685 E19712 L19762 E19782 L20077 E20111 L20154 E20188 L20245 E20272 L20322 E20342 L20560 E20580 L20644 E20664 L20721 E20741 L20805 E20825 L21120 E21147 L21204 E21224 L21281 E21301 L21365 E21385 L21603 E21623 L21680 E21700 L21841 E21861 L22240 E22260 L22324 E22344 L22485 E22512 L22562 E22582 L22800 E22820";

/// T2: the 15:14:47Z step of 3e2d19's R1 (Gate 1 data note).
const T2: &str = "E0 L3620 E7539 L7589 E7616 L15275 E15302 L15590 E15617 L15674 E15694 L15835 E15855 L16150 E16170 L16234 E16254 L16311 E16331 L16395 E16415 L16871 E16898 L16955 E16975 L17270 E17290 L17354 E17381 L17431 E17451 L17515 E17535 L17907 E17941 L17984 E18018 L18075 E18102 L18152 E18172 L18390 E18410 L18474 E18494 L18635 E18662 L18712 E18732 L18950 E18970 L19034 E19054 L19111 E19131 L19587 E19621 L19671 E19698 L19755 E19775 L19993 E20013 L20154 E20181 L21190 E21210 L21274 E21301 L21351 E21371 L21435 E21455 L21673 E21693 L21827 E21861 L21904 E21938 L21995 E22022 L22072 E22092 L22310 E22330 L22394 E22414 L22555 E22582 L22632 E22652";

/// What a case injects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// One step of `shift_ms`.
    Step { shift_ms: f64 },
    /// A replay of the Gate 1 data note (1 or 2).
    Replay(u8),
    /// −1 ms at 0, +1 ms at `a_s`, −1 ms at `a_s + g_s`.
    Pulse { a_s: f64, g_s: f64 },
}

/// One render-step case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub id: &'static str,
    pub drift: Drift,
    pub render: u32,
    pub input: Input,
}

impl Case {
    pub fn name(&self) -> String {
        let what = match self.input {
            Input::Step { shift_ms } => format!("step {shift_ms:+.1}ms"),
            Input::Replay(n) => format!("replay T{n}"),
            Input::Pulse { a_s, g_s } => format!("pulse a{a_s:.0}s g{g_s:.0}s"),
        };
        format!(
            "render step {} {what} {} C{CAPTURE} B{}",
            self.id,
            self.drift.name(),
            self.render
        )
    }

    /// The off-period wakes form one group of SPEC §5.11: each step within
    /// [`GROUP_HOLD_S`] of the one before. The window and its bounds are
    /// asserted only for such a case.
    pub fn one_group(&self) -> bool {
        self.steps()
            .windows(2)
            .all(|w| w[1].0 - w[0].0 < GROUP_HOLD_S)
    }

    /// The steps, offsets from the first one in s.
    pub fn steps(&self) -> Vec<(f64, f64)> {
        match self.input {
            Input::Step { shift_ms } => vec![(0.0, shift_ms / 1000.0)],
            Input::Replay(n) => replay(if n == 1 { T1 } else { T2 }),
            Input::Pulse { a_s, g_s } => {
                vec![(0.0, -0.001), (a_s, 0.001), (a_s + g_s, -0.001)]
            }
        }
    }
}

/// Parses a data-note sequence into `(offset_s, shift_s)`.
fn replay(seq: &str) -> Vec<(f64, f64)> {
    seq.split_whitespace()
        .map(|w| {
            let (k, ms) = w.split_at(1);
            let ms: f64 = ms.parse().expect("an offset in ms");
            let shift = match k {
                "E" => -0.001,
                "L" => 0.001,
                _ => panic!("bad replay word {w}"),
            };
            (ms / 1000.0, shift)
        })
        .collect()
}

/// S1: the reference (336, +100 ppm, one −1 ms step).
pub fn reference() -> Case {
    Case {
        id: "S1",
        drift: Drift::Plus100,
        render: 336,
        input: Input::Step { shift_ms: -1.0 },
    }
}

/// S1 to S4, T1, T2 and the 20 pulse cases.
pub fn cases() -> Vec<Case> {
    let step = |id, drift, render, shift_ms| Case {
        id,
        drift,
        render,
        input: Input::Step { shift_ms },
    };
    let mut out = vec![
        reference(),
        step("S2", Drift::Minus100, 336, -1.0),
        step("S3", Drift::Plus100, 336, 1.0),
        step("S4", Drift::Plus100, 480, -1.0),
        Case {
            id: "T1",
            drift: Drift::Plus100,
            render: 336,
            input: Input::Replay(1),
        },
        Case {
            id: "T2",
            drift: Drift::Plus100,
            render: 336,
            input: Input::Replay(2),
        },
    ];
    for a in [1.0, 3.0, 6.0, 12.0, 24.0] {
        for g in [3.0, 6.0, 12.0, 24.0] {
            out.push(Case {
                id: "P",
                drift: Drift::Plus100,
                render: 336,
                input: Input::Pulse { a_s: a, g_s: g },
            });
        }
    }
    out
}

/// The config of `case` for `seed` (its name seeds the RNG).
pub fn config(case: &Case, seed: u64) -> Config {
    let mut cfg = matrix_config(case.drift, CAPTURE, case.render, seed);
    cfg.name = case.name();
    cfg.duration_s = DURATION_S;
    cfg.render_steps = case
        .steps()
        .into_iter()
        .map(|(off, shift_s)| RenderStep {
            at_s: STEP_AT_S + off,
            shift_s,
        })
        .collect();
    cfg
}

fn secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

fn median(mut v: Vec<f64>) -> f64 {
    v.retain(|x| !x.is_nan());
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// 1 s means of `val` over the blocks from `t0_ns` on: `(mid time from
/// t0, mean)`, empty seconds skipped.
fn means(tr: &Trace, t0_ns: u64, val: impl Fn(usize) -> Option<f64>) -> Vec<(f64, f64)> {
    let mut acc: Vec<(f64, usize)> = Vec::new();
    for (i, b) in tr.blocks.iter().enumerate() {
        if b.t_ns < t0_ns {
            continue;
        }
        let Some(v) = val(i) else { continue };
        let k = ((b.t_ns - t0_ns) / 1_000_000_000) as usize;
        if acc.len() <= k {
            acc.resize(k + 1, (0.0, 0));
        }
        acc[k].0 += v;
        acc[k].1 += 1;
    }
    acc.iter()
        .enumerate()
        .filter(|(_, a)| a.1 > 0)
        .map(|(k, a)| (k as f64 + 0.5, a.0 / a.1 as f64))
        .collect()
}

/// The first `n` alternating extrema of `series`, with hysteresis `th`:
/// a lobe starts where the value passes `th` on the other side of zero.
fn extrema(series: &[(f64, f64)], th: f64, n: usize) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut sign = 0i8;
    for &(t, v) in series {
        let s = if v > th {
            1
        } else if v < -th {
            -1
        } else {
            0
        };
        if s != 0 && s != sign {
            if out.len() == n {
                break;
            }
            sign = s;
            out.push((v, t));
        } else if sign != 0
            && let Some(last) = out.last_mut()
            && f64::from(sign) * v > f64::from(sign) * last.0
        {
            *last = (v, t);
        }
    }
    out
}

/// Everything measured for one run.
#[derive(Debug, Clone)]
pub struct Measure {
    pub r: RunResult,
    /// Last off-period wake, s after the first early wake.
    pub last_off_s: f64,
    /// Fill error (1 s means) and trim deviation (1 s means) extrema:
    /// `(value, s after the first early wake)`, up to four.
    pub fill_ext: Vec<(f64, f64)>,
    pub trim_ext: Vec<(f64, f64)>,
    /// Last block with `|trim deviation|` above 8 ppm, last 1 s mean with
    /// `|fill_err_ms|` above 0.5 ms, last block with `|e_f|` above 0.5 ms,
    /// s after the first early wake.
    pub last_trim8_s: Option<f64>,
    pub last_fill05_s: Option<f64>,
    pub last_ef05_s: Option<f64>,
    /// Peak `|Ŷ − Y|` after the step, ms, and the last block with it above
    /// 0.1 ms, s after the first early wake.
    pub yhat_peak_ms: f64,
    pub yhat_back_s: Option<f64>,
    /// The render DLL's rate deviation minus its pre-step median, the
    /// largest in magnitude after the step (signed), ppm.
    pub ren_rate_peak_ppm: f64,
    /// True (ring) fill error extrema after the step, ms.
    pub true_min_ms: f64,
    pub true_max_ms: f64,
    /// Smallest `raw_above_wlow` over the run, ms.
    pub raw_wlow_min_ms: f64,
    /// Largest `|dδ/dt|` (TH-8 blocks), ppm/s.
    pub dd_max: f64,
    /// Per-block peaks after the step: `|fill_err_ms|`, ms, and
    /// `|trim deviation|`, ppm.
    pub fill_peak_ms: f64,
    pub trim_peak_ppm: f64,
}

/// Runs and checks one run of `case`.
pub fn run(case: &Case, seed: u64) -> Measure {
    let cfg = config(case, seed);
    let tr = sim::run(&cfg);
    measure(case, &tr)
}

/// Checks and measures one run.
#[allow(clippy::too_many_lines)]
pub fn measure(case: &Case, tr: &Trace) -> Measure {
    let steps = case.steps();
    let mut c = Vec::new();
    // The harness applied every step, and the line's total shift is the
    // sum; a replay or pulse never leaves {0, −1 ms}.
    c.push(Check::eq(
        "render steps applied",
        tr.render_steps.len() as f64,
        steps.len() as f64,
    ));
    let total: f64 = steps.iter().map(|s| s.1).sum();
    let end_shift = tr.render_steps.last().map_or(f64::NAN, |s| s.1);
    c.push(Check::yes(
        "line ends at the sum of the steps",
        (end_shift - total).abs() < 1e-12,
    ));
    if !matches!(case.input, Input::Step { .. }) {
        c.push(Check::yes(
            "line stays in {0, -1 ms}",
            tr.render_steps
                .iter()
                .all(|s| s.1.abs() < 1e-12 || (s.1 + 0.001).abs() < 1e-12),
        ));
    }
    let blk_t = |j: u64| tr.blocks.get(j as usize).map_or(u64::MAX, |b| b.t_ns);
    let t0 = tr.render_steps.first().map_or(u64::MAX, |s| blk_t(s.0));
    let t_last = tr.render_steps.last().map_or(u64::MAX, |s| blk_t(s.0));
    let t0_s = secs(t0);
    let last_off_s = secs(t_last) - t0_s;
    let win_from = secs(t0) - W_PRE_S;
    let win_to = secs(t_last) + W_S;
    let in_win = |i: usize| {
        let t = secs(tr.blocks[i].t_ns);
        t >= win_from && t <= win_to
    };

    // TH-7 and TH-10 outside the window, with the §5.11 windows.
    let cls = classify(tr, None);
    let mask: Vec<bool> = (0..tr.blocks.len()).map(|i| !in_win(i)).collect();
    let (s, _) = stats(tr, &cls, Some(&mask));
    let judged = case.one_group();
    let mut window_checks = Vec::new();
    th7_checks(&s, false, &mut window_checks);
    c.push(Check::le("TH-8 slew (ppm/s)", s.th8_max, 10.0));
    common_checks(&s, &mut c);
    c.push(Check::ge("TH-11 raw - rho*B (ms)", s.th11_min_ms, 0.0));
    c.push(Check::le(
        "TH-11 occupancy",
        s.max_occupancy as f64,
        (SLOT_RING_FRAMES - 1) as f64,
    ));
    c.push(Check::eq("underruns", f64::from(s.underruns), 0.0));
    c.push(Check::eq("overruns", f64::from(s.overruns), 0.0));
    c.push(Check::eq("rebuffers", f64::from(s.rebuffers), 0.0));
    c.push(Check::eq("reacquires", s.reacquires as f64, 0.0));
    c.push(Check::yes("finite state", tr.finite));
    c.push(Check::yes(
        "locked before the step",
        tr.blocks.iter().any(|b| b.locked_once && b.t_ns < t0),
    ));

    // The trim deviation: δ minus its median over the 60 s before the
    // window.
    let pre = |i: usize| {
        let t = secs(tr.blocks[i].t_ns);
        t >= win_from - BASELINE_S && t < win_from
    };
    let base_delta = median(
        (0..tr.blocks.len())
            .filter(|&i| pre(i))
            .map(|i| tr.blocks[i].delta * 1e6)
            .collect(),
    );
    let base_ren = median(
        (0..tr.blocks.len())
            .filter(|&i| pre(i))
            .map(|i| tr.blocks[i].ren_rate_ppm)
            .collect(),
    );
    let trim_dev = |i: usize| tr.blocks[i].delta * 1e6 - base_delta;
    let streaming = |i: usize| tr.blocks[i].after == StreamState::Streaming;

    // In the window.
    let win_fill = (0..tr.blocks.len())
        .filter(|&i| in_win(i))
        .filter_map(|i| tr.blocks[i].fill_err_ms)
        .map(f64::abs)
        .fold(0.0, f64::max);
    let win_trim = (0..tr.blocks.len())
        .filter(|&i| in_win(i))
        .map(|i| trim_dev(i).abs())
        .fold(0.0, f64::max);
    window_checks.push(Check::le(
        "in-window |fill - setpoint| (ms)",
        win_fill,
        IN_WINDOW_FILL_MS,
    ));
    window_checks.push(Check::le(
        "in-window |trim deviation| (ppm)",
        win_trim,
        IN_WINDOW_TRIM_PPM,
    ));
    // Steps closer together than the window are reported, not excused
    // (SPEC §5.11): their window checks are printed only.
    if judged {
        c.extend(window_checks);
    }

    let after: Vec<usize> = (0..tr.blocks.len())
        .filter(|&i| tr.blocks[i].t_ns >= t0)
        .collect();
    let rel = |i: usize| secs(tr.blocks[i].t_ns) - t0_s;
    let fill_means = means(tr, t0, |i| {
        streaming(i).then_some(tr.blocks[i].fill_err_ms).flatten()
    });
    let trim_means = means(tr, t0, |i| streaming(i).then(|| trim_dev(i)));
    let fill_ext = extrema(&fill_means, FILL_LOBE_MS, 4);
    let trim_ext = extrema(&trim_means, TRIM_LOBE_PPM, 4);
    let last_trim8_s = after
        .iter()
        .rev()
        .find(|&&i| trim_dev(i).abs() > 8.0)
        .map(|&i| rel(i));
    let last_fill05_s = fill_means
        .iter()
        .rev()
        .find(|m| m.1.abs() > 0.5)
        .map(|m| m.0);
    let last_ef05_s = after
        .iter()
        .rev()
        .find(|&&i| tr.blocks[i].e_f_ms.abs() > 0.5)
        .map(|&i| rel(i));
    let yhat_ms = |i: usize| {
        tr.blocks[i]
            .yhat_err
            .map_or(f64::INFINITY, |y| (y / f64::from(FS_OUT) * 1000.0).abs())
    };
    let yhat_peak_ms = after.iter().map(|&i| yhat_ms(i)).fold(0.0, f64::max);
    let yhat_back_s = after
        .iter()
        .rev()
        .find(|&&i| yhat_ms(i) > 0.1)
        .map(|&i| rel(i));
    let ren_rate_peak_ppm = after
        .iter()
        .map(|&i| tr.blocks[i].ren_rate_ppm - base_ren)
        .fold(0.0, |m: f64, v| if v.abs() > m.abs() { v } else { m });
    let trues: Vec<f64> = after
        .iter()
        .filter(|&&i| streaming(i))
        .filter_map(|&i| true_fill_err_ms(tr, i))
        .collect();
    let true_min_ms = trues.iter().copied().fold(f64::INFINITY, f64::min);
    let true_max_ms = trues.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let raw_wlow_min_ms = tr
        .blocks
        .iter()
        .filter_map(|b| b.raw_above_wlow)
        .fold(f64::INFINITY, f64::min)
        / f64::from(tr.cfg.fs_in)
        * 1000.0;
    let fill_peak_ms = after
        .iter()
        .filter_map(|&i| tr.blocks[i].fill_err_ms)
        .map(f64::abs)
        .fold(0.0, f64::max);
    let trim_peak_ppm = after.iter().map(|&i| trim_dev(i).abs()).fold(0.0, f64::max);
    let dd_max = s.th8_max;

    let mut r = result(&tr.cfg, case.name(), s, c);
    r.info = vec![
        ("first early wake (s)", format!("{t0_s:.3}")),
        ("last off-period wake (s)", format!("{last_off_s:.3}")),
        ("in-window max |fill err| (ms)", format!("{win_fill:.3}")),
        ("in-window max |trim dev| (ppm)", format!("{win_trim:.1}")),
    ];
    Measure {
        r,
        last_off_s,
        fill_ext,
        trim_ext,
        last_trim8_s,
        last_fill05_s,
        last_ef05_s,
        yhat_peak_ms,
        yhat_back_s,
        ren_rate_peak_ppm,
        true_min_ms,
        true_max_ms,
        raw_wlow_min_ms,
        dd_max,
        fill_peak_ms,
        trim_peak_ppm,
    }
}

/// `(min, median, max)` of the finite values of `v` (NaN for none).
fn mmm(v: &[f64]) -> (f64, f64, f64) {
    let w: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
    if w.is_empty() {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    (
        w.iter().copied().fold(f64::INFINITY, f64::min),
        median(w.clone()),
        w.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    )
}

fn row(t: &mut Table, name: &str, v: &[f64], p: usize) {
    let (a, m, b) = mmm(v);
    t.row(vec![
        name.into(),
        f(a, p),
        f(m, p),
        f(b, p),
        v.iter().filter(|x| !x.is_nan()).count().to_string(),
    ]);
}

fn opt(v: Option<f64>) -> f64 {
    v.unwrap_or(f64::NAN)
}

/// The per-case table: min / median / max over the seeds.
pub fn table(case: &Case, ms: &[Measure], out: &mut String) {
    let _ = writeln!(out, "\n{} ({} seeds)", case.name(), ms.len());
    let mut t = Table::new(&["quantity", "min", "median", "max", "n"]);
    for k in 0..4 {
        let v: Vec<f64> = ms
            .iter()
            .map(|m| m.fill_ext.get(k).map_or(f64::NAN, |e| e.0))
            .collect();
        row(&mut t, &format!("fill ext {} (ms)", k + 1), &v, 3);
        let v: Vec<f64> = ms
            .iter()
            .map(|m| m.fill_ext.get(k).map_or(f64::NAN, |e| e.1))
            .collect();
        row(&mut t, "  at (s)", &v, 1);
    }
    for k in 0..4 {
        let v: Vec<f64> = ms
            .iter()
            .map(|m| m.trim_ext.get(k).map_or(f64::NAN, |e| e.0))
            .collect();
        row(&mut t, &format!("trim ext {} (ppm)", k + 1), &v, 1);
        let v: Vec<f64> = ms
            .iter()
            .map(|m| m.trim_ext.get(k).map_or(f64::NAN, |e| e.1))
            .collect();
        row(&mut t, "  at (s)", &v, 1);
    }
    let col = |g: &dyn Fn(&Measure) -> f64| -> Vec<f64> { ms.iter().map(g).collect() };
    row(
        &mut t,
        "last off-period wake (s)",
        &col(&|m| m.last_off_s),
        3,
    );
    row(
        &mut t,
        "last |trim dev| > 8 ppm (s)",
        &col(&|m| opt(m.last_trim8_s)),
        1,
    );
    row(
        &mut t,
        "last |fill err| 1 s > 0.5 ms (s)",
        &col(&|m| opt(m.last_fill05_s)),
        1,
    );
    row(
        &mut t,
        "last |e_f| > 0.5 ms (s)",
        &col(&|m| opt(m.last_ef05_s)),
        1,
    );
    row(&mut t, "peak |fill err| (ms)", &col(&|m| m.fill_peak_ms), 3);
    row(
        &mut t,
        "peak |trim dev| (ppm)",
        &col(&|m| m.trim_peak_ppm),
        1,
    );
    row(&mut t, "peak |Yhat-Y| (ms)", &col(&|m| m.yhat_peak_ms), 3);
    row(
        &mut t,
        "last |Yhat-Y| > 0.1 ms (s)",
        &col(&|m| opt(m.yhat_back_s)),
        1,
    );
    row(
        &mut t,
        "peak render rate dev (ppm)",
        &col(&|m| m.ren_rate_peak_ppm),
        2,
    );
    row(
        &mut t,
        "true fill err min (ms)",
        &col(&|m| m.true_min_ms),
        3,
    );
    row(
        &mut t,
        "true fill err max (ms)",
        &col(&|m| m.true_max_ms),
        3,
    );
    row(
        &mut t,
        "min raw above W_low (ms)",
        &col(&|m| m.raw_wlow_min_ms),
        2,
    );
    row(&mut t, "max |d delta/dt| (ppm/s)", &col(&|m| m.dd_max), 2);
    t.render(out);
}

/// The median over seeds of extremum `k` of `sel`.
fn med_ext(ms: &[Measure], k: usize, fill: bool) -> f64 {
    median(
        ms.iter()
            .map(|m| {
                let e = if fill { &m.fill_ext } else { &m.trim_ext };
                e.get(k).map_or(f64::NAN, |e| e.0)
            })
            .collect(),
    )
}

fn within(v: f64, lo: f64, hi: f64) -> bool {
    v >= lo && v <= hi
}

/// The A4 bands for S1: the first fill extremum (a trough) in −0.95 to
/// −0.65 ms, the second (the overshoot) in +0.75 to +1.05 ms, each of the
/// first four trim extrema within 15 ppm of −122, +106, −75, +45, and the
/// last time above 8 ppm in 76 to 106 s (medians over the seeds).
pub fn s1_reproduces(ms: &[Measure]) -> bool {
    let trim_ok = [-122.0, 106.0, -75.0, 45.0]
        .iter()
        .enumerate()
        .all(|(k, &want)| (med_ext(ms, k, false) - want).abs() <= 15.0);
    let last8 = median(ms.iter().map(|m| opt(m.last_trim8_s)).collect());
    within(med_ext(ms, 0, true), -0.95, -0.65)
        && within(med_ext(ms, 1, true), 0.75, 1.05)
        && trim_ok
        && within(last8, 76.0, 106.0)
}

/// The A4 bands for T1 and T2: the first trough in −0.70 to −0.35 ms and
/// the overshoot in +0.15 to +0.50 ms (medians over the seeds).
pub fn toggle_reproduces(ms: &[Measure]) -> bool {
    within(med_ext(ms, 0, true), -0.70, -0.35) && within(med_ext(ms, 1, true), 0.15, 0.50)
}

/// The summary: per case the medians that A4 compares, the verdicts, and
/// the worst case over all cases and seeds.
pub fn summary(all: &[(Case, Vec<Measure>)], out: &mut String) {
    let _ = writeln!(
        out,
        "\nRender-step summary (medians over seeds; extrema of 1 s means, s after the first early wake)"
    );
    let mut t = Table::new(&[
        "case",
        "fill1",
        "at",
        "fill2",
        "at",
        "fill3",
        "fill4",
        "trim1",
        "trim2",
        "trim3",
        "trim4",
        "last>8ppm",
        "Yhat pk",
        "ren pk",
    ]);
    for (c, ms) in all {
        let med = |g: &dyn Fn(&Measure) -> f64| median(ms.iter().map(g).collect());
        let at = |k: usize| med(&|m| m.fill_ext.get(k).map_or(f64::NAN, |e| e.1));
        let label = match c.input {
            Input::Pulse { a_s, g_s } => format!("P({a_s:.0},{g_s:.0})"),
            _ => c.id.to_string(),
        };
        t.row(vec![
            label,
            f(med_ext(ms, 0, true), 3),
            f(at(0), 1),
            f(med_ext(ms, 1, true), 3),
            f(at(1), 1),
            f(med_ext(ms, 2, true), 3),
            f(med_ext(ms, 3, true), 3),
            f(med_ext(ms, 0, false), 1),
            f(med_ext(ms, 1, false), 1),
            f(med_ext(ms, 2, false), 1),
            f(med_ext(ms, 3, false), 1),
            f(med(&|m| opt(m.last_trim8_s)), 1),
            f(med(&|m| m.yhat_peak_ms), 3),
            f(med(&|m| m.ren_rate_peak_ppm), 2),
        ]);
    }
    t.render(out);
    for (c, ms) in all {
        match c.id {
            "S1" => {
                let _ = writeln!(out, "S1 reproduces (A4 bands): {}", s1_reproduces(ms));
            }
            "T1" | "T2" => {
                let _ = writeln!(
                    out,
                    "{} reproduces (A4 bands): {}",
                    c.id,
                    toggle_reproduces(ms)
                );
            }
            _ => {}
        }
    }
    // Worst cases, settle times from the last off-period wake (what W is
    // measured from): over the one-group cases (the window is asserted)
    // and over every case (the multi-group pulses are printed only).
    for (title, only_one) in [
        ("worst over the one-group cases and seeds (asserted)", true),
        ("worst over all cases and seeds", false),
    ] {
        worst_table(all, title, only_one, out);
    }
}

fn worst_table(all: &[(Case, Vec<Measure>)], title: &str, only_one: bool, out: &mut String) {
    let mut worst = Table::new(&[title, "value", "case", "seed"]);
    let mut pick = |name: &str, g: &dyn Fn(&Measure) -> f64, p: usize| {
        let mut best: Option<(f64, String, u64)> = None;
        for (c, ms) in all.iter().filter(|(c, _)| !only_one || c.one_group()) {
            for m in ms {
                let v = g(m);
                if !v.is_nan() && best.as_ref().is_none_or(|b| v > b.0) {
                    best = Some((v, c.name(), m.r.seed));
                }
            }
        }
        if let Some((v, n, s)) = best {
            worst.row(vec![name.into(), f(v, p), n, s.to_string()]);
        }
    };
    pick("peak |fill err| (ms)", &|m| m.fill_peak_ms, 3);
    pick("peak |trim dev| (ppm)", &|m| m.trim_peak_ppm, 1);
    pick(
        "last |trim dev| > 8 ppm after last off wake (s)",
        &|m| opt(m.last_trim8_s) - m.last_off_s,
        1,
    );
    pick(
        "last |fill err| 1 s > 0.5 ms after last off wake (s)",
        &|m| opt(m.last_fill05_s) - m.last_off_s,
        1,
    );
    pick(
        "last |e_f| > 0.5 ms after last off wake (s)",
        &|m| opt(m.last_ef05_s) - m.last_off_s,
        1,
    );
    pick("peak |Yhat-Y| (ms)", &|m| m.yhat_peak_ms, 3);
    pick(
        "|true fill err| (ms)",
        &|m| m.true_min_ms.abs().max(m.true_max_ms.abs()),
        3,
    );
    pick("max |d delta/dt| (ppm/s)", &|m| m.dd_max, 2);
    pick(
        "least raw above W_low, negated (ms)",
        &|m| -m.raw_wlow_min_ms,
        2,
    );
    worst.render(out);
}
