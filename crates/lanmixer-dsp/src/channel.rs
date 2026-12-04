//! Per-channel gain, mute, pan and meters (SPEC 5.5.4, 5.8).
//!
//! [`ChannelStrip`] runs on the render thread, in place, at `fs_out`, after
//! the ASRC and fades. It never allocates, locks or panics.
//!
//! # Gain, mute, pan
//!
//! The strip ramps the *total per-channel gain*: `lin(gain_db) * pan gain`,
//! or 0 when muted. Left and right ramp independently. Mute and unmute are
//! the same ramp, to and from 0.
//!
//! * `gain_db` is clamped to [`GAIN_DB_MIN`]..=[`GAIN_DB_MAX`] (-60..+12 dB),
//!   `pan` to -1..=1. A non-finite field in [`StripParams`] is ignored (the
//!   previous value of that field stays).
//! * Pan law, for `p` in -1..=1: `gL = min(1, 1 - p)` and
//!   `gR = min(1, 1 + p)` (see [`pan_gains`]). Centre is unity on both
//!   sides; `p = -1` silences the right channel, `p = +1` the left.
//! * A ramp lasts exactly [`ramp_frames`]`(fs_out) = (fs_out * 5 + 500) / 1000`
//!   frames (221, 240, 480, 960 at 44.1, 48, 96, 192 kHz). Frame `j` (from 0)
//!   after a retarget uses `start + (target - start) * (j + 1) / N`, so the
//!   `N`th frame lands bit-exactly on the target. The ramp is linear and
//!   monotonic. A new target arriving mid-ramp starts a full new ramp from
//!   the current value. Re-applying an unchanged target does nothing.
//!
//! # Meters
//!
//! [`ChannelStrip::new_metered`] returns a [`MeterReader`]. Meters are
//! post-strip, per channel: `peak = max |x|`, `rms = sqrt(sum(x^2) / n)`,
//! over the window since the previous publish. The render side accumulates
//! locally (peak `f32`, sum of squares `f64`, frame count) and, at the end of
//! each [`ChannelStrip::process`] block, publishes only if the reader has
//! asked. There is no peak hold or decay; an empty window reads 0. Input is
//! finite (sanitized at ingest, SPEC 5.2); as a safety net a non-finite
//! sample is ignored by the meters (counted as silence) and a gain of
//! exactly 0 (muted, or a fully panned-away side) outputs exactly 0 for any
//! input, `Inf` and `NaN` included.
//!
//! ## Publish protocol (single reader, single writer)
//!
//! `request: AtomicU32` is written only by the reader, `ack: AtomicU32` only
//! by the writer, and two `AtomicU64` words carry the values (peak L/R and
//! RMS L/R, two `f32` bit patterns each).
//!
//! 1. Reader: `request.store(r, Release)`.
//! 2. Writer, at block end: `request.load(Acquire)`; if it differs from the
//!    last one answered, store both words (`Relaxed`), then
//!    `ack.store(r, Release)`, and reset its accumulators.
//! 3. Reader: `ack.load(Acquire) == r`, then read both words (`Relaxed`).
//!
//! The reader issues the next request only after consuming the answer, so
//! the writer never overwrites words being read; the `Release`/`Acquire`
//! pair in steps 1/2 orders the reader's reads before the next overwrite, and
//! the pair in steps 2/3 makes both words visible together.
//!
//! # Command word
//!
//! [`StripCommandCell`] carries target params from the control thread to the
//! render thread in one `AtomicU64`, so generation and params cannot tear.
//! `publish` stores with `Release`, `load` with `Acquire`; the slot compares
//! the returned generation with the one it is bound to (SPEC 5.3.2).
//!
//! | Bits   | Field |
//! | :----- | :---- |
//! | 63-32  | generation (`u32`) |
//! | 31-16  | pan, Q15 `i16` (`round(pan * 32767)`) |
//! | 15-1   | gain, centi-dB, 15-bit two's complement |
//! | 0      | mute |
//!
//! Quantization: gain is stored in 0.01 dB steps (the clamped range
//! -6000..=1200 fits 15 bits, so nothing is lost versus an `i16`); pan in
//! steps of 1/32767, so it round-trips to within about 1/65534. Gain and pan are
//! clamped before encoding; a non-finite field is encoded as 0 dB / centre.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::ringbuf::Frame;

/// Lowest gain, dB.
pub const GAIN_DB_MIN: f32 = -60.0;
/// Highest gain, dB.
pub const GAIN_DB_MAX: f32 = 12.0;

/// Converts dB to a linear amplitude factor (0 dB = 1.0).
#[must_use]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Converts a linear amplitude to dB (1.0 = 0 dBFS). Zero (and any
/// non-positive input) maps to `-inf`.
#[must_use]
pub fn lin_to_db(lin: f32) -> f32 {
    if lin <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * lin.log10()
    }
}

/// Pan law: returns `(gL, gR) = (min(1, 1 - p), min(1, 1 + p))` for `pan`
/// clamped to -1..=1. A non-finite `pan` is treated as centre.
#[must_use]
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = if pan.is_finite() {
        pan.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    ((1.0 - p).min(1.0), (1.0 + p).min(1.0))
}

/// Number of output frames in a gain ramp at `fs_out`:
/// `(fs_out * 5 + 500) / 1000` (integer arithmetic), at least 1.
#[must_use]
pub fn ramp_frames(fs_out: u32) -> u32 {
    let n = (u64::from(fs_out) * 5 + 500) / 1000;
    u32::try_from(n).unwrap_or(u32::MAX).max(1)
}

/// User-facing strip parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripParams {
    /// Gain in dB (clamped to -60..+12).
    pub gain_db: f32,
    /// Pan/balance in -1..=1.
    pub pan: f32,
    /// Muted.
    pub muted: bool,
}

impl Default for StripParams {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            pan: 0.0,
            muted: false,
        }
    }
}

impl StripParams {
    fn sanitized(self) -> Self {
        Self {
            gain_db: if self.gain_db.is_finite() {
                self.gain_db.clamp(GAIN_DB_MIN, GAIN_DB_MAX)
            } else {
                0.0
            },
            pan: if self.pan.is_finite() {
                self.pan.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            muted: self.muted,
        }
    }
}

/// Per-channel strip: ramped gain/mute/pan plus optional meters.
///
/// Inf/NaN input is not sanitised: it passes through (scaled) while the gain
/// is non-zero, including during the 5 ms mute ramp, and the output becomes
/// exactly 0 only once the gain reaches exactly 0 (the final ramp frame).
/// Meters ignore non-finite samples.
#[derive(Debug)]
pub struct ChannelStrip {
    ramp_n: u32,
    params: StripParams,
    start: [f32; 2],
    target: [f32; 2],
    cur: [f32; 2],
    /// Frames of the current ramp already played; `>= ramp_n` means idle.
    k: u32,
    meter: Option<MeterWriter>,
}

impl ChannelStrip {
    /// Creates a strip at unity gain, centre, unmuted, without meters.
    #[must_use]
    pub fn new(fs_out: u32) -> Self {
        Self {
            ramp_n: ramp_frames(fs_out),
            params: StripParams::default(),
            start: [1.0; 2],
            target: [1.0; 2],
            cur: [1.0; 2],
            k: u32::MAX,
            meter: None,
        }
    }

    /// Creates a strip with meters; the reader goes to the thread that
    /// displays them. Allocates once, here.
    #[must_use]
    pub fn new_metered(fs_out: u32) -> (Self, MeterReader) {
        let (w, r) = meter_pair();
        let mut s = Self::new(fs_out);
        s.meter = Some(w);
        (s, r)
    }

    /// Ramp length in frames.
    #[must_use]
    pub fn ramp_frames(&self) -> u32 {
        self.ramp_n
    }

    /// Current (mid-ramp) total gain per channel, `[left, right]`.
    #[must_use]
    pub fn current_gain(&self) -> [f32; 2] {
        self.cur
    }

    /// Target total gain per channel, `[left, right]`.
    #[must_use]
    pub fn target_gain(&self) -> [f32; 2] {
        self.target
    }

    /// Current effective (sanitized) parameters.
    #[must_use]
    pub fn params(&self) -> StripParams {
        self.params
    }

    /// Sets new targets. Non-finite fields are ignored; others are clamped.
    /// If the resulting total gain target changes, a new full ramp starts
    /// from the current value; otherwise nothing happens.
    pub fn set_params(&mut self, p: StripParams) {
        let mut next = self.params;
        if p.gain_db.is_finite() {
            next.gain_db = p.gain_db;
        }
        if p.pan.is_finite() {
            next.pan = p.pan;
        }
        next.muted = p.muted;
        self.params = next.sanitized();
        let t = Self::total_target(self.params);
        if t != self.target {
            self.start = self.cur;
            self.target = t;
            self.k = 0;
        }
    }

    /// Jumps to `p` immediately, with no ramp (for slot (re)binding).
    pub fn reset_to(&mut self, p: StripParams) {
        self.params = p.sanitized();
        let t = Self::total_target(self.params);
        self.start = t;
        self.target = t;
        self.cur = t;
        self.k = u32::MAX;
    }

    /// The output device was (re)opened at `fs_out`: the ramp length
    /// follows the new rate ([`ramp_frames`]) and a ramp in progress snaps
    /// to its target (the device starts silent, so there is nothing to
    /// ramp from). Parameters and meters are kept. Never allocates.
    pub fn on_device_open(&mut self, fs_out: u32) {
        self.ramp_n = ramp_frames(fs_out);
        self.start = self.target;
        self.cur = self.target;
        self.k = u32::MAX;
    }

    fn total_target(p: StripParams) -> [f32; 2] {
        if p.muted {
            return [0.0, 0.0];
        }
        let lin = db_to_lin(p.gain_db);
        let (gl, gr) = pan_gains(p.pan);
        [lin * gl, lin * gr]
    }

    /// Applies the strip to `block` in place and updates the meters.
    pub fn process(&mut self, block: &mut [Frame]) {
        let ramping = self.ramp_n.saturating_sub(self.k) as usize;
        let n_ramp = ramping.min(block.len());
        let (head, tail) = block.split_at_mut(n_ramp);
        for f in head.iter_mut() {
            self.k += 1;
            if self.k >= self.ramp_n {
                self.cur = self.target;
            } else {
                let frac = self.k as f32 / self.ramp_n as f32;
                for c in 0..2 {
                    let (s, t) = (self.start[c], self.target[c]);
                    let v = s + (t - s) * frac;
                    self.cur[c] = v.clamp(s.min(t), s.max(t));
                }
            }
            f[0] = apply_gain(f[0], self.cur[0]);
            f[1] = apply_gain(f[1], self.cur[1]);
        }
        let [gl, gr] = self.cur;
        for f in tail.iter_mut() {
            f[0] = apply_gain(f[0], gl);
            f[1] = apply_gain(f[1], gr);
        }
        if let Some(m) = self.meter.as_mut() {
            m.observe(block);
            m.end_block();
        }
    }
}

/// `x * g`, except that a gain of exactly 0 yields exactly 0 for any `x`
/// (including `Inf` and `NaN`, where `0 * x` would be `NaN`). This makes a
/// muted (or fully panned-away) channel silent whatever the input.
#[inline]
fn apply_gain(x: f32, g: f32) -> f32 {
    if g == 0.0 { 0.0 } else { x * g }
}

/// Meter values for one window.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeterReading {
    /// Peak `max |x|` per channel, linear.
    pub peak: [f32; 2],
    /// RMS per channel, linear.
    pub rms: [f32; 2],
}

#[derive(Debug, Default)]
struct MeterShared {
    request: AtomicU32,
    ack: AtomicU32,
    peak: AtomicU64,
    rms: AtomicU64,
}

fn pack(v: [f32; 2]) -> u64 {
    u64::from(v[0].to_bits()) | (u64::from(v[1].to_bits()) << 32)
}

fn unpack(w: u64) -> [f32; 2] {
    [f32::from_bits(w as u32), f32::from_bits((w >> 32) as u32)]
}

fn meter_pair() -> (MeterWriter, MeterReader) {
    let shared = Arc::new(MeterShared::default());
    (
        MeterWriter {
            shared: Arc::clone(&shared),
            answered: 0,
            peak: [0.0; 2],
            sumsq: [0.0; 2],
            n: 0,
        },
        MeterReader {
            shared,
            requested: 0,
            outstanding: false,
        },
    )
}

/// Render-side meter accumulator (see the module docs for the protocol).
#[derive(Debug)]
pub(crate) struct MeterWriter {
    shared: Arc<MeterShared>,
    answered: u32,
    peak: [f32; 2],
    sumsq: [f64; 2],
    n: u64,
}

impl MeterWriter {
    /// Accumulates a block of post-strip frames. A non-finite sample
    /// contributes nothing to the peak or the sum of squares (it still
    /// counts as a frame of the window, i.e. as silence), so it cannot
    /// corrupt a window.
    pub(crate) fn observe(&mut self, block: &[Frame]) {
        for f in block {
            for c in 0..2 {
                let x = f[c];
                if !x.is_finite() {
                    continue;
                }
                let a = x.abs();
                if a > self.peak[c] {
                    self.peak[c] = a;
                }
                self.sumsq[c] += f64::from(x) * f64::from(x);
            }
        }
        self.n += block.len() as u64;
    }

    /// At block end: publishes and resets if the reader has asked.
    pub(crate) fn end_block(&mut self) {
        let req = self.shared.request.load(Ordering::Acquire);
        if req == self.answered {
            return;
        }
        let rms = if self.n == 0 {
            [0.0; 2]
        } else {
            let n = self.n as f64;
            [
                (self.sumsq[0] / n).sqrt() as f32,
                (self.sumsq[1] / n).sqrt() as f32,
            ]
        };
        self.shared.peak.store(pack(self.peak), Ordering::Relaxed);
        self.shared.rms.store(pack(rms), Ordering::Relaxed);
        self.shared.ack.store(req, Ordering::Release);
        self.answered = req;
        self.peak = [0.0; 2];
        self.sumsq = [0.0; 2];
        self.n = 0;
    }
}

/// Reader side of the meters. Single reader.
#[derive(Debug)]
pub struct MeterReader {
    shared: Arc<MeterShared>,
    requested: u32,
    outstanding: bool,
}

impl MeterReader {
    /// Returns the window published since the previous answered request, if
    /// the render side has answered, and arms the next request. The first
    /// call only arms (returns `None`). Never blocks.
    ///
    /// # Latency
    ///
    /// A reading covers the window from the render side's previous publish
    /// to the first block end after the request that this call armed one
    /// `read` earlier. If the reader pauses (no calls for a while), the
    /// request armed by the last call stays pending and is answered at the
    /// next block end. The first `read` after the pause therefore returns a
    /// normal-length window, but an old one from before the pause; the second
    /// `read` is the one that spans the whole pause (everything since that
    /// publish). The UI should discard the second reading after a pause and
    /// use the following ones.
    ///
    /// The same lag applies to a rebind: windows are not generation-tagged,
    /// and both the first and the second reading after a slot's generation
    /// changes start before the rebind, so they can hold the previous
    /// session's audio. `ControlSlots::telemetry` discards those two
    /// (SPEC §5.12).
    pub fn read(&mut self) -> Option<MeterReading> {
        let mut out = None;
        if self.outstanding && self.shared.ack.load(Ordering::Acquire) == self.requested {
            out = Some(MeterReading {
                peak: unpack(self.shared.peak.load(Ordering::Relaxed)),
                rms: unpack(self.shared.rms.load(Ordering::Relaxed)),
            });
            self.outstanding = false;
        }
        if !self.outstanding {
            self.requested = self.requested.wrapping_add(1);
            self.shared.request.store(self.requested, Ordering::Release);
            self.outstanding = true;
        }
        out
    }
}

/// A strip command: params tagged with a slot generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripCommand {
    /// Slot generation the command belongs to; 0 = nothing published yet.
    pub generation: u32,
    /// Target parameters (after quantization when loaded).
    pub params: StripParams,
}

/// Single-word command transport (see the module docs for the bit layout
/// and orderings).
#[derive(Debug)]
pub struct StripCommandCell(AtomicU64);

impl Default for StripCommandCell {
    fn default() -> Self {
        Self::new()
    }
}

impl StripCommandCell {
    /// Creates a cell holding generation 0 with default params.
    #[must_use]
    pub fn new() -> Self {
        Self(AtomicU64::new(encode(&StripCommand {
            generation: 0,
            params: StripParams::default(),
        })))
    }

    /// Publishes a command (`Release`). Writer: control thread.
    pub fn publish(&self, cmd: &StripCommand) {
        self.0.store(encode(cmd), Ordering::Release);
    }

    /// Loads the latest command (`Acquire`). Reader: render thread.
    #[must_use]
    pub fn load(&self) -> StripCommand {
        decode(self.0.load(Ordering::Acquire))
    }
}

const PAN_Q: f32 = 32767.0;

fn encode(cmd: &StripCommand) -> u64 {
    let p = cmd.params.sanitized();
    // Clamped, so -6000..=1200 and -32767..=32767: the casts cannot truncate.
    let gain = (p.gain_db * 100.0).round() as i32;
    let pan = (p.pan * PAN_Q).round() as i32;
    (u64::from(cmd.generation) << 32)
        | (u64::from(pan as i16 as u16) << 16)
        | (u64::from((gain as u32) & 0x7FFF) << 1)
        | u64::from(p.muted)
}

fn decode(w: u64) -> StripCommand {
    let raw = ((w >> 1) & 0x7FFF) as i32;
    let gain = (raw << 17) >> 17; // sign-extend 15 bits
    let pan = i32::from((w >> 16) as u16 as i16);
    StripCommand {
        generation: (w >> 32) as u32,
        params: StripParams {
            gain_db: gain as f32 / 100.0,
            pan: pan as f32 / PAN_Q,
            muted: w & 1 != 0,
        },
    }
}
