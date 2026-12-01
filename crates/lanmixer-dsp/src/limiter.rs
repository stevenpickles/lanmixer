//! Master bus summing, master gain and a sample-peak, stereo-linked soft
//! limiter with instant attack, 100 ms release and a final hard clamp
//! (SPEC 5.9).
//!
//! Everything here runs on the render thread, in place, at `fs_out`. It never
//! allocates, locks or panics, and the work per frame is bounded.
//!
//! # Summing
//!
//! [`mix_into`] adds one source block onto the bus. The caller zeroes the
//! bus first and picks the active slots.
//!
//! # Per-frame processing ([`MasterBus::process`])
//!
//! 1. Sanitize each bus sample: NaN becomes 0, anything else is clamped to
//!    ±[`BUS_BOUND`] (this bounds ±Inf and overflowed sums).
//! 2. Multiply by the master gain (fixed at construction).
//! 3. `peak = max(|L|, |R|)`.
//! 4. Target gain `g_t` in dB from the SPEC 5.9 static curve, with knee
//!    width `K = 4 dB` and ceiling `C`. A peak below
//!    `knee_lin = 10^((C - 2)/20)`, including zero, gives `g_t = 0` without
//!    taking a logarithm. Otherwise, with `x = 20·log10(peak)`,
//!    `g_t = -(x - C + 2)² / 8` in the knee and `g_t = C - x` above it.
//! 5. Attack/release: if `g_t < g` then `g = g_t` (same frame); otherwise
//!    `g = g_t + (g - g_t)·a` with `a = exp(-1 / (0.1·fs_out))`. When
//!    `g_t == 0` and `g > -1e-6` dB, `g` snaps to exactly `0.0`, so the gain
//!    state never decays into subnormals.
//! 6. Multiply both channels by `10^(g/20)`. When `g == 0` and the peak is
//!    below the knee, this step is skipped (the gain is exactly 1, so quiet
//!    signals pass bit-exactly at 0 dB master gain).
//! 7. Hard clamp to ±`10^(C/20)` (rounded down to `f32`).
//!
//! The output is therefore always finite and never exceeds the ceiling, and
//! the gain state `g` is always finite, `<= 0`, and either `0.0` or normal.

use crate::channel::{db_to_lin, lin_to_db};
use crate::ringbuf::Frame;

/// Default limiter ceiling, dBFS (`server.limiter_ceiling_db`).
pub const CEILING_DB_DEFAULT: f32 = -0.3;
/// Lowest accepted ceiling, dBFS.
pub const CEILING_DB_MIN: f32 = -20.0;
/// Highest accepted ceiling, dBFS.
pub const CEILING_DB_MAX: f32 = 0.0;
/// Default master gain, dB (`server.master_gain_db`).
pub const MASTER_GAIN_DB_DEFAULT: f32 = 0.0;
/// Lowest accepted master gain, dB.
pub const MASTER_GAIN_DB_MIN: f32 = -60.0;
/// Highest accepted master gain, dB.
pub const MASTER_GAIN_DB_MAX: f32 = 6.0;
/// Knee width `K`, dB.
pub const KNEE_DB: f32 = 4.0;
/// Release time constant, seconds.
pub const RELEASE_S: f64 = 0.1;
/// Bus samples are clamped to ±this before the master gain (step 1).
pub const BUS_BOUND: f32 = 32768.0;
/// A releasing gain above `-SNAP_DB` dB snaps to exactly 0 dB.
pub const SNAP_DB: f32 = 1e-6;

/// Adds `src` onto `bus`, frame by frame, over the shorter of the two
/// lengths. Never panics; overflow to ±Inf is handled by
/// [`MasterBus::process`].
pub fn mix_into(bus: &mut [Frame], src: &[Frame]) {
    for (b, s) in bus.iter_mut().zip(src) {
        b[0] += s[0];
        b[1] += s[1];
    }
}

/// Master gain plus limiter state for the stereo bus.
#[derive(Debug, Clone)]
pub struct MasterBus {
    ceiling_db: f32,
    master_gain_db: f32,
    ceil_lin: f32,
    knee_lin: f32,
    master_lin: f32,
    release_a: f32,
    /// Current gain, dB, `<= 0`.
    g: f32,
    /// Largest reduction (positive dB) during the last `process`.
    max_gr: f32,
}

/// Largest `fs_out` honoured by [`MasterBus::new`] (safety net; SPEC 4.C bounds
/// the real rate at 192 kHz).
pub const FS_OUT_MAX: u32 = 768_000;

impl MasterBus {
    /// Creates a bus at rest (0 dB gain reduction).
    ///
    /// A non-finite `ceiling_db` or `master_gain_db` falls back to its default
    /// (−0.3 dBFS, 0 dB); finite values are clamped to −20..=0 and −60..=+6.
    /// `fs_out` is clamped to `1..=`[`FS_OUT_MAX`]: SPEC 4.C bounds it at
    /// 192 kHz, so the upper clamp is a safety net. Without it the release
    /// coefficient `exp(-1/(0.1*fs))` rounds to 1.0 in `f32` above ~3e8 Hz
    /// and the gain would never release.
    #[must_use]
    pub fn new(fs_out: u32, ceiling_db: f32, master_gain_db: f32) -> Self {
        let c = if ceiling_db.is_finite() {
            ceiling_db.clamp(CEILING_DB_MIN, CEILING_DB_MAX)
        } else {
            CEILING_DB_DEFAULT
        };
        let m = if master_gain_db.is_finite() {
            master_gain_db.clamp(MASTER_GAIN_DB_MIN, MASTER_GAIN_DB_MAX)
        } else {
            MASTER_GAIN_DB_DEFAULT
        };
        let fs = f64::from(fs_out.clamp(1, FS_OUT_MAX));
        Self {
            ceiling_db: c,
            master_gain_db: m,
            ceil_lin: ceiling_lin(c),
            knee_lin: db_to_lin(c - KNEE_DB / 2.0),
            master_lin: db_to_lin(m),
            release_a: (-1.0 / (RELEASE_S * fs)).exp() as f32,
            g: 0.0,
            max_gr: 0.0,
        }
    }

    /// Effective (clamped) ceiling, dBFS.
    #[must_use]
    pub fn ceiling_db(&self) -> f32 {
        self.ceiling_db
    }

    /// Effective (clamped) master gain, dB.
    #[must_use]
    pub fn master_gain_db(&self) -> f32 {
        self.master_gain_db
    }

    /// Current limiter gain `g`, dB (`<= 0`; 0 at rest).
    #[must_use]
    pub fn gain_db(&self) -> f32 {
        self.g
    }

    /// Largest gain reduction during the last [`process`](Self::process)
    /// call, as positive dB (0 if nothing was limited or the block was
    /// empty). For telemetry (SPEC 5.12).
    #[must_use]
    pub fn gain_reduction_db(&self) -> f32 {
        self.max_gr
    }

    /// Returns to rest: 0 dB gain, no reduction reported.
    pub fn reset(&mut self) {
        self.g = 0.0;
        self.max_gr = 0.0;
    }

    /// Applies master gain, limiter and hard clamp to `bus` in place.
    pub fn process(&mut self, bus: &mut [Frame]) {
        let ceil = self.ceil_lin;
        let mut max_gr = 0.0f32;
        for f in bus.iter_mut() {
            let l = sanitize(f[0]) * self.master_lin;
            let r = sanitize(f[1]) * self.master_lin;
            let peak = l.abs().max(r.abs());
            // Equivalent to `!(peak >= knee_lin)` (clippy rejects the negated
            // form): zero and NaN (impossible after sanitize) both take the
            // 0 dB branch, never the logarithm.
            let below_knee = peak < self.knee_lin || peak.is_nan();
            let (ol, or) = if below_knee && self.g == 0.0 {
                // Fast path: exactly unity, no log/pow.
                (l, r)
            } else {
                let g_t = if below_knee {
                    0.0
                } else {
                    self.target_gain(peak)
                };
                self.update_gain(g_t);
                if -self.g > max_gr {
                    max_gr = -self.g;
                }
                if self.g == 0.0 {
                    (l, r)
                } else {
                    let k = db_to_lin(self.g);
                    (l * k, r * k)
                }
            };
            f[0] = ol.clamp(-ceil, ceil);
            f[1] = or.clamp(-ceil, ceil);
        }
        self.max_gr = max_gr;
    }

    /// Static-curve target gain (dB, `<= 0`) for a finite `peak >= knee_lin`.
    fn target_gain(&self, peak: f32) -> f32 {
        let c = self.ceiling_db;
        let x = lin_to_db(peak);
        let g_t = if x > c + KNEE_DB / 2.0 {
            c - x
        } else {
            let d = x - c + KNEE_DB / 2.0;
            -(d * d) / (2.0 * KNEE_DB)
        };
        // Defence in depth: `peak` is finite and positive here, so `g_t` is
        // finite; never let a non-finite value into the state.
        if g_t.is_finite() { g_t.min(0.0) } else { 0.0 }
    }

    fn update_gain(&mut self, g_t: f32) {
        if g_t < self.g {
            self.g = g_t;
        } else {
            self.g = g_t + (self.g - g_t) * self.release_a;
            if g_t == 0.0 && self.g > -SNAP_DB {
                self.g = 0.0;
            }
        }
        if !self.g.is_finite() {
            self.g = 0.0;
        }
    }
}

/// Step 1: NaN → 0, otherwise clamp to ±`BUS_BOUND`.
fn sanitize(s: f32) -> f32 {
    if s.is_nan() {
        0.0
    } else {
        s.clamp(-BUS_BOUND, BUS_BOUND)
    }
}

/// `10^(c/20)` computed in `f64` and rounded down to `f32`, so the clamp
/// never exceeds the exact ceiling.
fn ceiling_lin(c: f32) -> f32 {
    let exact = 10f64.powf(f64::from(c) / 20.0);
    let v = exact as f32;
    if f64::from(v) > exact {
        v.next_down()
    } else {
        v
    }
}
