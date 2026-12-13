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
//!
//! # Limits
//!
//! - **Close-in blind zone.** The notch hides everything within
//!   `12 * fs / N` Hz of the fundamental (8.8 Hz at fs 48 kHz, N = 2^16),
//!   plus the +/-7-bin window main lobe of whatever sits next to it. A
//!   product closer than 19 bins to `f0` is counted as signal (reads
//!   optimistic), and [`max_spur_db`] cannot see it either. Choose `N` so
//!   expected products sit at least 19 bins from `f0`; for a 48 kHz +100 ppm
//!   resampler (images at `f0 +/- k * 4.8 Hz`) that needs `N >= 2^18`;
//!   use 2^20.
//! - **Minimum record.** The four measurement functions panic below
//!   `N = 2^16`.
//! - **Band edges.** Bin ranges are inclusive and DC is excluded by any
//!   `f_lo > 0`. A component exactly at a band edge straddles bins and reads
//!   about 3.6 dB low.
//! - **Tone level.** [`tone_level_db`] is inaccurate within ~6 bins of DC or
//!   Nyquist (the window image overlaps) and panics within 8 bins of either;
//!   tones must be at least 11 bins apart.
//! - **Band power.** [`band_power_db`] counts the DC and Nyquist bins at half
//!   weight relative to a tone, i.e. it halves their power.
//! - **Silence.** Only an exactly all-zero record panics (no signal to
//!   measure against). Near-silence that is still representable does not: a
//!   1e-30-amplitude record reads about -600 dB from [`band_power_db`], so it
//!   passes any absolute threshold. Callers that assert an absolute level
//!   (band power, spur level) must also assert [`tone_level_db`] of the
//!   fundamental to prove the signal is alive.
//! - **Non-finite input.** The four measurement functions panic if any
//!   sample is NaN or infinite (it would poison the whole spectrum).
//! - **Underflow and overflow.** Power is computed in `f64`. Every
//!   measurement function panics, rather than return `-inf`, `+inf` or a
//!   degraded value, if a power it depends on is zero (while the record is
//!   not all zeros), subnormal (precision lost) or not finite, or if the
//!   resulting level is not finite. For [`thd_n_db`] that is both the notch
//!   (signal) power and the residual power; for the others, the band or lobe
//!   power. Tiny but normal signals return very low finite dB. At fs 48 kHz,
//!   N = 2^16 a lone sine panics from an amplitude of about 1e-158 down
//!   (and [`thd_n_db`] panics earlier, once the residual goes subnormal),
//!   and a huge finite amplitude (about 1e150 and up) panics on overflow.
//!   All of this is unreachable from `f32`-derived data.
//! - **DC and low f0.** If `f0` is within 19 bins of DC (about 14 Hz at
//!   fs 48 kHz, N = 2^16), DC leakage lands in the notch and inflates the
//!   signal power, so THD+N reads optimistic. Remove DC before measuring
//!   low-frequency tones.
//! - **Empty bands.** A band with no bins left after the notch (or the
//!   `max_spur_db` exclusions) panics instead of returning `-inf`.
//! - Invalid input (non-finite or non-positive `fs`, a band that is swapped,
//!   empty or above Nyquist) panics rather than returning `-inf`.

use std::f64::consts::PI;

/// Notch half-width in bins around the fundamental for [`thd_n_db`].
pub const NOTCH_BINS: usize = 12;
/// Bins on each side of a peak summed to get a tone's power. The window main
/// lobe is +/-7 bins wide, but its energy outside +/-5 is below 1e-7 dB.
pub const LOBE_BINS: usize = 5;
/// Search half-width in bins when locating a peak near a nominal frequency.
const PEAK_SEARCH_BINS: usize = 3;
/// Minimum record length for the measurement functions.
pub const MIN_N: usize = 1 << 16;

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
            "signal length must be a power of two and at least 8"
        );
        assert!(fs.is_finite() && fs > 0.0, "fs must be finite and > 0");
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

    /// As [`Spectrum::new`], but also enforces `N >= 2^16` (the measurement
    /// functions use this).
    fn measure(signal: &[f64], fs: f64) -> Self {
        assert!(
            signal.len() >= MIN_N,
            "analysis needs N >= 2^16 samples, got {}",
            signal.len()
        );
        let bad = signal.iter().position(|v| !v.is_finite());
        assert!(
            bad.is_none(),
            "sample {} is not finite ({}): cannot measure",
            bad.unwrap_or(0),
            signal[bad.unwrap_or(0)]
        );
        let s = Self::new(signal, fs);
        assert!(
            s.power.iter().any(|&p| p > 0.0),
            "record is all zeros (or underflows to zero power): nothing to measure"
        );
        s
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
        assert!(
            f_lo >= 0.0 && f_lo < f_hi && f_hi <= self.fs / 2.0,
            "band must satisfy 0 <= f_lo < f_hi <= fs/2, got {f_lo}..{f_hi} at fs {}",
            self.fs
        );
        let df = self.bin_hz();
        let lo = (f_lo / df).ceil().max(0.0) as usize;
        let hi = ((f_hi / df).floor().max(0.0) as usize).min(self.len() - 1);
        assert!(lo <= hi, "band {f_lo}..{f_hi} Hz contains no bins");
        (lo, hi)
    }

    /// Converts a summed one-sided bin power to dB re a full-scale sine.
    /// Panics unless `sum` is a normal `f64` (not zero, subnormal, infinite
    /// or NaN) and the resulting level is finite.
    fn to_db(&self, sum: f64) -> f64 {
        check_power(sum, "measured");
        let v = 10.0 * (4.0 * sum / (self.n as f64 * self.sum_w2)).log10();
        assert!(v.is_finite(), "level is not finite ({v})");
        v
    }

    /// Sum of power over bins `lo..=hi` (empty if `lo > hi`).
    fn sum(&self, lo: usize, hi: usize) -> f64 {
        if lo > hi {
            return 0.0;
        }
        self.power[lo..=hi].iter().sum()
    }
}

/// Panics unless `p` is a normal `f64`: zero (on a record that is not all
/// zeros), subnormal, infinite and NaN powers all mean the measurement
/// underflowed or overflowed and cannot be trusted.
fn check_power(p: f64, what: &str) {
    assert!(
        p.is_normal(),
        "{what} power {p:e} is zero, subnormal or not finite: the signal is          too small (underflow) or too large (overflow) to measure"
    );
}

/// THD+N in dB: power in `f_lo..=f_hi` outside a +/-12 bin notch around the
/// fundamental `f0`, relative to the power inside the notch.
pub fn thd_n_db(signal: &[f64], fs: f64, f0: f64, f_lo: f64, f_hi: f64) -> f64 {
    let s = Spectrum::measure(signal, fs);
    thd_n_with_notch(&s, f0, f_lo, f_hi, NOTCH_BINS)
}

/// [`thd_n_db`] of one tone in a multi-tone signal: power in `f_lo..=f_hi`
/// outside the +/-12-bin notches around `f0` and around every tone in
/// `others`, relative to the power inside the `f0` notch. With `others`
/// empty it equals [`thd_n_db`]. The residual is shared: for two tones the
/// two figures differ only by the tones' level difference.
///
/// Every tone needs the module's blind-zone distance (19 bins) from the
/// others. Panics as [`thd_n_db`] does.
pub fn thd_n_db_excluding(
    signal: &[f64],
    fs: f64,
    f0: f64,
    others: &[f64],
    f_lo: f64,
    f_hi: f64,
) -> f64 {
    let s = Spectrum::measure(signal, fs);
    thd_n_with_notches(&s, f0, others, f_lo, f_hi, NOTCH_BINS)
}

/// THD+N with the notch widened to at least `+/-notch_hz` around the peak
/// bin (never narrower than +/-12 bins): power in `f_lo..=f_hi` outside the
/// notch relative to the power inside it. With `notch_hz` below 12 bins it
/// equals [`thd_n_db`]. Used for loop-driven ratios (SPEC 5.7: a +/-2 Hz
/// notch at `N = 2^20`), where slow ratio wander spreads the tone.
///
/// Panics (besides the [`thd_n_db`] cases) if `notch_hz` is negative or not
/// finite, or if `f0` is outside 20 Hz..=20 kHz.
pub fn thd_n_db_notch(
    signal: &[f64],
    fs: f64,
    f0: f64,
    f_lo: f64,
    f_hi: f64,
    notch_hz: f64,
) -> f64 {
    check_f0(f0);
    let s = Spectrum::measure(signal, fs);
    let half = notch_half_bins(&s, notch_hz);
    thd_n_with_notch(&s, f0, f_lo, f_hi, half)
}

/// Close-in level in dBc: the power between the +/-12-bin notch edge and
/// `+/-outer_hz` around the peak bin, both sides, relative to the power
/// inside the +/-12-bin notch (the tone). At `N = 2^20`, fs 48 kHz and
/// `outer_hz = 2` that is the 0.55..2 Hz band (SPEC 5.7).
///
/// Panics if `f0` is outside 20 Hz..=20 kHz, if `outer_hz` is not finite or
/// does not reach past the 12-bin notch edge, if the outer band would leave
/// the spectrum, on an all-zero or non-finite record, or if a power is zero,
/// subnormal or not finite.
pub fn close_in_dbc(signal: &[f64], fs: f64, f0: f64, outer_hz: f64) -> f64 {
    check_f0(f0);
    let s = Spectrum::measure(signal, fs);
    assert!(
        f0 < fs / 2.0,
        "f0 {f0} Hz is not below Nyquist ({} Hz)",
        fs / 2.0
    );
    let outer = notch_half_bins(&s, outer_hz);
    assert!(
        outer > NOTCH_BINS,
        "outer_hz {outer_hz} does not reach past the {NOTCH_BINS}-bin notch edge ({} Hz)",
        NOTCH_BINS as f64 * s.bin_hz()
    );
    let pk = s.peak_bin(f0);
    assert!(
        pk > outer && pk + outer < s.len(),
        "+/-{outer_hz} Hz around {f0} Hz leaves the spectrum"
    );
    let notch = s.sum(pk - NOTCH_BINS, pk + NOTCH_BINS);
    let close = s.sum(pk - outer, pk - NOTCH_BINS - 1) + s.sum(pk + NOTCH_BINS + 1, pk + outer);
    check_power(notch, "notch (signal)");
    check_power(close, "close-in");
    let v = 10.0 * (close / notch).log10();
    assert!(v.is_finite(), "close-in level is not finite ({v})");
    v
}

/// Result of [`sine_fit`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SineFit {
    /// Fitted amplitude.
    pub amplitude: f64,
    /// Phase in radians: the fit is `amplitude * sin(2 pi f i / fs + phase)
    /// + offset`.
    pub phase: f64,
    /// Fitted DC offset.
    pub offset: f64,
    /// Largest `|signal[i] - fit(i)|`.
    pub peak_residual: f64,
}

/// Least-squares fit of `a sin(w i) + b cos(w i) + c` at the known
/// frequency `f` (`w = 2 pi f / fs`), i = 0 at the first sample. Used for
/// passband gain (TH-3) and click residuals. No FFT, so any length of at
/// least 3 samples works; use several periods of `f` for an accurate
/// amplitude.
///
/// Panics if `fs` is not finite and positive, `f` is not in `(0, fs/2)`, the
/// record has fewer than 3 samples or a non-finite sample, or the normal
/// equations are singular.
pub fn sine_fit(signal: &[f64], fs: f64, f: f64) -> SineFit {
    assert!(fs.is_finite() && fs > 0.0, "fs must be finite and > 0");
    assert!(
        f.is_finite() && f > 0.0 && f < fs / 2.0,
        "f must satisfy 0 < f < fs/2, got {f} at fs {fs}"
    );
    assert!(signal.len() >= 3, "sine fit needs at least 3 samples");
    let bad = signal.iter().position(|v| !v.is_finite());
    assert!(
        bad.is_none(),
        "sample {} is not finite: cannot fit",
        bad.unwrap_or(0)
    );
    let w = 2.0 * PI * f / fs;
    let mut m = [[0.0f64; 3]; 3];
    let mut v = [0.0f64; 3];
    for (k, &y) in signal.iter().enumerate() {
        let (s, c) = (w * k as f64).sin_cos();
        let basis = [s, c, 1.0];
        for i in 0..3 {
            v[i] += basis[i] * y;
            for j in 0..3 {
                m[i][j] += basis[i] * basis[j];
            }
        }
    }
    let [a, b, c] = solve3(m, v);
    let peak_residual = signal
        .iter()
        .enumerate()
        .map(|(k, &y)| {
            let (s, co) = (w * k as f64).sin_cos();
            (y - (a * s + b * co + c)).abs()
        })
        .fold(0.0, f64::max);
    SineFit {
        amplitude: a.hypot(b),
        phase: b.atan2(a),
        offset: c,
        peak_residual,
    }
}

/// Solves a 3x3 linear system by Gauss-Jordan elimination with partial
/// pivoting. Panics if it is singular.
fn solve3(mut m: [[f64; 3]; 3], mut v: [f64; 3]) -> [f64; 3] {
    for col in 0..3 {
        let piv = (col..3)
            .max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))
            .unwrap_or(col);
        m.swap(col, piv);
        v.swap(col, piv);
        let d = m[col][col];
        assert!(
            d.is_normal(),
            "sine fit is singular (too few samples or f too close to 0 or fs/2)"
        );
        for r in 0..3 {
            if r != col {
                let f = m[r][col] / d;
                for c in col..3 {
                    m[r][c] -= f * m[col][c];
                }
                v[r] -= f * v[col];
            }
        }
    }
    [v[0] / m[0][0], v[1] / m[1][1], v[2] / m[2][2]]
}

fn check_f0(f0: f64) {
    assert!(
        (20.0..=20_000.0).contains(&f0),
        "f0 must be within 20 Hz..=20 kHz, got {f0}"
    );
}

/// `max(NOTCH_BINS, ceil(hz / bin))`. Panics if `hz` is negative or not
/// finite.
fn notch_half_bins(s: &Spectrum, hz: f64) -> usize {
    assert!(
        hz.is_finite() && hz >= 0.0,
        "notch width must be finite and >= 0, got {hz}"
    );
    NOTCH_BINS.max((hz / s.bin_hz()).ceil() as usize)
}

fn thd_n_with_notch(s: &Spectrum, f0: f64, f_lo: f64, f_hi: f64, half: usize) -> f64 {
    thd_n_with_notches(s, f0, &[], f_lo, f_hi, half)
}

/// `half` is the half-width of the `f0` notch; those of `others` are always
/// [`NOTCH_BINS`].
fn thd_n_with_notches(
    s: &Spectrum,
    f0: f64,
    others: &[f64],
    f_lo: f64,
    f_hi: f64,
    half: usize,
) -> f64 {
    let excluded: Vec<usize> = others.iter().map(|&f| s.peak_bin(f)).collect();
    let residual = |lo: usize, hi: usize| -> f64 {
        (lo..=hi)
            .filter(|&k| excluded.iter().all(|&e| k.abs_diff(e) > NOTCH_BINS))
            .map(|k| s.power[k])
            .sum()
    };
    let pk = s.peak_bin(f0);
    let n_lo = pk.saturating_sub(half);
    let n_hi = (pk + half).min(s.len() - 1);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    let notch = s.sum(n_lo, n_hi);
    let below_hi = hi.min(n_lo.wrapping_sub(1));
    let has_below = n_lo > 0 && lo <= below_hi;
    let above_lo = lo.max(n_hi + 1);
    let has_above = above_lo <= hi;
    assert!(
        has_below || has_above,
        "no bins left in {f_lo}..{f_hi} Hz outside the notch around {f0} Hz"
    );
    let below = if has_below {
        residual(lo, below_hi)
    } else {
        0.0
    };
    let above = if has_above {
        residual(above_lo, hi)
    } else {
        0.0
    };
    check_power(notch, "notch (signal)");
    check_power(below + above, "residual (THD+N)");
    let v = 10.0 * ((below + above) / notch).log10();
    assert!(v.is_finite(), "THD+N is not finite ({v})");
    v
}

/// Level of the tone near `f` in dBFS (amplitude 1.0 sine = 0 dB). Sums power
/// over the window main lobe around the peak bin, so the result does not
/// depend on where the tone falls between bins.
pub fn tone_level_db(signal: &[f64], fs: f64, f: f64) -> f64 {
    let s = Spectrum::measure(signal, fs);
    let pk = s.peak_bin(f);
    assert!(
        pk >= 8 && pk + 8 < s.len(),
        "tone at {f} Hz is within 8 bins of DC or Nyquist"
    );
    s.to_db(s.sum(
        pk.saturating_sub(LOBE_BINS),
        (pk + LOBE_BINS).min(s.len() - 1),
    ))
}

/// Total power in `f_lo..=f_hi` in dB re the power of a full-scale sine.
/// Bins are inclusive; DC and Nyquist bins count at half weight (halved).
pub fn band_power_db(signal: &[f64], fs: f64, f_lo: f64, f_hi: f64) -> f64 {
    let s = Spectrum::measure(signal, fs);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    s.to_db(s.sum(lo, hi))
}

/// Absolute level in dBFS (not relative to the fundamental: TH-4 callers must
/// subtract the tone level) of the strongest spur in `f_lo..=f_hi`, ignoring
/// peak bins within +/-12 of each frequency in `exclude`. The level sums the
/// full +/-5-bin lobe like [`tone_level_db`], including bins outside the band
/// or inside an exclusion zone, so it errs pessimistic. Intended for tonal
/// spurs; on a noise floor it over-reads by roughly the lobe's noise
/// bandwidth. Cannot see spurs within the close-in blind zone (module docs).
/// Panics on an all-zero record, on underflow or overflow of the lobe power
/// (module docs), or if the exclusions leave no bin.
pub fn max_spur_db(signal: &[f64], fs: f64, f_lo: f64, f_hi: f64, exclude: &[f64]) -> f64 {
    let s = Spectrum::measure(signal, fs);
    let (lo, hi) = s.band_bins(f_lo, f_hi);
    let excl: Vec<usize> = exclude.iter().map(|&f| s.peak_bin(f)).collect();
    let eligible = |k: usize| excl.iter().all(|&e| k.abs_diff(e) > NOTCH_BINS);
    let pk = (lo..=hi)
        .filter(|&k| eligible(k))
        .max_by(|&a, &b| s.power[a].total_cmp(&s.power[b]))
        .expect("no bins left in the band after the exclusion zones");
    let sum: f64 = (pk.saturating_sub(LOBE_BINS)..=(pk + LOBE_BINS).min(s.len() - 1))
        .map(|k| s.power[k])
        .sum();
    s.to_db(sum)
}

/// Frequency in Hz of the strongest tone within `nominal +/- search_hz`: the
/// bin of the largest power in that range, refined by a 3-point parabola
/// through the log power of that bin and its two neighbours (7-term
/// Blackman-Harris window, as everywhere in this module). Resolves a
/// fraction of a bin: at fs 48 kHz and `N = 2^18` (0.18 Hz bins) the
/// estimate of a clean tone is within 0.0005 Hz.
///
/// Tones must be at least 11 bins apart (the window main lobe). Panics as
/// [`tone_level_db`] does on the record; also if `nominal` or `search_hz` is
/// not finite, if `search_hz` is not positive, if the search range leaves
/// 0..=fs/2 or holds no bin, and if the strongest bin is not a local
/// maximum (the tone sits at or beyond the edge of the search range). A tie
/// of the strongest bin with one neighbour is a tone half-way between the
/// two bins, not a failure.
pub fn tone_frequency_hz(signal: &[f64], fs: f64, nominal: f64, search_hz: f64) -> f64 {
    assert!(
        nominal.is_finite() && search_hz.is_finite() && search_hz > 0.0,
        "nominal ({nominal}) and search_hz ({search_hz}) must be finite, search_hz > 0"
    );
    let s = Spectrum::measure(signal, fs);
    let (lo, hi) = s.band_bins(nominal - search_hz, nominal + search_hz);
    let k = (lo..=hi)
        .max_by(|&a, &b| s.power[a].total_cmp(&s.power[b]))
        .unwrap_or(lo);
    assert!(
        k >= 1 && k + 1 < s.len(),
        "the strongest bin near {nominal} Hz has no neighbour on each side"
    );
    let [a, b, c] = [s.power[k - 1], s.power[k], s.power[k + 1]];
    for p in [a, b, c] {
        check_power(p, "peak");
    }
    let f = (k as f64 + parabola_offset(a, b, c)) * s.bin_hz();
    assert!(f.is_finite(), "frequency estimate is not finite ({f})");
    f
}

/// The offset in bins, within +/-0.5, of the vertex of the parabola through
/// the log of the linear powers `a`, `b`, `c` of three adjacent bins at
/// -1, 0 and 1. `b` must be a local maximum; a tie with one neighbour is
/// accepted and gives exactly -0.5 (tie with `a`) or 0.5 (tie with `c`).
fn parabola_offset(a: f64, b: f64, c: f64) -> f64 {
    assert!(
        b >= a && b >= c && (b > a || b > c),
        "the strongest bin is not a local maximum \
         (the tone is at or beyond the edge of the search range)"
    );
    let [a, b, c] = [a.ln(), b.ln(), c.ln()];
    // The vertex of the parabola through (-1, a), (0, b), (1, c); the
    // denominator is negative while b is a local maximum.
    0.5 * (a - c) / (a - 2.0 * b + c)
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
        assert!(v <= -155.0, "{v}");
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
            assert!((v - dbc).abs() < 0.01, "{dbc}: {v}");
        }
    }

    #[test]
    fn excluding_two_clean_tones_reads_the_floor() {
        let x = multi_tone(FS, &[(997.0, 0.1), (440.0, 0.1)], N);
        for (f0, other) in [(997.0, 440.0), (440.0, 997.0)] {
            // Without the exclusion the other tone is the residual.
            let plain = thd_n_db(&x, FS, f0, 20.0, 20_000.0);
            assert!(plain.abs() < 0.01, "{plain}");
            let v = thd_n_db_excluding(&x, FS, f0, &[other], 20.0, 20_000.0);
            println!("two clean tones, f0 {f0}: {v:.2} dB");
            assert!(v < -100.0, "{v}");
        }
    }

    #[test]
    fn excluding_counts_a_third_tone() {
        let third = 0.1 * lin(-50.0);
        let x = multi_tone(FS, &[(997.0, 0.1), (440.0, 0.1), (3000.0, third)], N);
        for (f0, other) in [(997.0, 440.0), (440.0, 997.0)] {
            let v = thd_n_db_excluding(&x, FS, f0, &[other], 20.0, 20_000.0);
            assert!((v + 50.0).abs() < 0.5, "{v}");
        }
        // All three excluded: the floor again.
        let v = thd_n_db_excluding(&x, FS, 997.0, &[440.0, 3000.0], 20.0, 20_000.0);
        assert!(v < -100.0, "{v}");
    }

    #[test]
    fn excluding_nothing_is_thd_n_db() {
        let mut x = multi_tone(FS, &[(997.0, 0.1), (1994.0, 1e-4)], N);
        for (s, n) in x.iter_mut().zip(white_noise(3, 1e-4, N)) {
            *s += n;
        }
        let a = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        let b = thd_n_db_excluding(&x, FS, 997.0, &[], 20.0, 20_000.0);
        assert_eq!(a, b);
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
        assert!(v < -155.0, "30 kHz leaked into band: {v}");
        let l = tone_level_db(&x, fs, 30_000.0);
        let expect = -1.0 - 40.0;
        assert!((l - expect).abs() < 0.01, "{l} vs {expect}");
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
        assert!(worst <= 1e-6, "{worst}");
    }

    #[test]
    fn dc_offset_does_not_disturb_thd_n_or_level() {
        let mut x = sine(FS, 997.0, lin(-1.0), N);
        for v in &mut x {
            *v += 0.2;
        }
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        println!("dc offset thd+n = {v:.2} dB");
        assert!(v <= -155.0, "{v}");
        assert!((tone_level_db(&x, FS, 997.0) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn close_in_spur_blind_zone_is_pinned() {
        // +5 Hz spur at -40 dBc, f0 997 Hz, fs 48 kHz.
        let a = lin(-1.0);
        let tones = [(997.0, a), (1002.0, a * lin(-40.0))];
        // N = 2^16: 5 Hz is ~6.8 bins, inside the notch, so it is hidden.
        let hidden = thd_n_db(&multi_tone(FS, &tones, N), FS, 997.0, 20.0, 20_000.0);
        println!("spur +5 Hz @2^16 thd+n = {hidden:.2} dB");
        assert!(hidden < -120.0, "expected hidden at 2^16, got {hidden}");
        // N = 2^20: 5 Hz is ~109 bins away and is measured.
        let n = 1 << 20;
        let x = multi_tone(FS, &tones, n);
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        let sp = max_spur_db(&x, FS, 20.0, 20_000.0, &[997.0]);
        println!("spur +5 Hz @2^20 thd+n = {v:.4} dB, max_spur = {sp:.4} dBFS");
        assert!((v + 40.0).abs() < 0.01, "{v}");
        assert!((sp - (-41.0)).abs() < 0.01, "{sp}");
        let t = tone_level_db(&x, FS, 997.0);
        assert!((t + 1.0).abs() < 1e-6, "{t}");
    }

    #[test]
    fn spur_16_bins_from_f0_is_measured_at_2_16() {
        // Pins NOTCH_BINS: a -40 dBc spur 16 bins from the peak bin must
        // count. Any notch of 13+ bins swallows part of its lobe and moves
        // the reading by more than the 0.01 dB tolerance.
        let df = FS / N as f64;
        let pk = (997.0 / df).round();
        let a = lin(-1.0);
        let x = multi_tone(FS, &[(997.0, a), ((pk + 16.0) * df, a * lin(-40.0))], N);
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        println!("spur 16 bins from f0 @2^16 thd+n = {v:.4} dB");
        assert!((v + 40.0).abs() < 0.01, "{v}");
    }

    #[test]
    #[should_panic(expected = "outside the notch")]
    fn thd_n_band_inside_notch_panics() {
        thd_n_db(&sine(FS, 997.0, 0.5, N), FS, 997.0, 992.0, 1002.0);
    }

    #[test]
    #[should_panic(expected = "exclusion zones")]
    fn max_spur_all_excluded_panics() {
        max_spur_db(&sine(FS, 997.0, 0.5, N), FS, 992.0, 1002.0, &[997.0]);
    }

    #[test]
    fn silence_panics_in_every_measurement() {
        use std::panic::catch_unwind;
        let z = vec![0.0; N];
        let r = catch_unwind(|| thd_n_db(&z, FS, 997.0, 20.0, 20_000.0));
        assert!(r.is_err(), "thd_n_db did not panic on silence");
        let r = catch_unwind(|| max_spur_db(&z, FS, 20.0, 20_000.0, &[997.0]));
        assert!(r.is_err(), "max_spur_db did not panic on silence");
        let r = catch_unwind(|| band_power_db(&z, FS, 20.0, 20_000.0));
        assert!(r.is_err(), "band_power_db did not panic on silence");
        let r = catch_unwind(|| tone_level_db(&z, FS, 997.0));
        assert!(r.is_err(), "tone_level_db did not panic on silence");
    }

    #[test]
    fn non_finite_samples_panic_with_clear_message() {
        use std::panic::catch_unwind;
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut x = sine(FS, 997.0, 0.5, N);
            x[1234] = bad;
            let msg = |r: Result<f64, Box<dyn std::any::Any + Send>>| {
                let e = r.expect_err("did not panic on non-finite input");
                e.downcast_ref::<String>().cloned().unwrap_or_default()
            };
            let m = msg(catch_unwind(|| thd_n_db(&x, FS, 997.0, 20.0, 20_000.0)));
            assert!(m.contains("sample 1234 is not finite"), "{m}");
            let m = msg(catch_unwind(|| {
                max_spur_db(&x, FS, 20.0, 20_000.0, &[997.0])
            }));
            assert!(m.contains("sample 1234 is not finite"), "{m}");
            let m = msg(catch_unwind(|| band_power_db(&x, FS, 20.0, 20_000.0)));
            assert!(m.contains("sample 1234 is not finite"), "{m}");
            let m = msg(catch_unwind(|| tone_level_db(&x, FS, 997.0)));
            assert!(m.contains("sample 1234 is not finite"), "{m}");
        }
        // All-NaN must not be reported as "all zeros".
        let x = vec![f64::NAN; N];
        let e = std::panic::catch_unwind(|| band_power_db(&x, FS, 20.0, 20_000.0)).unwrap_err();
        let m = e.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(!m.contains("zeros"), "{m}");
    }

    #[test]
    fn near_silence_does_not_panic_so_callers_must_check_tone() {
        // Documents the limit: a 1e-30 record reads ~-600 dB, no panic.
        let x = sine(FS, 997.0, 1e-30, N);
        let bp = band_power_db(&x, FS, 20.0, 20_000.0);
        assert!(bp < -500.0 && bp.is_finite(), "{bp}");
        assert!(tone_level_db(&x, FS, 997.0) < -500.0);
    }

    #[test]
    fn underflow_and_overflow_panic_in_every_measurement() {
        use std::panic::catch_unwind;
        for amp in [1e-158, 1e-163, 1e-170, 1e298] {
            let x = sine(FS, 997.0, amp, N);
            let r = catch_unwind(|| thd_n_db(&x, FS, 997.0, 20.0, 20_000.0));
            assert!(r.is_err(), "thd_n_db returned {r:?} at amp {amp:e}");
            let r = catch_unwind(|| max_spur_db(&x, FS, 20.0, 20_000.0, &[997.0]));
            assert!(r.is_err(), "max_spur_db returned {r:?} at amp {amp:e}");
            let r = catch_unwind(|| band_power_db(&x, FS, 20.0, 20_000.0));
            assert!(r.is_err(), "band_power_db returned {r:?} at amp {amp:e}");
            let r = catch_unwind(|| tone_level_db(&x, FS, 997.0));
            assert!(r.is_err(), "tone_level_db returned {r:?} at amp {amp:e}");
        }
        // Tiny but normal power stays measurable and finite.
        let x = sine(FS, 997.0, 1e-150, N);
        let t = tone_level_db(&x, FS, 997.0);
        assert!((t + 3000.0).abs() < 0.01, "{t}");
    }

    #[test]
    #[should_panic(expected = "0 <= f_lo < f_hi")]
    fn swapped_band_panics() {
        thd_n_db(&sine(FS, 997.0, 0.5, N), FS, 997.0, 20_000.0, 20.0);
    }

    #[test]
    #[should_panic(expected = "0 <= f_lo < f_hi")]
    fn band_above_nyquist_panics() {
        band_power_db(&sine(FS, 997.0, 0.5, N), FS, 20.0, 30_000.0);
    }

    #[test]
    #[should_panic(expected = "fs must be finite")]
    fn zero_fs_panics() {
        tone_level_db(&sine(FS, 997.0, 0.5, N), 0.0, 997.0);
    }

    #[test]
    #[should_panic(expected = "fs must be finite")]
    fn nan_fs_panics() {
        tone_level_db(&sine(FS, 997.0, 0.5, N), f64::NAN, 997.0);
    }

    #[test]
    #[should_panic(expected = "N >= 2^16")]
    fn short_record_panics() {
        thd_n_db(&sine(FS, 997.0, 0.5, 1 << 14), FS, 997.0, 20.0, 20_000.0);
    }

    #[test]
    #[should_panic(expected = "within 8 bins")]
    fn tone_near_dc_panics() {
        tone_level_db(&sine(FS, 2.0, 0.5, N), FS, 2.0);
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

    #[test]
    fn blind_zone_self_test_at_2_20() {
        // Spike S4 analyzer self-test: a -40 dBc spur 5 Hz above f0 reads
        // within 0.1 dB at N = 2^20 (outside the +/-0.55 Hz notch), with the
        // standard notch and with a +/-2 Hz notch.
        let n = 1 << 20;
        let a = lin(-1.0);
        let x = multi_tone(FS, &[(997.0, a), (1002.0, a * lin(-40.0))], n);
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        let w = thd_n_db_notch(&x, FS, 997.0, 20.0, 20_000.0, 2.0);
        println!("blind-zone self-test: thd_n {v:.4} dB, 2 Hz notch {w:.4} dB");
        assert!((v + 40.0).abs() <= 0.1, "{v}");
        assert!((w + 40.0).abs() <= 0.1, "{w}");
        // The spur is outside +/-2 Hz, so the close-in band sees only the
        // tone's own skirt.
        let c = close_in_dbc(&x, FS, 997.0, 2.0);
        assert!(c < -150.0, "{c}");
    }

    #[test]
    fn notch_widening_hides_close_spur_and_close_in_reads_it() {
        // Spur 1.2 Hz above f0 at -60 dBc: outside the 12-bin notch at 2^20
        // (0.55 Hz), inside a 2 Hz notch.
        let n = 1 << 20;
        let a = lin(-1.0);
        let x = multi_tone(FS, &[(997.0, a), (998.2, a * lin(-60.0))], n);
        let std = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        let wide = thd_n_db_notch(&x, FS, 997.0, 20.0, 20_000.0, 2.0);
        let close = close_in_dbc(&x, FS, 997.0, 2.0);
        println!("1.2 Hz spur: thd_n {std:.4}, 2 Hz notch {wide:.2}, close-in {close:.4} dBc");
        assert!((std + 60.0).abs() <= 0.1, "{std}");
        assert!((close + 60.0).abs() <= 0.1, "{close}");
        assert!(wide < -140.0, "{wide}");
        // Power adds up: standard = wide + close-in (here close-in dominates).
        let sum = 10.0 * (10f64.powf(wide / 10.0) + 10f64.powf(close / 10.0)).log10();
        assert!((sum - std).abs() < 0.01, "{sum} vs {std}");
    }

    #[test]
    fn narrow_notch_equals_thd_n() {
        let a = lin(-1.0);
        let x = multi_tone(FS, &[(997.0, a), (1994.0, a * lin(-90.0))], N);
        let v = thd_n_db(&x, FS, 997.0, 20.0, 20_000.0);
        for hz in [0.0, 1.0, 8.0] {
            let w = thd_n_db_notch(&x, FS, 997.0, 20.0, 20_000.0, hz);
            assert_eq!(v, w, "{hz}");
        }
    }

    #[test]
    #[should_panic(expected = "notch width")]
    fn negative_notch_panics() {
        thd_n_db_notch(&sine(FS, 997.0, 0.5, N), FS, 997.0, 20.0, 20_000.0, -1.0);
    }

    #[test]
    #[should_panic(expected = "notch width")]
    fn nan_notch_panics() {
        thd_n_db_notch(
            &sine(FS, 997.0, 0.5, N),
            FS,
            997.0,
            20.0,
            20_000.0,
            f64::NAN,
        );
    }

    #[test]
    #[should_panic(expected = "f0 must be within")]
    fn notch_f0_out_of_band_panics() {
        thd_n_db_notch(
            &sine(FS, 21_000.0, 0.5, N),
            FS,
            21_000.0,
            20.0,
            20_000.0,
            2.0,
        );
    }

    #[test]
    #[should_panic(expected = "f0 must be within")]
    fn close_in_f0_out_of_band_panics() {
        close_in_dbc(&sine(FS, 10.0, 0.5, N), FS, 10.0, 20.0);
    }

    #[test]
    #[should_panic(expected = "does not reach past")]
    fn close_in_empty_band_panics() {
        // 2 Hz is inside the 12-bin (8.8 Hz) notch at 2^16.
        close_in_dbc(&sine(FS, 997.0, 0.5, N), FS, 997.0, 2.0);
    }

    #[test]
    fn sine_fit_recovers_amplitude_phase_offset() {
        let fs = 44_100.0;
        for (f, amp, ph, dc) in [
            (20.0, 0.9, 0.3, 0.0),
            (997.0, 1e-3, -2.0, 0.1),
            (19_953.0, 0.5, 1.0, -0.2),
        ] {
            let x: Vec<f64> = (0..48_000)
                .map(|i| amp * (2.0 * PI * f * i as f64 / fs + ph).sin() + dc)
                .collect();
            let fit = sine_fit(&x, fs, f);
            assert!((fit.amplitude - amp).abs() < 1e-10, "{f}: {fit:?}");
            assert!((fit.phase - ph).abs() < 1e-9, "{f}: {fit:?}");
            assert!((fit.offset - dc).abs() < 1e-10, "{f}: {fit:?}");
            assert!(fit.peak_residual < 1e-10, "{f}: {fit:?}");
        }
    }

    #[test]
    fn sine_fit_residual_shows_a_click() {
        let mut x = sine(FS, 997.0, 0.5, 8192);
        x[4000] += 1e-6;
        let fit = sine_fit(&x, FS, 997.0);
        assert!((fit.peak_residual - 1e-6).abs() < 1e-8, "{fit:?}");
        assert!((fit.amplitude - 0.5).abs() < 1e-9, "{fit:?}");
    }

    #[test]
    #[should_panic(expected = "0 < f < fs/2")]
    fn sine_fit_bad_frequency_panics() {
        sine_fit(&sine(FS, 997.0, 0.5, 64), FS, 24_000.0);
    }

    #[test]
    #[should_panic(expected = "at least 3")]
    fn sine_fit_short_panics() {
        sine_fit(&[0.0, 1.0], FS, 997.0);
    }

    #[test]
    #[should_panic(expected = "not finite")]
    fn sine_fit_nan_panics() {
        let mut x = sine(FS, 997.0, 0.5, 64);
        x[3] = f64::NAN;
        sine_fit(&x, FS, 997.0);
    }

    /// `(tone, other)` pairs of the skeleton drift test (story 9d54f9): the
    /// expected tones at +100 and -100 ppm, and at 0 ppm.
    const DRIFT_TONES: [(f64, f64); 2] = [(997.0997, 439.9560), (997.0, 440.0)];

    #[test]
    fn tone_frequency_resolves_a_fraction_of_a_bin() {
        let n = 1 << 18;
        for (a, b) in DRIFT_TONES {
            let x = multi_tone(FS, &[(a, lin(-20.0)), (b, lin(-20.0))], n);
            for f in [a, b] {
                let nominal = f.round();
                let got = tone_frequency_hz(&x, FS, nominal, 5.0);
                assert!(
                    (got - f).abs() <= 0.0005,
                    "{f} Hz: estimate {got} Hz, off by {:+.6} Hz",
                    got - f
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "not a local maximum")]
    fn tone_frequency_outside_the_search_range_panics() {
        let x = sine(FS, 1000.0, 0.1, N);
        tone_frequency_hz(&x, FS, 990.0, 5.0);
    }

    #[test]
    #[should_panic(expected = "0 <= f_lo < f_hi")]
    fn tone_frequency_search_below_dc_panics() {
        tone_frequency_hz(&sine(FS, 997.0, 0.1, N), FS, 3.0, 5.0);
    }

    #[test]
    fn parabola_offset_of_a_tie_is_half_a_bin() {
        assert_eq!(parabola_offset(1.0, 1.0, 0.25), -0.5);
        assert_eq!(parabola_offset(0.25, 1.0, 1.0), 0.5);
        assert_eq!(parabola_offset(0.5, 1.0, 0.5), 0.0);
    }

    #[test]
    #[should_panic(expected = "not a local maximum")]
    fn parabola_offset_of_a_plateau_panics() {
        parabola_offset(1.0, 1.0, 1.0);
    }

    #[test]
    #[should_panic(expected = "singular")]
    fn sine_fit_singular_panics() {
        // At a near-zero frequency the sine column vanishes and the cosine
        // column equals the DC column, so the normal equations are singular.
        sine_fit(&[0.0, 0.0, 0.0], FS, 1e-12);
    }
}
