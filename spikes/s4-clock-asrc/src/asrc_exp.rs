//! ASRC measurements: analyzer self-test, TH-1..TH-4, ratio-step click
//! test, delay and allocation checks, filter sweep.

use std::f64::consts::PI;

use rubato::{SincInterpolationType, WindowFunction};

use crate::alloc_count;
use crate::analyzer::{Analyzer, db, sine_fit, sine_resid_max};
use crate::asrc::{AsrcDesign, Frame, StopRule};
use crate::report::{Table, f, pass};
use crate::resamplers::{CustomDriver, Driver, RubatoCfg, RubatoDriver};

/// 2^20 points (21.8 s at 48 kHz, 0.046 Hz bins). A 48k+100ppm ratio makes
/// products at f0 +- k 4.8 Hz; with 2^16 points the k = 1 pair sits inside
/// the +-12-bin notch (+-8.8 Hz) and is counted as signal. At 2^20 the notch
/// is +-0.55 Hz and 4.8 Hz is 105 bins away.
pub const FFT_N: usize = 1 << 20;
pub const AMP: f64 = 0.891_250_938_133_745_6; // -1 dBFS
const BLOCK: usize = 480;
const SETTLE: usize = 8192;

/// Chosen custom design (see the design note).
pub const TAPS: usize = 64;
pub const PHASES: usize = 256;

#[derive(Clone, Copy, Debug)]
pub struct Conv {
    pub label: &'static str,
    /// Nominal input rate (the filter is designed for it).
    pub fs_in: f64,
    /// True input rate in output-clock time (drift applied).
    pub fs_in_true: f64,
    pub fs_out: f64,
}

pub const CONV_48P: Conv = Conv {
    label: "48k+100ppm->48k",
    fs_in: 48_000.0,
    fs_in_true: 48_000.0 * (1.0 + 100e-6),
    fs_out: 48_000.0,
};
pub const CONV_44: Conv = Conv {
    label: "44.1k->48k",
    fs_in: 44_100.0,
    fs_in_true: 44_100.0,
    fs_out: 48_000.0,
};
pub const CONV_96: Conv = Conv {
    label: "96k->48k",
    fs_in: 96_000.0,
    fs_in_true: 96_000.0,
    fs_out: 48_000.0,
};

#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Custom {
        taps: usize,
        phases: usize,
        rule: StopRule,
    },
    Rubato(RubatoCfg),
}

impl Kind {
    pub fn label(&self) -> String {
        match self {
            Kind::Custom { taps, phases, rule } => {
                let r = match rule {
                    StopRule::InBand => "",
                    StopRule::StrictNyquist => " strict",
                };
                format!("custom N={taps} L={phases}{r}")
            }
            Kind::Rubato(c) => format!(
                "rubato len={} os={} {}",
                c.sinc_len,
                c.oversampling,
                match c.window {
                    WindowFunction::BlackmanHarris2 => "BH2",
                    WindowFunction::BlackmanHarris => "BH",
                    _ => "win",
                }
            ),
        }
    }

    pub fn build(&self, conv: &Conv, block: usize) -> Box<dyn Driver> {
        match self {
            Kind::Custom { taps, phases, rule } => {
                let d = AsrcDesign::new(conv.fs_in, conv.fs_out, *taps, *phases, *rule);
                Box::new(CustomDriver::new(&d, block))
            }
            Kind::Rubato(cfg) => Box::new(RubatoDriver::new(*cfg, conv.fs_in, conv.fs_out, block)),
        }
    }
}

pub fn custom_default() -> Kind {
    Kind::Custom {
        taps: TAPS,
        phases: PHASES,
        rule: StopRule::InBand,
    }
}

pub fn rubato_kinds() -> Vec<Kind> {
    let mk = |len, os| {
        Kind::Rubato(RubatoCfg {
            sinc_len: len,
            oversampling: os,
            window: WindowFunction::BlackmanHarris2,
            interp: SincInterpolationType::Cubic,
        })
    };
    vec![mk(64, 256), mk(128, 256), mk(256, 128)]
}

/// Tone source: input sample n = amp sin(2 pi inc n), inc in cycles/sample.
struct Tone {
    inc: f64,
    amp: f64,
    n: u64,
}

impl Tone {
    fn fill(&mut self, out: &mut [Frame]) {
        for fr in out.iter_mut() {
            let ph = (self.inc * self.n as f64).fract();
            let v = (self.amp * (2.0 * PI * ph).sin()) as f32;
            *fr = [v, v];
            self.n += 1;
        }
    }
}

pub struct RunOut {
    /// Left channel output.
    pub y: Vec<f64>,
    /// Cumulative ideal playhead (sum of rho) at each output frame.
    pub ph: Vec<f64>,
    /// Input frames supplied after each block.
    pub supplied: Vec<u64>,
}

/// Drive a resampler with a tone. `rho(b)` gives the ratio of block b.
pub fn run_tone(
    drv: &mut dyn Driver,
    inc: f64,
    amp: f64,
    n_out: usize,
    block: usize,
    mut rho: impl FnMut(usize) -> f64,
) -> RunOut {
    let blocks = n_out.div_ceil(block);
    let mut tone = Tone { inc, amp, n: 0 };
    let mut inbuf = vec![[0.0f32; 2]; 4 * block + 4096];
    let mut outbuf = vec![[0.0f32; 2]; block];
    let mut y = Vec::with_capacity(blocks * block);
    let mut ph = Vec::with_capacity(blocks * block);
    let mut supplied = Vec::with_capacity(blocks);
    let mut p = 0.0f64;
    let mut total = 0u64;
    for b in 0..blocks {
        let r = rho(b);
        let need = drv.prepare(r, block);
        tone.fill(&mut inbuf[..need]);
        drv.process(&inbuf[..need], &mut outbuf);
        total += need as u64;
        supplied.push(total);
        for (k, fr) in outbuf.iter().enumerate() {
            y.push(f64::from(fr[0]));
            ph.push(p + r * k as f64);
        }
        p += r * block as f64;
    }
    RunOut { y, ph, supplied }
}

fn thdn_of(kind: &Kind, conv: &Conv, f0: f64, an: &mut Analyzer) -> f64 {
    let mut drv = kind.build(conv, BLOCK);
    let rho = conv.fs_in_true / conv.fs_out;
    let out = run_tone(
        drv.as_mut(),
        f0 / conv.fs_in_true,
        AMP,
        SETTLE + FFT_N,
        BLOCK,
        |_| rho,
    );
    an.thdn(&out.y[SETTLE..], conv.fs_out, f0).db
}

pub fn selftest(an: &mut Analyzer) -> Table {
    let mut t = Table::new(
        "selftest",
        "Analyzer self-test (48 kHz, N = 2^20 unless stated, 7-term Blackman-Harris, +-12-bin notch)",
        &["Signal", "Expected", "Measured", "Requirement", "Result"],
    );
    let side = Analyzer::window_sidelobe_db(FFT_N);
    t.row(vec![
        "Window highest sidelobe".into(),
        "about -180 dB".into(),
        format!("{} dB", f(side, 1)),
        "<= -120 dB".into(),
        pass(side <= -120.0),
    ]);
    let fs = 48_000.0;
    let sine = |h2: f64| -> Vec<f64> {
        (0..FFT_N)
            .map(|k| {
                let x = 2.0 * PI * 997.0 * k as f64 / fs;
                AMP * (x.sin() + h2 * (2.0 * x).sin())
            })
            .collect()
    };
    let pure = an.thdn(&sine(0.0), fs, 997.0).db;
    t.row(vec![
        "f64 sine 997 Hz, -1 dBFS".into(),
        "far below -130 dB".into(),
        format!("{} dB", f(pure, 1)),
        "<= -130 dB".into(),
        pass(pure <= -130.0),
    ]);
    let q: Vec<f64> = sine(0.0).iter().map(|&v| f64::from(v as f32)).collect();
    let qd = an.thdn(&q, fs, 997.0).db;
    t.row(vec![
        "same, rounded to f32".into(),
        "f32 floor".into(),
        format!("{} dB", f(qd, 1)),
        "(context)".into(),
        "-".into(),
    ]);
    // Blind-zone check (orchestrator warning): a spur 5 Hz from f0 at -40 dBc.
    for (n, label) in [(FFT_N, "2^20"), (1usize << 16, "2^16")] {
        let mut a2 = Analyzer::new(n);
        let x: Vec<f64> = (0..n)
            .map(|k| {
                let t = k as f64 / fs;
                AMP * ((2.0 * PI * 997.0 * t).sin() + 0.01 * (2.0 * PI * 1002.0 * t).sin())
            })
            .collect();
        let m = a2.thdn(&x, fs, 997.0).db;
        let ok = (m + 40.0).abs() <= 0.1;
        t.row(vec![
            format!("sine + spur at f0+5 Hz, -40 dBc, N = {label}"),
            "-40 dB".into(),
            format!("{} dB", f(m, 2)),
            if n == FFT_N {
                "within 0.1 dB".into()
            } else {
                "(blind-zone demo)".into()
            },
            if n == FFT_N {
                pass(ok)
            } else if ok {
                "reads".into()
            } else {
                "misses (in notch)".into()
            },
        ]);
    }
    for lvl in [-100.0, -120.0] {
        let h = 10f64.powf(lvl / 20.0);
        let m = an.thdn(&sine(h), fs, 997.0).db;
        t.row(vec![
            format!("sine + 2nd harmonic at {lvl} dB"),
            format!("{lvl} dB"),
            format!("{} dB", f(m, 2)),
            "within 0.1 dB".into(),
            pass((m - lvl).abs() <= 0.1),
        ]);
    }
    t
}

pub fn thdn_table(kinds: &[Kind], an: &mut Analyzer) -> Table {
    let mut t = Table::new(
        "asrc_thdn",
        "TH-1 / TH-2: THD+N at a fixed ratio (20 Hz - 20 kHz, -1 dBFS, N = 2^20)",
        &[
            "Resampler",
            "Conversion",
            "997 Hz THD+N (dB)",
            "TH-1 (<= -100)",
            "19 kHz THD+N (dB)",
            "TH-2 (<= -90)",
        ],
    );
    for k in kinds {
        for conv in [CONV_48P, CONV_44] {
            let a = thdn_of(k, &conv, 997.0, an);
            let b = thdn_of(k, &conv, 19_000.0, an);
            t.row(vec![
                k.label(),
                conv.label.into(),
                f(a, 1),
                pass(a <= -100.0),
                f(b, 1),
                pass(b <= -90.0),
            ]);
        }
    }
    t
}

fn third_octaves() -> Vec<f64> {
    let mut v: Vec<f64> = (0..31)
        .map(|i| 1000.0 * 10f64.powf((i as f64 - 17.0) / 10.0))
        .filter(|&x| (20.0..=20_000.0).contains(&x))
        .collect();
    v.push(20_000.0);
    v.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    v
}

pub fn ripple_table(kinds: &[Kind]) -> Table {
    let mut t = Table::new(
        "asrc_ripple",
        "TH-3: passband gain, 20 Hz - 20 kHz (1/3-octave tones + 20 kHz, sine fit)",
        &[
            "Resampler",
            "Conversion",
            "Min gain (dB)",
            "Max gain (dB)",
            "Gain at 20 kHz (dB)",
            "Ripple (dB)",
            "TH-3 (<= 0.1)",
        ],
    );
    let n = 48_000;
    for k in kinds {
        for conv in [CONV_48P, CONV_44, CONV_96] {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            let mut g20 = 0.0;
            for fr in third_octaves() {
                let mut drv = k.build(&conv, BLOCK);
                let rho = conv.fs_in_true / conv.fs_out;
                let out = run_tone(
                    drv.as_mut(),
                    fr / conv.fs_in_true,
                    AMP,
                    SETTLE + n,
                    BLOCK,
                    |_| rho,
                );
                let w = 2.0 * PI * fr / conv.fs_out;
                let (a, _) = sine_fit(&out.y[SETTLE..SETTLE + n], w);
                let g = db(a / AMP);
                lo = lo.min(g);
                hi = hi.max(g);
                if (fr - 20_000.0).abs() < 1.0 {
                    g20 = g;
                }
            }
            t.row(vec![
                k.label(),
                conv.label.into(),
                f(lo, 4),
                f(hi, 4),
                f(g20, 4),
                f(hi - lo, 4),
                pass(hi - lo <= 0.1),
            ]);
        }
    }
    t
}

pub fn alias_table(kinds: &[Kind], an: &mut Analyzer) -> Table {
    let tones = [
        24_500.0, 25_000.0, 26_000.0, 28_000.0, 30_000.0, 34_000.0, 40_000.0, 47_000.0,
    ];
    let mut t = Table::new(
        "asrc_alias",
        "TH-4: 96 kHz -> 48 kHz alias products of -1 dBFS input tones above 24 kHz (dB re input tone, N = 2^20 band power)",
        &[
            "Resampler",
            "Input tone (kHz)",
            "Alias at (kHz)",
            "Output power 20 Hz-20 kHz (dB)",
            "Output power 20-24 kHz (dB)",
            "Output power 0-24 kHz (dB)",
            "TH-4 in-band (<= -90)",
            "TH-4 strict (<= -90)",
        ],
    );
    let conv = CONV_96;
    for k in kinds {
        let mut worst_in = f64::NEG_INFINITY;
        let mut worst_all = f64::NEG_INFINITY;
        let mut worst_ult = f64::NEG_INFINITY;
        for &ft in &tones {
            let mut drv = k.build(&conv, BLOCK);
            let rho = conv.fs_in_true / conv.fs_out;
            let out = run_tone(
                drv.as_mut(),
                ft / conv.fs_in,
                AMP,
                SETTLE + FFT_N,
                BLOCK,
                |_| rho,
            );
            let seg = &out.y[SETTLE..];
            let ref_ms = AMP * AMP / 2.0;
            let pin = an.band_power(seg, conv.fs_out, 20.0, 20_000.0);
            let pall = an.band_power(seg, conv.fs_out, 0.0, 24_000.0);
            let pult = an.band_power(seg, conv.fs_out, 20_000.0, 24_000.0);
            let dult = 10.0 * (pult.max(1e-20 * ref_ms) / ref_ms).log10();
            worst_ult = worst_ult.max(dult);
            let din = 10.0 * (pin.max(1e-20 * ref_ms) / ref_ms).log10();
            let dall = 10.0 * (pall.max(1e-20 * ref_ms) / ref_ms).log10();
            worst_in = worst_in.max(din);
            worst_all = worst_all.max(dall);
            t.row(vec![
                k.label(),
                f(ft / 1000.0, 1),
                f((conv.fs_out - ft).abs() / 1000.0, 1),
                f(din, 1),
                f(dult, 1),
                f(dall, 1),
                pass(din <= -90.0),
                pass(dall <= -90.0),
            ]);
        }
        t.row(vec![
            format!("**{} worst**", k.label()),
            "".into(),
            "".into(),
            f(worst_in, 1),
            f(worst_ult, 1),
            f(worst_all, 1),
            pass(worst_in <= -90.0),
            pass(worst_all <= -90.0),
        ]);
    }
    t.note("Band levels are floored at -200 dB: a band with no product (for example 20-24 kHz when the alias lands in band) shows -200.0.");
    t
}

/// Click test: rho steps by `step` (relative) at a block boundary in the
/// middle of the analysis window.
pub fn step_table(kinds: &[Kind]) -> Table {
    let mut t = Table::new(
        "asrc_step",
        "Ratio-step click test, 48k+100ppm->48k, 997 Hz at -1 dBFS, block 480",
        &[
            "Resampler",
            "rho step",
            "Max |residual| of piecewise sine fit, +-2048 frames around step (dBFS)",
            "Same run without step (dBFS)",
            "Max |residual| vs ideal near step (dBFS)",
            "Same, away from step (dBFS)",
        ],
    );
    let conv = CONV_48P;
    let rho0 = conv.fs_in_true / conv.fs_out;
    for k in kinds {
        for step in [500e-6, 2000e-6, -2000e-6] {
            let total = SETTLE + 32_768;
            let step_block = (SETTLE + 16_384) / BLOCK;
            let step_at = step_block * BLOCK;
            let run = |with: bool| {
                let mut drv = k.build(&conv, BLOCK);
                let out = run_tone(
                    drv.as_mut(),
                    997.0 / conv.fs_in_true,
                    AMP,
                    total,
                    BLOCK,
                    |b| {
                        if with && b >= step_block {
                            rho0 * (1.0 + step)
                        } else {
                            rho0
                        }
                    },
                );
                let has_phase = drv.phase().is_some();
                (out, has_phase)
            };
            let (with, has_phase) = run(true);
            let (without, _) = run(false);
            let s0 = step_at - 2048;
            // Fit a sine at the pre-step frequency before the step and at the
            // post-step frequency after it; a click shows as a residual peak.
            let inc = 997.0 / conv.fs_in_true;
            let w0 = 2.0 * PI * inc * rho0;
            let w1 = 2.0 * PI * inc * rho0 * (1.0 + step);
            let pw = |o: &RunOut, wb: f64| {
                let a = sine_resid_max(&o.y[s0..step_at], w0);
                let b = sine_resid_max(&o.y[step_at..step_at + 2048], wb);
                db(a.max(b))
            };
            let sh_w = pw(&with, w1);
            let sh_n = pw(&without, w0);
            let (res_near, res_far) = if has_phase {
                let inc = 997.0 / conv.fs_in_true;
                let resid = |o: &RunOut, a: usize, b: usize| {
                    (a..b)
                        .map(|i| (o.y[i] - AMP * (2.0 * PI * inc * o.ph[i]).sin()).abs())
                        .fold(0.0, f64::max)
                };
                (
                    f(db(resid(&with, step_at - 2048, step_at + 2048)), 1),
                    f(db(resid(&with, SETTLE, SETTLE + 4096)), 1),
                )
            } else {
                ("n/a (no phase)".into(), "n/a".into())
            };
            t.row(vec![
                k.label(),
                format!("{:+.0} ppm", step * 1e6),
                f(sh_w, 1),
                f(sh_n, 1),
                res_near,
                res_far,
            ]);
        }
    }
    t
}

/// Delay: phase-fit a 50 Hz tone to find which input position each output
/// frame represents, then measure how far the supplied input runs ahead of
/// it at each block end (the look-ahead the ring must hold, H).
pub fn delay_table(kinds: &[Kind]) -> Table {
    let mut t = Table::new(
        "asrc_delay",
        "Look-ahead / group delay (H), measured with a 50 Hz phase fit, block 480",
        &[
            "Resampler",
            "Conversion",
            "Reported H (input frames)",
            "Measured look-ahead min (input frames)",
            "mean",
            "max",
            "Measured min (ms)",
            "phi observable",
        ],
    );
    for k in kinds {
        for conv in [CONV_48P, CONV_44, CONV_96] {
            let mut drv = k.build(&conv, BLOCK);
            let rho = conv.fs_in_true / conv.fs_out;
            let ftone = 50.0;
            let inc = ftone / conv.fs_in_true;
            let n = SETTLE + 48_000;
            let out = run_tone(drv.as_mut(), inc, AMP, n, BLOCK, |_| rho);
            let w = 2.0 * PI * inc * rho;
            let (_, theta) = sine_fit(&out.y[SETTLE..n], w);
            // y_k = sin(2 pi inc (rho k + c)); at k = SETTLE the phase is theta.
            let period = 1.0 / inc;
            let mut c = theta / (2.0 * PI * inc) - rho * SETTLE as f64;
            c -= (c / period).round() * period;
            let mut la = Vec::new();
            for (b, &s) in out.supplied.iter().enumerate() {
                let kend = (b + 1) * BLOCK - 1;
                if kend < SETTLE {
                    continue;
                }
                la.push(s as f64 - (rho * kend as f64 + c));
            }
            let mn = la.iter().copied().fold(f64::INFINITY, f64::min);
            let mx = la.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let mean = la.iter().sum::<f64>() / la.len() as f64;
            t.row(vec![
                k.label(),
                conv.label.into(),
                f(drv.reported_delay_in(), 1),
                f(mn, 2),
                f(mean, 2),
                f(mx, 2),
                f(mn / conv.fs_in * 1000.0, 3),
                if drv.phase().is_some() {
                    "yes".into()
                } else {
                    "no".into()
                },
            ]);
        }
    }
    t
}

pub fn alloc_table(kinds: &[Kind]) -> Table {
    let mut t = Table::new(
        "asrc_alloc",
        "Allocations inside the per-block call (counting global allocator, 1000 blocks of 480, rho changed every block)",
        &["Resampler", "Conversion", "Allocations", "Bytes", "Result"],
    );
    for k in kinds {
        for conv in [CONV_48P, CONV_44, CONV_96] {
            let mut drv = k.build(&conv, BLOCK);
            let rho0 = conv.fs_in_true / conv.fs_out;
            let mut inbuf = vec![[0.1f32; 2]; 4 * BLOCK + 4096];
            let mut outbuf = vec![[0.0f32; 2]; BLOCK];
            for _ in 0..10 {
                let need = drv.prepare(rho0, BLOCK);
                drv.process(&inbuf[..need], &mut outbuf);
            }
            let (n, bytes) = alloc_count::count(|| {
                for b in 0..1000 {
                    let r = rho0 * (1.0 + 300e-6 * ((b as f64) * 0.1).sin());
                    let need = drv.prepare(r, BLOCK);
                    inbuf[0][0] = b as f32 * 1e-6;
                    drv.process(&inbuf[..need], &mut outbuf);
                }
            });
            t.row(vec![
                k.label(),
                conv.label.into(),
                n.to_string(),
                bytes.to_string(),
                pass(n == 0),
            ]);
        }
    }
    t
}

pub fn sweep_table(an: &mut Analyzer) -> Table {
    let mut t = Table::new(
        "asrc_sweep",
        "Custom filter sweep: worst THD+N over {48k+100ppm, 44.1k}->48k at 997 Hz and 19 kHz (N = 2^20)",
        &[
            "N (taps)",
            "L (phases)",
            "beta 44.1k / 48k",
            "Worst 997 Hz (dB)",
            "Worst 19 kHz (dB)",
            "TH-1",
            "TH-2",
            "H at 48k (ms)",
            "Table KiB",
        ],
    );
    for taps in [32usize, 48, 64, 80, 96] {
        for phases in [64usize, 128, 256, 512] {
            let k = Kind::Custom {
                taps,
                phases,
                rule: StopRule::InBand,
            };
            let mut w1 = f64::NEG_INFINITY;
            let mut w2 = f64::NEG_INFINITY;
            for conv in [CONV_48P, CONV_44] {
                w1 = w1.max(thdn_of(&k, &conv, 997.0, an));
                w2 = w2.max(thdn_of(&k, &conv, 19_000.0, an));
            }
            let d44 = AsrcDesign::new(44_100.0, 48_000.0, taps, phases, StopRule::InBand);
            let d48 = AsrcDesign::new(48_000.0, 48_000.0, taps, phases, StopRule::InBand);
            t.row(vec![
                taps.to_string(),
                phases.to_string(),
                format!("{} / {}", f(d44.beta, 2), f(d48.beta, 2)),
                f(w1, 1),
                f(w2, 1),
                pass(w1 <= -100.0),
                pass(w2 <= -90.0),
                f(taps as f64 / 2.0 / 48.0, 3),
                f(((phases + 1) * taps * 4) as f64 / 1024.0, 0),
            ]);
        }
    }
    t
}

pub fn design_table() -> Table {
    let mut t = Table::new(
        "asrc_design",
        "Custom ASRC design per conversion (N = 64, L = 256, in-band stopband rule)",
        &[
            "Conversion",
            "scale",
            "Pass edge (Hz)",
            "Stop edge (Hz)",
            "Cutoff (Hz)",
            "Design A (dB)",
            "Kaiser beta",
            "Taps per output",
            "H (input frames)",
            "H (ms)",
        ],
    );
    let rows: [(f64, f64, StopRule, &str); 7] = [
        (48_000.0, 48_000.0, StopRule::InBand, "48k->48k"),
        (44_100.0, 48_000.0, StopRule::InBand, "44.1k->48k"),
        (48_000.0, 44_100.0, StopRule::InBand, "48k->44.1k"),
        (96_000.0, 48_000.0, StopRule::InBand, "96k->48k"),
        (192_000.0, 48_000.0, StopRule::InBand, "192k->48k"),
        (48_000.0, 96_000.0, StopRule::InBand, "48k->96k"),
        (
            96_000.0,
            48_000.0,
            StopRule::StrictNyquist,
            "96k->48k (strict rule)",
        ),
    ];
    for (fi, fo, rule, label) in rows {
        let d = AsrcDesign::new(fi, fo, TAPS, PHASES, rule);
        let h = d.lookahead();
        t.row(vec![
            label.into(),
            f(d.scale, 4),
            f(d.pass_hz, 0),
            f(d.stop_hz, 0),
            f(d.cutoff_hz, 0),
            f(d.atten_db, 1),
            f(d.beta, 3),
            (2 * h).to_string(),
            h.to_string(),
            f(h as f64 / fi * 1000.0, 3),
        ]);
    }
    t
}

/// THD+N of a 997 Hz tone with the per-block ratio sequence `rhos` (from
/// the clock simulation after lock). Returns dB.
/// Uses the last blocks of `rhos` (steady tracking). Returns THD+N with the
/// standard +-12-bin notch, with a +-2 Hz notch, and the close-in level
/// (0.55-2 Hz from the tone) in dBc.
pub fn locked_thdn(
    kind: &Kind,
    conv: &Conv,
    rhos: &[f64],
    f0: f64,
    an: &mut Analyzer,
) -> (f64, f64, f64) {
    let mut drv = kind.build(conv, BLOCK);
    let need_blocks = (SETTLE + FFT_N).div_ceil(BLOCK);
    assert!(rhos.len() >= need_blocks, "not enough locked blocks");
    let out = run_tone(
        drv.as_mut(),
        f0 / conv.fs_in,
        AMP,
        SETTLE + FFT_N,
        BLOCK,
        |b| rhos[rhos.len() - need_blocks + b],
    );
    let a = an.thdn(&out.y[SETTLE..], conv.fs_out, f0).db;
    let b = an.thdn_notch(&out.y[SETTLE..], conv.fs_out, f0, 2.0).db;
    // Power between the +-12-bin and the +-2 Hz notch edges (close-in FM).
    let close = 10.0
        * (10f64.powf(a / 10.0) - 10f64.powf(b / 10.0))
            .max(1e-30)
            .log10();
    (a, b, close)
}

pub const CONV_192: Conv = Conv {
    label: "192k->48k",
    fs_in: 192_000.0,
    fs_in_true: 192_000.0,
    fs_out: 48_000.0,
};

/// Throughput benchmark (wall clock, machine-dependent, not part of the
/// committed tables): ns per stereo output frame, 10 s of output in blocks
/// of 480, best of 3.
pub fn bench() -> Table {
    let mut t = Table::new(
        "asrc_bench",
        "ASRC throughput (release build, this machine; wall clock, best of 3)",
        &[
            "Resampler",
            "Conversion",
            "Taps per output",
            "ns per stereo output frame",
            "CPU % of one core per 48 kHz stream",
        ],
    );
    let cases: Vec<(Kind, Conv, usize)> = vec![
        (custom_default(), CONV_48P, 64),
        (custom_default(), CONV_44, 64),
        (custom_default(), CONV_96, 128),
        (custom_default(), CONV_192, 256),
        (rubato_kinds()[0], CONV_48P, 64),
        (rubato_kinds()[2], CONV_48P, 256),
        (rubato_kinds()[0], CONV_96, 64),
    ];
    let n_out = 480_000usize;
    for (k, conv, taps) in cases {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let mut drv = k.build(&conv, BLOCK);
            let rho = conv.fs_in_true / conv.fs_out;
            let mut inbuf = vec![[0.25f32, -0.25]; 8 * BLOCK + 4096];
            let mut outbuf = vec![[0.0f32; 2]; BLOCK];
            let t0 = std::time::Instant::now();
            for b in 0..n_out / BLOCK {
                let need = drv.prepare(rho, BLOCK);
                inbuf[0][0] = b as f32 * 1e-6;
                drv.process(&inbuf[..need], &mut outbuf);
            }
            std::hint::black_box(&outbuf);
            best = best.min(t0.elapsed().as_secs_f64());
        }
        let ns = best / n_out as f64 * 1e9;
        t.row(vec![
            k.label(),
            conv.label.into(),
            taps.to_string(),
            f(ns, 1),
            f(ns * conv.fs_out * 1e-9 * 100.0, 2),
        ]);
    }
    t
}
