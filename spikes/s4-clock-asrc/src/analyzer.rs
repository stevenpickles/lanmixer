//! THD+N and band-power analyzer (Gate 1 decision 4).
//!
//! * f64 real FFT of length `n`. The spike uses N = 2^20 for every THD+N
//!   figure. Rule for the fold: N >= 2^18 (2^20 recommended) whenever the
//!   ratio is near unity (products at f0 +- k |rho - 1| fs_in, 4.8 Hz for
//!   100 ppm), because the blind zone is +-(12 + 7) fs/N around f0.
//! * 7-term Blackman-Harris window, periodic (DFT-even) form. Its highest
//!   sidelobe is about -180 dB, well below the -120 dB the gate requires;
//!   `window_sidelobe_db` measures it.
//! * THD+N: the fundamental is notched out (+-`NOTCH_BINS` bins around the
//!   peak), and the remaining power is integrated over 20 Hz - 20 kHz.
//!
//! Power is summed over bins. By Parseval, the summed power of a windowed
//! tone and of windowed noise both scale with sum(w^2), so the ratio needs no
//! window correction.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// 7-term Blackman-Harris coefficients (sidelobes about -180 dB).
const BH7: [f64; 7] = [
    0.271_051_400_693_42,
    0.433_297_939_234_48,
    0.218_122_999_543_11,
    0.065_925_446_388_03,
    0.010_811_742_098_37,
    0.000_776_584_825_22,
    0.000_013_887_217_35,
];

/// Main-lobe half-width of BH7 is 7 bins; the notch takes 12 so that a
/// slowly varying fundamental (loop noise, a ratio step) stays inside it.
pub const NOTCH_BINS: usize = 12;

pub struct Analyzer {
    n: usize,
    window: Vec<f64>,
    wsum2: f64,
    fft: Arc<dyn RealToComplex<f64>>,
    inbuf: Vec<f64>,
    spec: Vec<Complex<f64>>,
    power: Vec<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Thdn {
    pub db: f64,
}

fn bh7(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            BH7.iter()
                .enumerate()
                .map(|(k, a)| {
                    let s = if k % 2 == 0 { 1.0 } else { -1.0 };
                    s * a * (k as f64 * x).cos()
                })
                .sum()
        })
        .collect()
}

impl Analyzer {
    pub fn new(n: usize) -> Self {
        let mut planner = RealFftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(n);
        let window = bh7(n);
        let wsum2 = window.iter().map(|w| w * w).sum();
        let inbuf = fft.make_input_vec();
        let spec = fft.make_output_vec();
        Self {
            n,
            window,
            wsum2,
            fft,
            inbuf,
            spec,
            power: vec![0.0; n / 2 + 1],
        }
    }

    /// One-sided power per bin, scaled so that the sum over all bins is the
    /// mean square of the (unwindowed) signal.
    fn compute(&mut self, x: &[f64]) {
        assert!(x.len() >= self.n, "analyzer needs {} samples", self.n);
        for ((d, s), w) in self.inbuf.iter_mut().zip(x).zip(&self.window) {
            *d = s * w;
        }
        self.fft
            .process(&mut self.inbuf, &mut self.spec)
            .expect("fft sizes are fixed at construction");
        let norm = 1.0 / (self.n as f64 * self.wsum2);
        let last = self.n / 2;
        for (k, (p, c)) in self.power.iter_mut().zip(&self.spec).enumerate() {
            let one_sided = if k == 0 || k == last { 1.0 } else { 2.0 };
            *p = one_sided * c.norm_sqr() * norm;
        }
    }

    fn bin_of(&self, f: f64, fs: f64) -> f64 {
        f * self.n as f64 / fs
    }

    /// THD+N in dB of the first `n` samples of `x`.
    pub fn thdn(&mut self, x: &[f64], fs: f64, f0: f64) -> Thdn {
        self.thdn_notch(x, fs, f0, 0.0)
    }

    /// THD+N with the notch widened to at least +-`notch_hz` around the peak
    /// (never narrower than +-NOTCH_BINS).
    pub fn thdn_notch(&mut self, x: &[f64], fs: f64, f0: f64, notch_hz: f64) -> Thdn {
        assert!(
            fs > 0.0 && f0 > 20.0 && f0 < 20_000.0 && f0 < fs / 2.0,
            "invalid THD+N setup"
        );
        self.compute(x);
        // Search +-(3 bins + 1000 ppm of f0): a loop-driven tone sits up to a
        // few hundred ppm off its nominal frequency (41 bins at 19 kHz, 2^20).
        let expect = self.bin_of(f0, fs).round() as usize;
        let span = 3 + self.bin_of(f0 * 1e-3, fs).ceil() as usize;
        let lo = expect.saturating_sub(span);
        let hi = (expect + span).min(self.n / 2);
        let mut k0 = lo;
        for k in lo..=hi {
            if self.power[k] > self.power[k0] {
                k0 = k;
            }
        }
        let half = NOTCH_BINS.max((notch_hz * self.n as f64 / fs).ceil() as usize);
        let n_lo = k0.saturating_sub(half);
        let n_hi = (k0 + half).min(self.n / 2);
        let fund: f64 = self.power[n_lo..=n_hi].iter().sum();
        let b_lo = self.bin_of(20.0, fs).ceil() as usize;
        let b_hi = (self.bin_of(20_000.0, fs).floor() as usize).min(self.n / 2);
        let resid: f64 = self.power[b_lo..=b_hi]
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let k = b_lo + i;
                k < n_lo || k > n_hi
            })
            .map(|(_, p)| p)
            .sum();
        assert!(fund > 0.0 && resid.is_finite(), "degenerate spectrum");
        Thdn {
            db: 10.0 * (resid.max(1e-300) / fund).log10(),
        }
    }

    /// Mean-square power of `x` within [lo, hi] Hz.
    pub fn band_power(&mut self, x: &[f64], fs: f64, lo: f64, hi: f64) -> f64 {
        // An empty or invalid band would sum to 0 (-inf dB) and silently pass
        // a <= threshold, so reject it.
        assert!(
            fs > 0.0 && lo >= 0.0 && lo < hi && hi <= fs / 2.0,
            "invalid band {lo}..{hi} at {fs}"
        );
        self.compute(x);
        let b_lo = self.bin_of(lo, fs).ceil().max(0.0) as usize;
        let b_hi = (self.bin_of(hi, fs).floor() as usize).min(self.n / 2);
        self.power[b_lo..=b_hi].iter().sum()
    }

    /// Highest sidelobe of the window, in dB relative to the main lobe,
    /// measured with 16x zero padding outside +-7 bins.
    pub fn window_sidelobe_db(n: usize) -> f64 {
        let pad = 16;
        let w = bh7(n);
        let len = n * pad;
        let mut planner = RealFftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(len);
        let mut inb = fft.make_input_vec();
        inb[..n].copy_from_slice(&w);
        let mut out = fft.make_output_vec();
        fft.process(&mut inb, &mut out).expect("fft");
        let peak = out[0].norm_sqr();
        let side = out[(7 * pad + 1)..]
            .iter()
            .map(|c| c.norm_sqr())
            .fold(0.0, f64::max);
        10.0 * (side / peak).log10()
    }
}

/// Least-squares fit of `a sin(wk) + b cos(wk) + c` at a known angular
/// frequency `w` (radians per sample). Returns (amplitude, phase radians)
/// with y ~ amp * sin(w k + phase).
/// Largest |y - fit| after a least-squares sine fit at a known frequency.
pub fn sine_resid_max(y: &[f64], w: f64) -> f64 {
    let s = sine_fit_coeffs(y, w);
    y.iter()
        .enumerate()
        .map(|(k, &v)| {
            let (sn, cs) = (w * k as f64).sin_cos();
            (v - (s[0] * sn + s[1] * cs + s[2])).abs()
        })
        .fold(0.0, f64::max)
}

pub fn sine_fit(y: &[f64], w: f64) -> (f64, f64) {
    let sol = sine_fit_coeffs(y, w);
    let (a, b) = (sol[0], sol[1]);
    (a.hypot(b), b.atan2(a))
}

fn sine_fit_coeffs(y: &[f64], w: f64) -> [f64; 3] {
    // Normal equations for [s, c, 1].
    let mut m = [[0.0f64; 3]; 3];
    let mut v = [0.0f64; 3];
    for (k, &yk) in y.iter().enumerate() {
        let (s, c) = (w * k as f64).sin_cos();
        let basis = [s, c, 1.0];
        for i in 0..3 {
            v[i] += basis[i] * yk;
            for j in 0..3 {
                m[i][j] += basis[i] * basis[j];
            }
        }
    }
    solve3(m, v)
}

fn solve3(mut m: [[f64; 3]; 3], mut v: [f64; 3]) -> [f64; 3] {
    for col in 0..3 {
        let mut piv = col;
        for r in col + 1..3 {
            if m[r][col].abs() > m[piv][col].abs() {
                piv = r;
            }
        }
        m.swap(col, piv);
        v.swap(col, piv);
        for r in 0..3 {
            if r != col {
                let f = m[r][col] / m[col][col];
                for c in col..3 {
                    m[r][c] -= f * m[col][c];
                }
                v[r] -= f * v[col];
            }
        }
    }
    [v[0] / m[0][0], v[1] / m[1][1], v[2] / m[2][2]]
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-300).log10()
}
