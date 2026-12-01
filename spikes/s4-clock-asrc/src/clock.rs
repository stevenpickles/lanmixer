//! Clock recovery: timestamp DLLs and the PI trim controller (SPEC 5.6).
//!
//! Both pieces are written as they would run in production: plain f64
//! state, no allocation, one call per event.

use std::f64::consts::PI;

/// -3 dB bandwidth of the closed-loop response (Ks + w^2)/(s^2 + 2 z w s + w^2)
/// divided by the natural frequency: f3dB = kappa(zeta) * fn.
pub fn kappa(zeta: f64) -> f64 {
    let a = 1.0 + 2.0 * zeta * zeta;
    (a + (a * a + 1.0).sqrt()).sqrt()
}

/// Natural angular frequency for a given closed-loop -3 dB bandwidth.
pub fn omega_for(f3db: f64, zeta: f64) -> f64 {
    2.0 * PI * f3db / kappa(zeta)
}

// ---------------------------------------------------------------- DLL

#[derive(Clone, Copy, Debug)]
pub struct DllParams {
    /// Closed-loop -3 dB bandwidth at age 0, Hz.
    pub f_start: f64,
    /// Final bandwidth, Hz.
    pub f_end: f64,
    /// Geometric glide time from f_start to f_end, s.
    pub glide_s: f64,
    pub zeta: f64,
    /// Updates closer than this to the previous one belong to the same
    /// burst; the burst's update is redone with the latest point, so the
    /// DLL tracks the write index after each burst (0 disables).
    pub burst_eps_s: f64,
    /// Use least-squares (growing-memory) gains at start-up.
    pub least_squares_start: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct DllState {
    p: f64,
    r: f64,
    t: f64,
    age: f64,
    n: f64,
    /// Running mean square of the prediction error (frames^2).
    var: f64,
}

/// Second-order DLL over (time, cumulative frames) pairs with irregular
/// update spacing: gains are per unit time (K1 = 2 zeta w, K2 = w^2) and
/// are multiplied by the elapsed time at each update.
#[derive(Clone, Debug)]
pub struct Dll {
    prm: DllParams,
    st: DllState,
    pre_burst: DllState,
    last_t: f64,
    init: bool,
    seed_burst: bool,
    nominal: f64,
}

impl Dll {
    pub fn new(prm: DllParams, nominal_rate: f64) -> Self {
        Self {
            prm,
            st: DllState::default(),
            pre_burst: DllState::default(),
            last_t: 0.0,
            init: false,
            seed_burst: false,
            nominal: nominal_rate,
        }
    }

    pub fn is_init(&self) -> bool {
        self.init
    }

    pub fn rate(&self) -> f64 {
        self.st.r
    }

    /// Estimated standard error of the rate, as a fraction of the rate,
    /// from the least-squares formula sigma * sqrt(12 / (n T^2)).
    pub fn rate_sigma(&self) -> f64 {
        if self.st.n < 3.0 || self.st.age <= 0.0 {
            return f64::INFINITY;
        }
        self.st.var.sqrt() * (12.0 / (self.st.n * self.st.age * self.st.age)).sqrt() / self.st.r
    }

    /// Re-seed the phase at (t, w), keeping the rate estimate and age if
    /// the DLL was running (same clock pair).
    pub fn reseed(&mut self, t: f64, w: f64) {
        if !self.init {
            self.st = DllState {
                p: w,
                r: self.nominal,
                t,
                age: 0.0,
                n: 1.0,
                var: 0.0,
            };
            self.init = true;
            self.seed_burst = true;
        } else {
            self.st.p = w;
            self.st.t = t;
        }
        self.pre_burst = self.st;
        self.last_t = t;
    }

    /// Shift the tracked position by `dw` frames (frames of the source
    /// timeline that were never written, e.g. a lost stretch that started a
    /// new ring timeline).
    pub fn shift(&mut self, dw: f64) {
        self.st.p += dw;
        self.pre_burst.p += dw;
    }

    pub fn update(&mut self, t: f64, w: f64) {
        if !self.init {
            self.reseed(t, w);
            return;
        }
        let coalesce = self.prm.burst_eps_s > 0.0 && t - self.last_t < self.prm.burst_eps_s;
        if coalesce {
            self.st = self.pre_burst;
        } else {
            self.pre_burst = self.st;
        }
        self.last_t = t;
        if !coalesce {
            self.seed_burst = false;
        }
        if coalesce && self.seed_burst {
            // Still inside the first burst: move the seed to its end.
            self.st.p = w;
            self.st.t = t;
            self.pre_burst = self.st;
            return;
        }
        let dt = (t - self.st.t).max(0.0);
        let x = (self.st.age / self.prm.glide_s).clamp(0.0, 1.0);
        let f3 = self.prm.f_start * (self.prm.f_end / self.prm.f_start).powf(x);
        let w0 = omega_for(f3, self.prm.zeta);
        let pred = self.st.p + self.st.r * dt;
        let e = w - pred;
        self.st.n += 1.0;
        self.st.age += dt;
        // Growing-memory least-squares gains (alpha-beta form) until they
        // fall below the steady-state gains: removes the start-up transient.
        let n = self.st.n;
        let t_avg = (self.st.age / (n - 1.0)).max(1e-6);
        let k1_ls = 2.0 * (2.0 * n - 1.0) / (n * (n + 1.0));
        let k2_ls = 6.0 / (n * (n + 1.0) * t_avg);
        let k1_ss = (2.0 * self.prm.zeta * w0 * dt).min(1.0);
        let (k1, k2) = if self.prm.least_squares_start && k1_ls > k1_ss {
            (k1_ls, k2_ls)
        } else {
            (k1_ss, w0 * w0 * dt)
        };
        self.st.p = pred + k1 * e;
        self.st.r += k2 * e;
        let a = (dt / 2.0).min(1.0);
        self.st.var += a * (e * e - self.st.var);
        self.st.t = t;
    }

    /// Smoothed position at time t.
    pub fn eval(&self, t: f64) -> f64 {
        self.st.p + self.st.r * (t - self.st.t)
    }
}

// ---------------------------------------------------------------- PI loop

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Acquisition,
    Blend,
    Tracking,
}

#[derive(Clone, Copy, Debug)]
pub struct PiParams {
    /// Closed-loop -3 dB bandwidths, Hz.
    pub acq_f3db: f64,
    pub trk_f3db: f64,
    pub zeta: f64,
    /// Design damping of the tracking PI (the error low-pass lowers the
    /// effective damping, so this is set above the target value).
    pub zeta_trk: f64,
    /// Trim clamps (fraction, not ppm).
    pub clamp_acq: f64,
    pub clamp_trk: f64,
    /// Slew limits, fraction per second.
    pub slew_acq: f64,
    pub slew_trk: f64,
    /// Lock criterion: at least `lock_min_s` in acquisition, and the 0.5 s
    /// average error within +-`lock_err_ms` continuously for `lock_hold_s`.
    pub lock_min_s: f64,
    pub lock_err_ms: f64,
    pub lock_hold_s: f64,
    /// ... and the DLLs' combined rate standard error below this (fraction).
    pub lock_sigma: f64,
    /// Seed the integrator with the DLL rate ratio when the blend starts.
    pub seed_from_dll: bool,
    /// Keep feeding the (low-passed) DLL rate ratio forward after lock;
    /// otherwise it only seeds the integrator at lock.
    pub rate_ff: bool,
    /// Gain glide from acquisition to tracking, s. Lock is declared at its
    /// end.
    pub blend_s: f64,
    /// First-order low-pass on the error in tracking (time constant, s;
    /// glides in from 0 during the blend). Keeps block-rate DLL noise out of
    /// the proportional path, so the trim is smooth and the slew limiter
    /// does not chatter.
    pub err_lp_s: f64,
}

#[derive(Clone, Debug)]
pub struct ClockLoop {
    prm: PiParams,
    mode: Mode,
    t_mode: f64,
    integ: f64,
    delta: f64,
    kp_prev: f64,
    e_avg: f64,
    e_f: f64,
    /// Rate feed-forward from the DLLs (low-passed), used after lock.
    ff: f64,
    hold: f64,
    pub locked_trim: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Gains {
    pub kp: f64,
    pub ki: f64,
    pub clamp: f64,
    pub slew: f64,
}

impl ClockLoop {
    pub fn new(prm: PiParams) -> Self {
        Self {
            prm,
            mode: Mode::Acquisition,
            t_mode: 0.0,
            integ: 0.0,
            delta: 0.0,
            kp_prev: 0.0,
            e_avg: 0.0,
            e_f: 0.0,
            ff: 0.0,
            hold: 0.0,
            locked_trim: None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn delta(&self) -> f64 {
        self.delta
    }

    /// Gains per ms of fill error: Kp = 2 zeta w / 1000, Ki = w^2 / 1000,
    /// from the plant d(fill_ms)/dt = 1000 (drift - delta).
    pub fn gains_for(&self, mode: Mode, t_mode: f64) -> Gains {
        let p = &self.prm;
        let wa = omega_for(p.acq_f3db, p.zeta);
        let wt = omega_for(p.trk_f3db, p.zeta_trk);
        let (w, z, clamp, slew) = match mode {
            Mode::Acquisition => (wa, p.zeta, p.clamp_acq, p.slew_acq),
            Mode::Tracking => (wt, p.zeta_trk, p.clamp_trk, p.slew_trk),
            Mode::Blend => {
                let x = (t_mode / p.blend_s).clamp(0.0, 1.0);
                (
                    wa * (wt / wa).powf(x),
                    p.zeta + (p.zeta_trk - p.zeta) * x,
                    p.clamp_acq,
                    p.slew_acq * (p.slew_trk / p.slew_acq).powf(x),
                )
            }
        };
        Gains {
            kp: 2.0 * z * w / 1000.0,
            ki: w * w / 1000.0,
            clamp,
            slew,
        }
    }

    /// Enter Streaming. `seed` is the integrator seed (last locked trim on a
    /// re-prime), `mode` the starting mode.
    pub fn start(&mut self, seed: f64, mode: Mode) {
        self.mode = mode;
        self.t_mode = 0.0;
        if mode != Mode::Acquisition && self.prm.seed_from_dll {
            self.ff = seed;
            self.integ = 0.0;
        } else {
            self.ff = 0.0;
            self.integ = seed;
        }
        self.delta = seed;
        self.kp_prev = self.gains_for(mode, 0.0).kp;
        self.e_avg = 0.0;
        self.e_f = 0.0;
        self.hold = 0.0;
    }

    /// Back to acquisition (large target change after lock). The integrator
    /// is kept.
    pub fn reacquire(&mut self) {
        self.mode = Mode::Acquisition;
        self.t_mode = 0.0;
        self.hold = 0.0;
        self.kp_prev = self.gains_for(Mode::Acquisition, 0.0).kp;
        self.integ += self.ff;
        self.ff = 0.0;
    }

    /// One block: error in ms, block period in s. Returns the new trim.
    /// `rate` is the DLL estimate of the trim that matches the clocks,
    /// (r_W / fs_in) / (r_Y / fs_out) - 1, with its standard error.
    pub fn update(&mut self, e: f64, dt: f64, rate: (f64, f64)) -> f64 {
        self.t_mode += dt;
        let tau = match self.mode {
            Mode::Acquisition => 0.0,
            Mode::Blend => self.prm.err_lp_s * (self.t_mode / self.prm.blend_s).clamp(0.0, 1.0),
            Mode::Tracking => self.prm.err_lp_s,
        };
        self.e_f += (e - self.e_f) * dt / (tau + dt);
        let e_raw = e;
        let e = self.e_f;
        let g = self.gains_for(self.mode, self.t_mode);
        // Bumpless gain change: keep Kp e + I continuous.
        self.integ += (self.kp_prev - g.kp) * e;
        self.kp_prev = g.kp;
        if self.mode != Mode::Acquisition && self.prm.rate_ff && rate.0.is_finite() {
            let tf = self.prm.err_lp_s;
            self.ff += (rate.0 - self.ff) * dt / (tf + dt);
        }
        let i_next = self.integ + g.ki * e * dt;
        let raw = self.ff + g.kp * e + i_next;
        let clamped = raw.clamp(-g.clamp, g.clamp);
        let step = g.slew * dt;
        let limited = clamped.clamp(self.delta - step, self.delta + step);
        if limited == raw {
            self.integ = i_next;
        }
        self.delta = limited;

        // Mode logic.
        let a = (dt / 0.5).min(1.0);
        self.e_avg += a * (e_raw - self.e_avg);
        match self.mode {
            Mode::Acquisition => {
                if self.t_mode >= self.prm.lock_min_s
                    && self.e_avg.abs() <= self.prm.lock_err_ms
                    && rate.1 <= self.prm.lock_sigma
                {
                    self.hold += dt;
                } else {
                    self.hold = 0.0;
                }
                if self.hold >= self.prm.lock_hold_s {
                    self.mode = Mode::Blend;
                    self.t_mode = 0.0;
                    if self.prm.seed_from_dll {
                        self.ff = rate.0;
                        self.integ = 0.0;
                    }
                }
            }
            Mode::Blend => {
                if self.t_mode >= self.prm.blend_s {
                    self.mode = Mode::Tracking;
                    self.t_mode = 0.0;
                    self.kp_prev = self.gains_for(Mode::Tracking, 0.0).kp;
                }
            }
            Mode::Tracking => {
                self.locked_trim = Some(self.ff + self.integ);
            }
        }
        self.delta
    }
}
