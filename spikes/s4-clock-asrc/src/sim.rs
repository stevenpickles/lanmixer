//! Event-driven simulation of one client stream into one server slot:
//! client capture clock with drift, packetizer, jittered arrivals, server
//! ingest (SPEC 5.4, simplified to what clock recovery sees), the render
//! state machine (Priming / Streaming / Concealing / Stalled, SPEC 5.3.4 and
//! 5.5), the adaptive target (SPEC 5.6.4), both DLLs and the PI loop.
//!
//! Audio samples are not computed here; the ASRC is modelled by its read
//! position `P = R + phi` advancing by `rho` per output frame, which is
//! exactly what the custom ASRC does (`asrc.rs`).

use std::collections::VecDeque;

use crate::clock::{ClockLoop, Dll, DllParams, Mode, PiParams};
use crate::rng::{Rng, hash_str};

pub const RING_CAPACITY: f64 = 38_400.0;
pub const WARMUP_S: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetPolicy {
    /// SPEC 5.6.4 as written: the PI error uses target_ms directly.
    Immediate,
    /// Proposed: after lock the PI error uses a target that moves toward
    /// target_ms at most `rate` ms/s (rises and falls).
    Slewed,
}

#[derive(Clone, Copy, Debug)]
pub struct LoopCfg {
    pub arr_dll: DllParams,
    pub ren_dll: DllParams,
    pub pi: PiParams,
    pub target: TargetPolicy,
    pub target_rate_ms_s: f64,
    /// Proposed: on Priming -> Streaming, discard the excess so the loop
    /// starts with zero error.
    pub align_on_prime: bool,
    /// Proposed: a re-prime within a locked session resumes in Tracking.
    pub reprime_tracking: bool,
    /// Proposed: on a timeline reset with a known frame_index jump, shift the
    /// arrival DLL instead of re-seeding it.
    pub dll_shift_on_reset: bool,
    /// After lock, a target rise larger than this (ms) above the effective
    /// target sends the loop back to acquisition.
    pub relock_ms: f64,
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub name: String,
    pub fs_in: u32,
    pub fs_out: u32,
    pub capture: usize,
    pub render: usize,
    pub drift_ppm: f64,
    pub ramp_ppm_s: f64,
    pub jit_arr_p99_ms: f64,
    pub jit_ren_p99_ms: f64,
    pub duration_s: f64,
    /// (start s, duration ms) of a network dropout.
    pub loss: Option<(f64, f64)>,
    pub h: usize,
    pub seed: u64,
    pub cfg: LoopCfg,
    pub record: bool,
}

/// (t, delta ppm, drift ppm, fill ms, target ms, raw fill ms, mode, arrival
/// DLL rate error ppm, render DLL rate error ppm).
pub type TraceRow = (f64, f64, f64, f64, f64, f64, u8, f64, f64);

#[derive(Clone, Debug, Default)]
pub struct Trace {
    /// Per Streaming block after lock: rho.
    pub rho_locked: Vec<f64>,
    /// (t, delta, drift, fill_ms, target_ms, raw_ms, mode) per block.
    pub rows: Vec<TraceRow>,
}

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub stream_start: f64,
    pub lock_after_s: Option<f64>,
    pub max_trim_err_ppm: f64,
    pub rms_trim_err_ppm: f64,
    pub max_slew_ppm_s: f64,
    pub max_abs_trim_acq_ppm: f64,
    pub max_abs_trim_trk_ppm: f64,
    pub max_fill_err_ms: f64,
    pub max_fill_err_raw_target_ms: f64,
    pub min_raw_minus_block: f64,
    pub min_avail_minus_wlow: f64,
    pub max_ring: f64,
    pub underruns_after_warmup: u32,
    pub underruns_total: u32,
    pub overruns: u32,
    pub target_ms_mean: f64,
    pub target_ms_min: f64,
    pub target_ms_max: f64,
    // Loss scenario.
    pub loss_end: Option<f64>,
    /// Time until the filtered fill stays within +-0.5 ms of the loop target.
    pub recover_s: Option<f64>,
    /// Same against target_ms as computed by SPEC 5.6.4.
    pub recover_raw_s: Option<f64>,
    pub loss_max_trim_ppm: f64,
    pub loss_clamp_hit: bool,
    pub stalls: u32,
    pub reprimes: u32,
    pub relocks: u32,
    pub trace: Trace,
}

// ------------------------------------------------------------- client

struct Client {
    fs: f64,
    c: usize,
    p: usize,
    d0: f64,
    a: f64,
    f0: f64,
    k: u64,
    t_prev: f64,
    rng: Rng,
    jit_mean: f64,
    last_arrival: f64,
    frame_index: u64,
    loss: Option<(f64, f64)>,
    pending: VecDeque<(f64, u64, usize)>,
}

impl Client {
    fn frames_at(&self, t: f64) -> f64 {
        self.fs * (t + self.d0 * t + 0.5 * self.a * t * t) + self.f0
    }

    fn next_block(&mut self) {
        let target = ((self.k + 1) * self.c as u64) as f64;
        let mut t = self.t_prev + self.c as f64 / self.fs;
        for _ in 0..3 {
            let fx = self.frames_at(t) - target;
            let d = self.fs * (1.0 + self.d0 + self.a * t);
            t -= fx / d;
        }
        self.t_prev = t;
        self.k += 1;
        let n = self.c;
        let kd = n.div_ceil(self.p);
        let q = n / kd;
        let r = n % kd;
        let jit = self.rng.exponential(self.jit_mean);
        let lost = self.loss.is_some_and(|(s, d)| t >= s && t < s + d / 1000.0);
        for i in 0..kd {
            let sz = if i < r { q + 1 } else { q };
            let ta = (t + 0.0003 + jit + i as f64 * 5e-6).max(self.last_arrival);
            if !lost {
                self.last_arrival = ta;
                self.pending.push_back((ta, self.frame_index, sz));
            }
            self.frame_index += sz as u64;
        }
    }

    fn peek(&mut self) -> (f64, u64, usize) {
        while self.pending.is_empty() {
            self.next_block();
        }
        self.pending[0]
    }
}

// ------------------------------------------------------- burst estimator

/// Largest accepted inter-arrival interval in the trailing 10 s, kept in
/// 100 fixed 100 ms buckets (no allocation).
struct BurstEst {
    max_ms: [f64; 100],
    slot: [i64; 100],
    first: Option<f64>,
    hint_ms: f64,
}

impl BurstEst {
    fn record(&mut self, t: f64, ms: f64) {
        let s = (t / 0.1).floor() as i64;
        let i = s.rem_euclid(100) as usize;
        if self.slot[i] != s {
            self.slot[i] = s;
            self.max_ms[i] = 0.0;
        }
        self.max_ms[i] = self.max_ms[i].max(ms);
    }
    fn observed(&self, t: f64) -> f64 {
        let s = (t / 0.1).floor() as i64;
        let mut m: f64 = 0.0;
        for i in 0..100 {
            if self.slot[i] > s - 100 && self.slot[i] <= s {
                m = m.max(self.max_ms[i]);
            }
        }
        match self.first {
            Some(f0) if t - f0 >= 10.0 => m,
            _ => m.max(self.hint_ms),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Priming,
    Streaming,
    Concealing,
    Stalled,
}

pub fn w_low_frames(fs_in: u32, fs_out: u32, b: usize, h: usize) -> u64 {
    let num = (2 * u64::from(fs_out) + 1000 * b as u64) * u64::from(fs_in);
    let den = 1000 * u64::from(fs_out);
    num.div_ceil(den) + h as u64
}

pub fn run(sc: &Scenario) -> Metrics {
    let fs_in = f64::from(sc.fs_in);
    let fs_out = f64::from(sc.fs_out);
    let b = sc.render;
    let tb = b as f64 / fs_out;
    let mut rng = Rng::new(sc.seed ^ hash_str(&sc.name));
    let ln100 = 100f64.ln();
    let mut client = Client {
        fs: fs_in,
        c: sc.capture,
        p: ((sc.fs_in as usize) + 500) / 1000,
        d0: sc.drift_ppm * 1e-6,
        a: sc.ramp_ppm_s * 1e-6,
        f0: rng.uniform() * sc.capture as f64,
        k: 0,
        t_prev: 0.0,
        rng: Rng::new(rng.next_u64()),
        jit_mean: sc.jit_arr_p99_ms / 1000.0 / ln100,
        last_arrival: 0.0,
        frame_index: 0,
        loss: sc.loss,
        pending: VecDeque::new(),
    };
    client.p = client.p.min(172);
    let mut ren_rng = Rng::new(rng.next_u64());
    let ren_mean = sc.jit_ren_p99_ms / 1000.0 / ln100;
    let t_r0 = 0.05 + rng.uniform() * tb;

    let w_low = w_low_frames(sc.fs_in, sc.fs_out, b, sc.h) as f64;
    let g_frames = (fs_in * 0.050).round() as u64;
    let rho_nom = fs_in / fs_out;

    // Network-thread state.
    let mut w: u64 = 0;
    let mut next_frame: Option<u64> = None;
    let mut new_timeline = true;
    let mut last_accept = f64::NEG_INFINITY;
    let mut restart_request = false;
    let mut adll = Dll::new(sc.cfg.arr_dll, fs_in);
    let mut burst = BurstEst {
        max_ms: [0.0; 100],
        slot: [i64::MIN; 100],
        first: None,
        hint_ms: sc.capture as f64 / fs_in * 1000.0,
    };
    let mut resets: VecDeque<(f64, u64)> = VecDeque::new();

    // Render-thread state.
    let mut rdll = Dll::new(sc.cfg.ren_dll, fs_out);
    let mut state = State::Idle;
    let mut p_read: f64 = 0.0; // playhead R + phi, absolute input frames
    let mut debt = 0.0;
    let mut rho = rho_nom;
    let mut lp = ClockLoop::new(sc.cfg.pi);
    let mut ever_streamed = false;
    let mut target_eff: Option<f64> = None;
    let mut last_wake = 0.0;
    let mut prev_delta: Option<f64> = None;
    let mut lock_time: Option<f64> = None;

    let mut m = Metrics {
        min_raw_minus_block: f64::INFINITY,
        min_avail_minus_wlow: f64::INFINITY,
        target_ms_min: f64::INFINITY,
        ..Default::default()
    };
    let mut sq_err = 0.0;
    let mut n_err = 0u64;
    let mut tsum = 0.0;
    let mut tn = 0u64;
    let mut recover_candidate: Option<f64> = None;
    let mut recover_raw: Option<f64> = None;
    let mut in_loss_window = false;

    let mut j: u64 = 0;
    loop {
        let t_dev = t_r0 + j as f64 * tb;
        if t_dev > sc.duration_s {
            break;
        }
        let t_w = (t_dev + ren_rng.exponential(ren_mean)).max(last_wake);
        last_wake = t_w;

        // ---- network thread: every datagram that arrived before t_w.
        loop {
            let (ta, fi, n) = client.peek();
            if ta > t_w {
                break;
            }
            client.pending.pop_front();
            let mut exclude_interval = false;
            if ta - last_accept >= 0.050 {
                new_timeline = true;
            }
            if restart_request {
                restart_request = false;
                new_timeline = true;
            }
            let fd = next_frame.map_or(0, |nf| fi.saturating_sub(nf));
            let mut start_tl = new_timeline;
            if !start_tl
                && fd > 0
                && (fd > g_frames || (w + fd + n as u64) as f64 - p_read > RING_CAPACITY)
            {
                start_tl = true;
            }
            if start_tl {
                resets.push_back((ta, w));
                new_timeline = false;
                exclude_interval = true;
                if adll.is_init() {
                    if sc.cfg.dll_shift_on_reset {
                        adll.shift(-(fd as f64));
                    } else {
                        adll.reseed(ta, w as f64);
                    }
                }
            } else if fd > 0 {
                w += fd; // gap zero fill
                exclude_interval = true;
            }
            let occupancy = (w + n as u64) as f64 - (p_read.floor() + sc.h as f64);
            if occupancy > RING_CAPACITY {
                m.overruns += 1;
                continue;
            }
            m.max_ring = m.max_ring.max(occupancy);
            w += n as u64;
            adll.update(ta, w as f64);
            if burst.first.is_none() {
                burst.first = Some(ta);
            }
            if !exclude_interval && last_accept.is_finite() {
                burst.record(ta, (ta - last_accept) * 1000.0);
            }
            if in_loss_window && m.loss_end.is_none() {
                m.loss_end = Some(ta);
            }
            last_accept = ta;
            next_frame = Some(fi + n as u64);
        }
        if let Some((s, _)) = sc.loss
            && t_w >= s
            && m.loss_end.is_none()
        {
            in_loss_window = true;
        }

        // ---- render thread.
        rdll.update(t_w, (j * b as u64) as f64);
        let y_j = (j * b as u64) as f64;
        let obs = burst.observed(t_w);
        let plan_ms = obs + tb * 1000.0 + 2.0;
        let plan_frames = (plan_ms.min(100.0) * fs_in / 1000.0).ceil();
        let burst_frames = (obs * fs_in / 1000.0).ceil();
        let floor_frames = burst_frames + w_low + (fs_in / 1000.0).round();
        let target_frames = plan_frames.max(floor_frames);
        let target_ms = target_frames / fs_in * 1000.0;

        // Events.
        while let Some(&(t_ev, at)) = resets.front() {
            if t_ev > t_w {
                break;
            }
            resets.pop_front();
            if state != State::Idle {
                m.reprimes += 1;
            }
            p_read = at as f64;
            debt = 0.0;
            state = State::Priming;
        }

        let w_f = w as f64;
        let fill_at =
            |p: f64, rho: f64| -> f64 { adll.eval(t_w) - (p + rho * (rdll.eval(t_w) - y_j)) };
        let d_true = sc.drift_ppm * 1e-6 + sc.ramp_ppm_s * 1e-6 * t_w;

        if state == State::Priming && w_f - p_read.floor() >= target_frames {
            if sc.cfg.align_on_prime && adll.is_init() {
                let excess = fill_at(p_read, rho) - target_frames;
                let room = w_f - p_read.floor() - w_low;
                let skip = excess.min(room).max(0.0);
                p_read += skip;
            }
            state = State::Streaming;
            // The loop restarts from the target the priming aimed at.
            target_eff = None;
            if !ever_streamed {
                ever_streamed = true;
                m.stream_start = t_w;
                lp.start(0.0, Mode::Acquisition);
            } else {
                let seed = lp.locked_trim.unwrap_or(lp.delta());
                let mode = if sc.cfg.reprime_tracking && lp.locked_trim.is_some() {
                    Mode::Tracking
                } else {
                    Mode::Acquisition
                };
                lp.start(seed, mode);
            }
            prev_delta = None;
        }

        if state == State::Streaming {
            let avail = w_f - p_read.floor();
            if avail < w_low {
                state = State::Concealing;
                debt = 0.0;
                m.underruns_total += 1;
                if t_w >= WARMUP_S {
                    m.underruns_after_warmup += 1;
                }
            }
        }
        if state == State::Concealing {
            let avail = w_f - p_read.floor();
            if avail - debt >= w_low {
                p_read += debt;
                debt = 0.0;
                state = State::Streaming;
                prev_delta = None;
            } else if debt > g_frames as f64 {
                state = State::Stalled;
                m.stalls += 1;
                restart_request = true;
                p_read = w_f;
                debt = 0.0;
            } else {
                debt += rho * b as f64;
            }
        }
        if state == State::Stalled {
            p_read = w_f;
        }

        if state == State::Streaming {
            let fill = fill_at(p_read, rho);
            let fill_ms = fill / fs_in * 1000.0;
            let mode_before = lp.mode();
            let slewing = sc.cfg.target == TargetPolicy::Slewed && mode_before != Mode::Acquisition;
            let mut teff = if slewing {
                let cur = target_eff.unwrap_or(target_ms);
                let step = sc.cfg.target_rate_ms_s * tb;
                cur + (target_ms - cur).clamp(-step, step)
            } else {
                target_ms
            };
            if slewing && target_ms - teff > sc.cfg.relock_ms {
                lp.reacquire();
                m.relocks += 1;
                teff = target_ms;
            }
            target_eff = Some(teff);
            let e = fill_ms - teff;
            let d_hat = (adll.rate() / fs_in) / (rdll.rate() / fs_out) - 1.0;
            let sig = adll.rate_sigma().hypot(rdll.rate_sigma());
            let delta = lp.update(e, tb, (d_hat, sig));
            if sc.cfg.target == TargetPolicy::Slewed
                && mode_before == Mode::Acquisition
                && lp.mode() != Mode::Acquisition
            {
                // Bumpless target: the loop keeps the fill it has at lock.
                target_eff = Some(fill_ms);
            }
            rho = rho_nom * (1.0 + delta);

            let raw = w_f - p_read;
            m.min_raw_minus_block = m.min_raw_minus_block.min(raw - rho * b as f64);
            if t_w >= WARMUP_S {
                m.min_avail_minus_wlow = m.min_avail_minus_wlow.min(w_f - p_read.floor() - w_low);
            }
            tsum += target_ms;
            tn += 1;
            m.target_ms_min = m.target_ms_min.min(target_ms);
            m.target_ms_max = m.target_ms_max.max(target_ms);

            match lp.mode() {
                Mode::Tracking => {
                    m.max_abs_trim_trk_ppm = m.max_abs_trim_trk_ppm.max(delta.abs() * 1e6)
                }
                _ => m.max_abs_trim_acq_ppm = m.max_abs_trim_acq_ppm.max(delta.abs() * 1e6),
            }
            if lp.mode() == Mode::Tracking && lock_time.is_none() {
                lock_time = Some(t_w);
                m.lock_after_s = Some(t_w - m.stream_start);
            }
            let in_loss = sc.loss.is_some_and(|(s, _)| t_w >= s);
            if lock_time.is_some() && !in_loss {
                let err = (delta - d_true).abs() * 1e6;
                m.max_trim_err_ppm = m.max_trim_err_ppm.max(err);
                sq_err += err * err;
                n_err += 1;
                if let Some(pd) = prev_delta {
                    m.max_slew_ppm_s = m.max_slew_ppm_s.max((delta - pd).abs() * 1e6 / tb);
                }
                m.max_fill_err_ms = m.max_fill_err_ms.max((fill_ms - teff).abs());
                m.max_fill_err_raw_target_ms = m
                    .max_fill_err_raw_target_ms
                    .max((fill_ms - target_ms).abs());
                if sc.record && lp.mode() == Mode::Tracking {
                    m.trace.rho_locked.push(rho);
                }
            }
            if let Some(le) = m.loss_end
                && t_w >= le
            {
                m.loss_max_trim_ppm = m.loss_max_trim_ppm.max(delta.abs() * 1e6);
                let clamp = if lp.mode() == Mode::Tracking {
                    sc.cfg.pi.clamp_trk
                } else {
                    sc.cfg.pi.clamp_acq
                };
                if delta.abs() >= clamp {
                    m.loss_clamp_hit = true;
                }
                if (fill_ms - teff).abs() <= 0.5 {
                    if recover_candidate.is_none() {
                        recover_candidate = Some(t_w);
                    }
                } else {
                    recover_candidate = None;
                }
                if (fill_ms - target_ms).abs() <= 0.5 {
                    if recover_raw.is_none() {
                        recover_raw = Some(t_w);
                    }
                } else {
                    recover_raw = None;
                }
            }
            if sc.record {
                m.trace.rows.push((
                    t_w,
                    delta * 1e6,
                    d_true * 1e6,
                    fill_ms,
                    target_ms,
                    raw / fs_in * 1000.0,
                    lp.mode() as u8,
                    (adll.rate() / fs_in - 1.0 - d_true) * 1e6,
                    (rdll.rate() / fs_out - 1.0) * 1e6,
                ));
            }
            prev_delta = Some(delta);
            p_read += rho * b as f64;
        } else if let Some(le) = m.loss_end
            && t_w >= le
        {
            recover_candidate = None;
            recover_raw = None;
        }
        j += 1;
    }
    m.rms_trim_err_ppm = if n_err > 0 {
        (sq_err / n_err as f64).sqrt()
    } else {
        f64::NAN
    };
    m.target_ms_mean = if tn > 0 { tsum / tn as f64 } else { f64::NAN };
    if let (Some(le), Some(rc)) = (m.loss_end, recover_candidate) {
        m.recover_s = Some(rc - le);
    }
    if let (Some(le), Some(rc)) = (m.loss_end, recover_raw) {
        m.recover_raw_s = Some(rc - le);
    }
    m
}
