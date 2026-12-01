//! Custom polyphase windowed-sinc ASRC (graduation candidate for story
//! 0b18ec, Gate 1 decision 2).
//!
//! * f32 stereo frames in and out, f32 coefficients and accumulation.
//! * f64 read position and ratio. The playhead is `R + phi`: `R` is an
//!   absolute input frame index and `phi` in [0, 1) the fractional phase,
//!   both observable (`playhead`), as SPEC 5.6.2's fill formula needs.
//! * Kaiser-windowed sinc prototype of `taps` (N) taps per phase, tabulated
//!   at `phases` (L) sub-sample positions, linear interpolation between
//!   adjacent phases.
//! * Downsampling (`fs_out < fs_in`) stretches the kernel by
//!   `1 / scale` (scale = fs_out / fs_in), which scales the cutoff by
//!   `fs_out / fs_in` (SPEC 5.7) at the cost of `N / scale` taps.
//! * `process` never allocates: every buffer is sized in `new`.
//!
//! Look-ahead: an output frame at playhead `p` reads input frames
//! `floor(p) - (H - 1) ..= floor(p) + H`, with `H = ceil(N / (2 scale))`.

pub type Frame = [f32; 2];

/// Which stopband edge the design aims for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRule {
    /// Everything that would land in 0..20 kHz after conversion is in the
    /// stopband: `f_stop = min(fs_in, fs_out) - 20 kHz`.
    InBand,
    /// As `InBand`, but when downsampling `f_stop = fs_out / 2`, so every
    /// input component above the output Nyquist is attenuated (strict
    /// reading of TH-4).
    StrictNyquist,
}

#[derive(Clone, Debug)]
pub struct AsrcDesign {
    pub fs_in: f64,
    pub fs_out: f64,
    /// N, taps per phase at the reference rate (even).
    pub taps: usize,
    /// L, tabulated phases per input sample.
    pub phases: usize,
    pub beta: f64,
    /// Design stopband attenuation (Kaiser formula), dB.
    pub atten_db: f64,
    pub pass_hz: f64,
    pub stop_hz: f64,
    pub cutoff_hz: f64,
    /// min(1, fs_out / fs_in).
    pub scale: f64,
}

/// Cap on the design attenuation: the f32 data path cannot use more.
pub const ATTEN_CAP_DB: f64 = 140.0;
pub const PASS_HZ: f64 = 20_000.0;

impl AsrcDesign {
    /// Kaiser design (Kaiser 1974; Oppenheim and Schafer 7.6):
    /// `A = 8 + 14.36 N df` with `df = (f_stop - f_pass) / fs_ref`,
    /// `beta = 0.1102 (A - 8.7)` for A > 50 dB. When A exceeds the cap, the
    /// transition band is narrowed instead (pass edge kept at 20 kHz).
    pub fn new(fs_in: f64, fs_out: f64, taps: usize, phases: usize, rule: StopRule) -> Self {
        assert!(taps >= 8 && taps.is_multiple_of(2), "taps must be even");
        let fs_ref = fs_in.min(fs_out);
        let scale = (fs_out / fs_in).min(1.0);
        let mut stop = fs_ref - PASS_HZ;
        if rule == StopRule::StrictNyquist && fs_out < fs_in {
            stop = fs_out / 2.0;
        }
        let df = (stop - PASS_HZ) / fs_ref;
        let mut atten = 8.0 + 14.36 * taps as f64 * df;
        let mut stop_used = stop;
        if atten > ATTEN_CAP_DB {
            atten = ATTEN_CAP_DB;
            let df_used = (atten - 8.0) / (14.36 * taps as f64);
            stop_used = PASS_HZ + df_used * fs_ref;
        }
        let beta = if atten > 50.0 {
            0.1102 * (atten - 8.7)
        } else {
            0.5842 * (atten - 21.0).max(0.0).powf(0.4) + 0.07886 * (atten - 21.0).max(0.0)
        };
        Self {
            fs_in,
            fs_out,
            taps,
            phases,
            beta,
            atten_db: atten,
            pass_hz: PASS_HZ,
            stop_hz: stop_used,
            cutoff_hz: 0.5 * (PASS_HZ + stop_used),
            scale,
        }
    }

    /// H: input frames needed after the playhead's integer part.
    pub fn lookahead(&self) -> usize {
        (self.taps as f64 / (2.0 * self.scale)).ceil() as usize
    }

    /// Prototype impulse response at `t` prototype samples from centre.
    fn proto(&self, t: f64) -> f64 {
        let half = self.taps as f64 / 2.0;
        if t.abs() >= half {
            return 0.0;
        }
        let fs_ref = self.fs_in.min(self.fs_out);
        let fc = self.cutoff_hz / fs_ref; // cycles per reference sample
        let x = 2.0 * fc * t;
        let sinc = if x.abs() < 1e-12 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let r = t / half;
        let w = bessel_i0(self.beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(self.beta);
        2.0 * fc * sinc * w
    }
}

/// Modified Bessel function of the first kind, order 0 (power series).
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsrcError {
    /// `input.len()` differs from `input_needed`.
    InputLength { needed: usize, got: usize },
    /// Output block longer than the size given to `new`, or ratio out of range.
    Capacity,
}

pub struct Asrc {
    design: AsrcDesign,
    /// scale == 1: (L + 1) rows of N coefficients, row q = phase q / L.
    poly: Vec<f32>,
    /// scale < 1: flat prototype h(u / L - N / 2), u = 0 ..= N L, plus pad.
    flat: Vec<f32>,
    coef: Vec<f32>,
    buf: Vec<Frame>,
    fill: usize,
    /// Playhead relative to buf[0].
    pos: f64,
    /// Absolute input index of buf[0] (negative before the first rebase).
    base: i64,
    ka: usize,
    kb: usize,
    max_out: usize,
    max_rho: f64,
}

impl Asrc {
    /// Allocates all state. `max_out` is the largest output block,
    /// `max_rho` the largest ratio (input frames per output frame) used.
    pub fn new(design: &AsrcDesign, max_out: usize, max_rho: f64) -> Self {
        let n = design.taps;
        let l = design.phases;
        let ka = design.lookahead();
        let kb = ka - 1;
        let mut poly = Vec::new();
        let mut flat = Vec::new();
        if design.scale >= 1.0 {
            let mut p64 = vec![0.0f64; (l + 1) * n];
            for q in 0..=l {
                for j in 0..n {
                    let t = j as f64 + 1.0 - n as f64 / 2.0 - q as f64 / l as f64;
                    p64[q * n + j] = design.proto(t);
                }
            }
            // Normalise the mean DC gain over phases to 1.
            let dc: f64 = p64[..l * n].iter().sum::<f64>() / l as f64;
            poly = p64.iter().map(|v| (v / dc) as f32).collect();
        } else {
            let len = n * l + 1;
            let mut f64v: Vec<f64> = (0..len)
                .map(|u| design.proto(u as f64 / l as f64 - n as f64 / 2.0))
                .collect();
            let dc: f64 = f64v.iter().sum::<f64>() / l as f64;
            for v in &mut f64v {
                *v /= dc;
            }
            flat = f64v.iter().map(|&v| v as f32).collect();
            flat.push(0.0);
        }
        let cap = kb + ka + 4 + (max_rho * max_out as f64).ceil() as usize;
        let mut s = Self {
            design: design.clone(),
            poly,
            flat,
            coef: vec![0.0; if design.scale >= 1.0 { n } else { 2 * ka }],
            buf: vec![[0.0; 2]; cap],
            fill: 0,
            pos: 0.0,
            base: 0,
            ka,
            kb,
            max_out,
            max_rho,
        };
        s.reset(0.0);
        s
    }

    /// Zero the history and put the playhead at absolute input index
    /// `0 + phi`. Frames before index 0 read as silence.
    pub fn reset(&mut self, phi: f64) {
        self.buf.iter_mut().for_each(|f| *f = [0.0; 2]);
        self.fill = self.kb;
        self.pos = self.kb as f64 + phi.clamp(0.0, 0.999_999_999);
        self.base = -(self.kb as i64);
    }

    /// H, input frames read beyond the playhead's integer part.
    pub fn lookahead(&self) -> usize {
        self.ka
    }

    /// (R, phi): absolute input index and fractional phase of the next
    /// output frame.
    pub fn playhead(&self) -> (i64, f64) {
        let i = self.pos.floor();
        (self.base + i as i64, self.pos - i)
    }

    /// Input frames that must be supplied for the next `out` frames at `rho`.
    pub fn input_needed(&self, out: usize, rho: f64) -> usize {
        if out == 0 {
            return 0;
        }
        let last = self.pos + rho * (out - 1) as f64;
        let need = last.floor() as usize + self.ka + 1;
        need.saturating_sub(self.fill)
    }

    /// Resample one block at constant `rho`. `input` must hold exactly
    /// `input_needed(output.len(), rho)` frames. Never allocates.
    pub fn process(
        &mut self,
        rho: f64,
        input: &[Frame],
        output: &mut [Frame],
    ) -> Result<(), AsrcError> {
        if output.len() > self.max_out || !(rho > 0.0 && rho <= self.max_rho) {
            return Err(AsrcError::Capacity);
        }
        let needed = self.input_needed(output.len(), rho);
        if input.len() != needed {
            return Err(AsrcError::InputLength {
                needed,
                got: input.len(),
            });
        }
        let end = self.fill + needed;
        let dst = self
            .buf
            .get_mut(self.fill..end)
            .ok_or(AsrcError::Capacity)?;
        dst.copy_from_slice(input);
        self.fill = end;

        let pos0 = self.pos;
        if self.design.scale >= 1.0 {
            self.run_poly(pos0, rho, output)?;
        } else {
            self.run_flat(pos0, rho, output)?;
        }
        self.pos = pos0 + rho * output.len() as f64;

        // Rebase: keep kb frames before the playhead.
        let keep_from = (self.pos.floor() as usize).saturating_sub(self.kb);
        if keep_from > 0 {
            self.buf.copy_within(keep_from..self.fill, 0);
            self.fill -= keep_from;
            self.pos -= keep_from as f64;
            self.base += keep_from as i64;
        }
        Ok(())
    }

    fn run_poly(&mut self, pos0: f64, rho: f64, output: &mut [Frame]) -> Result<(), AsrcError> {
        let n = self.design.taps;
        let l = self.design.phases;
        let half = n / 2;
        for (k, out) in output.iter_mut().enumerate() {
            let p = pos0 + rho * k as f64;
            let i = p.floor();
            let q = (p - i) * l as f64;
            let q0 = (q.floor() as usize).min(l - 1);
            let a = (q - q0 as f64) as f32;
            let i = i as usize;
            let first = (i + 1).checked_sub(half).ok_or(AsrcError::Capacity)?;
            let (Some(row0), Some(row1), Some(x)) = (
                self.poly.get(q0 * n..q0 * n + n),
                self.poly.get((q0 + 1) * n..(q0 + 2) * n),
                self.buf.get(first..first + n),
            ) else {
                return Err(AsrcError::Capacity);
            };
            for ((c, r0), r1) in self.coef.iter_mut().zip(row0).zip(row1) {
                *c = r0 + a * (r1 - r0);
            }
            *out = dot2(x, &self.coef);
        }
        Ok(())
    }

    fn run_flat(&mut self, pos0: f64, rho: f64, output: &mut [Frame]) -> Result<(), AsrcError> {
        let n = self.design.taps as f64;
        let l = self.design.phases as f64;
        let s = self.design.scale;
        let span = self.ka + self.kb + 1;
        let top = (self.flat.len() - 2) as f64;
        for (k, out) in output.iter_mut().enumerate() {
            let p = pos0 + rho * k as f64;
            let i = p.floor() as usize;
            let first = i.checked_sub(self.kb).ok_or(AsrcError::Capacity)?;
            let coef = self.coef.get_mut(..span).ok_or(AsrcError::Capacity)?;
            for (j, c) in coef.iter_mut().enumerate() {
                // Per-tap position in the prototype table: f64 floor and lerp.
                let t = ((first + j) as f64 - p) * s;
                let u = (t + n / 2.0) * l;
                *c = if u <= 0.0 || u >= top {
                    0.0
                } else {
                    let u0 = u.floor() as usize;
                    let a = (u - u0 as f64) as f32;
                    match self.flat.get(u0..u0 + 2) {
                        Some([f0, f1]) => (f0 + a * (f1 - f0)) * s as f32,
                        _ => 0.0,
                    }
                };
            }
            let x = self
                .buf
                .get(first..first + span)
                .ok_or(AsrcError::Capacity)?;
            *out = dot2(x, coef);
        }
        Ok(())
    }
}

/// Stereo dot product with four partial sums per channel (f32).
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
