//! Clock-recovery experiments: design table, TH-5 loop identification,
//! scenario matrix (TH-6..TH-12), jitter sensitivity, loss (TH-15).

use std::f64::consts::PI;

use crate::analyzer::sine_fit;
use crate::clock::{ClockLoop, DllParams, Mode, PiParams, kappa, omega_for};
use crate::report::{Table, f, pass};
use crate::sim::{self, LoopCfg, Metrics, RING_CAPACITY, Scenario, TargetPolicy, w_low_frames};

pub const BASE_SEED: u64 = 0x5344_4B34_2026_1201;
/// Baseline timestamp jitter for the matrix (p99, ms): arrival includes
/// capture callback, sender, network and receive-thread wake; render
/// assumes device-clock timestamps (see OI-3 in the note).
pub const JIT_ARR_MS: f64 = 1.0;
pub const JIT_REN_MS: f64 = 0.1;
pub const H: usize = 32;

/// Development override (unset for the committed tables).
fn env_or(key: &str, d: f64) -> f64 {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

pub fn default_cfg() -> LoopCfg {
    let dll = DllParams {
        f3db: env_or("S4_DLL", 0.05),
        zeta: 0.7,
        burst_eps_s: 0.0005,
        least_squares_start: true,
        ls_max_s: env_or("S4_LSMAX", 1e9),
        min_window_s: env_or("S4_MW", 0.1),
        min_window_bursts: env_or("S4_MWB", 16.0),
    };
    LoopCfg {
        arr_dll: dll,
        ren_dll: DllParams {
            burst_eps_s: 0.0,
            min_window_s: env_or("S4_RMW", 0.1),
            min_window_bursts: env_or("S4_RMWB", 16.0),
            ..dll
        },
        pi: PiParams {
            acq_f3db: 1.0,
            trk_f3db: env_or("S4_FT", 0.065),
            zeta: 0.8,
            zeta_trk: env_or("S4_ZT", 1.2),
            clamp_acq: 2000e-6,
            clamp_trk: 500e-6,
            slew_acq: 20_000e-6,
            slew_trk: 8e-6,
            lock_min_s: env_or("S4_LMIN", 0.5),
            lock_err_ms: env_or("S4_LERR", 0.01),
            lock_hold_s: env_or("S4_HOLD", 0.5),
            lock_sigma: env_or("S4_LSIG", 2.5) * 1e-6,
            seed_from_dll: true,
            rate_ff: env_or("S4_FF", 0.0) > 0.0,
            blend_s: env_or("S4_BLEND", 0.0),
            err_lp_s: env_or("S4_ELP", 1.0),
            acq_err_lp_s: env_or("S4_AELP", 0.0),
            bumpless: env_or("S4_BUMP", 0.0) > 0.0,
        },
        target: match env_or("S4_TP", 2.0) as i32 {
            0 => TargetPolicy::Immediate,
            1 => TargetPolicy::Slewed,
            _ => TargetPolicy::Hysteresis,
        },
        target_rate_ms_s: 0.002,
        align_on_prime: true,
        reprime_tracking: true,
        dll_shift_on_reset: true,
        relock_ms: 2.0,
        hyst_head_ms: env_or("S4_HEAD", 1.0),
        hyst_fall_s: env_or("S4_FALL", 20.0),
        hyst_k: env_or("S4_HK", 1.5),
        rebuffer_ms: env_or("S4_REBUF", 2.0),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn scenario(
    fs_in: u32,
    c: usize,
    b: usize,
    drift: f64,
    ramp: f64,
    ja: f64,
    jr: f64,
    loss: Option<(f64, f64)>,
    cfg: LoopCfg,
) -> Scenario {
    let name = format!(
        "{fs_in}->48000 C{c} B{b} d{drift} r{ramp} ja{ja} jr{jr} loss{:?}",
        loss
    );
    Scenario {
        name,
        fs_in,
        fs_out: 48_000,
        capture: c,
        render: b,
        drift_ppm: drift,
        ramp_ppm_s: ramp,
        jit_arr_p99_ms: ja,
        jit_ren_p99_ms: jr,
        duration_s: 60.0,
        loss,
        capture_step: None,
        h: H,
        seed: BASE_SEED,
        cfg,
        record: false,
    }
}

// ------------------------------------------------------------ design

pub fn design_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_design",
        "Clock-loop parameters and derived gains",
        &["Item", "Value", "Derivation"],
    );
    let p = &cfg.pi;
    let wa = omega_for(p.acq_f3db, p.zeta);
    let wt = omega_for(p.trk_f3db, p.zeta_trk);
    let k = kappa(p.zeta);
    let kt = kappa(p.zeta_trk);
    let row = |t: &mut Table, a: &str, b: String, c: &str| t.row(vec![a.into(), b, c.into()]);
    row(
        &mut t,
        "PI design damping acq / trk",
        format!("{} / {}", f(p.zeta, 2), f(p.zeta_trk, 2)),
        "trk set above target: the error low-pass lowers it",
    );
    row(
        &mut t,
        "kappa(zeta) = f3dB / fn, acq / trk",
        format!("{} / {}", f(k, 4), f(kt, 4)),
        "sqrt(1+2z^2+sqrt((1+2z^2)^2+1))",
    );
    row(
        &mut t,
        "Acquisition f3dB / fn / wn",
        format!(
            "{} Hz / {} Hz / {} rad/s",
            f(p.acq_f3db, 3),
            f(p.acq_f3db / k, 4),
            f(wa, 4)
        ),
        "",
    );
    row(
        &mut t,
        "Acquisition Kp",
        format!("{} ppm per ms", f(2.0 * p.zeta * wa / 1000.0 * 1e6, 1)),
        "2 zeta wn / 1000",
    );
    row(
        &mut t,
        "Acquisition Ki",
        format!("{} ppm per ms.s", f(wa * wa / 1000.0 * 1e6, 1)),
        "wn^2 / 1000",
    );
    row(
        &mut t,
        "Tracking f3dB / fn / wn",
        format!(
            "{} Hz / {} Hz / {} rad/s",
            f(p.trk_f3db, 3),
            f(p.trk_f3db / kt, 4),
            f(wt, 4)
        ),
        "",
    );
    row(
        &mut t,
        "Tracking Kp",
        format!("{} ppm per ms", f(2.0 * p.zeta_trk * wt / 1000.0 * 1e6, 2)),
        "2 zeta wn / 1000",
    );
    row(
        &mut t,
        "Tracking Ki",
        format!("{} ppm per ms.s", f(wt * wt / 1000.0 * 1e6, 3)),
        "wn^2 / 1000",
    );
    row(
        &mut t,
        "Clamp acq / trk",
        format!(
            "{} / {} ppm",
            f(p.clamp_acq * 1e6, 0),
            f(p.clamp_trk * 1e6, 0)
        ),
        "SPEC 5.6.3",
    );
    row(
        &mut t,
        "Tracking error low-pass",
        format!("{} s (starts from 0 at lock)", f(p.err_lp_s, 2)),
        "keeps DLL noise out of Kp",
    );
    row(
        &mut t,
        "Slew acq / trk",
        format!(
            "{} / {} ppm/s",
            f(p.slew_acq * 1e6, 0),
            f(p.slew_trk * 1e6, 0)
        ),
        "trk <= 10 (TH-8)",
    );
    row(
        &mut t,
        "Lock criterion",
        format!(
            ">= {} s in acq; |e| (0.5 s avg) <= {} ms; DLL rate s.e. <= {} ppm; held {} s",
            f(p.lock_min_s, 1),
            f(p.lock_err_ms, 3),
            f(p.lock_sigma * 1e6, 1),
            f(p.lock_hold_s, 1)
        ),
        "",
    );
    row(
        &mut t,
        "Lock switch",
        "delta := I := d_hat (DLL rate ratio), tracking gains and limits at once, error low-pass restarts from 0".into(),
        "no blend; lock = switch",
    );
    row(
        &mut t,
        "target_ms (proposed 5.6.4)",
        format!(
            "requirement + head, head = max({} ms, {} x (observed_burst - capture period)); rise at once; fall to requirement + head after the requirement is > 2 heads below for {} s; free before first lock; any change after leaving acquisition re-acquires",
            f(cfg.hyst_head_ms, 1),
            f(cfg.hyst_k, 1),
            f(cfg.hyst_fall_s, 0)
        ),
        "",
    );
    let d = &cfg.arr_dll;
    let wd = omega_for(d.f3db, d.zeta);
    row(
        &mut t,
        "DLL f3dB / zeta",
        format!("{} Hz / {}", f(d.f3db, 3), f(d.zeta, 2)),
        "both DLLs",
    );
    row(
        &mut t,
        "DLL K1 / K2",
        format!("{} 1/s / {} 1/s^2", f(2.0 * d.zeta * wd, 5), f(wd * wd, 6)),
        "per unit time, times dt",
    );
    row(
        &mut t,
        "DLL start-up",
        format!(
            "least-squares gains k1=2(2n-1)/(n(n+1)), k2=6/(n(n+1)Tavg) while above K1 dt (ends at age about 4/K1 = {} s{})",
            f(4.0 / (2.0 * d.zeta * wd), 1),
            if d.ls_max_s < 1e8 {
                format!(", capped at {} s", f(d.ls_max_s, 0))
            } else {
                String::new()
            }
        ),
        "ramp lag bounded by a T/2",
    );
    row(
        &mut t,
        "Min-delay prefilter",
        format!(
            "arrival and render: per window of min({} bursts, {} s), only the point with the largest w - r t (earliest) updates the DLL",
            f(d.min_window_bursts, 0),
            f(d.min_window_s, 2)
        ),
        "assumes one-sided delay",
    );
    row(
        &mut t,
        "Arrival burst merge",
        format!("{} ms", f(d.burst_eps_s * 1000.0, 2)),
        "tracks W after each burst",
    );
    t
}

/// Discrete closed loop of the PI on the block-sampled plant
/// F[j+1] = F[j] - 1000 T delta[j] (target -> fill), evaluated numerically.
fn discrete_loop(kp: f64, ki: f64, tb: f64) -> (f64, f64, f64) {
    // Characteristic: z^2 + (-2 + 1000 T Kp + 1000 Ki T^2) z + (1 - 1000 T Kp)
    let a1 = -2.0 + 1000.0 * tb * kp + 1000.0 * ki * tb * tb;
    let a0 = 1.0 - 1000.0 * tb * kp;
    let disc = a1 * a1 - 4.0 * a0;
    let (re, im) = if disc < 0.0 {
        (-a1 / 2.0, (-disc).sqrt() / 2.0)
    } else {
        (-a1 / 2.0 + disc.sqrt() / 2.0, 0.0)
    };
    let mag = re.hypot(im);
    let ang = im.atan2(re);
    let s_re = mag.ln() / tb;
    let s_im = ang / tb;
    let wn = s_re.hypot(s_im);
    let zeta = -s_re / wn;
    // -3 dB of H(z) = L/(1+L), L = C(z) P(z).
    let h = |fr: f64| -> f64 {
        let w = 2.0 * PI * fr * tb;
        let z = (w.cos(), w.sin());
        let zm1 = (z.0 - 1.0, z.1);
        // C = Kp + Ki T z/(z-1); P = 1000 T / (z-1)  => L = 1000T (Kp (z-1) + Ki T z) / (z-1)^2
        let num = (
            1000.0 * tb * (kp * zm1.0 + ki * tb * z.0),
            1000.0 * tb * (kp * zm1.1 + ki * tb * z.1),
        );
        let den = (zm1.0 * zm1.0 - zm1.1 * zm1.1, 2.0 * zm1.0 * zm1.1);
        let one_plus = (den.0 + num.0, den.1 + num.1);
        num.0.hypot(num.1) / one_plus.0.hypot(one_plus.1)
    };
    let mut lo: f64 = 1e-4;
    let mut hi: f64 = 0.5 / tb;
    for _ in 0..200 {
        let mid = (lo * hi).sqrt();
        if h(mid) > std::f64::consts::FRAC_1_SQRT_2 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo, wn / (2.0 * PI), zeta)
}

/// Measure the closed-loop target -> fill response of the actual ClockLoop
/// code (no clamp, no slew, mode held) with sinusoidal target modulation.
fn measured_f3db(cfg: &LoopCfg, mode: Mode, tb: f64) -> (f64, f64) {
    let mut prm = cfg.pi;
    prm.clamp_acq = 1.0;
    prm.clamp_trk = 1.0;
    prm.slew_acq = 1e9;
    prm.slew_trk = 1e9;
    prm.lock_min_s = 1e9;
    let gain_at = |fr: f64| -> f64 {
        let mut lp = ClockLoop::new(prm);
        lp.start(0.0, mode);
        let mut fill = 0.0f64;
        let amp = 0.01;
        let settle = (10.0 / fr).max(20.0);
        let n_settle = (settle / tb) as usize;
        let n_meas = ((20.0 / fr).max(40.0) / tb) as usize;
        let mut ys = Vec::with_capacity(n_meas);
        for j in 0..n_settle + n_meas {
            let t = j as f64 * tb;
            let target = amp * (2.0 * PI * fr * t).sin();
            let delta = lp.update(fill - target, tb, (0.0, f64::INFINITY));
            fill -= 1000.0 * tb * delta;
            if j >= n_settle {
                ys.push(fill);
            }
        }
        let w = 2.0 * PI * fr * tb;
        let (a, _) = sine_fit(&ys, w);
        a / amp
    };
    let mut lo: f64 = 1e-3;
    let mut hi: f64 = 20.0;
    for _ in 0..30 {
        let mid = (lo * hi).sqrt();
        if gain_at(mid) > std::f64::consts::FRAC_1_SQRT_2 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    // Step overshoot of the error response.
    let mut lp = ClockLoop::new(prm);
    lp.start(0.0, mode);
    let mut fill = 0.0f64;
    let mut peak: f64 = 0.0;
    let dur = if mode == Mode::Tracking { 200.0 } else { 20.0 };
    for _ in 0..(dur / tb) as usize {
        let delta = lp.update(fill - 1.0, tb, (0.0, f64::INFINITY));
        fill -= 1000.0 * tb * delta;
        peak = peak.max(fill);
    }
    (lo, (peak - 1.0) * 100.0)
}

/// Step overshoot (%) of the pure continuous PI loop with damping z.
fn pi_overshoot(z: f64) -> f64 {
    let (kp, ki) = (2.0 * z, 1.0);
    let dt = 1e-3;
    let (mut x, mut i, mut peak): (f64, f64, f64) = (0.0, 0.0, 0.0);
    for _ in 0..40_000 {
        let e = x - 1.0;
        i += ki * e * dt;
        x -= (kp * e + i) * dt;
        peak = peak.max(x);
    }
    (peak - 1.0) * 100.0
}

/// Damping of the pure PI loop with the given overshoot (bisection).
fn zeta_from_overshoot(ov: f64) -> f64 {
    let (mut lo, mut hi) = (0.05f64, 3.0f64);
    for _ in 0..50 {
        let mid = 0.5 * (lo + hi);
        if pi_overshoot(mid) > ov {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

pub fn th5_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_th5",
        "TH-5: loop bandwidth and damping (continuous design, discrete-time analysis, measured on the ClockLoop code)",
        &[
            "Mode",
            "Block (frames @48k)",
            "Design f3dB (Hz)",
            "Discrete f3dB (Hz)",
            "Discrete fn (Hz)",
            "Discrete zeta",
            "Measured f3dB (Hz)",
            "Step overshoot (%)",
            "Equivalent zeta (from overshoot)",
            "TH-5",
        ],
    );
    let p = &cfg.pi;
    for (mode, f3, label) in [
        (Mode::Acquisition, p.acq_f3db, "acquisition"),
        (Mode::Tracking, p.trk_f3db, "tracking"),
    ] {
        let z = if mode == Mode::Tracking {
            p.zeta_trk
        } else {
            p.zeta
        };
        let w = omega_for(f3, z);
        let kp = 2.0 * z * w / 1000.0;
        let ki = w * w / 1000.0;
        for b in [128usize, 480] {
            let tb = b as f64 / 48_000.0;
            let (f3d, fnd, zd) = discrete_loop(kp, ki, tb);
            let (fm, ov) = measured_f3db(cfg, mode, tb);
            let ok_bw = if mode == Mode::Acquisition {
                (0.7..=1.4).contains(&fm)
            } else {
                (0.05..=0.1).contains(&fm)
            };
            let ze = zeta_from_overshoot(ov);
            let ok = ok_bw && (0.7..=1.0).contains(&ze);
            t.row(vec![
                label.into(),
                b.to_string(),
                f(f3, 3),
                f(f3d, 4),
                f(fnd, 4),
                f(zd, 3),
                f(fm, 4),
                f(ov, 1),
                f(ze, 3),
                pass(ok),
            ]);
        }
    }
    t.note("TH-5 pass band used here: acquisition 0.7-1.4 Hz (\"about 1 Hz\"), tracking 0.05-0.1 Hz, zeta 0.7-1.0. The pass check uses the measured bandwidth and the equivalent zeta: the zeta of a pure PI loop (Kp s + Ki)/(s^2 + Kp s + Ki) with the same step overshoot, which includes the effect of the tracking error low-pass. Bandwidth is the closed-loop -3 dB frequency of target -> fill (equivalently client phase -> read position).");
    t
}

// ------------------------------------------------------------ matrix

pub struct Row {
    pub sc: Scenario,
    pub m: Metrics,
}

pub fn th_pass(m: &Metrics) -> [bool; 7] {
    [
        m.lock_after_s.is_some_and(|l| l <= 10.0),
        m.lock_after_s.is_some() && m.max_trim_err_ppm <= 5.0,
        m.max_slew_ppm_s <= 10.0,
        m.max_abs_trim_acq_ppm <= 2000.0 + 1e-6 && m.max_abs_trim_trk_ppm <= 500.0 + 1e-6,
        m.lock_after_s.is_some() && m.max_fill_err_ms <= 0.5,
        m.min_raw_minus_block >= 0.0 && m.max_ring < RING_CAPACITY,
        m.underruns_after_warmup == 0 && m.overruns == 0,
    ]
}

fn opt(x: Option<f64>, p: usize) -> String {
    x.map_or("none".into(), |v| f(v, p))
}

fn pair(fs: u32) -> &'static str {
    if fs == 48_000 { "48->48" } else { "44.1->48" }
}

fn drift_label(sc: &Scenario) -> String {
    if sc.ramp_ppm_s != 0.0 {
        format!("{}+{}/s", sc.drift_ppm, sc.ramp_ppm_s)
    } else {
        format!("{}", sc.drift_ppm)
    }
}

fn fails(m: &Metrics) -> String {
    let names = ["6", "7", "8", "9", "10", "11", "12"];
    let v: Vec<&str> = names
        .iter()
        .zip(th_pass(m).iter())
        .filter(|(_, ok)| !**ok)
        .map(|(n, _)| *n)
        .collect();
    if v.is_empty() {
        "-".into()
    } else {
        format!("**TH-{}**", v.join(","))
    }
}

/// The design submitted to the first Gate 2 (for comparison only): mean
/// DLL at 0.02 Hz with uncapped least squares, 3 s blend with bumpless
/// gain transfer, slewed effective target.
pub fn first_draft_cfg() -> LoopCfg {
    let mut c = default_cfg();
    for d in [&mut c.arr_dll, &mut c.ren_dll] {
        d.f3db = 0.02;
        d.ls_max_s = 1e9;
        d.min_window_s = 0.0;
        d.min_window_bursts = 0.0;
    }
    c.pi.lock_min_s = 1.0;
    c.pi.lock_err_ms = 0.05;
    c.pi.blend_s = 3.0;
    c.pi.bumpless = true;
    c.target = TargetPolicy::Slewed;
    c
}

const DRIFTS: [(f64, f64); 6] = [
    (0.0, 0.0),
    (100.0, 0.0),
    (-100.0, 0.0),
    (300.0, 0.0),
    (-300.0, 0.0),
    (-30.0, 1.0),
];

pub fn matrix_rows(cfg: &LoopCfg, ja: f64, jr: f64) -> Vec<Row> {
    let mut rows = Vec::new();
    for fs_in in [48_000u32, 44_100] {
        for b in [128usize, 480] {
            for c in [48usize, 128, 480, 1024] {
                for (d, r) in DRIFTS {
                    let sc = scenario(fs_in, c, b, d, r, ja, jr, None, *cfg);
                    let m = sim::run(&sc);
                    rows.push(Row { sc, m });
                }
            }
        }
    }
    rows
}

pub fn matrix_table(rows: &[Row], ja: f64, jr: f64, name: &str) -> Table {
    let mut t = Table::new(
        name,
        &format!(
            "Scenario matrix, 60 s each, arrival jitter {ja} ms p99, render jitter {jr} ms p99 (TH-6..TH-12)"
        ),
        &[
            "Pair",
            "C",
            "B",
            "Drift (ppm)",
            "TH-6 lock (s)",
            "TH-7 max |delta-d| (ppm)",
            "rms (ppm)",
            "TH-8 max slew (ppm/s)",
            "TH-9 max |delta| acq/trk (ppm)",
            "TH-10 max |fill-target_ms| (ms)",
            "TH-11 min raw - block (frames)",
            "TH-12 underruns/overruns",
            "Acq rms |delta-d| (ppm) / at clamp",
            "Re-locks",
            "target_ms mean (ms)",
            "Fails",
        ],
    );
    for r in rows {
        let m = &r.m;
        t.row(vec![
            pair(r.sc.fs_in).into(),
            r.sc.capture.to_string(),
            r.sc.render.to_string(),
            drift_label(&r.sc),
            opt(m.lock_after_s, 1),
            f(m.max_trim_err_ppm, 1),
            f(m.rms_trim_err_ppm, 1),
            f(m.max_slew_ppm_s, 1),
            format!(
                "{}/{}",
                f(m.max_abs_trim_acq_ppm, 0),
                f(m.max_abs_trim_trk_ppm, 0)
            ),
            f(m.max_fill_err_ms, 3),
            f(m.min_raw_minus_block, 0),
            format!("{}/{}", m.underruns_after_warmup, m.overruns),
            format!(
                "{} / {:.0} %",
                f(m.acq_rms_ppm, 0),
                m.acq_clamp_frac * 100.0
            ),
            m.relocks.to_string(),
            f(m.target_ms_mean, 2),
            fails(m),
        ]);
    }
    t
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    if v.is_empty() {
        f64::NAN
    } else {
        v[v.len() / 2]
    }
}

/// One summary column per (label, rows) set.
pub fn summary_table(sets: &[(&str, &[Row])], name: &str, title: &str) -> Table {
    let mut headers = vec!["Threshold / statistic".to_string()];
    headers.extend(sets.iter().map(|(l, _)| l.to_string()));
    let hdr: Vec<&str> = headers.iter().map(String::as_str).collect();
    let mut t = Table::new(name, title, &hdr);
    let cnt = |rows: &[Row], i: usize| {
        format!(
            "{}/{}",
            rows.iter().filter(|r| th_pass(&r.m)[i]).count(),
            rows.len()
        )
    };
    let maxf = |rows: &[Row], g: &dyn Fn(&Row) -> Option<f64>| {
        rows.iter().filter_map(g).fold(f64::NEG_INFINITY, f64::max)
    };
    type StatFn<'a> = Box<dyn Fn(&[Row]) -> String + 'a>;
    let lines: Vec<(&str, StatFn)> = vec![
        ("TH-6 lock <= 10 s", Box::new(move |r: &[Row]| cnt(r, 0))),
        (
            "  worst / median lock (s)",
            Box::new(move |r: &[Row]| {
                format!(
                    "{} / {}",
                    f(maxf(r, &|x| Some(x.m.lock_after_s.unwrap_or(99.0))), 1),
                    f(
                        median(r.iter().map(|x| x.m.lock_after_s.unwrap_or(99.0)).collect()),
                        1
                    )
                )
            }),
        ),
        (
            "TH-7 |delta-d| <= 5 ppm",
            Box::new(move |r: &[Row]| cnt(r, 1)),
        ),
        (
            "  constant drift only",
            Box::new(|r: &[Row]| {
                let c: Vec<&Row> = r.iter().filter(|x| x.sc.ramp_ppm_s == 0.0).collect();
                format!(
                    "{}/{} (worst {} ppm)",
                    c.iter().filter(|x| th_pass(&x.m)[1]).count(),
                    c.len(),
                    f(
                        c.iter().map(|x| x.m.max_trim_err_ppm).fold(0.0, f64::max),
                        1
                    )
                )
            }),
        ),
        (
            "  1 ppm/s ramp only: worst peak / rms (ppm)",
            Box::new(|r: &[Row]| {
                let c: Vec<&Row> = r.iter().filter(|x| x.sc.ramp_ppm_s != 0.0).collect();
                format!(
                    "{} / {}",
                    f(
                        c.iter().map(|x| x.m.max_trim_err_ppm).fold(0.0, f64::max),
                        1
                    ),
                    f(
                        c.iter().map(|x| x.m.rms_trim_err_ppm).fold(0.0, f64::max),
                        1
                    )
                )
            }),
        ),
        ("TH-8 slew", Box::new(move |r: &[Row]| cnt(r, 2))),
        ("TH-9 clamp", Box::new(move |r: &[Row]| cnt(r, 3))),
        (
            "TH-10 |fill - target_ms| <= 0.5 ms",
            Box::new(move |r: &[Row]| {
                format!(
                    "{} (worst {} ms)",
                    cnt(r, 4),
                    f(maxf(r, &|x| Some(x.m.max_fill_err_ms)), 3)
                )
            }),
        ),
        ("TH-11 raw fill", Box::new(move |r: &[Row]| cnt(r, 5))),
        ("TH-12 no underruns", Box::new(move |r: &[Row]| cnt(r, 6))),
        (
            "Acquisition rms |delta-d| worst / median (ppm)",
            Box::new(|r: &[Row]| {
                format!(
                    "{} / {}",
                    f(r.iter().map(|x| x.m.acq_rms_ppm).fold(0.0, f64::max), 0),
                    f(median(r.iter().map(|x| x.m.acq_rms_ppm).collect()), 0)
                )
            }),
        ),
        (
            "Acquisition blocks at clamp, worst / median",
            Box::new(|r: &[Row]| {
                format!(
                    "{:.0} % / {:.0} %",
                    r.iter().map(|x| x.m.acq_clamp_frac).fold(0.0, f64::max) * 100.0,
                    median(r.iter().map(|x| x.m.acq_clamp_frac).collect()) * 100.0
                )
            }),
        ),
        (
            "Re-locks after lock (total)",
            Box::new(|r: &[Row]| r.iter().map(|x| x.m.relocks).sum::<u32>().to_string()),
        ),
        (
            "target_ms above the as-written requirement, worst (ms)",
            Box::new(|r: &[Row]| {
                f(
                    r.iter()
                        .map(|x| x.m.max_fill_err_aswritten_ms)
                        .fold(0.0, f64::max),
                    2,
                )
            }),
        ),
    ];
    for (label, g) in &lines {
        let mut row = vec![label.to_string()];
        row.extend(sets.iter().map(|(_, rows)| g(rows)));
        t.row(row);
    }
    t
}

/// Ablation: each change against the first draft, over the full matrix.
pub fn ablation_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_ablation",
        "Estimator and lock ablation over the 96-scenario matrix (render jitter 0.1 ms p99)",
        &[
            "Configuration",
            "Arrival p99 (ms)",
            "TH-6 pass",
            "Worst lock (s)",
            "TH-7 pass",
            "TH-7 constant drift",
            "Worst const (ppm)",
            "Worst ramp peak / rms (ppm)",
            "Underruns",
        ],
    );
    let mut no_min = *cfg;
    for d in [&mut no_min.arr_dll, &mut no_min.ren_dll] {
        d.min_window_s = 0.0;
        d.min_window_bursts = 0.0;
    }
    let mut no_cap = *cfg;
    no_cap.arr_dll.ls_max_s = 10.0;
    no_cap.ren_dll.ls_max_s = 10.0;
    let mut blend = *cfg;
    blend.pi.blend_s = 3.0;
    let mut no_ren_min = *cfg;
    no_ren_min.ren_dll.min_window_s = 0.0;
    no_ren_min.ren_dll.min_window_bursts = 0.0;
    let configs: [(&str, LoopCfg); 6] = [
        ("first draft (Gate 2 round 1)", first_draft_cfg()),
        ("proposed", *cfg),
        ("proposed, no min-delay prefilter", no_min),
        ("proposed, min-delay on arrival only", no_ren_min),
        ("proposed, least squares capped at 10 s", no_cap),
        ("proposed, 3 s blend instead of switch", blend),
    ];
    for ja in [1.0, 0.6] {
        for (label, c) in &configs {
            let rows = matrix_rows(c, ja, JIT_REN_MS);
            let cst: Vec<&Row> = rows.iter().filter(|x| x.sc.ramp_ppm_s == 0.0).collect();
            let rmp: Vec<&Row> = rows.iter().filter(|x| x.sc.ramp_ppm_s != 0.0).collect();
            t.row(vec![
                (*label).into(),
                f(ja, 1),
                format!("{}/96", rows.iter().filter(|r| th_pass(&r.m)[0]).count()),
                f(
                    rows.iter()
                        .map(|r| r.m.lock_after_s.unwrap_or(99.0))
                        .fold(0.0, f64::max),
                    1,
                ),
                format!("{}/96", rows.iter().filter(|r| th_pass(&r.m)[1]).count()),
                format!(
                    "{}/{}",
                    cst.iter().filter(|r| th_pass(&r.m)[1]).count(),
                    cst.len()
                ),
                f(
                    cst.iter().map(|r| r.m.max_trim_err_ppm).fold(0.0, f64::max),
                    1,
                ),
                format!(
                    "{} / {}",
                    f(
                        rmp.iter().map(|r| r.m.max_trim_err_ppm).fold(0.0, f64::max),
                        1
                    ),
                    f(
                        rmp.iter().map(|r| r.m.rms_trim_err_ppm).fold(0.0, f64::max),
                        1
                    )
                ),
                rows.iter()
                    .map(|r| r.m.underruns_after_warmup)
                    .sum::<u32>()
                    .to_string(),
            ]);
        }
    }
    t
}

/// Separate ramp-tracking lag from jitter noise.
pub fn ramp_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_ramp",
        "Ramp lag against jitter noise: 48->48, C 480, B 480; -30 ppm + 1 ppm/s ramp vs constant +100 ppm",
        &[
            "Configuration",
            "Arrival / render p99 (ms)",
            "Ramp: lock (s)",
            "Ramp: peak / rms |delta-d| (ppm)",
            "Constant: lock (s)",
            "Constant: peak / rms (ppm)",
        ],
    );
    let mut cap5 = *cfg;
    cap5.arr_dll.ls_max_s = 5.0;
    cap5.ren_dll.ls_max_s = 5.0;
    let mut cap10 = *cfg;
    cap10.arr_dll.ls_max_s = 10.0;
    cap10.ren_dll.ls_max_s = 10.0;
    let mut slow = *cfg;
    slow.arr_dll.f3db = 0.02;
    slow.ren_dll.f3db = 0.02;
    let configs: [(&str, LoopCfg); 5] = [
        ("first draft", first_draft_cfg()),
        ("proposed with 0.02 Hz DLLs (LS phase about 46 s)", slow),
        (
            "proposed (0.05 Hz, LS ends at about 2/(zeta w) = 18.6 s)",
            *cfg,
        ),
        ("proposed, LS capped at 10 s", cap10),
        ("proposed, LS capped at 5 s", cap5),
    ];
    for (label, c) in &configs {
        for (ja, jr) in [(0.01, 0.01), (0.6, 0.1), (1.0, 0.1)] {
            let mr = sim::run(&scenario(48_000, 480, 480, -30.0, 1.0, ja, jr, None, *c));
            let mc = sim::run(&scenario(48_000, 480, 480, 100.0, 0.0, ja, jr, None, *c));
            t.row(vec![
                (*label).into(),
                format!("{ja} / {jr}"),
                opt(mr.lock_after_s, 1),
                format!(
                    "{} / {}",
                    f(mr.max_trim_err_ppm, 1),
                    f(mr.rms_trim_err_ppm, 1)
                ),
                opt(mc.lock_after_s, 1),
                format!(
                    "{} / {}",
                    f(mc.max_trim_err_ppm, 1),
                    f(mc.rms_trim_err_ppm, 1)
                ),
            ]);
        }
    }
    t
}

// ------------------------------------------------------------ jitter

pub fn jitter_rows(cfg: &LoopCfg) -> Vec<Row> {
    let mut rows = Vec::new();
    let bases = [
        (48_000u32, 480usize, 480usize, 100.0, 0.0),
        (48_000, 480, 480, -30.0, 1.0),
        (48_000, 336, 336, 100.0, 0.0),
        (44_100, 1024, 128, -100.0, 0.0),
    ];
    for (fs, c, b, d, r) in bases {
        for ja in [0.1, 0.6, 1.0, 3.0] {
            for jr in [0.1, 1.0, 3.0] {
                let sc = scenario(fs, c, b, d, r, ja, jr, None, *cfg);
                let m = sim::run(&sc);
                rows.push(Row { sc, m });
            }
        }
    }
    rows
}

pub fn jitter_table(rows: &[Row]) -> Table {
    let mut t = Table::new(
        "clock_jitter",
        "Timestamp-jitter sensitivity (p99 of a one-sided exponential delay), 60 s",
        &[
            "Pair / C / B / drift",
            "Arrival p99 (ms)",
            "Render p99 (ms)",
            "Lock (s)",
            "Max |delta-d| (ppm)",
            "rms (ppm)",
            "Max |fill-target_ms| (ms)",
            "target_ms mean (ms)",
            "Min avail - W_low (frames)",
            "Underruns",
            "Re-locks",
            "Fails (TH-6..12)",
        ],
    );
    for r in rows {
        let m = &r.m;
        t.row(vec![
            format!(
                "{} / {} / {} / {}",
                pair(r.sc.fs_in),
                r.sc.capture,
                r.sc.render,
                drift_label(&r.sc)
            ),
            f(r.sc.jit_arr_p99_ms, 1),
            f(r.sc.jit_ren_p99_ms, 1),
            opt(m.lock_after_s, 1),
            f(m.max_trim_err_ppm, 1),
            f(m.rms_trim_err_ppm, 1),
            f(m.max_fill_err_ms, 3),
            f(m.target_ms_mean, 2),
            f(m.min_avail_minus_wlow, 0),
            m.underruns_after_warmup.to_string(),
            m.relocks.to_string(),
            fails(m),
        ]);
    }
    t
}

/// The deployed configuration measured by S1 on A: 7 ms bursts (336
/// frames at 48 kHz) in and out.
pub fn deployed_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_deployed",
        "Deployed configuration (S1 on A): 48->48, C 336, B 336 (7 ms), 60 s",
        &[
            "Drift (ppm)",
            "Arrival / render p99 (ms)",
            "Lock (s)",
            "Max |delta-d| (ppm)",
            "rms (ppm)",
            "Max |fill-target_ms| (ms)",
            "target_ms mean (ms)",
            "Underruns",
            "Fails (TH-6..12)",
        ],
    );
    for (ja, jr) in [(0.6, 0.1), (0.6, 0.6), (1.0, 0.1)] {
        for (d, r) in DRIFTS {
            let sc = scenario(48_000, 336, 336, d, r, ja, jr, None, *cfg);
            let m = sim::run(&sc);
            t.row(vec![
                drift_label(&sc),
                format!("{ja} / {jr}"),
                opt(m.lock_after_s, 1),
                f(m.max_trim_err_ppm, 1),
                f(m.rms_trim_err_ppm, 1),
                f(m.max_fill_err_ms, 3),
                f(m.target_ms_mean, 2),
                m.underruns_after_warmup.to_string(),
                fails(&m),
            ]);
        }
    }
    t
}

pub fn render_tolerance_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_render_jitter",
        &format!(
            "OI-3: render-timestamp jitter tolerance (48->48 +100 ppm, C 480, arrival {JIT_ARR_MS} ms p99)"
        ),
        &[
            "B",
            "Render p99 (ms)",
            "Lock (s)",
            "Max |delta-d| (ppm)",
            "rms (ppm)",
            "Max |fill-target_ms| (ms)",
            "Underruns",
        ],
    );
    for b in [128usize, 480] {
        for jr in [0.03, 0.1, 0.3, 1.0, 2.0, 3.0, 5.0] {
            let sc = scenario(48_000, 480, b, 100.0, 0.0, JIT_ARR_MS, jr, None, *cfg);
            let m = sim::run(&sc);
            t.row(vec![
                b.to_string(),
                f(jr, 2),
                opt(m.lock_after_s, 1),
                f(m.max_trim_err_ppm, 1),
                f(m.rms_trim_err_ppm, 1),
                f(m.max_fill_err_ms, 3),
                m.underruns_after_warmup.to_string(),
            ]);
        }
    }
    t
}

// ------------------------------------------------------------ target

/// SPEC 5.6.4 as written, the first-draft slewed effective target, and the
/// proposed hysteresis target_ms.
pub fn target_policy_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_target_policy",
        "target_ms policy (baseline jitter, 60 s): as written in SPEC 5.6.4, first-draft slewed effective target, proposed hysteresis",
        &[
            "Pair / C / B / drift",
            "Policy",
            "Lock (s)",
            "Max |delta-d| (ppm)",
            "rms (ppm)",
            "Max |fill - target_ms| (ms)",
            "target_ms min..max (ms)",
            "Above as-written requirement, worst (ms)",
            "Re-locks",
        ],
    );
    let cases = [
        (48_000u32, 480usize, 480usize, 100.0, 0.0),
        (44_100, 1024, 128, -100.0, 0.0),
        (48_000, 128, 128, 300.0, 0.0),
        (48_000, 480, 480, -30.0, 1.0),
    ];
    for (fs, c, b, d, r) in cases {
        for (label, pol) in [
            ("as written", TargetPolicy::Immediate),
            ("slewed effective target (draft 1)", TargetPolicy::Slewed),
            ("hysteresis (proposed)", TargetPolicy::Hysteresis),
        ] {
            let v = LoopCfg {
                target: pol,
                ..*cfg
            };
            let sc = scenario(fs, c, b, d, r, JIT_ARR_MS, JIT_REN_MS, None, v);
            let m = sim::run(&sc);
            t.row(vec![
                format!("{} / {c} / {b} / {}", pair(fs), drift_label(&sc)),
                label.into(),
                opt(m.lock_after_s, 1),
                f(m.max_trim_err_ppm, 1),
                f(m.rms_trim_err_ppm, 1),
                f(m.max_fill_err_raw_target_ms, 3),
                format!("{}..{}", f(m.target_ms_min, 2), f(m.target_ms_max, 2)),
                f(m.max_fill_err_aswritten_ms, 2),
                m.relocks.to_string(),
            ]);
        }
    }
    t
}

/// Burst-size steps at t = 30 s (90 s runs).
pub fn burst_step_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_burst_step",
        "Capture-block (burst) steps at t = 30 s, 48->48 +100 ppm, B 480, baseline jitter, 90 s",
        &[
            "Step (frames)",
            "Policy",
            "target_ms before -> end (ms)",
            "First target change after step (s)",
            "Back in tracking after step (s)",
            "Underruns after step",
            "Re-locks / re-buffers",
            "Max |delta-d| in tracking (ppm)",
            "Max |fill-target_ms| in tracking (ms)",
        ],
    );
    for (c1, c2) in [(480usize, 1024usize), (1024, 480), (480, 528), (528, 480)] {
        for (label, pol) in [
            ("as written", TargetPolicy::Immediate),
            ("hysteresis (proposed)", TargetPolicy::Hysteresis),
        ] {
            let v = LoopCfg {
                target: pol,
                ..*cfg
            };
            let mut sc = scenario(48_000, c1, 480, 100.0, 0.0, JIT_ARR_MS, JIT_REN_MS, None, v);
            sc.name.push_str(&format!(" step{c2}"));
            sc.capture_step = Some((30.0, c2));
            sc.duration_s = 90.0;
            let m = sim::run(&sc);
            t.row(vec![
                format!("{c1} -> {c2} ({:+.2} ms)", (c2 as f64 - c1 as f64) / 48.0),
                label.into(),
                format!(
                    "{} -> {}",
                    f(m.step_target_before, 2),
                    f(m.step_target_after, 2)
                ),
                opt(m.step_change_after_s, 2),
                opt(m.step_relocked_after_s, 2),
                m.step_underruns.to_string(),
                format!("{} / {}", m.relocks, m.rebuffers),
                f(m.max_trim_err_ppm, 1),
                f(m.max_fill_err_ms, 3),
            ]);
        }
    }
    t.note("For the as-written policy target changes go straight into the PI (no re-lock); `Back in tracking` then stays `none`.");
    t
}

// ------------------------------------------------------------ loss

pub fn loss_table(cfg: &LoopCfg) -> Table {
    let mut t = Table::new(
        "clock_loss",
        "TH-15: network dropout at t = 30 s (48->48 +100 ppm, C 480, B 480, baseline jitter)",
        &[
            "Dropout",
            "Variant",
            "Stalls / re-primes",
            "Underruns (concealing entries)",
            "Fill within +-0.5 ms of target_ms after (s)",
            "Max |delta| after (ppm)",
            "Clamp reached",
            "TH-15",
        ],
    );
    let variants: [(&str, LoopCfg); 3] = [
        ("proposed (DLL shift, resume tracking, align)", *cfg),
        (
            "re-prime in acquisition",
            LoopCfg {
                reprime_tracking: false,
                ..*cfg
            },
        ),
        (
            "arrival DLL re-seeded instead of shifted",
            LoopCfg {
                dll_shift_on_reset: false,
                ..*cfg
            },
        ),
    ];
    for dur in [200.0, 20.0] {
        for (label, v) in &variants {
            let sc = scenario(
                48_000,
                480,
                480,
                100.0,
                0.0,
                JIT_ARR_MS,
                JIT_REN_MS,
                Some((30.0, dur)),
                *v,
            );
            let m = sim::run(&sc);
            let ok = m.recover_raw_s.is_some_and(|r| r <= 5.0) && !m.loss_clamp_hit;
            t.row(vec![
                format!("{dur} ms"),
                (*label).into(),
                format!("{} / {}", m.stalls, m.reprimes),
                m.underruns_total.to_string(),
                opt(m.recover_raw_s, 2),
                f(m.loss_max_trim_ppm, 1),
                if m.loss_clamp_hit {
                    "yes".into()
                } else {
                    "no".into()
                },
                pass(ok),
            ]);
        }
    }
    t
}

/// The rho sequence of a locked 90 s run (B = 480) for the loop-driven TH-1.
pub fn locked_rhos(fs_in: u32, drift: f64, cfg: &LoopCfg) -> (Vec<f64>, Option<f64>) {
    let mut sc = scenario(
        fs_in, 480, 480, drift, 0.0, JIT_ARR_MS, JIT_REN_MS, None, *cfg,
    );
    sc.duration_s = 90.0;
    sc.record = true;
    let m = sim::run(&sc);
    (m.trace.rho_locked, m.lock_after_s)
}

pub fn w_low_table() -> Table {
    let mut t = Table::new(
        "w_low",
        "W_low with H = 32 (N = 64, fs_in <= fs_out) and H = 64 (96k -> 48k)",
        &[
            "fs_in",
            "B (frames @48k)",
            "H",
            "W_low (frames)",
            "W_low (ms)",
        ],
    );
    for (fs, h) in [(44_100u32, 32usize), (48_000, 32), (96_000, 64)] {
        for b in [128usize, 480] {
            let w = w_low_frames(fs, 48_000, b, h);
            t.row(vec![
                fs.to_string(),
                b.to_string(),
                h.to_string(),
                w.to_string(),
                f(w as f64 / f64::from(fs) * 1000.0, 3),
            ]);
        }
    }
    t
}

pub fn brief(rows: &[Row]) -> String {
    let n = rows.len();
    let p = |i: usize| rows.iter().filter(|r| th_pass(&r.m)[i]).count();
    let lock = |f: &dyn Fn(&Row) -> bool| {
        rows.iter()
            .filter(|r| f(r))
            .map(|r| r.m.lock_after_s.unwrap_or(99.0))
            .fold(0.0, f64::max)
    };
    let err = |f: &dyn Fn(&Row) -> bool| {
        rows.iter()
            .filter(|r| f(r))
            .map(|r| r.m.max_trim_err_ppm)
            .fold(0.0, f64::max)
    };
    let ramp = |r: &Row| r.sc.ramp_ppm_s != 0.0;
    let cst = |r: &Row| r.sc.ramp_ppm_s == 0.0;
    format!(
        "TH6 {}/{n} TH7 {}/{n} TH10 {}/{n} TH12 {}/{n} | lock worst {:.1} (C48 {:.1}) | err const {:.1} ramp {:.1} | TH7 const {}/{} | acq rms max {:.0} clamp {:.2} | relocks {} tchg {} | fill-as-written {:.2}",
        p(0),
        p(1),
        p(4),
        p(6),
        lock(&|_| true),
        lock(&|r| r.sc.capture == 48),
        err(&cst),
        err(&ramp),
        rows.iter().filter(|r| cst(r) && th_pass(&r.m)[1]).count(),
        rows.iter().filter(|r| cst(r)).count(),
        rows.iter().map(|r| r.m.acq_rms_ppm).fold(0.0, f64::max),
        rows.iter().map(|r| r.m.acq_clamp_frac).fold(0.0, f64::max),
        rows.iter().map(|r| r.m.relocks).sum::<u32>(),
        rows.iter()
            .map(|r| r.m.target_changes_after_lock)
            .sum::<u32>(),
        rows.iter()
            .map(|r| r.m.max_fill_err_aswritten_ms)
            .fold(0.0, f64::max),
    )
}
