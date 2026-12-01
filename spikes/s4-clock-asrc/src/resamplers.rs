//! A common driver interface over the custom ASRC and rubato, so the same
//! measurements run on both.

use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Adjustable, Async, FixedAsync, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

use crate::asrc::{Asrc, AsrcDesign, Frame};

pub trait Driver {
    /// Set the ratio (input frames per output frame) for the next block of
    /// `out` frames and return how many input frames it needs.
    fn prepare(&mut self, rho: f64, out: usize) -> usize;
    /// Process the block prepared last. `input.len()` is what `prepare`
    /// returned.
    fn process(&mut self, input: &[Frame], output: &mut [Frame]);
    /// Reported algorithmic delay, in input frames (the look-ahead H).
    fn reported_delay_in(&self) -> f64;
    /// Fractional phase phi, if the implementation exposes it.
    fn phase(&self) -> Option<f64>;
}

pub struct CustomDriver {
    pub asrc: Asrc,
    rho: f64,
}

impl CustomDriver {
    pub fn new(design: &AsrcDesign, max_out: usize) -> Self {
        let nominal = design.fs_in / design.fs_out;
        Self {
            asrc: Asrc::new(design, max_out, nominal * 1.01),
            rho: nominal,
        }
    }
}

impl Driver for CustomDriver {
    fn prepare(&mut self, rho: f64, out: usize) -> usize {
        self.rho = rho;
        self.asrc.input_needed(out, rho)
    }
    fn process(&mut self, input: &[Frame], output: &mut [Frame]) {
        self.asrc
            .process(self.rho, input, output)
            .expect("custom asrc block");
    }
    fn reported_delay_in(&self) -> f64 {
        self.asrc.lookahead() as f64
    }
    fn phase(&self) -> Option<f64> {
        Some(self.asrc.playhead().1)
    }
}

/// rubato 5 `Async` sinc resampler, fixed output block, f32.
pub struct RubatoDriver {
    r: Async<f32>,
    inbuf: Vec<f32>,
    outbuf: Vec<f32>,
    nominal_ratio: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct RubatoCfg {
    pub sinc_len: usize,
    pub oversampling: usize,
    pub window: WindowFunction,
    pub interp: SincInterpolationType,
}

impl RubatoDriver {
    pub fn new(cfg: RubatoCfg, fs_in: f64, fs_out: f64, block: usize) -> Self {
        let params = SincInterpolationParameters::new(cfg.sinc_len, cfg.window)
            .oversampling_factor(cfg.oversampling)
            .interpolation(cfg.interp);
        let ratio = fs_out / fs_in;
        let r = Async::<f32>::new_sinc(ratio, 1.01, &params, block, 2, FixedAsync::Output)
            .expect("rubato construction");
        let inmax = r.input_frames_max();
        let outmax = r.output_frames_max();
        Self {
            r,
            inbuf: vec![0.0; 2 * inmax],
            outbuf: vec![0.0; 2 * outmax],
            nominal_ratio: ratio,
        }
    }
}

impl Driver for RubatoDriver {
    fn prepare(&mut self, rho: f64, out: usize) -> usize {
        assert_eq!(out, self.r.output_frames_next(), "fixed output block");
        // rubato's ratio is output / input = 1 / rho. No ramp: the ratio
        // steps at the block boundary, like the custom ASRC.
        let rel = (1.0 / rho) / self.nominal_ratio;
        self.r
            .set_resample_ratio_relative(rel, false)
            .expect("ratio in range");
        self.r.input_frames_next()
    }
    fn process(&mut self, input: &[Frame], output: &mut [Frame]) {
        let nin = input.len();
        let nout = output.len();
        self.inbuf[..2 * nin].copy_from_slice(input.as_flattened());
        let ia = InterleavedSlice::new(&self.inbuf[..], 2, nin).expect("in adapter");
        let outlen = self.outbuf.len() / 2;
        let mut oa =
            InterleavedSlice::new_mut(&mut self.outbuf[..], 2, outlen).expect("out adapter");
        let (_, written) = self
            .r
            .process_into_buffer(&ia, &mut oa, None)
            .expect("rubato process");
        assert_eq!(written, nout);
        output
            .as_flattened_mut()
            .copy_from_slice(&self.outbuf[..2 * nout]);
    }
    fn reported_delay_in(&self) -> f64 {
        // output_delay() is in output frames, truncated to an integer.
        self.r.output_delay() as f64 / self.nominal_ratio
    }
    fn phase(&self) -> Option<f64> {
        None
    }
}
