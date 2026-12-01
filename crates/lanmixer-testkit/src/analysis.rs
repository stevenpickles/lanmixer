//! FFT and THD+N signal analysis helpers for measured quality claims.
//!
//! Method (matches spike S4): `f64` iterative radix-2 FFT, record length a
//! power of two (use `N >= 2^16`), periodic 7-term Blackman-Harris window,
//! fundamental = peak bin near the nominal frequency, notch of +/-12 bins
//! around it, THD+N = power in the band outside the notch divided by power
//! inside the notch.
//!
//! All levels are in dB where a full-scale (amplitude 1.0) sine is 0 dB.
//! This module allocates freely; never call it inside `assert_no_alloc`.

use std::f64::consts::PI;

/// Notch half-width in bins around the fundamental for [`thd_n_db`].
pub const NOTCH_BINS: usize = 12;
/// Bins on each side of a peak summed to get a tone's power (main lobe is +/-4).
pub const LOBE_BINS: usize = 5;
/// Search half-width in bins when locating a peak near a nominal frequency.
const PEAK_SEARCH_BINS: usize = 3;

/// Published 7-term Blackman-Harris coefficients (Albrecht, -180 dB sidelobes).
const BH7: [f64; 7] = [
    0.271_051_400_693_42,
    0.433_297_939_234_48,
    0.218_122_999_543_11,
    0.065_925_446_388_03,
    0.010_811_742_098_37,
    0.000_776_584_825_22,
    0.000_013_887_217_35,
];

/// Generates `amp * sin(2 pi freq i / fs)` for `i in 0..n`.
pub fn sine(fs: f64, freq: f64, amp: f64, n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| amp * (2.0 * PI * freq * i as f64 / fs).sin())
        .collect()
}

/// Sum of sines given as `(freq, amp)` pairs.
pub fn multi_tone(fs: f64, tones: &[(f64, f64)], n: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    for &(f, a) in tones {
        for (i, o) in out.iter_mut().enumerate() {
            *o += a * (2.0 * PI * f * i as f64 / fs).sin();
        }
    }
    out
}

/// Widens `f32` samples to `f64`.
pub fn to_f64(x: &[f32]) -> Vec<f64> {
    x.iter().map(|&v| f64::from(v)).collect()
}

/// Seeded white noise (uniform distribution) with the given RMS (splitmix64).
pub fn white_noise(seed: u64, rms: f64, n: usize) -> Vec<f64> {
    let mut s = seed;
    let half_width = rms * 3.0_f64.sqrt();
    (0..n)
        .map(|_| {
            s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = s;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let u = (z >> 11) as f64 / (1u64 << 53) as f64; // [0, 1)
            (2.0 * u - 1.0) * half_width
        })
        .collect()
}

/// In-place iterative radix-2 FFT (forward, unnormalised). Panics unless
/// `re.len() == im.len()` is a power of two.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    assert_eq!(n, im.len(), "re/im length mismatch");
    assert!(n.is_power_of_two(), "FFT length must be a power of two");
    if n < 2 {
        return;
    }
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if j > i {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    // Twiddles computed directly (not by recurrence) for accuracy.
    let tw: Vec<(f64, f64)> = (0..n / 2)
        .map(|k| {
            let a = -2.0 * PI * k as f64 / n as f64;
            (a.cos(), a.sin())
        })
        .collect();
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (wr, wi) = tw[k * step];
                let a = start + k;
                let b = a + len / 2;
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len *= 2;
    }
}

/// Periodic 7-term Blackman-Harris window of length `n` (peak value 1.0).
pub fn blackman_harris7(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = 2.0 * PI * i as f64 / n as f64;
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

/// Windowed one-sided power spectrum of a real signal.
pub struct Spectrum {
    /// `|X[k]|^2` for `k = 0..=n/2`.
    power: Vec<f64>,
    n: usize,
    fs: f64,
    /// Sum of squared window samples, for power normalisation.
    sum_w2: f64,
}

impl Spectrum {
    /// Windows `signal` (7-term Blackman-Harris) and transforms it.
    /// Panics unless the length is a power of two (use `>= 2^16`).
    pub fn new(signal: &[f64], fs: f64) -> Self {
        let n = signal.len();
        assert!(
            n >= 8 && n.is_power_of_two(),
            "signal length must be a power of two"
        );
        let w = blackman_harris7(n);
        let sum_w2 = w.iter().map(|v| v * v).sum();
        let mut re: Vec<f64> = signal.iter().zip(&w).map(|(s, w)| s * w).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let power = (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
        Self {
            power,
            n,
            fs,
            sum_w2,
        }
    }

    /// Bin spacing in Hz.
    pub fn bin_hz(&self) -> f64 {
        self.fs / self.n as f64
    }

    /// Number of one-sided bins (`n/2 + 1`).
    pub fn len(&self) -> usize {
        self.power.len()
    }

    /// Always false (a spectrum has at least 5 bins).
    pub fn is_empty(&self) -> bool {
        self.power.is_empty()
    }

    /// Raw `|X[k]|^2`.
    pub fn power(&self, k: usize) -> f64 {
        self.power[k]
    }

    fn nearest_bin(&self, f: f64) -> usize {
        ((f / self.bin_hz()).round().max(0.0) as usize).min(self.len() - 1)
    }

    /// Bin of the largest power within +/-3 bins of the nominal frequency.
    pub fn peak_bin(&self, f: f64) -> usize {
        let c = self.nearest_bin(f);
        let lo = c.saturating_sub(PEAK_SEARCH_BINS);
        let hi = (c + PEAK_SEARCH_BINS).min(self.len() - 1);
        (lo..=hi)
            .max_by(|&a, &b| self.power[a].total_cmp(&self.power[b]))
            .unwrap_or(c)
    }

    /// Inclusive bin range covering `f_lo..=f_hi` Hz.
    fn band_bins(&self, f_lo: f64, f_hi: f64) -> (usize, usize) {
        let df = self.bin_hz();
        let lo = (f_lo / df).ceil().max(0.0) as usize;
        let hi = ((f_hi / df).floor().max(0.0) as usize).min(self.len() - 1);
        (lo, hi)
    }

    /// Converts a summed one-sided bin power to dB re a full-scale sine.
    fn to_db(&self, sum: f64) -> f64 {
        10.0 * (4.0 * sum / (self.n as f64 * self.sum_w2)).log10()
    }

    /// Sum of power over bins `lo..=hi` (empty if `lo > hi`).
    fn sum(&self, lo: usize, hi: usize) -> f64 {
        if lo > hi {
            return 0.0;
        }
        self.power[lo..=hi].iter().sum()
    }
}

/// THD+N in dB: power in `f_lo..=f_hi` outside a +/-12 bin notch around the
/// fundamental `f0`, relative to the power inside the notch.
pub fn thd_n_db(signal: &[f64], fs: f64, f0: f64, f_lo: f64, f_hi: f64) -> f64 {
    let s = Spectrum::new(signal, fs);
    let pk = s.peak_bin(f0);
    let n_lo = pk.saturating_sub(NOTCH_BINS);
    let n_hi = (pk + NOTCH_BINS).min(s.len() - 1);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    let notch = s.sum(n_lo, n_hi);
    let below = if n_lo == 0 {
        0.0
    } else {
        s.sum(lo, hi.min(n_lo - 1))
    };
    let above = s.sum(lo.max(n_hi + 1), hi);
    10.0 * ((below + above) / notch).log10()
}

/// Level of the tone near `f` in dBFS (amplitude 1.0 sine = 0 dB). Sums power
/// over the window main lobe around the peak bin, so the result does not
/// depend on where the tone falls between bins.
pub fn tone_level_db(signal: &[f64], fs: f64, f: f64) -> f64 {
    let s = Spectrum::new(signal, fs);
    let pk = s.peak_bin(f);
    s.to_db(s.sum(
        pk.saturating_sub(LOBE_BINS),
        (pk + LOBE_BINS).min(s.len() - 1),
    ))
}

/// Total power in `f_lo..=f_hi` in dB re the power of a full-scale sine.
pub fn band_power_db(signal: &[f64], fs: f64, f_lo: f64, f_hi: f64) -> f64 {
    let s = Spectrum::new(signal, fs);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    s.to_db(s.sum(lo, hi))
}

/// Level (dBFS, main-lobe-summed like [`tone_level_db`]) of the strongest
/// spur in `f_lo..=f_hi`, ignoring bins within +/-12 of each frequency in
/// `exclude`. Intended for tonal spurs (alias/imaging products); on a noise
/// floor it over-reads by roughly the lobe's noise bandwidth. Returns
/// `f64::NEG_INFINITY` if no bin is eligible.
pub fn max_spur_db(signal: &[f64], fs: f64, f_lo: f64, f_hi: f64, exclude: &[f64]) -> f64 {
    let s = Spectrum::new(signal, fs);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    let excl: Vec<usize> = exclude.iter().map(|&f| s.peak_bin(f)).collect();
    let eligible = |k: usize| excl.iter().all(|&e| k.abs_diff(e) > NOTCH_BINS);
    let Some(pk) = (lo..=hi)
        .filter(|&k| eligible(k))
        .max_by(|&a, &b| s.power[a].total_cmp(&s.power[b]))
    else {
        return f64::NEG_INFINITY;
    };
    let sum: f64 = (pk.saturating_sub(LOBE_BINS)..=(pk + LOBE_BINS).min(s.len() - 1))
        .filter(|&k| k >= lo && k <= hi && eligible(k))
        .map(|k| s.power[k])
        .sum();
    s.to_db(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48_000.0;
    const N: usize = 1 << 16;

    fn lin(db: f64) -> f64 {
        10f64.powf(db / 20.0)
    }

    #[test]
    fn fft_matches_naive_dft_and_parseval() {
        let n = 64;
        let x: Vec<f64> = (0..n)
            .map(|i| (i as f64 * 0.37).sin() + 0.5 * (i as f64 * 1.9).cos() + (i % 5) as f64 * 0.1)
            .collect();
        let mut re = x.clone();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mut e_freq = 0.0;
        for k in 0..n {
            let (mut sr, mut si) = (0.0, 0.0);
            for (t, v) in x.iter().enumerate() {
                let a = -2.0 * PI * (k * t) as f64 / n as f64;
                sr += v * a.cos();
                si += v * a.sin();
            }
            assert!((re[k] - sr).abs() < 1e-10, "re bin {k}");
            assert!((im[k] - si).abs() < 1e-10, "im bin {k}");
            e_freq += re[k] * re[k] + im[k] * im[k];
        }
        let e_time: f64 = x.iter().map(|v| v * v).sum();
        assert!((e_freq / n as f64 - e_time).abs() < 1e-9 * e_time);
    }

    #[test]
    fn window_coefficients_sum_to_one() {
        assert!((BH7.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        let w = blackman_harris7(1024);
        assert!((w[512] - 1.0).abs() < 1e-12);
        assert!(w[0].abs() < 1e-6);
    }

    #[test]
    fn thd_n_floor_of_f64_sine() {
        let x = sine(FS, 997.0, lin(-1.0), N);
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        println!("thd+n floor f64 = {v:.2} dB");
        assert!(v <= -140.0, "{v}");
    }

    #[test]
    fn f32_input_floor_is_above_f64_floor() {
        let x: Vec<f32> = sine(FS, 997.0, lin(-1.0), N)
            .iter()
            .map(|&v| v as f32)
            .collect();
        let v = thd_n_db(&to_f64(&x), FS, 997.0, 20.0, 20_000.0);
        println!("thd+n floor f32 = {v:.2} dB");
        assert!(v < -135.0 && v > -160.0, "{v}");
    }

    #[test]
    fn harmonic_levels_measured_within_half_db() {
        for dbc in [-60.0, -80.0, -100.0] {
            let a = lin(-1.0);
            let x = multi_tone(FS, &[(997.0, a), (1994.0, a * lin(dbc))], N);
            let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
            println!("harmonic {dbc} dBc -> {v:.4} dB");
            assert!((v - dbc).abs() < 0.5, "{dbc}: {v}");
        }
    }

    #[test]
    fn white_noise_power_measured_within_half_db() {
        let a = lin(-1.0);
        for (seed, rms) in [(1u64, 1e-3), (7, 1e-4), (42, 1e-5)] {
            let mut x = sine(FS, 997.0, a, N);
            for (s, n) in x.iter_mut().zip(white_noise(seed, rms, N)) {
                *s += n;
            }
            let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
            // In-band noise power: rms^2 * (band fraction of Nyquist), less
            // the 25 notched bins out of the band's bin count.
            let band_bins = (20_000.0 - 20.0) / (FS / N as f64);
            let frac = (band_bins - 25.0) / (N as f64 / 2.0);
            let expect = 10.0 * (rms * rms * frac / (a * a / 2.0)).log10();
            println!("noise rms {rms}: measured {v:.3}, expected {expect:.3}");
            assert!((v - expect).abs() < 0.5, "{v} vs {expect}");
        }
    }

    #[test]
    fn out_of_band_component_excluded_and_measured() {
        let fs = 96_000.0;
        let a = lin(-1.0);
        let x = multi_tone(fs, &[(997.0, a), (30_000.0, a * lin(-40.0))], N);
        let v = thd_n_db(&x, fs, 997.0, 20.0, 20_000.0);
        assert!(v < -140.0, "30 kHz leaked into band: {v}");
        let l = tone_level_db(&x, fs, 30_000.0);
        let expect = -1.0 - 40.0;
        assert!((l - expect).abs() < 0.1, "{l} vs {expect}");
        let bp = band_power_db(&x, fs, 25_000.0, 35_000.0);
        assert!((bp - expect).abs() < 0.1, "{bp}");
    }

    #[test]
    fn tone_level_accurate_off_bin() {
        let mut worst: f64 = 0.0;
        for fs in [48_000.0, 96_000.0] {
            for i in 0..60 {
                // Non-bin-centred sweep 20 Hz..20 kHz.
                let f = 20.0 + (19_960.0 * i as f64 / 59.0) + 0.37 * (i % 7) as f64;
                let amp_db = -1.0 - (i % 5) as f64 * 20.0;
                let x = sine(fs, f, lin(amp_db), N);
                let l = tone_level_db(&x, fs, f);
                worst = worst.max((l - amp_db).abs());
            }
        }
        // Worst case: exactly half a bin off-centre.
        for fs in [48_000.0, 96_000.0] {
            let df = fs / N as f64;
            for k in [27.0, 1000.0, 13_000.0] {
                let f = (k + 0.5) * df;
                let l = tone_level_db(&sine(fs, f, 0.5, N), fs, f);
                worst = worst.max((l - 20.0 * 0.5f64.log10()).abs());
            }
        }
        println!("tone_level worst error = {worst:.2e} dB");
        assert!(worst <= 0.01, "{worst}");
    }

    #[test]
    fn max_spur_finds_alias_and_honours_exclusions() {
        let a = lin(-1.0);
        let x = multi_tone(FS, &[(1000.5, a), (7000.3, a * lin(-95.0))], N);
        let s = max_spur_db(&x, FS, 20.0, 20_000.0, &[1000.5]);
        assert!((s - (-96.0)).abs() < 0.05, "{s}");
        let none = max_spur_db(&x, FS, 20.0, 20_000.0, &[1000.5, 7000.3]);
        assert!(none < -140.0, "{none}");
    }
}
