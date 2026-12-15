//! Arithmetic of the latency measurement tool (story `1a0079`,
//! `crates/lanmixer/examples/latency.rs`): everything that needs no device
//! or socket.
//!
//! The tool measures `L_mix`, "mix point to mix point": the time from a
//! pulse's appearance in the engine mix of a client's captured render
//! endpoint to its appearance in the engine mix of the server's output
//! endpoint, each read at a WASAPI loopback tap (SPEC §1.2, §7 M2).
//!
//! * [`pulse_value`], [`pulse_table`]: the band-limited pulse, a
//!   Blackman-windowed sinc 2 ms long with its cutoff at
//!   [`PULSE_CUTOFF_HZ`], defined in continuous time so that each side
//!   samples it at its own rate. Its spectrum ends at about 13.5 kHz, below
//!   0.4 × 44.1 kHz, so it survives the ASRC and a 44.1 ↔ 48 kHz session.
//! * [`pulse_schedule`]: pulse centres 500 ms apart with a seeded offset of
//!   up to ±50 ms ([`Rng`]).
//! * [`Detector`]: matched filter over a tap's samples, peak picking, and
//!   sub-frame location by evaluating the correlation against the
//!   continuous pulse (golden-section search), so there is no
//!   interpolation bias.
//! * [`Timeline`], [`TimelineFit`]: each tap's frames on a line of local
//!   time. A point is (cumulative frames at the end of a delivered block,
//!   the block's wake time). Wake lateness is one-sided, so the line is the
//!   lower envelope: the slope is a least-squares fit to the points nearest
//!   the envelope (the lowest 10 % of residuals in each tenth of the run,
//!   refitted four times), the intercept the lowest residual. The envelope
//!   check ([`TimelineFit::envelope_ns`]) takes the lowest point of each
//!   tenth of the run against that line, so it sees a step only when a
//!   whole tenth lies on the step's higher side. A step of ±0.3 ms or more
//!   between 10 % and 90 % of the run is always caught
//!   (`timeline_lower_envelope`; `manual_envelope_step_sweep` gave 0 misses
//!   in 400 runs per position from 10 % to 90 %). Steps of ±0.15 and
//!   ±0.2 ms are caught from 20 % to 80 %; a -0.15 or -0.2 ms step exactly
//!   at 10 % (17.8 % of runs) or a +0.15 or +0.2 ms step exactly at 90 %
//!   (18.2 %) is missed, the opposite signs are caught (a boundary effect:
//!   0 % misses at 10.2 % and 89.8 %). In the first or the last tenth only
//!   a step whose short end is the lower side is caught: a negative step
//!   in the first tenth or a positive one in the last tenth escapes (100 %
//!   of runs at 2 to 8 % and 92 to 98 %; at 9.5 %, a -0.3 ms step is missed
//!   in 36 %). The rule also flags a bowed line: a rate that changes
//!   linearly by `Δ` over a run of `T` s bows it by about `Δ·T/8`, so the
//!   run is invalid at about 1.4 ppm (rate rising) to 2.1 ppm (rate
//!   falling) over 600 s (the test's envelope: 108 µs at +1.5 ppm, 96 µs,
//!   just under the limit, at −2 ppm), and at about 28 to 42 ppm over 30 s.
//! * [`OffsetSample`], [`fit_offset`]: the clock offset between two
//!   machines, a line through the lowest-round-trip sample of each 1 s
//!   window; its uncertainty is half the lowest round trip.
//! * [`analyze`]: matching, run statistics and the validity rules, giving a
//!   [`Report`].
//! * [`Request`], [`Reply`]: the two datagrams between `probe` and
//!   `listen`.
//!
//! This module allocates freely except in the datagram codec; only
//! [`Request::decode`], [`Reply::decode`] and the two `encode` functions
//! are allocation-free.
//!
//! # Datagrams
//!
//! Not part of the lanmixer protocol (SPEC §4 does not change). All
//! integers and floats are little-endian. A datagram of any other length,
//! magic, version or kind is dropped; decoding allocates nothing and cannot
//! panic. Times are nanoseconds of the sender's `monotonic_ns` base.
//!
//! Request, [`REQUEST_LEN`] = 64 bytes, probe → listen, 20 per second:
//!
//! | Offset | Size | Field |
//! | :--- | :--- | :--- |
//! | 0 | 4 | magic `LMLT` |
//! | 4 | 1 | version, 1 |
//! | 5 | 1 | kind, 1 (request) |
//! | 6 | 2 | flags: bit 0 = the run is over |
//! | 8 | 4 | sequence number |
//! | 12 | 4 | reserved, 0 |
//! | 16 | 8 | `t1`: probe send time |
//! | 24 | 40 | reserved, 0 |
//!
//! Reply, [`REPLY_LEN`] = 224 bytes (3.5 × the request), listen → probe,
//! at most one per request:
//!
//! | Offset | Size | Field |
//! | :--- | :--- | :--- |
//! | 0 | 4 | magic `LMLT` |
//! | 4 | 1 | version, 1 |
//! | 5 | 1 | kind, 2 (reply) |
//! | 6 | 1 | detections in this reply, 0 to 8 |
//! | 7 | 1 | reserved, 0 |
//! | 8 | 4 | the request's sequence number |
//! | 12 | 4 | status bits ([`STATUS_QUIET_DONE`] and the others) |
//! | 16 | 8 | `t1`, echoed |
//! | 24 | 8 | `t2`: listen receive time |
//! | 32 | 8 | `t3`: listen send time |
//! | 40 | 4 | detections so far on the listen tap |
//! | 44 | 4 | listen tap block size, frames |
//! | 48 | 4 | listen tap nominal rate, Hz |
//! | 52 | 4 | reserved, 0 |
//! | 56 | 8 | time line slope, ns per frame (`f64`) |
//! | 64 | 8 | time line at frame 0, ns (`f64`) |
//! | 72 | 8 | time line envelope check ([`TimelineFit::envelope_ns`]), ns (`f64`) |
//! | 80 | 8 | time line residual p99, ns (`f64`) |
//! | 88 | 8 | time line residual maximum, ns (`f64`) |
//! | 96 | 8 × 16 | detections: index (`u32`), reserved (`u32`), position in frames since the tap started (`f64`) |
//!
//! A reply carries the listen side's most recent detections, newest last.
//! Peer values reach only the arithmetic and the report: a non-finite or
//! out-of-range time, slope or position makes that sample or detection
//! unused.

use std::f64::consts::PI;
use std::fmt;
use std::io::{self, Write};

/// Half the pulse length, seconds: the pulse is 2 ms long.
pub const PULSE_HALF_S: f64 = 0.001;
/// Cutoff of the pulse's windowed sinc, Hz. With the Blackman window's
/// main lobe (±1.5 kHz for 2 ms) the spectrum ends near 13.5 kHz.
pub const PULSE_CUTOFF_HZ: f64 = 12_000.0;
/// Default pulse peak level, dBFS.
pub const DEFAULT_LEVEL_DBFS: f64 = -20.0;
/// Nominal pulse spacing, seconds.
pub const PULSE_SPACING_S: f64 = 0.5;
/// Largest seeded offset added to each spacing, seconds.
pub const PULSE_JITTER_S: f64 = 0.05;
/// The first pulse centre, seconds after the pulses are armed.
pub const FIRST_PULSE_S: f64 = 0.25;
/// The last pulse centre is at least this long before the end of the run,
/// seconds.
pub const TAIL_S: f64 = 0.3;
/// Matching window around a probe pulse, ns: `[-5 ms, +250 ms)`.
pub const MATCH_BEFORE_NS: f64 = 5.0e6;
/// See [`MATCH_BEFORE_NS`].
pub const MATCH_AFTER_NS: f64 = 250.0e6;
/// Fewest matched pulses in a valid run.
pub const MIN_MATCHED: usize = 20;
/// Lowest matched fraction of the pulses sent in a valid run.
pub const MIN_MATCHED_FRACTION: f64 = 0.9;
/// Largest envelope check ([`TimelineFit::envelope_ns`]) of a time line in
/// a valid run, ns.
pub const MAX_ENVELOPE_NS: f64 = 100_000.0;
/// Largest clock-offset uncertainty in a valid run, ns.
pub const MAX_OFFSET_UNCERTAINTY_NS: f64 = 250_000.0;
/// The quiet check fails above this fraction of the expected peak.
pub const QUIET_FRACTION: f64 = 0.5;
/// A detection needs this fraction of the expected peak.
pub const DETECT_FRACTION: f64 = 0.25;
/// Largest clock drift accepted between the two machines (1000 ppm).
pub const MAX_DRIFT: f64 = 1e-3;
/// Clock-offset window, ns: one lowest-round-trip sample per window.
pub const OFFSET_WINDOW_NS: u64 = 1_000_000_000;

/// `10^(db / 20)`.
#[must_use]
pub fn db_to_amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

// ---------------------------------------------------------------------------
// Random numbers
// ---------------------------------------------------------------------------

/// SplitMix64: a small seeded generator for the pulse schedule and the
/// simulations. Not for anything secret.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// A generator with the given seed.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `[lo, hi)`.
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next_f64()
    }

    /// Exponential with the given mean.
    pub fn exponential(&mut self, mean: f64) -> f64 {
        -mean * (1.0 - self.next_f64()).ln()
    }

    /// Standard normal (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let u1 = 1.0 - self.next_f64();
        let u2 = self.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }
}

// ---------------------------------------------------------------------------
// Pulse
// ---------------------------------------------------------------------------

/// The unit-peak pulse at `t` seconds from its centre: a Blackman window
/// 2 ms long times `sinc(2 fc t)`, `fc` = [`PULSE_CUTOFF_HZ`]. Zero outside
/// `|t| < 1 ms`; 1 at `t = 0`.
#[must_use]
pub fn pulse_value(t: f64) -> f64 {
    if !t.is_finite() || t.abs() >= PULSE_HALF_S {
        return 0.0;
    }
    let r = t / PULSE_HALF_S;
    let window = 0.42 + 0.5 * (PI * r).cos() + 0.08 * (2.0 * PI * r).cos();
    let x = 2.0 * PULSE_CUTOFF_HZ * t;
    let sinc = if x == 0.0 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    };
    window * sinc
}

/// Frames on each side of the pulse centre at `rate`.
#[must_use]
pub fn pulse_half_frames(rate: u32) -> usize {
    (PULSE_HALF_S * f64::from(rate)).floor() as usize
}

/// The pulse sampled at `rate`, scaled to peak `amplitude`: `2 h + 1`
/// samples with the centre at index `h` = [`pulse_half_frames`].
#[must_use]
pub fn pulse_table(rate: u32, amplitude: f64) -> Vec<f32> {
    let h = pulse_half_frames(rate) as i64;
    let fs = f64::from(rate);
    (-h..=h)
        .map(|k| (amplitude * pulse_value(k as f64 / fs)) as f32)
        .collect()
}

/// Pulse centres in frames at `rate`, counted from the moment the pulses
/// are armed: the first at [`FIRST_PULSE_S`], then every
/// [`PULSE_SPACING_S`] ± up to [`PULSE_JITTER_S`] (seeded), the last at
/// least [`TAIL_S`] before `duration_s`.
#[must_use]
pub fn pulse_schedule(seed: u64, rate: u32, duration_s: f64) -> Vec<u64> {
    let mut rng = Rng::new(seed);
    let fs = f64::from(rate);
    let mut out = Vec::new();
    let mut t = FIRST_PULSE_S;
    while t <= duration_s - TAIL_S {
        out.push((t * fs).round() as u64);
        t += PULSE_SPACING_S + rng.uniform(-PULSE_JITTER_S, PULSE_JITTER_S);
    }
    out
}

// ---------------------------------------------------------------------------
// Detector
// ---------------------------------------------------------------------------

/// One pulse found on a tap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detection {
    /// Position of the pulse centre, frames since the tap's first sample
    /// (sub-frame).
    pub position: f64,
    /// Matched-filter output at the peak, in units of the pulse peak
    /// amplitude (a clean pulse at amplitude `a` gives `a`).
    pub peak: f64,
}

/// Streaming matched filter for the pulse at one rate.
///
/// [`push`](Self::push) takes a tap's samples (mono) in order. The filter
/// output at frame `c` is the correlation of the samples with the pulse
/// centred on `c`, normalized so that a clean pulse of amplitude `a`
/// gives `a`. A peak above the threshold that stays the largest for
/// [`HOLDOFF_S`](Self::HOLDOFF_S) is a detection, located to a fraction of
/// a frame by maximizing the correlation with the continuous pulse over
/// `[c - 1, c + 1]`.
#[derive(Debug, Clone)]
pub struct Detector {
    rate: f64,
    template: Vec<f64>,
    half: usize,
    norm: f64,
    threshold: f64,
    holdoff: u64,
    buf: Vec<f32>,
    buf_start: u64,
    next_center: u64,
    cand: Option<(u64, f64)>,
    max_abs: f64,
}

impl Detector {
    /// A detection must stay the largest output for this long, seconds.
    pub const HOLDOFF_S: f64 = 0.02;

    /// A detector at `rate` that reports peaks above `threshold` (in the
    /// units of [`Detection::peak`]).
    #[must_use]
    pub fn new(rate: u32, threshold: f64) -> Self {
        let half = pulse_half_frames(rate);
        let fs = f64::from(rate);
        let h = half as i64;
        let template: Vec<f64> = (-h..=h).map(|k| pulse_value(k as f64 / fs)).collect();
        let energy: f64 = template.iter().map(|v| v * v).sum();
        Self {
            rate: fs,
            template,
            half,
            norm: 1.0 / energy,
            threshold,
            holdoff: ((Self::HOLDOFF_S * fs).ceil() as u64).max(4),
            buf: Vec::new(),
            buf_start: 0,
            next_center: half as u64,
            cand: None,
            max_abs: 0.0,
        }
    }

    /// Frames pushed so far.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.buf_start + self.buf.len() as u64
    }

    /// Largest `|output|` since the last [`reset_max`](Self::reset_max)
    /// (the quiet check).
    #[must_use]
    pub fn max_abs(&self) -> f64 {
        self.max_abs
    }

    /// Starts a new quiet-check window.
    pub fn reset_max(&mut self) {
        self.max_abs = 0.0;
    }

    fn sample(&self, abs: u64) -> f64 {
        abs.checked_sub(self.buf_start)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| self.buf.get(i))
            .map_or(0.0, |&v| f64::from(v))
    }

    fn output_at(&self, center: u64) -> f64 {
        let first = center.saturating_sub(self.half as u64);
        let window = first
            .checked_sub(self.buf_start)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| self.buf.get(i..i + self.template.len()));
        match window {
            Some(w) => {
                let acc: f64 = w
                    .iter()
                    .zip(&self.template)
                    .map(|(&x, &p)| f64::from(x) * p)
                    .sum();
                acc * self.norm
            }
            None => 0.0,
        }
    }

    /// The correlation with the continuous pulse centred at `tau` frames.
    fn output_cont(&self, tau: f64) -> f64 {
        let reach = PULSE_HALF_S * self.rate;
        let lo = (tau - reach).ceil().max(0.0) as u64;
        let hi = (tau + reach).floor().max(0.0) as u64;
        let mut acc = 0.0;
        for n in lo..=hi {
            acc += self.sample(n) * pulse_value((n as f64 - tau) / self.rate);
        }
        acc * self.norm
    }

    fn refine(&self, center: u64) -> Detection {
        // Golden-section search for the maximum on [c - 1, c + 1]; the
        // correlation's main lobe is wider than that, so it is unimodal.
        let g = (5f64.sqrt() - 1.0) / 2.0;
        let (mut a, mut b) = (center as f64 - 1.0, center as f64 + 1.0);
        let mut x1 = b - g * (b - a);
        let mut x2 = a + g * (b - a);
        let mut f1 = self.output_cont(x1);
        let mut f2 = self.output_cont(x2);
        for _ in 0..40 {
            if f1 < f2 {
                a = x1;
                x1 = x2;
                f1 = f2;
                x2 = a + g * (b - a);
                f2 = self.output_cont(x2);
            } else {
                b = x2;
                x2 = x1;
                f2 = f1;
                x1 = b - g * (b - a);
                f1 = self.output_cont(x1);
            }
        }
        let position = (a + b) / 2.0;
        Detection {
            position,
            peak: self.output_cont(position),
        }
    }

    /// Feeds samples; appends each completed detection to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<Detection>) {
        self.buf.extend_from_slice(samples);
        let end = self.frames();
        while self.next_center + (self.half as u64) < end {
            let c = self.next_center;
            let y = self.output_at(c);
            self.max_abs = self.max_abs.max(y.abs());
            if y > self.threshold {
                match self.cand {
                    Some((_, best)) if best >= y => {}
                    _ => self.cand = Some((c, y)),
                }
            }
            if let Some((cc, _)) = self.cand
                && c >= cc + self.holdoff
            {
                out.push(self.refine(cc));
                self.cand = None;
            }
            self.next_center += 1;
        }
        // Keep what the next outputs and a pending refinement need.
        let keep_from = self
            .cand
            .map_or(self.next_center, |(cc, _)| cc.min(self.next_center))
            .saturating_sub(self.half as u64 + 2);
        let drop = keep_from.saturating_sub(self.buf_start) as usize;
        if drop > 0 && drop >= self.buf.len() / 2 {
            self.buf.drain(..drop.min(self.buf.len()));
            self.buf_start += drop as u64;
        }
    }
}

// ---------------------------------------------------------------------------
// Time line
// ---------------------------------------------------------------------------

/// A tap's delivered blocks: (cumulative frames at the end of a block, the
/// block's wake time in ns).
#[derive(Debug, Clone, Default)]
pub struct Timeline {
    origin: Option<(u64, u64)>,
    xs: Vec<f64>,
    ys: Vec<f64>,
}

/// A tap's fitted time line: the wake time of a frame position, on the
/// tap's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineFit {
    /// Nanoseconds per frame.
    pub slope_ns_per_frame: f64,
    /// The line at frame 0, ns.
    pub frame0_ns: f64,
    /// The envelope check, ns: the largest height, above the whole-run
    /// line, of the lowest point of a tenth of the run (by frames). About 0
    /// for a straight envelope. A step of the line lifts the tenths on its
    /// higher side by about the step, whatever the fit's slope absorbed,
    /// but only a whole tenth counts: a step of ±0.3 ms or more between 10
    /// % and 90 % of the run is always caught; a -0.15 or -0.2 ms step at
    /// 10 % (17.8 % of runs) or a +0.15 or +0.2 ms step at 90 % (18.2 %) is
    /// missed, the opposite signs are caught; in the first or last tenth
    /// only a step with the short end on the lower side is caught (the
    /// others escape in 100 % of runs at 2 to 8 % and 92 to 98 %). A bowed
    /// line also counts: a rate drifting by about 1.4 ppm (rising) to 2.1
    /// ppm (falling) over 600 s, or 28 to 42 ppm over 30 s. A run above
    /// [`MAX_ENVELOPE_NS`] is invalid.
    pub envelope_ns: f64,
    /// 99th percentile of the points' distance above the line, ns.
    pub resid_p99_ns: f64,
    /// Largest distance above the line, ns.
    pub resid_max_ns: f64,
    /// Points in the fit.
    pub points: usize,
}

impl TimelineFit {
    /// The time of frame position `pos` (frames since the tap started),
    /// ns.
    #[must_use]
    pub fn time_ns(&self, pos: f64) -> f64 {
        self.frame0_ns + self.slope_ns_per_frame * pos
    }

    /// The tap's rate on its own clock, frames per second.
    #[must_use]
    pub fn rate_hz(&self) -> f64 {
        1e9 / self.slope_ns_per_frame
    }

    /// True if every field is finite and the slope is that of a rate
    /// between 1 kHz and 1 MHz.
    #[must_use]
    pub fn is_sane(&self) -> bool {
        self.slope_ns_per_frame.is_finite()
            && (1_000.0..=1_000_000.0).contains(&self.slope_ns_per_frame)
            && self.frame0_ns.is_finite()
            && self.frame0_ns.abs() < 1e18
            && self.envelope_ns.is_finite()
            && self.resid_p99_ns.is_finite()
            && self.resid_max_ns.is_finite()
    }
}

/// Least-squares slope of `ys` on `xs` over `idx`.
fn ls_slope(xs: &[f64], ys: &[f64], idx: &[usize]) -> Option<f64> {
    let n = idx.len() as f64;
    if idx.len() < 2 {
        return None;
    }
    let mx = idx.iter().map(|&i| xs[i]).sum::<f64>() / n;
    let my = idx.iter().map(|&i| ys[i]).sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for &i in idx {
        let dx = xs[i] - mx;
        sxy += dx * (ys[i] - my);
        sxx += dx * dx;
    }
    (sxx > 0.0).then(|| sxy / sxx)
}

/// Lower-envelope line over `idx` (in frame order): (slope, intercept).
///
/// The slope is a least-squares fit to the points nearest the envelope:
/// the run is cut into [`SEGMENTS`] pieces and the lowest 10 % of each
/// piece's residuals (at least 2 points) are kept, so the kept points span
/// the run whatever the current slope; this is repeated
/// [`REFITS`] times. The intercept is then the lowest residual.
fn lower_line(xs: &[f64], ys: &[f64], idx: &[usize]) -> Option<(f64, f64)> {
    let mut slope = ls_slope(xs, ys, idx)?;
    let seg_len = idx.len().div_ceil(SEGMENTS).max(1);
    let mut low: Vec<usize> = Vec::with_capacity(idx.len() / 5 + 2 * SEGMENTS);
    let mut seg: Vec<(f64, usize)> = Vec::with_capacity(seg_len);
    for _ in 0..REFITS {
        low.clear();
        for chunk in idx.chunks(seg_len) {
            seg.clear();
            seg.extend(chunk.iter().map(|&i| (ys[i] - slope * xs[i], i)));
            seg.sort_by(|a, b| a.0.total_cmp(&b.0));
            let keep = (chunk.len() / 10).max(2).min(chunk.len());
            low.extend(seg.iter().take(keep).map(|&(_, i)| i));
        }
        match ls_slope(xs, ys, &low) {
            Some(s) => slope = s,
            None => break,
        }
    }
    let intercept = idx
        .iter()
        .map(|&i| ys[i] - slope * xs[i])
        .fold(f64::INFINITY, f64::min);
    Some((slope, intercept))
}

/// Pieces of a run in the envelope check ([`TimelineFit::envelope_ns`]).
const ENVELOPE_PIECES: usize = 10;
/// Pieces of a run in the lower-envelope fit.
const SEGMENTS: usize = 10;
/// Refits in the lower-envelope fit.
const REFITS: usize = 4;

impl Timeline {
    /// An empty time line.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a block that ended at cumulative frame `end_frame` and was
    /// delivered at `ts_ns`.
    pub fn push(&mut self, end_frame: u64, ts_ns: u64) {
        let (f0, t0) = *self.origin.get_or_insert((end_frame, ts_ns));
        self.xs.push(end_frame as f64 - f0 as f64);
        self.ys.push(ts_ns as f64 - t0 as f64);
    }

    /// Points so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.xs.len()
    }

    /// True if there are no points.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.xs.is_empty()
    }

    /// Fits the line; `None` with fewer than 16 points or no frame span.
    #[must_use]
    pub fn fit(&self) -> Option<TimelineFit> {
        let (f0, t0) = self.origin?;
        let n = self.xs.len();
        if n < 16 {
            return None;
        }
        let all: Vec<usize> = (0..n).collect();
        let (slope, intercept) = lower_line(&self.xs, &self.ys, &all)?;
        // Each tenth of the run (by frames): its lowest point's height
        // above the whole-run line. A straight envelope gives about 0 in
        // every tenth; a step anywhere lifts the tenths on its higher side.
        let x_lo = self.xs.iter().copied().fold(f64::INFINITY, f64::min);
        let x_hi = self.xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let span = (x_hi - x_lo).max(f64::MIN_POSITIVE);
        let mut tenth_min = [f64::INFINITY; ENVELOPE_PIECES];
        for (&x, &y) in self.xs.iter().zip(&self.ys) {
            let k =
                (((x - x_lo) / span * ENVELOPE_PIECES as f64) as usize).min(ENVELOPE_PIECES - 1);
            tenth_min[k] = tenth_min[k].min(y - slope * x - intercept);
        }
        let envelope_ns = tenth_min
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        let mut resid: Vec<f64> = all
            .iter()
            .map(|&i| self.ys[i] - slope * self.xs[i] - intercept)
            .collect();
        resid.sort_by(f64::total_cmp);
        Some(TimelineFit {
            slope_ns_per_frame: slope,
            frame0_ns: t0 as f64 + intercept - slope * f0 as f64,
            envelope_ns,
            resid_p99_ns: percentile_sorted(&resid, 0.99),
            resid_max_ns: resid.last().copied().unwrap_or(0.0),
            points: n,
        })
    }
}

/// Linear-interpolated percentile `q` in `[0, 1]` of sorted values; 0 for
/// an empty slice.
#[must_use]
pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    match sorted.len() {
        0 => 0.0,
        1 => sorted[0],
        n => {
            let pos = q.clamp(0.0, 1.0) * (n - 1) as f64;
            let i = pos.floor() as usize;
            let j = (i + 1).min(n - 1);
            let f = pos - i as f64;
            sorted[i] + (sorted[j] - sorted[i]) * f
        }
    }
}

// ---------------------------------------------------------------------------
// Clock offset
// ---------------------------------------------------------------------------

/// One time exchange: `t1` probe send, `t2` listen receive, `t3` listen
/// send, `t4` probe receive, each in ns on its own side's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetSample {
    /// Probe send time.
    pub t1: u64,
    /// Listen receive time.
    pub t2: u64,
    /// Listen send time.
    pub t3: u64,
    /// Probe receive time.
    pub t4: u64,
}

impl OffsetSample {
    /// (probe midpoint ns, listen − probe offset ns, round trip ns), or
    /// `None` when the times are out of order or a round trip or hold is
    /// 1 s or more (the sample is unused).
    #[must_use]
    pub fn eval(&self) -> Option<(f64, f64, f64)> {
        let (t1, t2, t3, t4) = (
            i128::from(self.t1),
            i128::from(self.t2),
            i128::from(self.t3),
            i128::from(self.t4),
        );
        let hold = t3 - t2;
        let elapsed = t4 - t1;
        let rtt = elapsed - hold;
        if hold < 0 || elapsed < 0 || rtt < 0 || hold >= 1_000_000_000 || rtt >= 1_000_000_000 {
            return None;
        }
        let offset = ((t2 - t1) + (t3 - t4)) as f64 / 2.0;
        let mid = (t1 + t4) as f64 / 2.0;
        Some((mid, offset, rtt as f64))
    }
}

/// The fitted clock offset, listen − probe, as a line in probe time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffsetFit {
    /// Reference probe time, ns.
    pub ref_ns: f64,
    /// Offset at `ref_ns`, ns.
    pub offset_ns: f64,
    /// Offset change per probe ns (the drift; 50 ppm is 5e-5).
    pub drift: f64,
    /// The lowest round trip of all samples, ns.
    pub min_rtt_ns: f64,
    /// Windows in the fit.
    pub windows: usize,
}

impl OffsetFit {
    /// Half the lowest round trip, ns.
    #[must_use]
    pub fn uncertainty_ns(&self) -> f64 {
        self.min_rtt_ns / 2.0
    }

    /// Offset (listen − probe) at probe time `probe_ns`.
    #[must_use]
    pub fn offset_at(&self, probe_ns: f64) -> f64 {
        self.offset_ns + self.drift * (probe_ns - self.ref_ns)
    }

    /// The probe time of listen time `listen_ns`.
    #[must_use]
    pub fn to_probe_ns(&self, listen_ns: f64) -> f64 {
        (listen_ns - self.offset_ns + self.drift * self.ref_ns) / (1.0 + self.drift)
    }
}

/// Fits the offset line through the lowest-round-trip sample of each
/// `window_ns` window (windows whose best round trip is more than twice
/// the lowest plus 50 µs are left out, and so are windows whose offset
/// implies a drift above [`MAX_DRIFT`] from the median window). `None`
/// without a usable sample, when that bound leaves out most windows, or
/// when the fitted drift is above [`MAX_DRIFT`].
#[must_use]
pub fn fit_offset(samples: &[OffsetSample], window_ns: u64) -> Option<OffsetFit> {
    let mut usable: Vec<(f64, f64, f64)> = samples.iter().filter_map(OffsetSample::eval).collect();
    if usable.is_empty() || window_ns == 0 {
        return None;
    }
    usable.sort_by(|a, b| a.0.total_cmp(&b.0));
    let first = usable[0].0;
    let min_rtt = usable.iter().map(|s| s.2).fold(f64::INFINITY, f64::min);
    let w = window_ns as f64;
    let mut best: Vec<(f64, f64, f64)> = Vec::new();
    let mut current: Option<(u64, (f64, f64, f64))> = None;
    for s in usable {
        let key = ((s.0 - first) / w).floor() as u64;
        match current {
            Some((k, b)) if k == key => {
                if s.2 < b.2 {
                    current = Some((k, s));
                }
            }
            Some((_, b)) => {
                best.push(b);
                current = Some((key, s));
            }
            None => current = Some((key, s)),
        }
    }
    if let Some((_, b)) = current {
        best.push(b);
    }
    best.retain(|s| s.2 <= 2.0 * min_rtt + 50_000.0);
    // Drift bound: a window whose offset is further from the median
    // window's than |drift| <= MAX_DRIFT (plus 1 ms) allows is unused; a
    // peer can put any t2, t3 in its replies.
    let mut by_offset: Vec<(f64, f64, f64)> = best.clone();
    by_offset.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (tm, om, _) = by_offset[by_offset.len() / 2];
    let windows = best.len();
    best.retain(|s| (s.1 - om).abs() <= MAX_DRIFT * (s.0 - tm).abs() + 1_000_000.0);
    if 2 * best.len() < windows {
        // Most windows disagree with each other beyond the bound.
        return None;
    }
    let n = best.len() as f64;
    let mx = best.iter().map(|s| s.0).sum::<f64>() / n;
    let my = best.iter().map(|s| s.1).sum::<f64>() / n;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for s in &best {
        sxy += (s.0 - mx) * (s.1 - my);
        sxx += (s.0 - mx) * (s.0 - mx);
    }
    let drift = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    if !(drift.is_finite() && drift.abs() <= MAX_DRIFT && my.is_finite()) {
        return None;
    }
    Some(OffsetFit {
        ref_ns: mx,
        offset_ns: my,
        drift,
        min_rtt_ns: min_rtt,
        windows: best.len(),
    })
}

// ---------------------------------------------------------------------------
// Analysis
// ---------------------------------------------------------------------------

/// Which tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The probe tap (the client's captured endpoint).
    Probe,
    /// The listen tap (the server's output endpoint).
    Listen,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Probe => "probe",
            Self::Listen => "listen",
        })
    }
}

/// Why a run is invalid.
#[derive(Debug, Clone, PartialEq)]
pub enum Invalid {
    /// The tap was not quiet before the first pulse.
    QuietCheck(Side),
    /// The capture reported a discontinuity during the run.
    Discontinuity(Side),
    /// Blocks did not fit the capture ring (count).
    RingOverflow(Side, u64),
    /// No time line could be fitted.
    NoTimeline(Side),
    /// A tenth of the time line's lower envelope is more than 0.1 ms above
    /// the whole-run line (ns): a step of the line.
    TimelineEnvelope(Side, f64),
    /// No usable time exchange with the listen side.
    NoOffset,
    /// Half the lowest round trip is above 0.25 ms (ns).
    OffsetUncertainty(f64),
    /// Fewer than [`MIN_MATCHED`] pulses matched.
    TooFewMatched(usize),
    /// Under 90 % of the pulses sent matched (matched, sent).
    LowMatchRate(usize, u64),
    /// Something else, said in words (a device error, a lost peer).
    Other(String),
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QuietCheck(s) => write!(
                f,
                "quiet check failed on the {s} tap: other audio would hide the pulses; stop \
                 other playback on that endpoint and retry"
            ),
            Self::Discontinuity(s) => write!(f, "the {s} capture reported a discontinuity"),
            Self::RingOverflow(s, n) => write!(f, "{n} {s} blocks did not fit the capture ring"),
            Self::NoTimeline(s) => write!(f, "no time line for the {s} tap"),
            Self::TimelineEnvelope(s, ns) => write!(
                f,
                "the {s} time line's lower envelope is {:.3} ms off a straight line \
                 (a step of the line during the run)",
                ns / 1e6
            ),
            Self::NoOffset => f.write_str("no usable time exchange with the listen side"),
            Self::OffsetUncertainty(ns) => write!(
                f,
                "clock offset uncertainty {:.3} ms is above 0.25 ms",
                ns / 1e6
            ),
            Self::TooFewMatched(n) => write!(f, "only {n} pulses matched (need {MIN_MATCHED})"),
            Self::LowMatchRate(m, s) => write!(f, "only {m} of {s} pulses matched (need 90 %)"),
            Self::Other(text) => f.write_str(text),
        }
    }
}

/// One tap's inputs to [`analyze`].
#[derive(Debug, Clone, Default)]
pub struct TapInput {
    /// Detected pulse positions, frames since the tap started.
    pub detections: Vec<f64>,
    /// The tap's time line.
    pub fit: Option<TimelineFit>,
    /// The tap's nominal rate, Hz.
    pub nominal_rate: u32,
    /// The tap's block size, frames.
    pub block_frames: u32,
    /// The quiet check failed.
    pub quiet_failed: bool,
    /// The capture reported a discontinuity during the run.
    pub discontinuity: bool,
    /// Blocks that did not fit the capture ring.
    pub overflows: u64,
}

/// How the two taps' clocks relate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClockInput {
    /// One process, one clock.
    Local,
    /// Two machines; the fitted offset, if any.
    Remote(Option<OffsetFit>),
}

/// Everything [`analyze`] needs.
#[derive(Debug, Clone)]
pub struct RunInput {
    /// Pulses the probe played.
    pub pulses_sent: u64,
    /// The probe tap.
    pub probe: TapInput,
    /// The listen tap.
    pub listen: TapInput,
    /// The clocks.
    pub clock: ClockInput,
    /// Reasons found outside the arithmetic (device errors).
    pub extra: Vec<Invalid>,
}

/// One matched pulse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatchRow {
    /// Index of the probe-side detection.
    pub pulse: usize,
    /// Probe detection time, probe clock, ns.
    pub probe_ns: f64,
    /// Listen detection time, listen clock, ns.
    pub listen_ns: f64,
    /// Offset (listen − probe) applied, ns.
    pub offset_ns: f64,
    /// `L_mix`, ns.
    pub l_mix_ns: f64,
}

/// `L_mix` statistics over the matched pulses, ns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// Median.
    pub median_ns: f64,
    /// Minimum.
    pub min_ns: f64,
    /// Maximum.
    pub max_ns: f64,
    /// Half the 5th to 95th percentile range.
    pub half_p5_p95_ns: f64,
}

/// One tap in the summary.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapSummary {
    /// Pulses detected.
    pub detected: usize,
    /// Nominal rate, Hz.
    pub nominal_rate: u32,
    /// Fitted rate on the tap's clock, Hz.
    pub rate_hz: Option<f64>,
    /// Block size, frames.
    pub block_frames: u32,
    /// Fit residual p99, ns.
    pub resid_p99_ns: Option<f64>,
    /// Fit residual maximum, ns.
    pub resid_max_ns: Option<f64>,
    /// Envelope check ([`TimelineFit::envelope_ns`]), ns.
    pub envelope_ns: Option<f64>,
}

/// The result of a run.
#[derive(Debug, Clone)]
pub struct Report {
    /// Pulses the probe played.
    pub pulses_sent: u64,
    /// The probe tap.
    pub probe: TapSummary,
    /// The listen tap.
    pub listen: TapSummary,
    /// Matched pulses.
    pub rows: Vec<MatchRow>,
    /// Statistics, when anything matched.
    pub stats: Option<Stats>,
    /// `None` for `local`; otherwise (lowest round trip, uncertainty), ns.
    pub clock: Option<(f64, f64)>,
    /// Empty for a valid run.
    pub invalid: Vec<Invalid>,
}

fn tap_summary(t: &TapInput) -> TapSummary {
    TapSummary {
        detected: t.detections.len(),
        nominal_rate: t.nominal_rate,
        rate_hz: t.fit.map(|f| f.rate_hz()),
        block_frames: t.block_frames,
        resid_p99_ns: t.fit.map(|f| f.resid_p99_ns),
        resid_max_ns: t.fit.map(|f| f.resid_max_ns),
        envelope_ns: t.fit.map(|f| f.envelope_ns),
    }
}

fn tap_checks(side: Side, t: &TapInput, out: &mut Vec<Invalid>) {
    if t.quiet_failed {
        out.push(Invalid::QuietCheck(side));
    }
    if t.discontinuity {
        out.push(Invalid::Discontinuity(side));
    }
    if t.overflows > 0 {
        out.push(Invalid::RingOverflow(side, t.overflows));
    }
    match t.fit {
        None => out.push(Invalid::NoTimeline(side)),
        Some(f) if !f.is_sane() => out.push(Invalid::NoTimeline(side)),
        Some(f) if f.envelope_ns > MAX_ENVELOPE_NS => {
            out.push(Invalid::TimelineEnvelope(side, f.envelope_ns));
        }
        Some(_) => {}
    }
}

/// Probe-clock times of listen detections, with the offset applied at
/// each: (listen ns on the listen clock, probe-clock ns, offset ns).
fn listen_times(listen: &TapInput, clock: ClockInput) -> Vec<(f64, f64, f64)> {
    let Some(fit) = listen.fit.filter(TimelineFit::is_sane) else {
        return Vec::new();
    };
    listen
        .detections
        .iter()
        .filter(|p| p.is_finite() && **p >= 0.0 && **p < 1e13)
        .map(|&p| {
            let l = fit.time_ns(p);
            match clock {
                ClockInput::Local => (l, l, 0.0),
                ClockInput::Remote(Some(o)) => {
                    let pt = o.to_probe_ns(l);
                    (l, pt, o.offset_at(pt))
                }
                ClockInput::Remote(None) => (l, f64::NAN, f64::NAN),
            }
        })
        .filter(|t| t.1.is_finite())
        .collect()
}

/// Matches each probe time to the listen times in
/// `[probe − 5 ms, probe + 250 ms)`: exactly one candidate matches, none
/// or several leave the pulse unmatched. Returns (probe index, listen
/// index) pairs.
#[must_use]
pub fn match_pulses(probe_ns: &[f64], listen_ns: &[f64]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, &p) in probe_ns.iter().enumerate() {
        let mut found = None;
        let mut count = 0;
        for (j, &l) in listen_ns.iter().enumerate() {
            let d = l - p;
            if (-MATCH_BEFORE_NS..MATCH_AFTER_NS).contains(&d) {
                count += 1;
                found = Some(j);
            }
        }
        if let (1, Some(j)) = (count, found) {
            out.push((i, j));
        }
    }
    out
}

/// Statistics of a set of values; `None` if empty.
#[must_use]
pub fn stats(values: &[f64]) -> Option<Stats> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    Some(Stats {
        median_ns: percentile_sorted(&v, 0.5),
        min_ns: v[0],
        max_ns: v[v.len() - 1],
        half_p5_p95_ns: (percentile_sorted(&v, 0.95) - percentile_sorted(&v, 0.05)) / 2.0,
    })
}

/// Matches the pulses, computes `L_mix` and applies the validity rules.
#[must_use]
pub fn analyze(input: &RunInput) -> Report {
    let mut invalid = input.extra.clone();
    tap_checks(Side::Probe, &input.probe, &mut invalid);
    tap_checks(Side::Listen, &input.listen, &mut invalid);
    let clock = match input.clock {
        ClockInput::Local => None,
        ClockInput::Remote(None) => {
            invalid.push(Invalid::NoOffset);
            None
        }
        ClockInput::Remote(Some(o)) => {
            if o.uncertainty_ns() > MAX_OFFSET_UNCERTAINTY_NS {
                invalid.push(Invalid::OffsetUncertainty(o.uncertainty_ns()));
            }
            Some((o.min_rtt_ns, o.uncertainty_ns()))
        }
    };
    let probe_times: Vec<f64> = match input.probe.fit.filter(TimelineFit::is_sane) {
        Some(f) => input
            .probe
            .detections
            .iter()
            .map(|&p| f.time_ns(p))
            .collect(),
        None => Vec::new(),
    };
    let listen = listen_times(&input.listen, input.clock);
    let listen_probe: Vec<f64> = listen.iter().map(|t| t.1).collect();
    let rows: Vec<MatchRow> = match_pulses(&probe_times, &listen_probe)
        .into_iter()
        .map(|(i, j)| {
            let (l, lp, off) = listen[j];
            MatchRow {
                pulse: i,
                probe_ns: probe_times[i],
                listen_ns: l,
                offset_ns: off,
                l_mix_ns: lp - probe_times[i],
            }
        })
        .collect();
    let matched = rows.len();
    if matched < MIN_MATCHED {
        invalid.push(Invalid::TooFewMatched(matched));
    }
    if (matched as f64) < MIN_MATCHED_FRACTION * input.pulses_sent as f64 {
        invalid.push(Invalid::LowMatchRate(matched, input.pulses_sent));
    }
    let l: Vec<f64> = rows.iter().map(|r| r.l_mix_ns).collect();
    Report {
        pulses_sent: input.pulses_sent,
        probe: tap_summary(&input.probe),
        listen: tap_summary(&input.listen),
        stats: stats(&l),
        rows,
        clock,
        invalid,
    }
}

fn ms(ns: f64) -> f64 {
    ns / 1e6
}

impl Report {
    /// True if no validity rule failed.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.invalid.is_empty()
    }

    /// The `valid` or `invalid: <reasons>` line.
    #[must_use]
    pub fn verdict(&self) -> String {
        if self.is_valid() {
            "valid".to_owned()
        } else {
            let reasons: Vec<String> = self.invalid.iter().map(ToString::to_string).collect();
            format!("invalid: {}", reasons.join("; "))
        }
    }

    /// Writes the summary.
    ///
    /// # Errors
    ///
    /// Any error of `w`.
    pub fn write_summary(&self, w: &mut dyn Write) -> io::Result<()> {
        let matched = self.rows.len();
        let pct = if self.pulses_sent > 0 {
            100.0 * matched as f64 / self.pulses_sent as f64
        } else {
            0.0
        };
        writeln!(
            w,
            "pulses: sent {}, detected probe {} listen {}, matched {} ({pct:.1} %)",
            self.pulses_sent, self.probe.detected, self.listen.detected, matched
        )?;
        match self.stats {
            Some(s) => writeln!(
                w,
                "L_mix ms: median {:.3}, min {:.3}, max {:.3}, half 5-95 % range {:.3}",
                ms(s.median_ns),
                ms(s.min_ns),
                ms(s.max_ns),
                ms(s.half_p5_p95_ns)
            )?,
            None => writeln!(w, "L_mix ms: no matched pulses")?,
        }
        for (name, t) in [("probe", &self.probe), ("listen", &self.listen)] {
            let rate = t
                .rate_hz
                .map_or_else(|| "-".to_owned(), |r| format!("{r:.3}"));
            let fit = match (t.resid_p99_ns, t.resid_max_ns, t.envelope_ns) {
                (Some(p), Some(m), Some(e)) => format!(
                    "p99 {:.3} ms, max {:.3} ms, envelope {:.3} ms",
                    ms(p),
                    ms(m),
                    ms(e)
                ),
                _ => "-".to_owned(),
            };
            writeln!(
                w,
                "{name} tap: rate {rate} Hz (nominal {}), block {} frames, fit residual {fit}",
                t.nominal_rate, t.block_frames
            )?;
        }
        match self.clock {
            None => writeln!(
                w,
                "clock: local (one clock), lowest round trip 0, offset uncertainty 0"
            )?,
            Some((rtt, unc)) => writeln!(
                w,
                "clock: lowest round trip {:.3} ms, offset uncertainty {:.3} ms",
                ms(rtt),
                ms(unc)
            )?,
        }
        writeln!(w, "{}", self.verdict())
    }

    /// Writes one CSV line per matched pulse, with a header: pulse index,
    /// probe time, listen time, offset and `L_mix`, all in ms.
    ///
    /// # Errors
    ///
    /// Any error of `w`.
    pub fn write_csv(&self, w: &mut dyn Write) -> io::Result<()> {
        writeln!(w, "pulse,probe_ms,listen_ms,offset_ms,l_mix_ms")?;
        for r in &self.rows {
            writeln!(
                w,
                "{},{:.6},{:.6},{:.6},{:.6}",
                r.pulse,
                ms(r.probe_ns),
                ms(r.listen_ns),
                ms(r.offset_ns),
                ms(r.l_mix_ns)
            )?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Datagrams
// ---------------------------------------------------------------------------

/// Datagram magic.
pub const MAGIC: [u8; 4] = *b"LMLT";
/// Datagram version.
pub const VERSION: u8 = 1;
/// Request kind.
pub const KIND_REQUEST: u8 = 1;
/// Reply kind.
pub const KIND_REPLY: u8 = 2;
/// Request length, bytes.
pub const REQUEST_LEN: usize = 64;
/// Reply length, bytes.
pub const REPLY_LEN: usize = 224;
/// Most detections in one reply.
pub const MAX_REPLY_DETECTIONS: usize = 8;
/// Request flag: the run is over.
pub const FLAG_END: u16 = 1;
/// Status: the listen side's quiet check is done.
pub const STATUS_QUIET_DONE: u32 = 1;
/// Status: the listen side's quiet check failed.
pub const STATUS_QUIET_FAILED: u32 = 2;
/// Status: the listen capture reported a discontinuity.
pub const STATUS_DISCONTINUITY: u32 = 4;
/// Status: a listen block did not fit the capture ring.
pub const STATUS_OVERFLOW: u32 = 8;
/// Status: the listen capture failed.
pub const STATUS_FAULT: u32 = 16;

/// Why a datagram was dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Not the expected length.
    Length,
    /// Wrong magic.
    Magic,
    /// Wrong version.
    Version,
    /// Wrong kind.
    Kind,
    /// More than [`MAX_REPLY_DETECTIONS`] detections.
    Count,
}

fn rd_u16(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2)
        .and_then(|s| <[u8; 2]>::try_from(s).ok())
        .map_or(0, u16::from_le_bytes)
}

fn rd_u32(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map_or(0, u32::from_le_bytes)
}

fn rd_u64(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8)
        .and_then(|s| <[u8; 8]>::try_from(s).ok())
        .map_or(0, u64::from_le_bytes)
}

fn rd_f64(b: &[u8], at: usize) -> f64 {
    f64::from_bits(rd_u64(b, at))
}

fn wr(b: &mut [u8], at: usize, bytes: &[u8]) {
    if let Some(dst) = b.get_mut(at..at + bytes.len()) {
        dst.copy_from_slice(bytes);
    }
}

fn check_header(b: &[u8], len: usize, kind: u8) -> Result<(), DecodeError> {
    if b.len() != len {
        return Err(DecodeError::Length);
    }
    if b.get(0..4) != Some(&MAGIC[..]) {
        return Err(DecodeError::Magic);
    }
    if b.get(4) != Some(&VERSION) {
        return Err(DecodeError::Version);
    }
    if b.get(5) != Some(&kind) {
        return Err(DecodeError::Kind);
    }
    Ok(())
}

/// The probe's time request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Request {
    /// Flags ([`FLAG_END`]).
    pub flags: u16,
    /// Sequence number.
    pub seq: u32,
    /// Probe send time, ns.
    pub t1: u64,
}

impl Request {
    /// Encodes the request.
    #[must_use]
    pub fn encode(&self) -> [u8; REQUEST_LEN] {
        let mut b = [0u8; REQUEST_LEN];
        wr(&mut b, 0, &MAGIC);
        wr(&mut b, 4, &[VERSION, KIND_REQUEST]);
        wr(&mut b, 6, &self.flags.to_le_bytes());
        wr(&mut b, 8, &self.seq.to_le_bytes());
        wr(&mut b, 16, &self.t1.to_le_bytes());
        b
    }

    /// Decodes a request.
    ///
    /// # Errors
    ///
    /// A [`DecodeError`] for any datagram that is not a request.
    pub fn decode(b: &[u8]) -> Result<Self, DecodeError> {
        check_header(b, REQUEST_LEN, KIND_REQUEST)?;
        Ok(Self {
            flags: rd_u16(b, 6),
            seq: rd_u32(b, 8),
            t1: rd_u64(b, 16),
        })
    }
}

/// One detection in a reply.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WireDetection {
    /// The listen side's detection index.
    pub index: u32,
    /// Position, frames since the listen tap started.
    pub position: f64,
}

/// The listen side's reply.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reply {
    /// The request's sequence number.
    pub seq: u32,
    /// Status bits.
    pub status: u32,
    /// The request's `t1`.
    pub t1: u64,
    /// Listen receive time, ns.
    pub t2: u64,
    /// Listen send time, ns.
    pub t3: u64,
    /// Detections so far on the listen tap.
    pub detections_total: u32,
    /// Listen tap block size, frames.
    pub block_frames: u32,
    /// Listen tap nominal rate, Hz.
    pub sample_rate: u32,
    /// Listen time line slope, ns per frame.
    pub slope_ns_per_frame: f64,
    /// Listen time line at frame 0, ns.
    pub frame0_ns: f64,
    /// Listen time line envelope check, ns.
    pub envelope_ns: f64,
    /// Listen fit residual p99, ns.
    pub resid_p99_ns: f64,
    /// Listen fit residual maximum, ns.
    pub resid_max_ns: f64,
    /// Detections in this reply (0 to 8).
    pub count: u8,
    /// The detections; only the first `count` are meaningful.
    pub detections: [WireDetection; MAX_REPLY_DETECTIONS],
}

impl Reply {
    /// The listen time line, if the reply carries a sane one (a slope of 0
    /// means none yet).
    #[must_use]
    pub fn fit(&self) -> Option<TimelineFit> {
        let f = TimelineFit {
            slope_ns_per_frame: self.slope_ns_per_frame,
            frame0_ns: self.frame0_ns,
            envelope_ns: self.envelope_ns,
            resid_p99_ns: self.resid_p99_ns,
            resid_max_ns: self.resid_max_ns,
            points: 0,
        };
        f.is_sane().then_some(f)
    }

    /// The detections carried (at most 8).
    #[must_use]
    pub fn carried(&self) -> &[WireDetection] {
        let n = usize::from(self.count).min(MAX_REPLY_DETECTIONS);
        self.detections.get(..n).unwrap_or(&[])
    }

    /// Encodes the reply (a `count` above 8 is written as 8).
    #[must_use]
    pub fn encode(&self) -> [u8; REPLY_LEN] {
        let mut b = [0u8; REPLY_LEN];
        let count = self.count.min(MAX_REPLY_DETECTIONS as u8);
        wr(&mut b, 0, &MAGIC);
        wr(&mut b, 4, &[VERSION, KIND_REPLY, count]);
        wr(&mut b, 8, &self.seq.to_le_bytes());
        wr(&mut b, 12, &self.status.to_le_bytes());
        wr(&mut b, 16, &self.t1.to_le_bytes());
        wr(&mut b, 24, &self.t2.to_le_bytes());
        wr(&mut b, 32, &self.t3.to_le_bytes());
        wr(&mut b, 40, &self.detections_total.to_le_bytes());
        wr(&mut b, 44, &self.block_frames.to_le_bytes());
        wr(&mut b, 48, &self.sample_rate.to_le_bytes());
        wr(&mut b, 56, &self.slope_ns_per_frame.to_le_bytes());
        wr(&mut b, 64, &self.frame0_ns.to_le_bytes());
        wr(&mut b, 72, &self.envelope_ns.to_le_bytes());
        wr(&mut b, 80, &self.resid_p99_ns.to_le_bytes());
        wr(&mut b, 88, &self.resid_max_ns.to_le_bytes());
        for (k, d) in self.detections.iter().take(usize::from(count)).enumerate() {
            let at = 96 + 16 * k;
            wr(&mut b, at, &d.index.to_le_bytes());
            wr(&mut b, at + 8, &d.position.to_le_bytes());
        }
        b
    }

    /// Decodes a reply.
    ///
    /// # Errors
    ///
    /// A [`DecodeError`] for any datagram that is not a reply.
    pub fn decode(b: &[u8]) -> Result<Self, DecodeError> {
        check_header(b, REPLY_LEN, KIND_REPLY)?;
        let count = b.get(6).copied().unwrap_or(u8::MAX);
        if usize::from(count) > MAX_REPLY_DETECTIONS {
            return Err(DecodeError::Count);
        }
        let mut detections = [WireDetection::default(); MAX_REPLY_DETECTIONS];
        for (k, d) in detections.iter_mut().take(usize::from(count)).enumerate() {
            let at = 96 + 16 * k;
            *d = WireDetection {
                index: rd_u32(b, at),
                position: rd_f64(b, at + 8),
            };
        }
        Ok(Self {
            seq: rd_u32(b, 8),
            status: rd_u32(b, 12),
            t1: rd_u64(b, 16),
            t2: rd_u64(b, 24),
            t3: rd_u64(b, 32),
            detections_total: rd_u32(b, 40),
            block_frames: rd_u32(b, 44),
            sample_rate: rd_u32(b, 48),
            slope_ns_per_frame: rd_f64(b, 56),
            frame0_ns: rd_f64(b, 64),
            envelope_ns: rd_f64(b, 72),
            resid_p99_ns: rd_f64(b, 80),
            resid_max_ns: rd_f64(b, 88),
            count,
            detections,
        })
    }
}

// ---------------------------------------------------------------------------
// Tests (at module level, so their names are `latency::<name>`)
// ---------------------------------------------------------------------------

/// Test helpers: a windowed-sinc rate change and the run simulation.
#[cfg(test)]
mod sim {
    use super::*;

    /// Resamples `x` from `from` to `to` Hz with a Blackman-windowed sinc
    /// (cutoff 0.45 × the lower rate, ±32 input taps at the lower rate),
    /// with zero delay: output frame `m` is input time `m · from / to`.
    pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
        let ratio = f64::from(from) / f64::from(to);
        let fc = 0.45 * f64::from(from.min(to)) / f64::from(from); // cycles per input sample
        let reach = 32.0 * (f64::from(from) / f64::from(from.min(to)));
        let n_out = (x.len() as f64 / ratio).floor() as usize;
        (0..n_out)
            .map(|m| {
                let u = m as f64 * ratio;
                let lo = (u - reach).ceil().max(0.0) as usize;
                let hi = ((u + reach).floor() as usize).min(x.len().saturating_sub(1));
                let mut acc = 0.0;
                for (n, &v) in x.iter().enumerate().take(hi + 1).skip(lo) {
                    let d = n as f64 - u;
                    let r = d / reach;
                    let w = 0.42 + 0.5 * (PI * r).cos() + 0.08 * (2.0 * PI * r).cos();
                    let a = 2.0 * fc * d;
                    let s = if a == 0.0 {
                        1.0
                    } else {
                        (PI * a).sin() / (PI * a)
                    };
                    acc += f64::from(v) * 2.0 * fc * s * w;
                }
                acc as f32
            })
            .collect()
    }

    /// A pulse of peak `amp` centred at fractional frame `pos` in `len`
    /// frames at `rate`.
    pub fn pulse_at(len: usize, rate: u32, pos: f64, amp: f64) -> Vec<f32> {
        (0..len)
            .map(|n| (amp * pulse_value((n as f64 - pos) / f64::from(rate))) as f32)
            .collect()
    }

    /// One-sided wake lateness, ns: mostly small, some up to 2 ms.
    pub fn lateness(rng: &mut Rng) -> f64 {
        if rng.next_f64() < 0.7 {
            rng.exponential(150_000.0).min(2_000_000.0)
        } else {
            rng.uniform(0.0, 2_000_000.0)
        }
    }

    /// Time-line points of a tap: blocks of `block` frames at `rate_act`
    /// frames per second of the tap's clock, the first block starting at
    /// `t0_ns`; one-sided lateness; 5 % of blocks are delivered in the
    /// next block's wake. `step = Some((at_s, ns))` adds `ns` to the true
    /// line from `at_s` seconds on.
    pub fn timeline(
        rng: &mut Rng,
        block: u32,
        rate_act: f64,
        t0_ns: f64,
        dur_s: f64,
        step: Option<(f64, f64)>,
    ) -> Timeline {
        let truth = |f: f64| {
            let t = f / rate_act;
            let s = match step {
                Some((at, ns)) if t >= at => ns,
                _ => 0.0,
            };
            t0_ns + t * 1e9 + s
        };
        let blocks = (dur_s * rate_act / f64::from(block)) as u64;
        let mut tl = Timeline::new();
        let mut k = 0;
        while k < blocks {
            let end = f64::from(block) * (k + 1) as f64;
            if rng.next_f64() < 0.05 && k + 1 < blocks {
                // Two blocks in one wake: both stamped at the later one's.
                let end2 = end + f64::from(block);
                let ts = truth(end2) + lateness(rng);
                tl.push(end as u64, ts as u64);
                tl.push(end2 as u64, ts as u64);
                k += 2;
            } else {
                let ts = truth(end) + lateness(rng);
                tl.push(end as u64, ts as u64);
                k += 1;
            }
        }
        tl
    }

    /// Time exchanges over `dur_s` at 20 per second: the listen clock is
    /// `theta0 + (1 + drift) t`; forward delay 40 µs + jitter (heavy),
    /// back 60 µs + jitter (light), hold 20 to 200 µs.
    pub fn exchanges(
        rng: &mut Rng,
        theta0: f64,
        drift: f64,
        dur_s: f64,
        base_ns: (f64, f64),
    ) -> Vec<OffsetSample> {
        let listen = |t: f64| theta0 + (1.0 + drift) * t;
        let mut out = Vec::new();
        let mut t1 = 1e9;
        while t1 < 1e9 + dur_s * 1e9 {
            let df = base_ns.0
                + if rng.next_f64() < 0.3 {
                    rng.exponential(400_000.0)
                } else {
                    rng.exponential(30_000.0)
                };
            let db = base_ns.1 + rng.exponential(20_000.0);
            let hold = rng.uniform(20_000.0, 200_000.0);
            let t2 = listen(t1 + df);
            let t3 = t2 + hold;
            let t4 = t1 + df + hold / (1.0 + drift) + db;
            out.push(OffsetSample {
                t1: t1 as u64,
                t2: t2 as u64,
                t3: t3 as u64,
                t4: t4 as u64,
            });
            t1 += 50e6;
        }
        out
    }

    /// One simulated two-machine run; returns the report.
    pub fn run(seed: u64, probe_rate: u32, delay_ns: f64) -> Report {
        let mut rng = Rng::new(seed);
        let dur = 30.0;
        let drift = rng.uniform(-50e-6, 50e-6);
        let theta0 = rng.uniform(1e9, 1e12);
        let listen_clock = |t: f64| theta0 + (1.0 + drift) * t;
        let fs_p = f64::from(probe_rate) * (1.0 + rng.uniform(-50e-6, 50e-6));
        let fs_l = 48_000.0 * (1.0 + rng.uniform(-50e-6, 50e-6));
        let t0p = rng.uniform(1e9, 2e9);
        let t0l = listen_clock(rng.uniform(1e9, 2e9));
        let ptl = timeline(&mut rng, 480, fs_p, t0p, dur + 2.0, None);
        let ltl = timeline(&mut rng, 336, fs_l, t0l, dur + 2.0, None);
        let mut probe_det = Vec::new();
        let mut listen_det = Vec::new();
        let sched = pulse_schedule(seed, 48_000, dur);
        for &c in &sched {
            let p = t0p + 1.5e9 + c as f64 / 48_000.0 * 1e9;
            probe_det.push((p - t0p) * fs_p / 1e9 + rng.uniform(-0.1, 0.1));
            if rng.next_f64() < 0.02 {
                continue;
            }
            let l = listen_clock(p + delay_ns);
            listen_det.push((l - t0l) * fs_l / 1e9 + rng.uniform(-0.1, 0.1));
        }
        let samples = exchanges(&mut rng, theta0, drift, dur + 2.0, (40_000.0, 60_000.0));
        analyze(&RunInput {
            pulses_sent: sched.len() as u64,
            probe: TapInput {
                detections: probe_det,
                fit: ptl.fit(),
                nominal_rate: probe_rate,
                block_frames: 480,
                ..TapInput::default()
            },
            listen: TapInput {
                detections: listen_det,
                fit: ltl.fit(),
                nominal_rate: 48_000,
                block_frames: 336,
                ..TapInput::default()
            },
            clock: ClockInput::Remote(fit_offset(&samples, OFFSET_WINDOW_NS)),
            extra: Vec::new(),
        })
    }

    /// A perfect 48 kHz time line starting at 0 ns.
    pub fn perfect_fit() -> TimelineFit {
        TimelineFit {
            slope_ns_per_frame: 1e9 / 48_000.0,
            frame0_ns: 0.0,
            envelope_ns: 0.0,
            resid_p99_ns: 0.0,
            resid_max_ns: 0.0,
            points: 100,
        }
    }

    /// A local run on perfect time lines: probe pulses at `probe_ms`,
    /// listen detections at `listen_ms`.
    pub fn local(sent: u64, probe_ms: &[f64], listen_ms: &[f64]) -> RunInput {
        let pos = |ms: &[f64]| ms.iter().map(|m| m * 48.0).collect::<Vec<_>>();
        RunInput {
            pulses_sent: sent,
            probe: TapInput {
                detections: pos(probe_ms),
                fit: Some(perfect_fit()),
                nominal_rate: 48_000,
                block_frames: 480,
                ..TapInput::default()
            },
            listen: TapInput {
                detections: pos(listen_ms),
                fit: Some(perfect_fit()),
                nominal_rate: 48_000,
                block_frames: 336,
                ..TapInput::default()
            },
            clock: ClockInput::Local,
            extra: Vec::new(),
        }
    }
}

#[cfg(test)]
#[test]
fn pulse_band_limited() {
    // Energy above 0.4 × 44.1 kHz is at least 50 dB below the peak bin.
    let rate = 44_100;
    let table = pulse_table(rate, 1.0);
    let n = 4096;
    let mut peak: f64 = 0.0;
    let mut above: f64 = 0.0;
    for k in 0..n / 2 {
        let f = k as f64 * f64::from(rate) / n as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in table.iter().enumerate() {
            let ph = -2.0 * PI * (k * i) as f64 / n as f64;
            re += f64::from(v) * ph.cos();
            im += f64::from(v) * ph.sin();
        }
        let p = re * re + im * im;
        peak = peak.max(p);
        if f > 0.4 * f64::from(rate) {
            above = above.max(p);
        }
    }
    assert!(10.0 * (above / peak).log10() < -50.0, "{above} vs {peak}");
}

#[cfg(test)]
#[test]
fn detector_subframe() {
    let amp = db_to_amplitude(DEFAULT_LEVEL_DBFS);
    let noise_rms = db_to_amplitude(-60.0);
    let mut rng = Rng::new(7);
    for &(rate, other) in &[(44_100u32, 48_000u32), (48_000, 44_100)] {
        for k in 0..20 {
            let frac = f64::from(k) / 20.0;
            // Direct, and after a rate change from the other rate.
            for resampled in [false, true] {
                let (mut x, expected) = if resampled {
                    let pos_src = 3000.0 + frac * f64::from(other) / f64::from(rate);
                    let src = sim::pulse_at(9000, other, pos_src, amp);
                    let out = sim::resample(&src, other, rate);
                    (out, pos_src * f64::from(rate) / f64::from(other))
                } else {
                    let pos = 3000.0 + frac;
                    (sim::pulse_at(8000, rate, pos, amp), pos)
                };
                for v in &mut x {
                    *v += (noise_rms * rng.normal()) as f32;
                }
                let mut det = Detector::new(rate, DETECT_FRACTION * amp);
                let mut found = Vec::new();
                for block in x.chunks(480) {
                    det.push(block, &mut found);
                }
                assert_eq!(
                    found.len(),
                    1,
                    "rate {rate} frac {frac} resampled {resampled}"
                );
                let err = found[0].position - expected;
                assert!(
                    err.abs() <= 0.1,
                    "rate {rate} frac {frac} resampled {resampled}: error {err} frames"
                );
                assert!((found[0].peak - amp).abs() < 0.1 * amp, "{}", found[0].peak);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn timeline_lower_envelope() {
    let rate_act = 48_000.0 * (1.0 + 50e-6);
    let t0 = 5e9;
    // No step: the line is within 20 us of the true one and the run is
    // valid, at 480- and 336-frame blocks.
    for seed in 0..10 {
        let mut rng = Rng::new(seed);
        let block = if seed % 2 == 0 { 480 } else { 336 };
        let tl = sim::timeline(&mut rng, block, rate_act, t0, 30.0, None);
        let fit = tl.fit().expect("fit");
        for i in 0..=100 {
            let f = rate_act * 30.0 * f64::from(i) / 100.0;
            let truth = t0 + f / rate_act * 1e9;
            let err = fit.time_ns(f) - truth;
            assert!(err.abs() <= 20_000.0, "seed {seed}: {err} ns at frame {f}");
        }
        assert!(
            fit.envelope_ns < MAX_ENVELOPE_NS,
            "seed {seed}: envelope {} ns without a step",
            fit.envelope_ns
        );
        // Lateness up to 2 ms, plus one period for a block delivered in the
        // next block's wake.
        assert!(fit.resid_max_ns <= 2_000_000.0 + 1e7 + 20_000.0);
        let mut input = sim::local(30, &[], &[]);
        input.probe.fit = Some(fit);
        assert!(
            !analyze(&input)
                .invalid
                .iter()
                .any(|r| matches!(r, Invalid::TimelineEnvelope(..))),
            "seed {seed}"
        );
    }
    // A step of +-0.3 or +-1 ms anywhere from 10 % to 90 % of the run makes
    // it invalid, however much of it the slope absorbs.
    let mut seed = 100;
    for step_ns in [-1_000_000.0, -300_000.0, 300_000.0, 1_000_000.0] {
        for pct in (10..=90).step_by(5) {
            for block in [480, 336] {
                seed += 1;
                let mut rng = Rng::new(seed);
                let at = 30.0 * f64::from(pct) / 100.0;
                let tl = sim::timeline(&mut rng, block, rate_act, t0, 30.0, Some((at, step_ns)));
                let fit = tl.fit().expect("fit");
                let mut input = sim::local(30, &[], &[]);
                input.probe.fit = Some(fit);
                let report = analyze(&input);
                assert!(
                    report
                        .invalid
                        .iter()
                        .any(|r| matches!(r, Invalid::TimelineEnvelope(Side::Probe, _))),
                    "step {step_ns} ns at {pct} %, block {block}: envelope {} ns, {:?}",
                    fit.envelope_ns,
                    report.invalid
                );
            }
        }
    }
    // +0.3 ms at 5 % and -0.3 ms at 95 % of the run: the short end is the
    // lower side, so the step is caught.
    for (at, step_ns) in [(1.5, 300_000.0), (28.5, -300_000.0)] {
        for seed in 0..10 {
            let block = if seed % 2 == 0 { 480 } else { 336 };
            let mut rng = Rng::new(500 + seed);
            let tl = sim::timeline(&mut rng, block, rate_act, t0, 30.0, Some((at, step_ns)));
            let fit = tl.fit().expect("fit");
            assert!(
                fit.envelope_ns > MAX_ENVELOPE_NS,
                "step {step_ns} ns at {at} s, seed {seed}: envelope {} ns",
                fit.envelope_ns
            );
        }
    }
}

#[cfg(test)]
#[test]
fn timeline_envelope_flags_curvature() {
    // A jitter-free time line of 480-frame blocks at 48 kHz over 600 s whose
    // rate changes linearly by `delta` (relative) from start to end.
    let envelope = |delta: f64| {
        let (t_run, r0, block) = (600.0, 48_000.0, 480.0);
        let a = delta / (2.0 * t_run);
        let mut tl = Timeline::new();
        for k in 1..=(t_run * r0 / block) as u64 {
            let f = k as f64 * block;
            // Frames f = r0 (t + a t^2), solved for t.
            let t = 2.0 * f / r0 / (1.0 + (1.0 + 4.0 * a * f / r0).sqrt());
            tl.push(f as u64, (5e9 + t * 1e9) as u64);
        }
        tl.fit().expect("fit").envelope_ns
    };
    for ppm in [1.0, 1.5, 2.0] {
        for sign in [1.0, -1.0] {
            println!(
                "curvature {:+} ppm over 600 s: envelope {:.1} us",
                sign * ppm,
                envelope(sign * ppm * 1e-6) / 1e3
            );
        }
    }
    for ppm in [3.0, -3.0] {
        let e = envelope(ppm * 1e-6);
        assert!(e > MAX_ENVELOPE_NS, "{ppm} ppm: envelope {e} ns");
    }
    for ppm in [0.5, -0.5] {
        let e = envelope(ppm * 1e-6);
        assert!(e < MAX_ENVELOPE_NS, "{ppm} ppm: envelope {e} ns");
    }
}

#[cfg(test)]
#[test]
#[ignore = "manual: prints the envelope rule's miss rates"]
fn manual_envelope_step_sweep() {
    let rate_act = 48_000.0 * (1.0 + 50e-6);
    let t0 = 5e9;
    let seeds = 200;
    println!("fraction of runs not flagged (blocks 480 and 336 together, {seeds} seeds each)");
    print!("{:>6}", "at %");
    let steps = [-1.0e6, -0.3e6, -0.2e6, -0.15e6, 0.15e6, 0.2e6, 0.3e6, 1.0e6];
    for s in steps {
        print!("{:>10}", format!("{:+} ms", s / 1e6));
    }
    println!();
    for pct in [2, 5, 8, 10, 20, 30, 40, 50, 60, 70, 80, 90, 92, 95, 98] {
        print!("{pct:>6}");
        for step_ns in steps {
            let mut missed = 0;
            let mut runs = 0;
            for block in [480, 336] {
                for seed in 0..seeds {
                    let mut rng = Rng::new(10_000 + seed);
                    let at = 30.0 * f64::from(pct) / 100.0;
                    let tl =
                        sim::timeline(&mut rng, block, rate_act, t0, 30.0, Some((at, step_ns)));
                    let fit = tl.fit().expect("fit");
                    runs += 1;
                    if fit.envelope_ns <= MAX_ENVELOPE_NS {
                        missed += 1;
                    }
                    if (10..=90).contains(&pct) && step_ns.abs() >= 0.3e6 {
                        assert!(
                            fit.envelope_ns > MAX_ENVELOPE_NS,
                            "step {step_ns} ns at {pct} %, block {block}, seed {seed}"
                        );
                    }
                }
            }
            print!(
                "{:>10}",
                format!("{:.1}%", 100.0 * f64::from(missed) / f64::from(runs))
            );
        }
        println!();
    }
}

#[cfg(test)]
#[test]
fn offset_fit_refuses_drift_just_above_the_bound() {
    // Only the final drift check refuses these: the window filter still
    // keeps a majority of the windows.
    for drift in [1.05e-3, -1.05e-3, 1.1e-3] {
        let mut rng = Rng::new(77);
        let samples = sim::exchanges(
            &mut rng,
            123_456_789_000.0,
            drift,
            30.0,
            (40_000.0, 60_000.0),
        );
        assert!(
            fit_offset(&samples, OFFSET_WINDOW_NS).is_none(),
            "drift {drift}"
        );
    }
    let mut rng = Rng::new(77);
    let samples = sim::exchanges(
        &mut rng,
        123_456_789_000.0,
        0.95e-3,
        30.0,
        (40_000.0, 60_000.0),
    );
    let fit = fit_offset(&samples, OFFSET_WINDOW_NS).expect("fit");
    assert!((fit.drift - 0.95e-3).abs() < 1e-5, "drift {}", fit.drift);
}

#[cfg(test)]
#[test]
fn offset_min_round_trip() {
    for seed in 0..10 {
        let mut rng = Rng::new(100 + seed);
        let drift = if seed % 2 == 0 { 50e-6 } else { -50e-6 };
        let theta0 = 123_456_789_000.0;
        let samples = sim::exchanges(&mut rng, theta0, drift, 30.0, (40_000.0, 60_000.0));
        let fit = fit_offset(&samples, OFFSET_WINDOW_NS).expect("fit");
        for i in 0..=300 {
            let t = 1e9 + 30e9 * f64::from(i) / 300.0;
            let truth = theta0 + drift * t;
            let err = fit.offset_at(t) - truth;
            assert!(
                err.abs() <= fit.uncertainty_ns() + 20_000.0,
                "seed {seed}: error {err} ns, bound {}",
                fit.uncertainty_ns()
            );
            // The inverse mapping agrees.
            let l = t + truth;
            assert!((fit.to_probe_ns(l) - t).abs() <= fit.uncertainty_ns() + 20_000.0);
        }
        assert!(fit.uncertainty_ns() <= MAX_OFFSET_UNCERTAINTY_NS);
    }
    // Half the lowest round trip above 0.25 ms makes the run invalid.
    let mut rng = Rng::new(9);
    let samples = sim::exchanges(&mut rng, 1e9, 20e-6, 30.0, (300_000.0, 300_000.0));
    let fit = fit_offset(&samples, OFFSET_WINDOW_NS).expect("fit");
    assert!(fit.uncertainty_ns() > MAX_OFFSET_UNCERTAINTY_NS);
    let mut input = sim::local(30, &[], &[]);
    input.clock = ClockInput::Remote(Some(fit));
    let report = analyze(&input);
    assert!(
        report
            .invalid
            .iter()
            .any(|r| matches!(r, Invalid::OffsetUncertainty(_))),
        "{:?}",
        report.invalid
    );
    // Unusable samples (out of order, from a hostile peer) are ignored.
    let bad = [OffsetSample {
        t1: 10,
        t2: u64::MAX,
        t3: 0,
        t4: 5,
    }];
    assert!(fit_offset(&bad, OFFSET_WINDOW_NS).is_none());
    // A peer whose times imply a drift above 1e-3 gives no fit, and one
    // wild window among good ones is left out.
    let mut rng = Rng::new(11);
    let fast = sim::exchanges(&mut rng, 1e9, 5e-3, 30.0, (40_000.0, 60_000.0));
    assert!(fit_offset(&fast, OFFSET_WINDOW_NS).is_none());
    let mut rng = Rng::new(12);
    let mut some_wild = sim::exchanges(&mut rng, 1e9, 20e-6, 30.0, (40_000.0, 60_000.0));
    for s in some_wild.iter_mut().skip(200).take(20) {
        s.t2 += 50_000_000;
        s.t3 += 50_000_000;
    }
    let fit = fit_offset(&some_wild, OFFSET_WINDOW_NS).expect("fit");
    assert!((fit.drift - 20e-6).abs() < 1e-6, "{}", fit.drift);
}

#[cfg(test)]
#[test]
fn simulated_runs_repeat() {
    let delay = 35.123e6;
    for seed in 0..100u64 {
        let rate = if seed % 2 == 0 { 44_100 } else { 48_000 };
        let report = sim::run(1000 + seed, rate, delay);
        assert!(report.is_valid(), "seed {seed}: {}", report.verdict());
        let s = report.stats.expect("stats");
        let err = s.median_ns - delay;
        assert!(
            err.abs() <= 100_000.0,
            "seed {seed}: median off by {err} ns"
        );
    }
}

#[cfg(test)]
#[test]
fn matching_and_validity() {
    let probe: Vec<f64> = (0..30).map(|i| 1000.0 + 500.0 * f64::from(i)).collect();
    let listen: Vec<f64> = probe.iter().map(|p| p + 35.0).collect();

    // All matched: valid, median 35 ms.
    let report = analyze(&sim::local(30, &probe, &listen));
    assert!(report.is_valid(), "{}", report.verdict());
    assert_eq!(report.rows.len(), 30);
    let s = report.stats.expect("stats");
    assert!((s.median_ns - 35e6).abs() < 1.0);

    // Missing, duplicate and out-of-window detections are unmatched.
    let mut l = listen.clone();
    l.retain(|&x| (x - (probe[3] + 35.0)).abs() > 1e-6); // missing: pulse 3
    l.push(probe[5] + 40.0); // duplicate: pulse 5
    l.retain(|&x| (x - (probe[7] + 35.0)).abs() > 1e-6 && (x - (probe[8] + 35.0)).abs() > 1e-6);
    l.push(probe[7] - 6.0); // 6 ms early: outside [-5, 250)
    l.push(probe[8] + 250.0); // exactly +250 ms: outside
    let report = analyze(&sim::local(30, &probe, &l));
    let matched: Vec<usize> = report.rows.iter().map(|r| r.pulse).collect();
    for unmatched in [3, 5, 7, 8] {
        assert!(!matched.contains(&unmatched), "pulse {unmatched} matched");
    }
    assert_eq!(matched.len(), 26);
    assert_eq!(report.invalid, vec![Invalid::LowMatchRate(26, 30)]);

    // A detection 4.9 ms early still matches.
    let mut l = listen.clone();
    l[0] = probe[0] - 4.9;
    assert_eq!(analyze(&sim::local(30, &probe, &l)).rows.len(), 30);

    // Fewer than 20 matched (all of 19 sent): that reason alone.
    let report = analyze(&sim::local(19, &probe[..19], &listen[..19]));
    assert_eq!(report.invalid, vec![Invalid::TooFewMatched(19)]);

    // Each tap fault gives its own reason.
    let mut input = sim::local(30, &probe, &listen);
    input.listen.discontinuity = true;
    assert_eq!(
        analyze(&input).invalid,
        vec![Invalid::Discontinuity(Side::Listen)]
    );
    let mut input = sim::local(30, &probe, &listen);
    input.probe.overflows = 3;
    assert_eq!(
        analyze(&input).invalid,
        vec![Invalid::RingOverflow(Side::Probe, 3)]
    );
    let mut input = sim::local(30, &probe, &listen);
    input.probe.quiet_failed = true;
    let report = analyze(&input);
    assert_eq!(report.invalid, vec![Invalid::QuietCheck(Side::Probe)]);
    assert!(report.verdict().contains("stop other playback"));
    let mut input = sim::local(30, &probe, &listen);
    input.listen.fit = None;
    assert!(
        analyze(&input)
            .invalid
            .contains(&Invalid::NoTimeline(Side::Listen))
    );

    // The summary and CSV say what the requirements list.
    let report = analyze(&sim::local(30, &probe, &listen));
    let mut text = Vec::new();
    report.write_summary(&mut text).expect("write");
    let text = String::from_utf8(text).expect("utf8");
    assert!(text.contains("matched 30 (100.0 %)"), "{text}");
    assert!(text.contains("median 35.000"), "{text}");
    assert!(text.contains("offset uncertainty 0"), "{text}");
    assert!(text.contains("probe tap: rate"), "{text}");
    assert_eq!(text.matches("envelope 0.000 ms").count(), 2, "{text}");
    assert!(text.trim_end().ends_with("valid"), "{text}");
    let mut csv = Vec::new();
    report.write_csv(&mut csv).expect("write");
    let csv = String::from_utf8(csv).expect("utf8");
    assert_eq!(csv.lines().count(), 31);
    assert!(
        csv.lines().nth(1).expect("row").ends_with(",35.000000"),
        "{csv}"
    );
}

#[cfg(test)]
#[test]
fn datagram_codec() {
    use crate::no_alloc::assert_no_alloc;

    let req = Request {
        flags: FLAG_END,
        seq: 0xDEAD_BEEF,
        t1: 0x0123_4567_89AB_CDEF,
    };
    let bytes = req.encode();
    assert_eq!(assert_no_alloc(|| Request::decode(&bytes)), Ok(req));

    let mut reply = Reply {
        seq: 7,
        status: STATUS_QUIET_DONE | STATUS_OVERFLOW,
        t1: 1,
        t2: 2,
        t3: 3,
        detections_total: 42,
        block_frames: 336,
        sample_rate: 48_000,
        slope_ns_per_frame: 1e9 / 48_000.0,
        frame0_ns: 123.456,
        envelope_ns: -7.5,
        resid_p99_ns: 1000.0,
        resid_max_ns: 2000.0,
        count: 3,
        ..Reply::default()
    };
    for (k, d) in reply.detections.iter_mut().take(3).enumerate() {
        *d = WireDetection {
            index: k as u32 + 10,
            position: 1234.5 + k as f64,
        };
    }
    let bytes = reply.encode();
    assert_eq!(assert_no_alloc(|| Reply::decode(&bytes)), Ok(reply));
    assert_eq!(reply.carried().len(), 3);
    assert!(reply.fit().is_some());
    // No amplification: one reply is a small multiple of a request.
    const { assert!(REPLY_LEN <= 4 * REQUEST_LEN) };

    // Random byte strings of length 0 to 256: an error or a value, never a
    // panic, and no allocation.
    let mut rng = Rng::new(0x5EED);
    let mut buf = [0u8; 256];
    for len in 0..=256 {
        for round in 0..64 {
            for b in buf.iter_mut().take(len) {
                *b = rng.next_u64() as u8;
            }
            // Give some strings a valid header so the bodies are reached.
            if round % 2 == 0 && len >= 6 {
                buf[..4].copy_from_slice(&MAGIC);
                buf[4] = VERSION;
                buf[5] = if round % 4 == 0 {
                    KIND_REQUEST
                } else {
                    KIND_REPLY
                };
                if len > 6 && round % 8 == 2 {
                    buf[6] = (rng.next_u64() % 10) as u8;
                }
            }
            let s = &buf[..len];
            let (r, p) = assert_no_alloc(|| (Request::decode(s), Reply::decode(s)));
            if len != REQUEST_LEN {
                assert_eq!(r, Err(DecodeError::Length));
            }
            if len != REPLY_LEN {
                assert_eq!(p, Err(DecodeError::Length));
            }
            if let Ok(p) = p {
                assert!(p.carried().len() <= MAX_REPLY_DETECTIONS);
                let _ = p.fit();
            }
        }
    }

    // Every single-byte corruption of magic, version and kind is refused;
    // a length off by one is refused.
    let good_req = req.encode();
    let good_reply = reply.encode();
    for pos in 0..6 {
        for v in 0..=255u8 {
            let mut r = good_req;
            if r[pos] != v {
                r[pos] = v;
                let dr = assert_no_alloc(|| Request::decode(&r));
                assert!(dr.is_err(), "request byte {pos} = {v}");
            }
            let mut p = good_reply;
            if p[pos] != v {
                p[pos] = v;
                let dp = assert_no_alloc(|| Reply::decode(&p));
                assert!(dp.is_err(), "reply byte {pos} = {v}");
            }
        }
    }
    // The count byte above 8 is refused.
    for v in 9..=255u8 {
        let mut p = good_reply;
        p[6] = v;
        assert_eq!(
            assert_no_alloc(|| Reply::decode(&p)),
            Err(DecodeError::Count)
        );
    }
    let mut long = [0u8; REPLY_LEN + 1];
    long[..REPLY_LEN].copy_from_slice(&good_reply);
    assert_eq!(Reply::decode(&long), Err(DecodeError::Length));
    assert_eq!(
        Reply::decode(&good_reply[..REPLY_LEN - 1]),
        Err(DecodeError::Length)
    );
    let mut long = [0u8; REQUEST_LEN + 1];
    long[..REQUEST_LEN].copy_from_slice(&good_req);
    assert_eq!(Request::decode(&long), Err(DecodeError::Length));
    assert_eq!(
        Request::decode(&good_req[..REQUEST_LEN - 1]),
        Err(DecodeError::Length)
    );
    // Non-finite peer values make the fit unusable rather than wrong.
    let mut bad = reply;
    bad.slope_ns_per_frame = f64::NAN;
    assert!(
        Reply::decode(&bad.encode())
            .expect("decode")
            .fit()
            .is_none()
    );
}
