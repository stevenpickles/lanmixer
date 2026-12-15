//! The 2bacdb checks. The clock thresholds use the `clock_sim` checkers
//! and masks unchanged (`check_matrix`, `classify`, `stats`,
//! `common_checks`, `th15_recovery`, `clamp_ratio_from`); this module adds
//! the output checks (TH-1, TH-2, TH-13, TH-14), the loss attribution and
//! the counter checks.

use lanmixer_testkit::analysis::{close_in_dbc, thd_n_db_notch};

use crate::harness::{self, Impair, PipeConfig, PipeTrace, Signal};
use crate::scenarios::{self, Check, Drift, RunResult};
use crate::sim::{self, FS_OUT};

/// DC level of the control and loss runs (TH-14 is judged on it).
pub const DC: f32 = 0.5;
/// Tone amplitude: −1 dBFS.
pub fn tone_amp() -> f64 {
    10f64.powf(-1.0 / 20.0)
}
/// Tone frequencies (TH-1 on the left channel, TH-2 on the right).
pub const F_TH1: u32 = 997;
pub const F_TH2: u32 = 19_000;
/// Strip gain of the tone runs, dB (Gate 1 decision 3).
pub const TONE_STRIP_DB: f32 = -6.0;
/// Analysis length of the tone runs.
pub const N_FFT: usize = 1 << 20;

/// A matrix cell with an impairment: the `clock_sim` cell config (its name
/// seeds the timing) with DC audio at unity strip gain.
pub fn cell(d: Drift, capture: u32, render: u32, seed: u64, impair: Impair) -> PipeConfig {
    PipeConfig {
        sim: scenarios::matrix_config(d, capture, render, seed),
        impair,
        drop: None,
        signal: Signal::Dc(DC),
        strip_gain_db: 0.0,
        record: false,
    }
}

/// A loss-free tone run at 480/480 (TH-1 left, TH-2 right).
pub fn tone_cell(d: Drift, seed: u64) -> PipeConfig {
    PipeConfig {
        sim: scenarios::matrix_config(d, 480, 480, seed),
        impair: Impair::None,
        drop: None,
        signal: Signal::Tones {
            l_hz: F_TH1,
            r_hz: F_TH2,
            amp: tone_amp(),
        },
        strip_gain_db: TONE_STRIP_DB,
        record: true,
    }
}

// ------------------------------------------------------------ control

/// A loss-free control run, judged by `clock_sim`'s `check_matrix`.
#[derive(Debug, Clone)]
pub struct ControlResult {
    pub run: RunResult,
    /// Largest `|δ_pipeline − δ_clock_sim|` over the blocks, ppm.
    pub d_delta_ppm: f64,
    /// Block times and burst words equal those of `clock_sim`.
    pub timing_equal: bool,
    /// Largest per-frame step of the applied level.
    pub level_step: u32,
}

pub fn check_control(d: Drift, pt: &PipeTrace) -> ControlResult {
    let mut run = scenarios::check_matrix(d, &pt.tr);
    // The same cell and seed in clock_sim (modelled ASRC).
    let cs = sim::run(&pt.tr.cfg);
    let a = &pt.tr.blocks;
    let b = &cs.blocks;
    let timing_equal = a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.t_ns == y.t_ns && x.burst == y.burst);
    let d_delta_ppm = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x.delta - y.delta).abs() * 1e6)
        .fold(0.0, f64::max);
    run.checks
        .push(Check::yes("harness: timing = clock_sim", timing_equal));
    run.checks
        .push(Check::eq("render_faults", pt.render_faults as f64, 0.0));
    run.checks.push(level_step(pt));
    ControlResult {
        run,
        d_delta_ppm,
        timing_equal,
        level_step: pt.level_step_max,
    }
}

// ------------------------------------------------------------ impairments

/// Report values of an impairment run.
#[derive(Debug, Clone, Default)]
pub struct ImpairMetrics {
    pub th9_ratio: f64,
    pub peak_over_ceiling: f64,
    pub th14_step: f64,
    pub th14_bound: f64,
    /// `DC/F`: the step of a fade at the TH-14 limit.
    pub th14_ramp: f64,
    pub straddled: u64,
    pub straddled_peak: f64,
    pub gap_peak: f64,
    pub zero_peak: f64,
    /// `Th14::zero_ratio`.
    pub zero_ratio: f64,
    /// The level-probe alignment error and its limit, ppm of DC
    /// (`alignment_ppm`), and the frames it covers.
    pub align_ppm: f64,
    pub align_limit_ppm: f64,
    pub align_frames: u64,
    /// Largest per-frame step of the applied level.
    pub level_step: u32,
    pub underruns: u64,
    /// Underruns in the first 10 s (the §5.11 warm-up, before any
    /// impairment starts).
    pub underruns_warm_up: u64,
    /// Unattributed Concealing entries in the warm-up and after it.
    pub unattributed_warm_up: u64,
    pub unattributed: u64,
    /// Largest delay from a loss to the Concealing entry it explains, ms,
    /// and the bound `target_ms + T_block` at that entry.
    pub attr_delay_ms: f64,
    pub attr_bound_ms: f64,
    pub th15_rec_s: Option<f64>,
    pub th15_clamp: f64,
    pub losses: u64,
    pub lost_counter: u64,
    pub timeline_reset: u64,
    pub gap_fill_ok: bool,
    pub rebuffers: u64,
    pub reacquires: u64,
    pub render_faults: u64,
    pub injected: u64,
    pub gr_published: f32,
}

#[derive(Debug, Clone)]
pub struct ImpairResult {
    pub run: RunResult,
    pub m: ImpairMetrics,
}

/// In the §5.11 warm-up (the first 10 s of a scenario).
fn in_warm_up(t_ns: u64) -> bool {
    (t_ns as f64) < sim::WARMUP_S * 1e9
}

/// A reported quantity: listed in the table, never fails.
fn reported(th: &'static str, measured: f64) -> Check {
    Check::le(th, measured, f64::INFINITY).no_margin()
}

/// TH-14 bound on DC: the bound of `render_continuity::th14_dc` for a
/// unit signal, `1/F + 1e-6 + 2·dev`, scaled by the DC level.
pub fn th14_bound(fade_len: u32, fs_in: u32) -> f64 {
    f64::from(DC) * (1.0 / f64::from(fade_len) + 1e-6 + 2.0 * harness::kernel_dc_dev(fs_in))
}

/// TH-14 on the applied concealment level (SPEC 5.11): it never moves by
/// more than 1 of `F` per frame, over the whole run and across block
/// boundaries. It does not depend on the signal, so every run asserts it,
/// next to `render_faults == 0`.
fn level_step(pt: &PipeTrace) -> Check {
    Check::le("TH-14 level step", f64::from(pt.level_step_max), 1.0).no_margin()
}

/// The level-scaled bound where a window touches zeroed history (an ASRC
/// reset, `zero_from`): `|v| <= DC·(level/F)·(1 + OVERSHOOT)` per frame,
/// with a DC-scaled `1e-6` for rounding.
/// Asserted in ppm of DC so the limit (`1.0`, i.e. `DC·1e-6`) prints at
/// the report's four decimals.
fn zero_excess(pt: &PipeTrace) -> Check {
    Check::le(
        "TH-14 zeroed-window excess over level x 1.15 (ppm of DC)",
        pt.th14.zero_excess / f64::from(DC) * 1e6,
        1.0,
    )
    .no_margin()
}

/// The level probe and the output are the same frame: clean frames at a
/// partial level satisfy `|out − DC·level/F| <= DC·(2·dev + 1e-6)` (the
/// derived bound of `th14_bound` without its `1/F` term). A one-frame
/// shift gives about `DC/F`.
fn level_alignment(pt: &PipeTrace, fs_in: u32) -> Check {
    let (measured, limit) = alignment_ppm(pt, fs_in);
    Check::le("TH-14 level-probe alignment (ppm of DC)", measured, limit).no_margin()
}

/// The alignment error and its limit, in ppm of DC: the one source of the
/// asserted pair and the reported pair.
fn alignment_ppm(pt: &PipeTrace, fs_in: u32) -> (f64, f64) {
    (
        pt.th14.align_err / f64::from(DC) * 1e6,
        (2.0 * harness::kernel_dc_dev(fs_in) + 1e-6) * 1e6,
    )
}

/// Largest step-response overshoot allowed where a window straddles
/// zeroed history (as `render_continuity::th14_dc`, below 15 %).
pub const OVERSHOOT: f64 = 0.15;

#[allow(clippy::too_many_lines)]
pub fn check_impair(kind: Impair, d: Drift, pt: &PipeTrace) -> ImpairResult {
    let tr = &pt.tr;
    let cfg = &tr.cfg;
    let tb_ms = cfg.tb_s() * 1000.0;
    let first_loss = pt.losses.first().map(|l| l.t_ns);
    let cls = scenarios::classify(tr, first_loss);
    let (s, _) = scenarios::stats(tr, &cls, None);
    let mut c = Vec::new();
    // TH-9 on every block.
    scenarios::common_checks(&s, &mut c);
    // TH-13.
    let peak = pt.out_peak / harness::ceiling();
    c.push(Check::yes("TH-13 finite", pt.out_finite));
    c.push(Check::le("TH-13 |out|/ceiling", peak, 1.0).no_margin());
    c.push(Check::eq("render_faults", pt.render_faults as f64, 0.0));
    c.push(level_step(pt));
    let mut m = ImpairMetrics {
        th9_ratio: s.th9_ratio,
        peak_over_ceiling: peak,
        straddled: pt.th14.straddled,
        straddled_peak: pt.th14.straddled_peak,
        gap_peak: pt.th14.gap_peak,
        zero_peak: pt.th14.zero_peak,
        zero_ratio: pt.th14.zero_ratio,
        align_frames: pt.th14.align_frames,
        level_step: pt.level_step_max,
        underruns: pt.underrun,
        underruns_warm_up: tr
            .blocks
            .iter()
            .filter(|b| b.underrun && in_warm_up(b.t_ns))
            .count() as u64,
        losses: pt.losses.len() as u64,
        lost_counter: pt.counters.lost,
        timeline_reset: pt.counters.timeline_reset,
        gap_fill_ok: pt.written == pt.sent_end,
        rebuffers: pt.rebuffers,
        reacquires: pt.reacquires,
        render_faults: pt.render_faults,
        injected: pt.injected,
        gr_published: pt.gr_published,
        ..ImpairMetrics::default()
    };
    match kind {
        Impair::Random | Impair::Burst => {
            // TH-14 on DC, with render_faults == 0 (above).
            m.th14_step = pt.th14.max_step;
            m.th14_bound = th14_bound(pt.th14.fade_len, cfg.fs_in);
            m.th14_ramp = f64::from(DC) / f64::from(pt.th14.fade_len);
            (m.align_ppm, m.align_limit_ppm) = alignment_ppm(pt, cfg.fs_in);
            // Fades run at exactly 1/F per frame, so the step meets the
            // limit by design: no margin is listed.
            c.push(Check::le("TH-14 DC step", m.th14_step, m.th14_bound).no_margin());
            // The step check skips windows over zeroed input, so bound
            // them directly: every frame whose window reads lost
            // (zero-filled) input is silent (the gap envelope is at 0), and
            // a window over other zeroed input (below an ASRC reset, past
            // `zero_from`) overshoots its own applied level by under 15 %.
            c.push(
                Check::le(
                    "TH-14 level in gap windows (1e-6 of full scale)",
                    m.gap_peak * 1e6,
                    1.0,
                )
                .no_margin(),
            );
            c.push(zero_excess(pt));
            c.push(level_alignment(pt, cfg.fs_in));
            c.push(Check::ge(
                "alignment frames",
                pt.th14.align_frames as f64,
                1.0,
            ));
            c.push(reported(
                "TH-14 zeroed-window peak / DC",
                m.zero_peak / f64::from(DC),
            ));
            c.push(Check::ge("injected losses", m.losses as f64, 1.0));
            // Every Concealing entry is attributable to an injected loss:
            // no earlier than it, no later than target_ms + T_block after.
            for blk in tr.blocks.iter().filter(|b| b.underrun) {
                let i = pt.losses.partition_point(|l| l.t_ns <= blk.t_ns);
                let bound = blk.target_ms + tb_ms;
                let delay = i
                    .checked_sub(1)
                    .map(|i| (blk.t_ns - pt.losses[i].t_ns) as f64 / 1e6);
                match delay {
                    Some(dl) if dl <= bound => {
                        if dl > m.attr_delay_ms {
                            m.attr_delay_ms = dl;
                            m.attr_bound_ms = bound;
                        }
                    }
                    _ if in_warm_up(blk.t_ns) => m.unattributed_warm_up += 1,
                    _ => m.unattributed += 1,
                }
            }
            // Every impairment starts after the 10 s warm-up, so an entry
            // in it is unattributed: none is allowed (start-up underruns,
            // story 139eac; §7 M1 item 5).
            c.push(Check::eq(
                "unattributed underruns (warm-up)",
                m.unattributed_warm_up as f64,
                0.0,
            ));
            c.push(Check::eq(
                "unattributed underruns (after warm-up)",
                m.unattributed as f64,
                0.0,
            ));
            // Underrun counts are reported, not asserted: a burst need not
            // underrun when the buffer covers the arrival gap.
            c.push(reported(
                "underruns (after warm-up)",
                (m.underruns - m.underruns_warm_up) as f64,
            ));
            // TH-15: the fill back within ±0.5 ms of target within 5 s of
            // the first accepted datagram after the (last) loss, and staying
            // there; |δ| below its mode's clamp from the first loss. For a
            // burst, asserted when the burst caused an underrun.
            let t0 = pt.after_loss_ns.unwrap_or(u64::MAX);
            m.th15_rec_s = scenarios::th15_recovery(tr, t0);
            m.th15_clamp = scenarios::clamp_ratio_from(tr, first_loss.unwrap_or(u64::MAX));
            let rec = Check::le(
                "TH-15 recovery (s)",
                m.th15_rec_s.unwrap_or(f64::INFINITY),
                5.0,
            );
            let clamp = Check::le("TH-15 |delta|/clamp", m.th15_clamp, 0.999_999);
            if kind == Impair::Burst && m.underruns == m.underruns_warm_up {
                c.push(reported("TH-15 recovery (s, no underrun)", rec.measured));
                c.push(reported(
                    "TH-15 |delta|/clamp (no underrun)",
                    clamp.measured,
                ));
            } else {
                c.push(rec);
                c.push(clamp);
            }
            // No timeline reset: every gap is below 50 ms. Then `lost`
            // counts the injected datagrams and the gaps were filled with
            // exactly the lost frames.
            c.push(Check::eq("timeline_reset", m.timeline_reset as f64, 0.0));
            c.push(Check::eq(
                "lost = injected datagrams",
                m.lost_counter as f64,
                m.losses as f64,
            ));
            c.push(Check::yes("gap fill = injected frames", m.gap_fill_ok));
        }
        Impair::Inject => {
            c.push(Check::ge("injected samples", m.injected as f64, 1.0));
            c.push(Check::yes("limiter GR published > 0", m.gr_published > 0.0));
            c.push(Check::eq(
                "underrun (warm-up)",
                m.underruns_warm_up as f64,
                0.0,
            ));
            c.push(Check::eq(
                "underrun (after warm-up)",
                (m.underruns - m.underruns_warm_up) as f64,
                0.0,
            ));
            c.push(Check::eq("rebuffers", m.rebuffers as f64, 0.0));
            c.push(Check::eq("reacquires", m.reacquires as f64, 0.0));
            c.push(Check::eq(
                "post-lock target changes",
                scenarios::post_lock_target_changes(&pt.tr) as f64,
                0.0,
            ));
            c.push(Check::eq("lost", m.lost_counter as f64, 0.0));
        }
        Impair::None => unreachable!("not an impairment"),
    }
    let label = format!("{} {}", d.name(), kind.name());
    ImpairResult {
        run: scenarios::result(cfg, label, s, c),
        m,
    }
}

// ------------------------------------------------------------ render stall

/// The a00397 render-stall run on the real path: the `clock_sim`
/// render-stall case (its name seeds the timing) with DC audio.
pub fn render_stall_cell(case: &crate::render_stall::Case, seed: u64) -> PipeConfig {
    PipeConfig {
        sim: crate::render_stall::config(case, seed),
        impair: Impair::None,
        drop: None,
        signal: Signal::Dc(DC),
        strip_gain_db: 0.0,
        record: false,
    }
}

/// A render-stall run: the `clock_sim` render-stall checks ((a) to (e),
/// TH-9, TH-11) on the real `Mixer` path, plus TH-13, TH-14 on DC,
/// `render_faults == 0` and the timing of `clock_sim`.
pub fn check_render_stall(case: &crate::render_stall::Case, pt: &PipeTrace) -> RunResult {
    let mut run = crate::render_stall::check(case, &pt.tr);
    let cs = sim::run(&pt.tr.cfg);
    let timing_equal = pt.tr.blocks.len() == cs.blocks.len()
        && pt
            .tr
            .blocks
            .iter()
            .zip(&cs.blocks)
            .all(|(x, y)| x.t_ns == y.t_ns);
    let peak = pt.out_peak / harness::ceiling();
    let bound = th14_bound(pt.th14.fade_len, pt.tr.cfg.fs_in);
    let c = &mut run.checks;
    c.push(Check::yes("harness: timing = clock_sim", timing_equal));
    c.push(Check::yes("TH-13 finite", pt.out_finite));
    c.push(Check::le("TH-13 |out|/ceiling", peak, 1.0).no_margin());
    c.push(Check::le("TH-14 DC step", pt.th14.max_step, bound).no_margin());
    c.push(zero_excess(pt));
    c.push(level_alignment(pt, pt.tr.cfg.fs_in));
    c.push(Check::ge(
        "alignment frames",
        pt.th14.align_frames as f64,
        1.0,
    ));
    c.push(reported(
        "TH-14 zeroed-window peak / DC",
        pt.th14.zero_peak / f64::from(DC),
    ));
    c.push(Check::eq("render_faults", pt.render_faults as f64, 0.0));
    c.push(level_step(pt));
    run.info.push(("TH-13 |out|/ceiling", format!("{peak:.4}")));
    run.info.push((
        "TH-14 step / bound",
        format!("{:.6} / {bound:.6}", pt.th14.max_step),
    ));
    run.info.push((
        "TH-14 zeroed peak / DC",
        format!("{:.4}", pt.th14.zero_peak / f64::from(DC)),
    ));
    run.info.push((
        "TH-14 zeroed |v|/(DC level/F), level >= 10",
        format!("{:.4}", pt.th14.zero_ratio),
    ));
    let (align, align_limit) = alignment_ppm(pt, pt.tr.cfg.fs_in);
    run.info.push((
        "TH-14 alignment / limit (ppm of DC)",
        format!("{align:.4} / {align_limit:.4}"),
    ));
    run.info
        .push(("alignment frames", pt.th14.align_frames.to_string()));
    run.info
        .push(("TH-14 max level step", pt.level_step_max.to_string()));
    run.info
        .push(("timeline_reset", pt.counters.timeline_reset.to_string()));
    run.info
        .push(("render_faults", pt.render_faults.to_string()));
    run
}

/// A frames-lost render-stall run (709261): [`check_render_stall`], and
/// the output below full gain (the concealment level under `F`) after the
/// stall for at most 2 render blocks plus 2 `F` frames in all: the 2 ms
/// fade-out, the Priming block and the fade-in of the re-prime.
pub fn check_render_stall_frames_lost(
    case: &crate::render_stall::Case,
    pt: &PipeTrace,
) -> RunResult {
    let mut run = check_render_stall(case, pt);
    let at = (crate::render_stall::STALL_AT_S * 1e9) as u64;
    let after: Vec<&(u64, u64)> = pt.gaps.iter().filter(|g| g.0 >= at).collect();
    let below: u64 = after.iter().map(|g| g.1).sum();
    let limit = 2 * u64::from(pt.tr.cfg.render) + 2 * u64::from(pt.th14.fade_len);
    run.checks.push(
        Check::le(
            "frames below full gain after the stall",
            below as f64,
            limit as f64,
        )
        .no_margin(),
    );
    run.checks.push(Check::eq(
        "gaps before the stall",
        pt.gaps.iter().filter(|g| g.0 < at).count() as f64,
        0.0,
    ));
    run.info.push((
        "below full gain after the stall (frames / ms)",
        format!("{below} / {:.2}", below as f64 / f64::from(FS_OUT) * 1000.0),
    ));
    run.info
        .push(("gaps after the stall", after.len().to_string()));
    run
}

// ------------------------------------------- pre-lock frames-lost stall

/// The pre-lock frames-lost stall (story d0e2a9): its length, s, ...
pub const PRELOCK_FL_LEN_S: f64 = 0.3;
/// ... and its start after the first Primed block of the run without a
/// stall, s.
pub const PRELOCK_FL_AT_S: f64 = 1.0;
/// Output below full gain around the re-prime, at most, frames (709261
/// measured 574 at 48 kHz).
pub const PRELOCK_FL_BELOW_MAX: u64 = 600;
/// TH-6, s (§5.11).
const TH6_S: f64 = 15.0;

/// The pre-lock frames-lost run (story d0e2a9) on the real path: the
/// loss-free matrix cell 48 kHz +100 ppm, 480/480, 60 s, with DC audio,
/// and one 0.3 s frames-lost stall placed 1.0 s after the first Primed
/// block of the same seed's `clock_sim` run without a stall (a stall
/// changes no RNG draw). Returns the config, that first Primed block and
/// the lock of the run without a stall, s.
pub fn prelock_frames_lost_cell(seed: u64) -> (PipeConfig, f64, Option<f64>) {
    let mut cfg = scenarios::matrix_config(Drift::Plus100, 480, 480, seed);
    cfg.duration_s = crate::render_stall::DURATION_S;
    let base = sim::run(&cfg);
    let secs = |ns: u64| ns as f64 / 1e9;
    let primed = base
        .blocks
        .iter()
        .find(|b| b.cause == Some(lanmixer_dsp::plc::Cause::Primed))
        .map(|b| secs(b.t_ns))
        .expect("the run without a stall primes");
    let lock = base
        .blocks
        .iter()
        .find(|b| b.locked_once)
        .map(|b| secs(b.t_ns));
    cfg.render_stalls = vec![sim::RenderStall {
        at_s: primed + PRELOCK_FL_AT_S,
        len_s: PRELOCK_FL_LEN_S,
        pattern: sim::StallPattern::FramesLost,
    }];
    let pc = PipeConfig {
        sim: cfg,
        impair: Impair::None,
        drop: None,
        signal: Signal::Dc(DC),
        strip_gain_db: 0.0,
        record: false,
    };
    (pc, primed, lock)
}

/// The pre-lock frames-lost run's checks: the stall came before the lock
/// of the run without it, one re-buffer (by the pre-lock backlog bound),
/// no underrun, the output below full gain for at most
/// [`PRELOCK_FL_BELOW_MAX`] frames from the stall on and never before it,
/// the first lock within TH-6 of the first Primed block, TH-13, TH-14 on
/// DC and `render_faults == 0`.
pub fn check_prelock_frames_lost(
    pt: &PipeTrace,
    primed_s: f64,
    base_lock_s: Option<f64>,
) -> RunResult {
    let tr = &pt.tr;
    let (s, _) = scenarios::stats(tr, &scenarios::classify(tr, None), None);
    let at_s = primed_s + PRELOCK_FL_AT_S;
    let at = (at_s * 1e9) as u64;
    let below: u64 = pt.gaps.iter().filter(|g| g.0 >= at).map(|g| g.1).sum();
    let rule_ok = tr
        .blocks
        .iter()
        .filter(|b| b.rebuffered)
        .all(|b| b.rebuffer_rule == Some(lanmixer_dsp::clock::RebufferRule::PrelockBacklog));
    let cs = sim::run(&tr.cfg);
    let timing_equal = tr.blocks.len() == cs.blocks.len()
        && tr
            .blocks
            .iter()
            .zip(&cs.blocks)
            .all(|(x, y)| x.t_ns == y.t_ns);
    let peak = pt.out_peak / harness::ceiling();
    let bound = th14_bound(pt.th14.fade_len, tr.cfg.fs_in);
    let mut c = vec![
        Check::yes("harness: timing = clock_sim", timing_equal),
        Check::yes(
            "stall before the lock without it",
            base_lock_s.is_none_or(|l| l >= at_s),
        ),
        Check::eq("rebuffers", pt.rebuffers as f64, 1.0),
        Check::yes("re-buffer by the backlog bound", rule_ok),
        Check::eq("underrun", pt.underrun as f64, 0.0),
        Check::eq("reacquires", pt.reacquires as f64, 0.0),
        Check::le(
            "frames below full gain after the stall",
            below as f64,
            PRELOCK_FL_BELOW_MAX as f64,
        )
        .no_margin(),
        Check::eq(
            "gaps before the stall",
            pt.gaps.iter().filter(|g| g.0 < at).count() as f64,
            0.0,
        ),
        Check::le("TH-6 lock (s)", s.lock_s.unwrap_or(f64::INFINITY), TH6_S),
        Check::le("TH-9 |delta|/clamp", s.th9_ratio, 1.0).no_margin(),
        Check::yes("TH-13 finite", pt.out_finite),
        Check::le("TH-13 |out|/ceiling", peak, 1.0).no_margin(),
        Check::le("TH-14 DC step", pt.th14.max_step, bound).no_margin(),
        zero_excess(pt),
        level_alignment(pt, tr.cfg.fs_in),
        Check::eq("render_faults", pt.render_faults as f64, 0.0),
        level_step(pt),
    ];
    c.push(reported(
        "TH-14 zeroed-window peak / DC",
        pt.th14.zero_peak / f64::from(DC),
    ));
    let label = format!(
        "pipeline pre-lock stall {:.0}ms@{PRELOCK_FL_AT_S:.1}s frames lost {} C480 B480",
        PRELOCK_FL_LEN_S * 1000.0,
        Drift::Plus100.name()
    );
    let lock_s = s.lock_s;
    let mut run = scenarios::result(&tr.cfg, label, s, c);
    let rebuf_at = tr
        .blocks
        .iter()
        .find(|b| b.rebuffered)
        .map(|b| b.t_ns as f64 / 1e9 - at_s - PRELOCK_FL_LEN_S);
    run.info = vec![
        ("first Primed (s)", format!("{primed_s:.3}")),
        (
            "no-stall lock at (s)",
            scenarios::fmt_opt(base_lock_s.map(|l| l - primed_s), 2),
        ),
        ("lock (s)", scenarios::fmt_opt(lock_s, 2)),
        ("rebuf after stall end (s)", scenarios::fmt_opt(rebuf_at, 3)),
        (
            "below full gain after the stall (frames / ms)",
            format!("{below} / {:.2}", below as f64 / f64::from(FS_OUT) * 1000.0),
        ),
        ("TH-13 |out|/ceiling", format!("{peak:.4}")),
        (
            "TH-14 step / bound",
            format!("{:.6} / {bound:.6}", pt.th14.max_step),
        ),
        (
            "underrun/rebuffers",
            format!("{}/{}", pt.underrun, pt.rebuffers),
        ),
        ("render_faults", pt.render_faults.to_string()),
    ];
    run
}

// ------------------------------------------------------------ TH-1, TH-2

#[derive(Debug, Clone)]
pub struct ToneResult {
    pub run: RunResult,
    pub thd1: f64,
    pub ci1: f64,
    pub thd2: f64,
    pub ci2: f64,
    /// Window start after the (first) lock switch, s of render time.
    pub after_lock_s: f64,
    pub gr_window: f32,
    /// Block times, burst words and every block's `ρ` equal those of
    /// `clock_sim` for the same cell and seed (bit for bit).
    pub rho_equal: bool,
    /// Peak-to-peak `δ` over the analysis window, ppm.
    pub delta_pp_ppm: f64,
    /// Largest per-frame step of the applied level.
    pub level_step: u32,
}

pub fn check_tones(d: Drift, pt: &PipeTrace) -> ToneResult {
    let tr = &pt.tr;
    let cfg = &tr.cfg;
    let b = cfg.render as usize;
    let total = pt.out.len();
    assert!(total >= N_FFT, "run too short for the analysis window");
    let start = total - N_FFT;
    // The lock switch (§5.11): the loop moves from acquisition to tracking
    // in a block that is not a Primed block. The last one counts (a
    // re-lock opens a new settle window); a loss-free run has one.
    let lock = tr.blocks.iter().enumerate().rposition(|(i, blk)| {
        blk.tracking
            && i > 0
            && !tr.blocks[i - 1].tracking
            && blk.cause != Some(lanmixer_dsp::plc::Cause::Primed)
    });
    let after_lock_s = lock.map_or(f64::NEG_INFINITY, |i| {
        (start as f64 - (i * b) as f64) / f64::from(FS_OUT)
    });
    let gr_window = pt.gr[start / b..].iter().copied().fold(0.0, f32::max);
    let cs = sim::run(cfg);
    let rho_equal = tr.blocks.len() == cs.blocks.len()
        && tr.blocks.iter().zip(&cs.blocks).all(|(x, y)| {
            x.t_ns == y.t_ns && x.burst == y.burst && x.rho_plan.to_bits() == y.rho_plan.to_bits()
        });
    let win = &tr.blocks[start / b..];
    let win_underruns = win.iter().filter(|x| x.underrun).count();
    let reacquires = tr.blocks.last().map_or(0, |x| x.reacquires);
    let rebuffers = tr.blocks.iter().filter(|x| x.rebuffered).count();
    let delta_pp_ppm = (win
        .iter()
        .map(|x| x.delta)
        .fold(f64::NEG_INFINITY, f64::max)
        - win.iter().map(|x| x.delta).fold(f64::INFINITY, f64::min))
        * 1e6;
    let drift = cfg.drift_ppm * 1e-6;
    let fs = f64::from(FS_OUT);
    let chan =
        |ch: usize| -> Vec<f64> { pt.out[start..].iter().map(|f| f64::from(f[ch])).collect() };
    let l = chan(0);
    let f1 = f64::from(F_TH1) * (1.0 + drift);
    let thd1 = thd_n_db_notch(&l, fs, f1, 20.0, 20_000.0, 2.0);
    let ci1 = close_in_dbc(&l, fs, f1, 2.0);
    let r = chan(1);
    let f2 = f64::from(F_TH2) * (1.0 + drift);
    let thd2 = thd_n_db_notch(&r, fs, f2, 20.0, 20_000.0, 2.0);
    let ci2 = close_in_dbc(&r, fs, f2, 2.0);
    let c = vec![
        Check::le("TH-1 THD+N (dB)", thd1, -100.0),
        Check::le("TH-1 close-in (dBc)", ci1, -80.0),
        // Loop-driven TH-2 limit (SPEC §5.11): −85 dB; the ASRC-only TH-2
        // (fixed ρ) stays at −90 dB in `tests/asrc.rs`.
        Check::le("TH-2 THD+N loop-driven (dB)", thd2, -85.0),
        Check::le("TH-2 close-in (dBc)", ci2, -54.0),
        Check::ge("window after lock (s)", after_lock_s, 5.0),
        Check::eq("limiter GR in window (dB)", f64::from(gr_window), 0.0),
        Check::eq("underruns in window", win_underruns as f64, 0.0),
        Check::eq("reacquires", reacquires as f64, 0.0),
        Check::eq(
            "post-lock target changes",
            scenarios::post_lock_target_changes(tr) as f64,
            0.0,
        ),
        Check::eq("rebuffers", rebuffers as f64, 0.0),
        Check::eq("render_faults", pt.render_faults as f64, 0.0),
        level_step(pt),
        Check::yes("harness: timing and rho = clock_sim", rho_equal),
    ];
    let (s, _) = scenarios::stats(tr, &scenarios::classify(tr, None), None);
    ToneResult {
        run: scenarios::result(cfg, format!("{} tones", d.name()), s, c),
        thd1,
        ci1,
        thd2,
        ci2,
        after_lock_s,
        gr_window,
        rho_equal,
        delta_pp_ppm,
        level_step: pt.level_step_max,
    }
}

// ------------------------------------------------------------ isolation

/// The ASRC alone, driven with a tone run's own block `ρ` sequence from
/// 200 blocks before the analysis window (history warm), times the strip
/// gain, and the same with a fixed `ρ = ρ_nom·(1 + d)`. The first output
/// must equal the pipeline's window bit for bit: then everything between
/// the wire and the ASRC (codec, ingest, PLC, strip, bus, limiter) adds
/// nothing, and the THD+N is the ASRC's under the loop's `ρ`.
pub struct Isolation {
    pub bit_identical: bool,
    pub max_diff: f32,
    pub driven: [f64; 4],
    pub fixed: [f64; 4],
}

pub fn tone_isolation(pc: &PipeConfig, pt: &PipeTrace) -> Isolation {
    use lanmixer_dsp::asrc::{Asrc, AsrcKernel};
    use lanmixer_dsp::channel::db_to_lin;
    let fs_in = pc.sim.fs_in;
    let b = pc.sim.render as usize;
    let k = AsrcKernel::new(fs_in, FS_OUT).expect("kernel");
    let start = pt.out.len() - N_FFT;
    let ws = start / b;
    let pre = 200usize;
    let i0 = ws - pre;
    let g = db_to_lin(pc.strip_gain_db);
    let run = |rho_of: &dyn Fn(usize) -> f64| -> Vec<[f32; 2]> {
        let mut a = Asrc::new(b);
        a.reset(&k, pt.reps[i0].r, pt.reps[i0].phi);
        let mut y = Vec::with_capacity((pt.reps.len() - i0) * b);
        let mut out = vec![[0.0f32; 2]; b];
        let mut input = Vec::new();
        for i in i0..pt.reps.len() {
            let rho = rho_of(i);
            let need = a.input_needed(b, rho);
            let first = a.next_input();
            input.clear();
            input.extend((0..need as u64).map(|m| pc.signal.frame(first + m - pt.w0, fs_in)));
            a.process(&k, rho, &input, None, &mut out).expect("asrc");
            y.extend(out.iter().map(|f| [f[0] * g, f[1] * g]));
        }
        y
    };
    let measure = |v: &[[f32; 2]]| -> [f64; 4] {
        let drift = pc.sim.drift_ppm * 1e-6;
        let fs = f64::from(FS_OUT);
        let ch = |c: usize| -> Vec<f64> {
            v[v.len() - N_FFT..]
                .iter()
                .map(|f| f64::from(f[c]))
                .collect()
        };
        let (l, r) = (ch(0), ch(1));
        let f1 = f64::from(F_TH1) * (1.0 + drift);
        let f2 = f64::from(F_TH2) * (1.0 + drift);
        [
            thd_n_db_notch(&l, fs, f1, 20.0, 20_000.0, 2.0),
            close_in_dbc(&l, fs, f1, 2.0),
            thd_n_db_notch(&r, fs, f2, 20.0, 20_000.0, 2.0),
            close_in_dbc(&r, fs, f2, 2.0),
        ]
    };
    let driven = run(&|i| pt.reps[i].rho);
    let max_diff = driven[pre * b..]
        .iter()
        .zip(&pt.out[ws * b..])
        .map(|(a, o)| (a[0] - o[0]).abs().max((a[1] - o[1]).abs()))
        .fold(0.0f32, f32::max);
    let bit_identical = driven[pre * b..]
        .iter()
        .zip(&pt.out[ws * b..])
        .all(|(a, o)| a[0].to_bits() == o[0].to_bits() && a[1].to_bits() == o[1].to_bits());
    let nom = f64::from(fs_in) / f64::from(FS_OUT) * (1.0 + pc.sim.drift_ppm * 1e-6);
    let fixed = run(&|_| nom);
    Isolation {
        bit_identical,
        max_diff,
        driven: measure(&driven),
        fixed: measure(&fixed),
    }
}

// ------------------------------------------------------------ c11f29 no gap

/// The c11f29 "no output gap" run: the "A trace" holds at +21 ppm through
/// the real pipeline with a 997 Hz tone on both channels.
pub fn no_gap_cell(seed: u64) -> PipeConfig {
    PipeConfig {
        sim: crate::holds::hold_config(crate::holds::HoldRun::ATrace, 21.0, seed),
        impair: Impair::None,
        drop: None,
        signal: Signal::Tones {
            l_hz: F_TH1,
            r_hz: F_TH1,
            amp: tone_amp(),
        },
        strip_gain_db: TONE_STRIP_DB,
        record: false,
    }
}

/// Story efd07a: the "consecutive holds" run (case 1 episode at 90, 150
/// and 210 s) at +21 ppm through the real pipeline with a 997 Hz tone.
pub fn consecutive_no_gap_cell(seed: u64) -> PipeConfig {
    PipeConfig {
        sim: crate::holds::hold_config(crate::holds::HoldRun::Consecutive, 21.0, seed),
        ..no_gap_cell(seed)
    }
}

/// From t = 95 s (after the first episode) no frame below full
/// concealment level and no zero run of 1 ms or more; `render_faults ==
/// 0`; TH-14 over the whole run.
pub fn check_consecutive_no_gap(pt: &PipeTrace) -> RunResult {
    let settled = (crate::holds::EPISODE_SETTLED_S * 1e9) as u64;
    let ms = |frames: u64| frames as f64 / f64::from(FS_OUT) * 1000.0;
    let late_gaps: Vec<&(u64, u64)> = pt.gaps.iter().filter(|g| g.0 >= settled).collect();
    let late_zero: Vec<&(u64, u64)> = pt.zero_runs.iter().filter(|z| z.0 >= settled).collect();
    let mut c = vec![
        Check::eq("gaps from 95 s", late_gaps.len() as f64, 0.0),
        Check::eq("zero runs >= 1 ms from 95 s", late_zero.len() as f64, 0.0),
        Check::eq("render_faults", pt.render_faults as f64, 0.0),
        level_step(pt),
        Check::eq("reacquires", pt.reacquires as f64, 0.0),
        Check::yes("finite output", pt.out_finite),
    ];
    c.push(Check::le("TH-13 |out|", pt.out_peak, harness::ceiling()).no_margin());
    let mut r = scenarios::result(
        &pt.tr.cfg,
        pt.tr.cfg.name.clone(),
        scenarios::Stats::default(),
        c,
    );
    let fmt = |v: &[&(u64, u64)]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.iter()
                .map(|g| format!("{:.3}s {:.2}ms", g.0 as f64 / 1e9, ms(g.1)))
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    r.info = vec![
        ("gaps", fmt(&pt.gaps.iter().collect::<Vec<_>>())),
        (
            "zero runs >= 1 ms",
            fmt(&pt.zero_runs.iter().collect::<Vec<_>>()),
        ),
        (
            "underrun/rebuffers",
            format!("{}/{}", pt.underrun, pt.rebuffers),
        ),
        ("render_faults", pt.render_faults.to_string()),
        ("max level step", pt.level_step_max.to_string()),
    ];
    r
}

/// From t = 35 s no frame below full concealment level and no zero run of
/// 1 ms or more; before, at most one gap, shorter than 100 ms
/// (*provisional*); `render_faults == 0`; TH-14 over the whole run.
pub fn check_no_gap(pt: &PipeTrace) -> RunResult {
    let settled = (crate::holds::SETTLED_S * 1e9) as u64;
    let ms = |frames: u64| frames as f64 / f64::from(FS_OUT) * 1000.0;
    let late_gaps: Vec<&(u64, u64)> = pt.gaps.iter().filter(|g| g.0 >= settled).collect();
    let early_gaps: Vec<&(u64, u64)> = pt.gaps.iter().filter(|g| g.0 < settled).collect();
    let late_zero: Vec<&(u64, u64)> = pt.zero_runs.iter().filter(|z| z.0 >= settled).collect();
    let longest_early = early_gaps.iter().map(|g| ms(g.1)).fold(0.0, f64::max);
    let mut c = vec![
        Check::eq("gaps from 35 s", late_gaps.len() as f64, 0.0),
        Check::eq("zero runs >= 1 ms from 35 s", late_zero.len() as f64, 0.0),
        Check::le("gaps before 35 s", early_gaps.len() as f64, 1.0).no_margin(),
        Check::le("gap before 35 s (ms)", longest_early, 100.0).prov(),
        Check::eq("render_faults", pt.render_faults as f64, 0.0),
        level_step(pt),
        Check::eq("reacquires", pt.reacquires as f64, 0.0),
        Check::yes("finite output", pt.out_finite),
    ];
    c.push(Check::le("TH-13 |out|", pt.out_peak, harness::ceiling()).no_margin());
    let mut r = scenarios::result(
        &pt.tr.cfg,
        pt.tr.cfg.name.clone(),
        scenarios::Stats::default(),
        c,
    );
    let fmt = |v: &[&(u64, u64)]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.iter()
                .map(|g| format!("{:.3}s {:.2}ms", g.0 as f64 / 1e9, ms(g.1)))
                .collect::<Vec<_>>()
                .join(" ")
        }
    };
    r.info = vec![
        ("gaps before 35 s", fmt(&early_gaps)),
        ("gaps from 35 s", fmt(&late_gaps)),
        (
            "zero runs >= 1 ms",
            fmt(&pt.zero_runs.iter().collect::<Vec<_>>()),
        ),
        (
            "underrun/rebuffers",
            format!("{}/{}", pt.underrun, pt.rebuffers),
        ),
        ("render_faults", pt.render_faults.to_string()),
        ("max level step", pt.level_step_max.to_string()),
    ];
    r
}
