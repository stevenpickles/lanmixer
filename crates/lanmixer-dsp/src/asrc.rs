//! Asynchronous sample-rate conversion using a polyphase windowed-sinc (Kaiser) resampler.
//!
//! SPEC §5.7. A custom polyphase interpolator with a continuous ratio `ρ`
//! (input frames per output frame), constant within a block.
//!
//! # Filter
//!
//! The prototype is a Kaiser-windowed sinc of **N = 64** taps at
//! `fs_ref = min(fs_in, fs_out)`, designed in `f64` with the SPEC §5.7 rule
//! (`f_pass = 20 kHz`, `f_stop = fs_ref − 20 kHz`, `A` capped at 140 dB) and
//! stored in `f32`. It is tabulated at **L = 256** phases. One code path
//! serves every ratio: with `s = min(1, fs_out/fs_in)` the table has
//! `L + 1` rows of `T = 2H` taps and row `q` holds `s·h((j + 1 − H − q/L)·s)`
//! for tap `j`, which stretches the kernel by `1/s` when downsampling and so
//! scales the cutoff by `fs_out/fs_in`. The table is normalised to unit
//! mean DC gain over the `L` phases. `H` is [`lookahead_frames`]. The two
//! rows around `φ·L` are blended linearly in `f32`.
//!
//! [`AsrcKernel`] holds the table. It allocates, is immutable and is
//! `Send + Sync`; build it off the render thread. [`Asrc`] is the per-slot
//! state: the history buffer and the read position. It borrows a kernel in
//! each call and never owns one.
//!
//! # Position
//!
//! The read position is `R + φ` with `R: u64` an absolute input frame index
//! and `φ ∈ [0, 1)`. Output frame `k` of a block reads at `R + p` with
//! `p = φ + ρ·k` (the expression `plc::out_frames_until` inverts), using
//! input frames `R + floor(p) − H + 1 ..= R + floor(p) + H`. At the end of
//! a block of `n` frames, `R += floor(φ + ρ·n)` and `φ` becomes the
//! fraction.
//!
//! # Input
//!
//! Input frames are supplied in order. [`Asrc::next_input`] is the absolute
//! index of the next frame the state expects; the caller keeps its ring read
//! index equal to it. [`Asrc::input_needed`] says how many frames the next
//! [`Asrc::process`] call takes. [`Asrc::seek`] and [`Asrc::reset`] move the
//! read position (see their docs).
//!
//! # Real time
//!
//! [`Asrc::process`], [`Asrc::seek`], [`Asrc::reset`] and
//! [`Asrc::input_needed`] never allocate, lock, make a system call or panic.
//! All buffers are sized in [`Asrc::new`] for the largest look-ahead
//! ([`MAX_LOOKAHEAD`]) and ratio ([`MAX_RHO`]). Indexing is checked. The
//! input is assumed sanitized (SPEC §5.2); any finite input gives finite
//! output.

use crate::ringbuf::Frame;

/// Prototype length `N` in taps at `fs_ref`.
pub const TAPS: u32 = 64;
/// Tabulated phases `L` per input frame.
pub const PHASES: usize = 256;
/// Passband edge, Hz.
pub const PASS_HZ: f64 = 20_000.0;
/// Cap on the design stopband attenuation `A`, dB.
pub const ATTEN_CAP_DB: f64 = 140.0;
/// Largest supported `fs_in / fs_out` (192 kHz → 44.1 kHz).
pub const MAX_RATIO: f64 = 192_000.0 / 44_100.0;
/// Largest look-ahead `H` (192 kHz → 44.1 kHz).
pub const MAX_LOOKAHEAD: u32 = lookahead_frames(192_000, 44_100);
/// Largest ratio a block can run at: `2 × MAX_RATIO` (the guard's upper
/// clamp at the largest supported conversion).
pub const MAX_RHO: f64 = 2.0 * MAX_RATIO;

/// Look-ahead `H` in input frames: `ceil(N·max(1, fs_in/fs_out)/2)`, that is
/// 32 when `fs_in ≤ fs_out`, else `ceil(32·fs_in/fs_out)` (35 for
/// 48 → 44.1 kHz, 64 for 96 → 48, 128 for 192 → 48, 140 for 192 → 44.1).
///
/// An output frame at read position `R + φ` reads input frames
/// `R − H + 1 ..= R + H`. `fs_out = 0` gives `u32::MAX`; the result
/// saturates at `u32::MAX`.
#[must_use]
pub const fn lookahead_frames(fs_in: u32, fs_out: u32) -> u32 {
    let half = (TAPS / 2) as u64;
    if fs_in <= fs_out {
        return half as u32;
    }
    if fs_out == 0 {
        return u32::MAX;
    }
    let h = (half * fs_in as u64).div_ceil(fs_out as u64);
    if h > u32::MAX as u64 {
        u32::MAX
    } else {
        h as u32
    }
}

/// Errors from kernel construction and from [`Asrc`] calls. An `Asrc` call
/// that returns an error has changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsrcError {
    /// The conversion is not supported: a rate is 0, `min(fs_in, fs_out)`
    /// is not above 40 kHz (no room for the 20 kHz passband), or
    /// `fs_in / fs_out` exceeds [`MAX_RATIO`].
    UnsupportedRates {
        /// Input rate, Hz.
        fs_in: u32,
        /// Output rate, Hz.
        fs_out: u32,
    },
    /// No kernel is bound yet: call [`Asrc::reset`] first.
    NotBound,
    /// The kernel passed is not for the bound conversion. A format change
    /// needs [`Asrc::reset`].
    KernelMismatch,
    /// The output block is longer than the `max_out` given to [`Asrc::new`].
    BlockTooLong {
        /// Requested output frames.
        len: usize,
        /// Largest block.
        max: usize,
    },
    /// Wrong input length: more than [`Asrc::input_needed`], or fewer
    /// where a missing frame is below `zero_from`.
    InputLength {
        /// Frames the call needs.
        needed: usize,
        /// Frames supplied.
        got: usize,
    },
    /// [`Asrc::seek`] to an index below the current `R`.
    SeekBackward {
        /// Requested index.
        to: u64,
        /// Current `R`.
        r: u64,
    },
}

impl core::fmt::Display for AsrcError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::UnsupportedRates { fs_in, fs_out } => {
                write!(f, "unsupported ASRC conversion {fs_in} Hz -> {fs_out} Hz")
            }
            Self::NotBound => f.write_str("ASRC state has no kernel bound"),
            Self::KernelMismatch => f.write_str("kernel does not match the bound conversion"),
            Self::BlockTooLong { len, max } => {
                write!(f, "output block of {len} frames exceeds {max}")
            }
            Self::InputLength { needed, got } => {
                write!(f, "input of {got} frames where {needed} are needed")
            }
            Self::SeekBackward { to, r } => write!(f, "seek to {to} is below R = {r}"),
        }
    }
}

impl std::error::Error for AsrcError {}

/// The SPEC §5.7 filter design for one conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AsrcDesign {
    /// Input rate, Hz.
    pub fs_in: u32,
    /// Output rate, Hz.
    pub fs_out: u32,
    /// `min(fs_in, fs_out)`, Hz: the rate the prototype is designed at.
    pub fs_ref: f64,
    /// `s = min(1, fs_out/fs_in)`.
    pub scale: f64,
    /// Passband edge, Hz.
    pub pass_hz: f64,
    /// Stopband edge used, Hz (narrowed when `A` is capped).
    pub stop_hz: f64,
    /// Cutoff `fc = (f_pass + f_stop)/2`, Hz.
    pub cutoff_hz: f64,
    /// Design attenuation `A`, dB.
    pub atten_db: f64,
    /// Kaiser `β = 0.1102·(A − 8.7)`.
    pub beta: f64,
    /// Look-ahead `H`, input frames.
    pub lookahead: u32,
    /// Taps per output frame, `T = 2H`.
    pub taps: u32,
}

impl AsrcDesign {
    /// Designs the filter for `fs_in → fs_out` (SPEC §5.7 design rule).
    ///
    /// # Errors
    ///
    /// [`AsrcError::UnsupportedRates`] (see there).
    pub fn new(fs_in: u32, fs_out: u32) -> Result<Self, AsrcError> {
        let unsupported = AsrcError::UnsupportedRates { fs_in, fs_out };
        let ref_rate = fs_in.min(fs_out);
        // fs_in / fs_out <= 192000 / 44100, exactly.
        let ratio_ok = u64::from(fs_in) * 44_100 <= u64::from(fs_out) * 192_000;
        if ref_rate <= 40_000 || !ratio_ok {
            return Err(unsupported);
        }
        let fs_ref = f64::from(ref_rate);
        let scale = (f64::from(fs_out) / f64::from(fs_in)).min(1.0);
        let n = f64::from(TAPS);
        let mut stop = fs_ref - PASS_HZ;
        let mut atten = 8.0 + 14.36 * n * (stop - PASS_HZ) / fs_ref;
        if atten > ATTEN_CAP_DB {
            atten = ATTEN_CAP_DB;
            stop = PASS_HZ + (atten - 8.0) * fs_ref / (14.36 * n);
        }
        // Every supported conversion has A > 50 dB (the 44.1 kHz reference
        // gives 93.4 dB), so the large-A Kaiser formula applies.
        let beta = 0.1102 * (atten - 8.7);
        let lookahead = lookahead_frames(fs_in, fs_out);
        Ok(Self {
            fs_in,
            fs_out,
            fs_ref,
            scale,
            pass_hz: PASS_HZ,
            stop_hz: stop,
            cutoff_hz: 0.5 * (PASS_HZ + stop),
            atten_db: atten,
            beta,
            lookahead,
            taps: 2 * lookahead,
        })
    }

    /// Prototype `h(t)` at `t` reference samples from the centre (SPEC §5.7),
    /// before normalisation.
    #[must_use]
    pub fn proto(&self, t: f64) -> f64 {
        let half = f64::from(TAPS) / 2.0;
        if t.abs() >= half {
            return 0.0;
        }
        let fc = self.cutoff_hz / self.fs_ref;
        let x = 2.0 * fc * t;
        let sinc = if x.abs() < 1e-12 {
            1.0
        } else {
            (core::f64::consts::PI * x).sin() / (core::f64::consts::PI * x)
        };
        let r = t / half;
        let w = bessel_i0(self.beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(self.beta);
        2.0 * fc * sinc * w
    }
}

/// Modified Bessel function of the first kind, order 0 (power series).
#[must_use]
pub fn bessel_i0(x: f64) -> f64 {
    let y = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut k = 1.0;
    while term > 1e-17 * sum {
        term *= y / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

/// The immutable polyphase table for one conversion. Built off the render
/// thread (it allocates); shared read-only.
#[derive(Debug, Clone)]
pub struct AsrcKernel {
    design: AsrcDesign,
    /// `T`, taps per row.
    taps: usize,
    /// `H`.
    h: usize,
    /// `fs_in / fs_out`.
    nominal: f64,
    /// `(L + 1) × T` coefficients; row `q` is phase `q / L`.
    table: Box<[f32]>,
}

impl AsrcKernel {
    /// Designs and tabulates the kernel for `fs_in → fs_out`. Allocates
    /// `(L + 1) × 2H` `f32` coefficients (64.25 KiB for `fs_in ≤ fs_out`,
    /// about 281 KiB for 192 → 44.1 kHz).
    ///
    /// # Errors
    ///
    /// [`AsrcError::UnsupportedRates`] (see there).
    pub fn new(fs_in: u32, fs_out: u32) -> Result<Self, AsrcError> {
        let design = AsrcDesign::new(fs_in, fs_out)?;
        let h = design.lookahead as usize;
        let taps = 2 * h;
        let s = design.scale;
        let l = PHASES as f64;
        let mut t64 = vec![0.0f64; (PHASES + 1) * taps];
        for (q, row) in t64.chunks_exact_mut(taps).enumerate() {
            let phase = q as f64 / l;
            for (j, c) in row.iter_mut().enumerate() {
                let t_in = (j as f64 + 1.0 - h as f64) - phase;
                *c = s * design.proto(t_in * s);
            }
        }
        // Unit mean DC gain over the L phases (row L repeats row 0 shifted).
        let dc = t64.iter().take(PHASES * taps).sum::<f64>() / l;
        let table = t64.iter().map(|&v| (v / dc) as f32).collect();
        Ok(Self {
            design,
            taps,
            h,
            nominal: f64::from(fs_in) / f64::from(fs_out),
            table,
        })
    }

    /// The design parameters.
    #[must_use]
    pub fn design(&self) -> &AsrcDesign {
        &self.design
    }

    /// Look-ahead `H` in input frames.
    #[must_use]
    pub fn lookahead(&self) -> u32 {
        self.design.lookahead
    }

    /// Taps per output frame, `T = 2H`.
    #[must_use]
    pub fn taps(&self) -> usize {
        self.taps
    }

    /// Nominal ratio `ρ_nom = fs_in / fs_out`.
    #[must_use]
    pub fn nominal_rho(&self) -> f64 {
        self.nominal
    }

    /// The ratio guard (same rule as `plc::BlockPlan::rho`): a non-finite or
    /// non-positive `rho` becomes `ρ_nom`; anything else is clamped to
    /// `ρ_nom × [0.5, 2]`.
    #[must_use]
    pub fn guard_rho(&self, rho: f64) -> f64 {
        guard(self.nominal, rho)
    }

    /// Coefficient row `q` (`0..=L`), `T` taps; tap `j` weights input frame
    /// `R − H + 1 + j` at phase `φ = q / L`.
    #[must_use]
    pub fn row(&self, q: usize) -> Option<&[f32]> {
        let start = q.checked_mul(self.taps)?;
        self.table.get(start..start.checked_add(self.taps)?)
    }

    /// Table size in bytes.
    #[must_use]
    pub fn table_bytes(&self) -> usize {
        core::mem::size_of_val(&*self.table)
    }

    fn binding(&self) -> Binding {
        Binding {
            fs_in: self.design.fs_in,
            fs_out: self.design.fs_out,
            h: self.h,
            taps: self.taps,
            nominal: self.nominal,
        }
    }
}

fn guard(nominal: f64, rho: f64) -> f64 {
    if rho.is_finite() && rho > 0.0 {
        rho.max(nominal * 0.5).min(nominal * 2.0)
    } else {
        nominal
    }
}

/// `φ` forced into `[0, 1)`: NaN and negatives become 0, values ≥ 1 the
/// largest value below 1.
fn sanitize_phi(phi: f64) -> f64 {
    if phi >= 1.0 {
        1.0 - f64::EPSILON / 2.0
    } else if phi >= 0.0 {
        phi
    } else {
        0.0
    }
}

/// The scalar parameters of the bound kernel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Binding {
    fs_in: u32,
    fs_out: u32,
    h: usize,
    taps: usize,
    nominal: f64,
}

/// Per-slot resampler state: history buffer and read position.
///
/// `buf[0..fill]` holds input frames `R − H + 1 ..` (`next_input` is
/// `R − H + 1 + fill`). Frames below the index given to the last
/// [`Asrc::reset`] read as zero.
///
/// Positions saturate at `u64::MAX` instead of wrapping. Once `R` has
/// reached `u64::MAX` it no longer advances. Once the window is full (at
/// most one more block, which can still take up to `H − 1` frames and
/// render signal), [`Asrc::input_needed`] returns 0 and the blocks rendered
/// are exactly silent; only [`Asrc::reset`] leaves that state. It cannot be
/// reached in practice (2^64 frames is about 3 million years at 192 kHz).
/// The guard exists so that a corrupt index cannot panic the render thread.
#[derive(Debug, Clone)]
pub struct Asrc {
    max_out: usize,
    buf: Box<[Frame]>,
    coef: Box<[f32]>,
    fill: usize,
    r: u64,
    phi: f64,
    next_input: u64,
    bound: Option<Binding>,
}

impl Asrc {
    /// Allocates the state for output blocks of up to `max_out` frames,
    /// sized for `H = MAX_LOOKAHEAD` and `ρ = MAX_RHO`. No kernel is bound
    /// until [`Asrc::reset`].
    #[must_use]
    pub fn new(max_out: usize) -> Self {
        let h = MAX_LOOKAHEAD as usize;
        // Window span 2H plus floor(φ + ρ·(n − 1)) ≤ ρ·n, with slack for
        // rounding of the clamp bound.
        let span = (MAX_RHO * max_out as f64).ceil() as usize;
        let cap = 2 * h + span + 4;
        Self {
            max_out,
            buf: vec![[0.0; 2]; cap].into_boxed_slice(),
            coef: vec![0.0; 2 * h].into_boxed_slice(),
            fill: 0,
            r: 0,
            phi: 0.0,
            next_input: 0,
            bound: None,
        }
    }

    /// Largest output block.
    #[must_use]
    pub fn max_out(&self) -> usize {
        self.max_out
    }

    /// The read position `(R, φ)` of the next output frame.
    #[must_use]
    pub fn position(&self) -> (u64, f64) {
        (self.r, self.phi)
    }

    /// Absolute index of the next input frame expected.
    #[must_use]
    pub fn next_input(&self) -> u64 {
        self.next_input
    }

    /// Whether a kernel is bound.
    #[must_use]
    pub fn is_bound(&self) -> bool {
        self.bound.is_some()
    }

    /// Input frames the next [`Asrc::process`] call takes for `n` output
    /// frames at `rho` (guarded as in `process`): the frames from
    /// [`Asrc::next_input`] up to `R + floor(φ + ρ·(n − 1)) + H`. 0 when
    /// `n = 0` or no kernel is bound.
    #[must_use]
    pub fn input_needed(&self, n: usize, rho: f64) -> usize {
        let Some(b) = self.bound else {
            return 0;
        };
        if n == 0 {
            return 0;
        }
        let rho = guard(b.nominal, rho);
        let end = self.needed_end(&b, n, rho);
        let needed = end.saturating_sub(self.next_input);
        usize::try_from(needed).unwrap_or(usize::MAX)
    }

    /// Absolute index one past the last input frame `n` frames read.
    fn needed_end(&self, b: &Binding, n: usize, rho: f64) -> u64 {
        let last = consumed(self.phi, rho, (n - 1) as u64);
        self.r.saturating_add(last).saturating_add(b.h as u64 + 1)
    }

    /// Binds `kernel`, zeroes the history and sets the read position to
    /// `(to, φ)`; [`Asrc::next_input`] becomes `to`. Frames below `to` read
    /// as zero. Use it for a foreign `Reset`, a format change or Stalled.
    /// `φ` is clamped into `[0, 1)`.
    pub fn reset(&mut self, kernel: &AsrcKernel, to: u64, phi: f64) {
        let b = kernel.binding();
        let zeros = b.h - 1;
        // `buf` holds at least 2·MAX_LOOKAHEAD frames and h ≤ MAX_LOOKAHEAD.
        if let Some(z) = self.buf.get_mut(..zeros) {
            z.fill([0.0; 2]);
        }
        self.fill = zeros;
        self.r = to;
        self.phi = sanitize_phi(phi);
        self.next_input = to;
        self.bound = Some(b);
    }

    /// Moves the read position forward to `(to, φ)` (`to ≥ R`), keeping
    /// the buffered frames from `to − H + 1`. If those frames are not all
    /// buffered, [`Asrc::next_input`] becomes `to − H + 1`; the caller skips
    /// its ring to it and supplies the rest in the next `process` call.
    /// This is the PLC's `discard_to` plus `refill_history`.
    ///
    /// # Errors
    ///
    /// [`AsrcError::NotBound`], or [`AsrcError::SeekBackward`] if `to < R`.
    pub fn seek(&mut self, to: u64, phi: f64) -> Result<(), AsrcError> {
        let b = self.bound.ok_or(AsrcError::NotBound)?;
        let d = to
            .checked_sub(self.r)
            .ok_or(AsrcError::SeekBackward { to, r: self.r })?;
        self.drop_front(d, &b, to);
        self.phi = sanitize_phi(phi);
        Ok(())
    }

    /// Drops `d` frames from the front of the window and sets `R = to`
    /// (`to = R + d`).
    fn drop_front(&mut self, d: u64, b: &Binding, to: u64) {
        match usize::try_from(d) {
            Ok(d) if d < self.fill => {
                self.buf.copy_within(d..self.fill, 0);
                self.fill -= d;
            }
            _ => {
                // Nothing buffered survives; the new window starts at
                // to − H + 1, written as to − (H − 1) so it is exact at
                // u64::MAX. That is ≥ next_input except where positions
                // saturate at u64::MAX, where `max` keeps next_input from
                // going back.
                self.fill = 0;
                let h = b.h as u64;
                let start = to.saturating_sub(h.saturating_sub(1));
                self.next_input = self.next_input.max(start);
            }
        }
        self.r = to;
    }

    /// Renders `out.len()` frames at ratio `rho` (guarded: non-finite or
    /// ≤ 0 becomes `ρ_nom`, else clamped to `ρ_nom × [0.5, 2]`), consuming
    /// `input`, which continues from [`Asrc::next_input`].
    ///
    /// `input` holds [`Asrc::input_needed`] frames. With `zero_from =
    /// Some(at)`, input frames at or after `at` read as zero: the dot
    /// product stops before them, and the buffer keeps them (a later
    /// [`Asrc::seek`] can still use them). `input` may then be shorter, as
    /// long as every missing frame is at or after `at`.
    ///
    /// Call once per render block; a block longer than `max_out` is an
    /// error, never split.
    ///
    /// # Errors
    ///
    /// [`AsrcError::NotBound`], [`AsrcError::KernelMismatch`],
    /// [`AsrcError::BlockTooLong`], [`AsrcError::InputLength`]. On error
    /// nothing changes and `out` is untouched.
    pub fn process(
        &mut self,
        kernel: &AsrcKernel,
        rho: f64,
        input: &[Frame],
        zero_from: Option<u64>,
        out: &mut [Frame],
    ) -> Result<(), AsrcError> {
        let b = self.bound.ok_or(AsrcError::NotBound)?;
        if kernel.binding() != b {
            return Err(AsrcError::KernelMismatch);
        }
        let n = out.len();
        if n > self.max_out {
            return Err(AsrcError::BlockTooLong {
                len: n,
                max: self.max_out,
            });
        }
        let rho = guard(b.nominal, rho);
        let needed = self.input_needed(n, rho);
        let got = input.len();
        let short_ok = zero_from.is_some_and(|at| self.next_input.saturating_add(got as u64) >= at);
        if got > needed || (got < needed && !short_ok) {
            return Err(AsrcError::InputLength { needed, got });
        }
        let new_fill = self.fill + got;
        let Some(dst) = self.buf.get_mut(self.fill..new_fill) else {
            // Unreachable: `new` sizes the buffer for the largest window.
            return Err(AsrcError::InputLength { needed, got });
        };
        dst.copy_from_slice(input);
        self.fill = new_fill;
        self.next_input = self.next_input.saturating_add(got as u64);

        // Buffer index bound of the frames the dot product may read.
        let mask_end = match zero_from {
            None => new_fill,
            Some(at) => {
                // Window start R − H + 1, in signed arithmetic.
                let start = i128::from(self.r) + 1 - b.h as i128;
                let rel = (i128::from(at) - start).clamp(0, new_fill as i128);
                rel as usize
            }
        };
        render(
            kernel,
            &self.buf,
            &mut self.coef,
            mask_end,
            self.phi,
            rho,
            out,
        );

        let end = self.phi + rho * n as f64;
        let adv = end.floor();
        let to = self.r.saturating_add(adv as u64);
        self.drop_front(adv as u64, &b, to);
        self.phi = sanitize_phi(end - adv);
        Ok(())
    }
}

/// Input frames consumed by `k` output frames from fraction `phi` (the same
/// expression as `plc::consumed`).
fn consumed(phi: f64, rho: f64, k: u64) -> u64 {
    (phi + rho * k as f64).floor() as u64
}

/// The per-frame loop. `buf[0]` is input frame `R − H + 1`; taps at buffer
/// indices `≥ mask_end` are left out.
fn render(
    kernel: &AsrcKernel,
    buf: &[Frame],
    coef: &mut [f32],
    mask_end: usize,
    phi: f64,
    rho: f64,
    out: &mut [Frame],
) {
    let t = kernel.taps;
    let l = PHASES as f64;
    for (k, o) in out.iter_mut().enumerate() {
        let p = phi + rho * k as f64;
        let fl = p.floor();
        let i = fl as usize;
        let ql = (p - fl) * l;
        let q0 = (ql as usize).min(PHASES - 1);
        let a = (ql - q0 as f64) as f32;
        let end = (i + t).min(mask_end);
        let m = end.saturating_sub(i);
        let (Some(r0), Some(r1), Some(x), Some(c)) = (
            kernel.row(q0).and_then(|r| r.get(..m)),
            kernel.row(q0 + 1).and_then(|r| r.get(..m)),
            buf.get(i..end.max(i)),
            coef.get_mut(..m),
        ) else {
            *o = [0.0; 2];
            continue;
        };
        for ((c, r0), r1) in c.iter_mut().zip(r0).zip(r1) {
            *c = r0 + a * (r1 - r0);
        }
        *o = dot2(x, c);
    }
}

/// Stereo dot product with four partial sums per channel (`f32`).
#[inline]
fn dot2(x: &[Frame], c: &[f32]) -> Frame {
    let mut l = [0.0f32; 4];
    let mut r = [0.0f32; 4];
    let (xc, xr) = x.as_chunks::<4>();
    let (cc, cr) = c.as_chunks::<4>();
    for (xs, cs) in xc.iter().zip(cc) {
        for u in 0..4 {
            l[u] += xs[u][0] * cs[u];
            r[u] += xs[u][1] * cs[u];
        }
    }
    for (xf, cf) in xr.iter().zip(cr) {
        l[0] += xf[0] * cf;
        r[0] += xf[1] * cf;
    }
    [(l[0] + l[1]) + (l[2] + l[3]), (r[0] + r[1]) + (r[2] + r[3])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookahead_values() {
        assert_eq!(lookahead_frames(48_000, 48_000), 32);
        assert_eq!(lookahead_frames(44_100, 192_000), 32);
        assert_eq!(lookahead_frames(48_000, 44_100), 35);
        assert_eq!(lookahead_frames(96_000, 48_000), 64);
        assert_eq!(lookahead_frames(192_000, 48_000), 128);
        assert_eq!(lookahead_frames(192_000, 44_100), 140);
        assert_eq!(MAX_LOOKAHEAD, 140);
        assert_eq!(lookahead_frames(1, 0), u32::MAX);
        assert_eq!(lookahead_frames(u32::MAX, 1), u32::MAX);
        const C: u32 = lookahead_frames(96_000, 48_000);
        assert_eq!(C, 64);
    }

    #[test]
    fn spec_design_figures() {
        let d = AsrcDesign::new(48_000, 48_000).unwrap();
        assert_eq!(d.atten_db, 140.0);
        assert!((d.beta - 14.469).abs() < 1e-3, "{}", d.beta);
        assert!((d.cutoff_hz - 23_447.0).abs() < 1.0, "{}", d.cutoff_hz);
        assert!((d.stop_hz - 26_894.0).abs() < 1.0, "{}", d.stop_hz);
        let d = AsrcDesign::new(44_100, 48_000).unwrap();
        assert!((d.atten_db - 93.4).abs() < 0.05, "{}", d.atten_db);
        assert!((d.beta - 9.339).abs() < 1e-3, "{}", d.beta);
        assert!((d.cutoff_hz - 22_050.0).abs() < 1e-6);
        let d = AsrcDesign::new(48_000, 44_100).unwrap();
        assert_eq!((d.lookahead, d.taps), (35, 70));
        assert!((d.scale - 0.91875).abs() < 1e-12);
        let d = AsrcDesign::new(192_000, 44_100).unwrap();
        assert_eq!((d.lookahead, d.taps), (140, 280));
    }

    #[test]
    fn unsupported_rates() {
        for (i, o) in [
            (0, 48_000),
            (48_000, 0),
            (40_000, 48_000),
            (192_000, 44_099),
            (192_001, 44_100),
        ] {
            assert_eq!(
                AsrcKernel::new(i, o).unwrap_err(),
                AsrcError::UnsupportedRates {
                    fs_in: i,
                    fs_out: o
                }
            );
        }
        assert!(AsrcKernel::new(192_000, 44_100).is_ok());
    }

    #[test]
    fn table_shape_and_dc_gain() {
        for (i, o, kib) in [
            (48_000, 48_000, 64.25),
            (96_000, 48_000, 128.5),
            (192_000, 44_100, 281.09375),
        ] {
            let k = AsrcKernel::new(i, o).unwrap();
            assert_eq!(k.table_bytes(), (PHASES + 1) * k.taps() * 4);
            assert!((k.table_bytes() as f64 / 1024.0 - kib).abs() < 1e-9);
            let mean: f64 = (0..PHASES)
                .map(|q| k.row(q).unwrap().iter().map(|&c| f64::from(c)).sum::<f64>())
                .sum::<f64>()
                / PHASES as f64;
            assert!((mean - 1.0).abs() < 1e-6, "{i}->{o}: {mean}");
            // Row L is row 0 shifted by one tap.
            let r0 = k.row(0).unwrap();
            let rl = k.row(PHASES).unwrap();
            for j in 1..k.taps() {
                assert!((rl[j] - r0[j - 1]).abs() < 1e-7, "{i}->{o} tap {j}");
            }
            assert!(k.row(PHASES + 1).is_none());
        }
    }

    #[test]
    fn kernel_is_centred() {
        // Row 0 (φ = 0) has its peak on input frame R, tap H − 1, with the
        // prototype centre value s·2·fc/fs_ref (the DC normalisation is
        // within 1e-3 of 1).
        for (i, o) in [
            (48_000, 48_000),
            (44_100, 48_000),
            (96_000, 48_000),
            (192_000, 44_100),
        ] {
            let k = AsrcKernel::new(i, o).unwrap();
            let d = k.design();
            let row = k.row(0).unwrap();
            let peak = (0..k.taps())
                .max_by(|&a, &b| row[a].abs().total_cmp(&row[b].abs()))
                .unwrap();
            assert_eq!(peak, k.lookahead() as usize - 1, "{i}->{o}");
            let centre = d.scale * 2.0 * d.cutoff_hz / d.fs_ref;
            let got = f64::from(row[peak]);
            assert!(
                (got / centre - 1.0).abs() < 1e-3,
                "{i}->{o}: {got} vs {centre}"
            );
            // Row L/2 (φ = 0.5) is symmetric about the half-way point.
            let half = k.row(PHASES / 2).unwrap();
            let t = k.taps();
            for j in 0..t / 2 {
                assert!((half[j] - half[t - 1 - j]).abs() < 1e-6, "{i}->{o} tap {j}");
            }
        }
    }

    #[test]
    fn kernel_is_send_sync() {
        fn check<T: Send + Sync>() {}
        check::<AsrcKernel>();
        check::<Asrc>();
    }

    #[test]
    fn guard_matches_block_plan_rule() {
        let k = AsrcKernel::new(44_100, 48_000).unwrap();
        let nom = 44_100.0 / 48_000.0;
        assert_eq!(k.guard_rho(f64::NAN), nom);
        assert_eq!(k.guard_rho(f64::INFINITY), nom);
        assert_eq!(k.guard_rho(-1.0), nom);
        assert_eq!(k.guard_rho(0.0), nom);
        assert_eq!(k.guard_rho(1e-9), nom * 0.5);
        assert_eq!(k.guard_rho(100.0), nom * 2.0);
        assert_eq!(k.guard_rho(nom * 1.001), nom * 1.001);
    }
}
