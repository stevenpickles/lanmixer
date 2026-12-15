//! One pipeline run: the `clock_sim` timing generator ([`sim::Timing`]:
//! the drifting client, its packetizer and arrival jitter, and the
//! jittered render wake-ups) drives the real server path. Each datagram is
//! encoded with `packet::encode`, decoded with `packet::decode` and handed
//! to the real `SlotIngest::on_datagram` with the real `ArrivalClock`
//! hook; `poll` runs on the 5 ms grid and after every datagram, as in
//! `clock_sim`. Each render wake-up is one `Mixer::process` call of `B`
//! frames on a one-slot `SlotTable` (2 channels, 48 kHz), inside
//! `assert_no_alloc`.
//!
//! Every render block is recorded as a [`sim::Blk`], so the `clock_sim`
//! checkers and masks judge the run unchanged. The output is checked on
//! the fly (TH-13, TH-14) and, for the tone runs, recorded.
//!
//! Impairments draw from their own RNG stream (`seed ^ FNV-1a(name +
//! " impairment")`), so the timing draws equal those of `clock_sim` for
//! the same cell and seed. Nothing here reads a wall clock, spawns a
//! thread or iterates a hash map: a run is a pure function of its
//! [`PipeConfig`] on one platform.

use lanmixer_dsp::asrc::AsrcKernel;
use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::clock::{ArrivalClock, Mode};
use lanmixer_dsp::ingest::{IngestCounters, IngestOutcome, SlotIngest};
use lanmixer_dsp::limiter::CEILING_DB_DEFAULT;
use lanmixer_dsp::mixer::{Mixer, MixerConfig};
use lanmixer_dsp::plc::StreamState;
use lanmixer_dsp::render::{BlockReport, KernelSet, SlotTelemetry};
use lanmixer_dsp::slot::SlotTable;
use lanmixer_protocol::packet::{decode, encode};
use lanmixer_testkit::no_alloc::assert_no_alloc;

use crate::checks::OVERSHOOT;
use crate::rng::{Rng, hash_str};
use crate::sim::{self, Blk, CHANNELS, Config, FS_OUT, MAX_DGRAM, PEER, POLL_NS, SESSION, Timing};

/// Random loss probability per datagram.
pub const RANDOM_P: f64 = 0.02;
/// Random loss window `[from, to)`, s of arrival time.
pub const RANDOM_FROM_S: f64 = 15.0;
pub const RANDOM_TO_S: f64 = 50.0;
/// Burst loss: every datagram whose first frame is sampled in
/// `[at, at + dur)` of sender time (`frame_index / fs_in`). Defined by
/// datagram, not by capture block, so a 20 ms burst always drops data even
/// with 1024-frame (21.3 ms) capture blocks.
pub const BURST_AT_S: f64 = 30.0;
pub const BURST_DUR_S: f64 = 0.020;
/// Injection from this arrival time on, about one frame in `1/INJECT_P`.
pub const INJECT_FROM_S: f64 = 15.0;
pub const INJECT_P: f64 = 1e-3;
/// Injected sample values.
pub const INJECT_VALUES: [f32; 5] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30];

/// The impairment of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Impair {
    /// Loss-free control.
    None,
    /// 2 % i.i.d. loss per datagram arriving in `[15 s, 50 s)`.
    Random,
    /// Every datagram whose first frame is sampled in `[30 s, 30.020 s)` is
    /// lost.
    Burst,
    /// NaN, ±Inf and ±1e30 samples from 15 s on, no loss.
    Inject,
}

impl Impair {
    pub const KINDS: [Self; 3] = [Self::Random, Self::Burst, Self::Inject];

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "loss-free",
            Self::Random => "random loss 2%",
            Self::Burst => "burst loss 20ms",
            Self::Inject => "NaN/Inf/1e30 injection",
        }
    }
}

/// The audio the client sends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Signal {
    /// The same value on both channels.
    Dc(f32),
    /// `amp·sin(2π·f·k/fs_in)` in `f64`, cast to `f32`: `l_hz` on the
    /// left channel, `r_hz` on the right.
    Tones { l_hz: u32, r_hz: u32, amp: f64 },
}

impl Signal {
    pub fn frame(self, k: u64, fs_in: u32) -> [f32; 2] {
        match self {
            Self::Dc(v) => [v, v],
            Self::Tones { l_hz, r_hz, amp } => {
                // The phase is reduced exactly in integers: f·k mod fs_in.
                let fs = u64::from(fs_in);
                let ph = |f: u32| {
                    let m = (u64::from(f) * (k % fs)) % fs;
                    (amp * (std::f64::consts::TAU * m as f64 / fs as f64).sin()) as f32
                };
                [ph(l_hz), ph(r_hz)]
            }
        }
    }
}

/// One run.
#[derive(Debug, Clone)]
pub struct PipeConfig {
    /// The `clock_sim` config: name (which seeds the timing), seed, rates,
    /// blocks, drift, duration. Its `event` is always `Event::None`.
    pub sim: Config,
    pub impair: Impair,
    /// A window of arrival time in which every datagram is lost, in
    /// addition to `impair` (story 95a11c).
    pub drop: Option<DropWindow>,
    pub signal: Signal,
    /// Strip gain, dB (pan centre, unmuted).
    pub strip_gain_db: f32,
    /// Keep every output frame and the per-block limiter reduction.
    pub record: bool,
}

/// Every datagram that arrives in `from_ns <= t < to_ns` is lost.
#[derive(Debug, Clone, Copy)]
pub struct DropWindow {
    pub from_ns: u64,
    pub to_ns: u64,
}

/// One injected loss.
#[derive(Debug, Clone, Copy)]
pub struct Loss {
    /// The arrival time the datagram would have had, ns.
    pub t_ns: u64,
    pub frames: u32,
}

/// What the TH-14 step check on DC saw.
#[derive(Debug, Clone, Copy, Default)]
pub struct Th14 {
    /// Largest per-frame `|Δ|` between frames whose windows read only
    /// clean input.
    pub max_step: f64,
    /// Frames whose window straddles zeroed input (excluded, as in
    /// `render_continuity::th14_dc`), and their largest `|v|`.
    pub straddled: u64,
    pub straddled_peak: f64,
    /// Largest `|v|` over rendered frames whose window overlaps lost
    /// (zero-filled) input: the gap envelope must hold them at 0.
    pub gap_peak: f64,
    /// Largest `|v|` over rendered frames whose window straddles other
    /// zeroed input (history below an ASRC reset, or past `zero_from`).
    pub zero_peak: f64,
    /// Largest `|v| − DC·(level/F)·(1 + OVERSHOOT)` over rendered frames
    /// whose window touches zeroed history, with `level` the applied
    /// concealment level of the same frame (`Mixer::last_levels`): the
    /// kernel's step overshoot scaled by the level, so a frame early in a
    /// fade is bounded by its own level (0af2c8). At least 0.
    pub zero_excess: f64,
    /// Largest `|v| / (DC·level/F)` over those frames with `level ≥ 10`
    /// (as `render_continuity::th14_dc`): the margin to `1 + OVERSHOOT`.
    pub zero_ratio: f64,
    /// Largest `|v − DC·level/F|` over rendered clean frames (not in a gap
    /// or zeroed window) at a partial level (`0 < level < F`): the frame
    /// alignment of `Mixer::last_levels` and the output (3adacd). A
    /// one-frame shift gives about `DC/F`.
    pub align_err: f64,
    /// How many frames `align_err` covers.
    pub align_frames: u64,
    /// Fade length `F` of the last block.
    pub fade_len: u32,
}

/// Everything a run produced.
#[derive(Debug, Clone)]
pub struct PipeTrace {
    /// The blocks as `clock_sim` records them, for its checkers.
    pub tr: sim::Trace,
    pub losses: Vec<Loss>,
    /// With a [`DropWindow`]: the arrival times (ns) of the last datagram
    /// before it and the first after it, whether or not another impairment
    /// then loses them (no case combines the two).
    pub drop_applied: Option<(u64, u64)>,
    /// Arrival of the first accepted datagram after the last loss, ns.
    pub after_loss_ns: Option<u64>,
    /// Injected samples.
    pub injected: u64,
    /// Every output sample was finite.
    pub out_finite: bool,
    /// Largest `|out|`.
    pub out_peak: f64,
    /// FNV-1a over the bits of every output sample.
    pub out_digest: u64,
    pub th14: Th14,
    /// Largest `MasterBus::gain_reduction_db` over all blocks, dB.
    pub gr_max: f32,
    /// Largest published limiter reduction read by the "control thread"
    /// (every 100 ms), dB.
    pub gr_published: f32,
    /// Renderer telemetry at the end of the run.
    pub underrun: u64,
    pub rebuffers: u64,
    pub reacquires: u64,
    pub render_faults: u64,
    /// Ingest counters at the end of the run.
    pub counters: IngestCounters,
    /// `W` at the end minus the ring index of frame 0, and the end of the
    /// last accepted datagram's frames: equal when every gap was filled
    /// with exactly the lost frames.
    pub written: u64,
    pub sent_end: u64,
    /// Every output frame `(L, R)` (only with `record`).
    pub out: Vec<[f32; 2]>,
    /// Per block: limiter reduction, dB (only with `record`).
    pub gr: Vec<f32>,
    /// Per block: the render report (only with `record`).
    pub reps: Vec<BlockReport>,
    /// Per block: the slot's telemetry after the block (only with
    /// `record`; story 7fd335).
    pub tel: Vec<SlotTelemetry>,
    /// Ring index of frame_index 0.
    pub w0: u64,
    /// Concealment gaps after the first frame at full level: `(block
    /// time of the first frame below full level, ns, length in frames)`
    /// (c11f29).
    pub gaps: Vec<(u64, u64)>,
    /// Largest per-frame change of the concealment level over the run
    /// (TH-14 holds at ≤ 1).
    pub level_step_max: u32,
    /// Runs of at least 1 ms of exact zeros on the left output channel
    /// after the first frame at full level: `(block time, ns, length in
    /// frames)` (c11f29).
    pub zero_runs: Vec<(u64, u64)>,
}

/// The limiter ceiling, linear (TH-13 bound).
pub fn ceiling() -> f64 {
    10f64.powf(f64::from(CEILING_DB_DEFAULT) / 20.0)
}

/// Largest deviation of a kernel phase's DC gain from 1 for `fs_in →
/// 48 kHz` (as `render_continuity::kernel_dc_dev`, for one conversion).
pub fn kernel_dc_dev(fs_in: u32) -> f64 {
    let k = AsrcKernel::new(fs_in, FS_OUT).expect("kernel");
    let mut dev = 0.0f64;
    for q in 0..=256 {
        let s: f64 = k
            .row(q)
            .expect("phase row")
            .iter()
            .map(|&c| f64::from(c))
            .sum();
        dev = dev.max((s - 1.0).abs());
    }
    dev
}

/// Does `[lo, hi]` overlap a range of `ranges` (sorted, disjoint)?
fn overlaps(ranges: &[(u64, u64)], lo: u64, hi: u64) -> bool {
    let i = ranges.partition_point(|&(_, end)| end <= lo);
    ranges.get(i).is_some_and(|&(start, _)| start <= hi)
}

/// Runs one configuration.
#[allow(clippy::too_many_lines)]
pub fn run(pc: &PipeConfig) -> PipeTrace {
    let cfg = &pc.sim;
    let b = cfg.render as usize;
    let mut timing = Timing::new(cfg);
    let mut irng = Rng::new(cfg.seed ^ hash_str(&format!("{} impairment", cfg.name)));

    // The slot table, split three ways; the control side admits the one
    // client the timing generator sends for.
    let (mut control, net, render) = SlotTable::new(1).expect("slot table").split();
    let (mut mixer, readers) = Mixer::new(
        render,
        MixerConfig {
            fs_out: FS_OUT,
            max_target_ms: cfg.max_target_ms,
            ..MixerConfig::default()
        },
    );
    for (i, r) in readers.into_iter().enumerate() {
        control.set_meter_reader(i, r).expect("meter reader");
    }
    let strip = StripParams {
        gain_db: pc.strip_gain_db,
        pan: 0.0,
        muted: false,
    };
    let adm = control
        .admit(SESSION, PEER, cfg.fs_in, CHANNELS, strip)
        .expect("admit");
    assert_eq!(adm.index, 0);
    let (fp, ep, shared, _tel) = net
        .into_parts()
        .0
        .into_vec()
        .into_iter()
        .next()
        .expect("one slot")
        .into_parts();
    let mut ing = SlotIngest::new(fp, ep);
    let mut arrival = ArrivalClock::new();
    arrival.set_capture_block_frames(cfg.capture);
    arrival.set_burst_seed(cfg.burst_seed_ns);
    let ks = KernelSet::with_rates(FS_OUT, &[cfg.fs_in]);
    let old = assert_no_alloc(|| mixer.on_device_open(FS_OUT, 2, ks));
    assert!(old.is_none());

    let th14_on = matches!(pc.signal, Signal::Dc(_)) && pc.impair != Impair::Inject;
    let dc = match pc.signal {
        Signal::Dc(v) => f64::from(v),
        Signal::Tones { .. } => 1.0,
    };

    let mut pt = PipeTrace {
        tr: sim::Trace {
            cfg: cfg.clone(),
            blocks: Vec::new(),
            marks: Vec::new(),
            overwrites: Vec::new(),
            steps: Vec::new(),
            overruns: Vec::new(),
            max_occupancy: 0,
            occupancy_by_s: Vec::new(),
            counters: IngestCounters::default(),
            last_action: None,
            resume_at: None,
            resume_audible_ns: None,
            resume_bound_ms: None,
            finite: true,
            lost_frames: 0,
            arr_rate_peak_ppm: 0.0,
            ren_rate_peak_ppm: 0.0,
            arr_at_bound_ns: None,
            ren_at_bound_ns: None,
            holds: Vec::new(),
            episodes: Vec::new(),
            episode_min_raw: vec![f64::INFINITY; pc.sim.episodes.len()],
            last_burst: (0, 0),
            w_low: 0,
            catch_up_ends: Vec::new(),
            last_full_ns: None,
            render_steps: Vec::new(),
        },
        losses: Vec::new(),
        drop_applied: None,
        after_loss_ns: None,
        injected: 0,
        out_finite: true,
        out_peak: 0.0,
        out_digest: 0xcbf2_9ce4_8422_2325,
        th14: Th14::default(),
        gr_max: 0.0,
        gr_published: 0.0,
        underrun: 0,
        rebuffers: 0,
        reacquires: 0,
        render_faults: 0,
        counters: IngestCounters::default(),
        written: 0,
        sent_end: 0,
        out: Vec::new(),
        gr: Vec::new(),
        reps: Vec::new(),
        tel: Vec::new(),
        w0: 0,
        gaps: Vec::new(),
        level_step_max: 0,
        zero_runs: Vec::new(),
    };
    // c11f29 gap tracking: the previous level, whether full level was
    // reached, the open gap and the open zero run.
    let mut last_level: Option<u32> = None;
    let mut audible = false;
    let mut open_gap: Option<(u64, u64)> = None;
    let mut open_zero: Option<(u64, u64)> = None;
    let zero_min = u64::from(FS_OUT / 1000);

    let mut out = vec![0.0f32; b * 2];
    let mut samples = [0.0f32; MAX_DGRAM as usize * 2];
    let mut wire = [0u8; 1500];
    // Ring index of frame_index 0 (the first accepted datagram's `W`).
    let mut w0: Option<u64> = None;
    // Lost frames as ring index ranges (TH-14 straddle test).
    let mut lost_ranges: Vec<(u64, u64)> = Vec::new();
    let mut loss_open = false;
    // The drop window's neighbours: last arrival before, first after.
    let mut drop_before: Option<u64> = None;
    let mut drop_after: Option<u64> = None;
    let mut next_poll = 0u64;
    let mut next_tel = 0u64;
    // TH-14 state across blocks.
    let mut zero_below = 0u64;
    let mut prev: Option<(f64, bool)> = None;
    let mut j: u64 = 0;
    while let Some(t_w) = timing.wake(j) {
        // ---- network thread: every datagram that arrived by t_w.
        loop {
            let d = timing.client.peek();
            if d.t_ns > t_w {
                break;
            }
            timing.client.pop();
            let snap = shared.snapshot();
            while next_poll <= d.t_ns {
                ing.poll(shared.stream(), &snap, next_poll);
                next_poll += POLL_NS;
            }
            let t_s = d.t_ns as f64 / 1e9;
            let lost = match pc.impair {
                Impair::Random => {
                    (RANDOM_FROM_S..RANDOM_TO_S).contains(&t_s) && irng.uniform() < RANDOM_P
                }
                Impair::Burst => {
                    let t_first = f64::from(d.header.frame_index) / f64::from(cfg.fs_in);
                    (BURST_AT_S..BURST_AT_S + BURST_DUR_S).contains(&t_first)
                }
                Impair::None | Impair::Inject => false,
            };
            let dropped = pc
                .drop
                .is_some_and(|w| (w.from_ns..w.to_ns).contains(&d.t_ns));
            if let Some(w) = pc.drop
                && !dropped
            {
                if d.t_ns < w.from_ns {
                    drop_before = Some(d.t_ns);
                } else if drop_after.is_none() {
                    drop_after = Some(d.t_ns);
                }
            }
            let lost = lost || dropped;
            let n = usize::from(d.header.frame_count);
            let fi = u64::from(d.header.frame_index);
            if lost {
                pt.losses.push(Loss {
                    t_ns: d.t_ns,
                    frames: u32::from(d.header.frame_count),
                });
                let base = w0.expect("a loss after the first datagram");
                lost_ranges.push((base + fi, base + fi + n as u64));
                loss_open = true;
                continue;
            }
            let inject = pc.impair == Impair::Inject && t_s >= INJECT_FROM_S;
            for k in 0..n {
                let mut fr = pc.signal.frame(fi + k as u64, cfg.fs_in);
                if inject && irng.uniform() < INJECT_P {
                    let v = INJECT_VALUES[(irng.next_u64() % 5) as usize];
                    fr[(irng.next_u64() & 1) as usize] = v;
                    pt.injected += 1;
                }
                samples[2 * k] = fr[0];
                samples[2 * k + 1] = fr[1];
            }
            let len = encode(&d.header, &samples[..2 * n], &mut wire).expect("encode");
            let (h, payload) = decode(&wire[..len]).expect("decode");
            let w_before = ing.write_index();
            let mut hook = arrival.hook(shared.clock());
            let o = ing.on_datagram(shared.stream(), &snap, PEER, &h, payload, d.t_ns, &mut hook);
            ing.poll(shared.stream(), &snap, d.t_ns);
            if matches!(
                o,
                IngestOutcome::Overrun(_) | IngestOutcome::EventOverflow(_)
            ) {
                pt.tr.overruns.push(d.t_ns);
            }
            if o.arrival().is_some() {
                w0.get_or_insert(w_before);
                pt.sent_end = fi + n as u64;
                if loss_open {
                    loss_open = false;
                    pt.after_loss_ns = Some(d.t_ns);
                }
            }
            let ren = mixer.renderer(0).expect("slot 0");
            let occ = ing.write_index().saturating_sub(ren.read_index());
            pt.tr.max_occupancy = pt.tr.max_occupancy.max(occ as usize);
            sim::note_occupancy(&mut pt.tr.occupancy_by_s, d.t_ns, occ as usize);
        }
        {
            let snap = shared.snapshot();
            while next_poll <= t_w {
                ing.poll(shared.stream(), &snap, next_poll);
                next_poll += POLL_NS;
            }
        }
        // ---- control thread: the single limiter reader, every 100 ms.
        if t_w >= next_tel {
            pt.gr_published = pt
                .gr_published
                .max(control.global_telemetry().limiter_gr_db);
            next_tel = t_w + 100_000_000;
        }

        // ---- render thread.
        let ren = mixer.renderer(0).expect("slot 0");
        let fsp0 = ren.plc().final_segment_pending();
        let (r0, phi0) = ren.position();
        let tel0 = ren.telemetry();
        assert_no_alloc(|| mixer.process(t_w, &mut out));
        let rep = mixer.last_report(0).expect("slot 0 rendered");
        let ren = mixer.renderer(0).expect("slot 0");
        let clock = ren.clock();
        let tel = ren.telemetry();
        let raw_margin = (rep.before == StreamState::Streaming && !fsp0)
            .then_some(rep.w as f64 - (r0 as f64 + phi0) - rep.rho * b as f64);
        let w_low = ren.plc().w_low(cfg.render, rep.h) as f64;
        let raw_above_wlow = (rep.before == StreamState::Streaming && !fsp0)
            .then_some(rep.w as f64 - (r0 as f64 + phi0) - w_low);
        // Mirrors `SlotClock::post_block`'s update condition, as
        // `clock_sim` does: the fill is defined exactly when both DLLs
        // have a point.
        let pi_updated = rep.after == StreamState::Streaming
            && !ren.plc().final_segment_pending()
            && clock.fill_ms().is_some();
        let delta = clock.delta();
        let fill_err_ms = clock.fill_ms().map(|f| f - clock.setpoint_ms());
        let e_f_ms = clock.pi().filtered_error();
        if !(delta.is_finite() && e_f_ms.is_finite() && fill_err_ms.is_none_or(f64::is_finite)) {
            pt.tr.finite = false;
        }
        pt.tr.blocks.push(Blk {
            t_ns: t_w,
            before: rep.before,
            after: rep.after,
            cause: rep.cause,
            underrun: tel.underrun > tel0.underrun,
            rebuffered: tel.rebuffers > tel0.rebuffers,
            delta,
            tracking: clock.mode() == Mode::Tracking,
            locked_once: clock.locked_once(),
            fill_err_ms,
            e_f_ms,
            target_frames: clock.target_frames(),
            target_ms: clock.target_ms(),
            setpoint_frames: clock.setpoint_frames(),
            setpoint_ms: clock.setpoint_ms(),
            target_capped: clock.target_capped(),
            pi_updated,
            raw_margin,
            raw_above_wlow,
            reacquires: clock.reacquires(),
            rho_in: clock.rho(),
            rho_plan: rep.rho,
            rho_adv: rep.rho,
            fs_in: ren.plc().fs_in(),
            burst: shared.clock().load_burst(),
            yhat_err: mixer
                .render_dll()
                .eval(t_w)
                .map(|v| v - timing.device_frames(t_w)),
            ren_rate_ppm: (mixer.render_dll().rate() / f64::from(sim::FS_OUT) - 1.0) * 1e6,
            pi_hold_s: clock.pi().hold_s(),
            pi_t_mode_s: clock.pi().time_in_mode_s(),
            pi_e_avg_ms: clock.pi().error_average(),
            lock_sigma: clock.lock_statistic(),
            d_hat: clock.drift_estimate(),
            ring_excess_ms: clock.ring_excess_ms(),
            hold_s: clock.fill_bound_hold_s(),
            rebuffer_rule: clock.rebuffer_rule(),
            prime_skip: None,
        });
        let gr = mixer.master().gain_reduction_db();
        pt.gr_max = pt.gr_max.max(gr);

        // ---- c11f29: concealment gaps, level steps and zero runs.
        let full = rep.fade_len;
        for (k, &lv) in mixer.last_levels().iter().take(b).enumerate() {
            if let Some(p) = last_level {
                pt.level_step_max = pt.level_step_max.max(lv.abs_diff(p));
            }
            last_level = Some(lv);
            if lv >= full {
                audible = true;
                if let Some(g) = open_gap.take() {
                    pt.gaps.push(g);
                }
            } else if audible {
                open_gap.get_or_insert((t_w, 0)).1 += 1;
            }
            let x = out[2 * k];
            if audible && x == 0.0 {
                open_zero.get_or_insert((t_w, 0)).1 += 1;
            } else if let Some(z) = open_zero.take()
                && z.1 >= zero_min
            {
                pt.zero_runs.push(z);
            }
        }

        // ---- output: TH-13, TH-14 (DC), recording.
        for x in &out {
            pt.out_digest ^= u64::from(x.to_bits());
            pt.out_digest = pt.out_digest.wrapping_mul(0x0000_0100_0000_01B3);
            if x.is_finite() {
                pt.out_peak = pt.out_peak.max(f64::from(x.abs()));
            } else {
                pt.out_finite = false;
            }
        }
        if let Some(z) = rep.asrc_reset {
            zero_below = z;
        }
        if th14_on {
            pt.th14.fade_len = rep.fade_len;
            let h = u64::from(rep.h);
            let fl = f64::from(rep.fade_len);
            // The levels of this block's frames: `out[2k]` is frame `k`
            // (the strip, bus and limiter add no delay).
            let levels = mixer.last_levels();
            for k in 0..b {
                let v = f64::from(out[2 * k]);
                let level = levels.get(k).copied().unwrap_or(0);
                let rendered = k < rep.render_frames as usize && !rep.fault;
                let (in_gap, in_zero) = if rendered {
                    let pos = (rep.phi + rep.rho * k as f64).floor() as u64 + rep.r;
                    let (lo, hi) = (pos.saturating_add(1).saturating_sub(h), pos + h);
                    (
                        overlaps(&lost_ranges, lo, hi),
                        lo < zero_below || rep.zero_from.is_some_and(|z| hi >= z),
                    )
                } else {
                    (false, false)
                };
                if in_gap {
                    pt.th14.gap_peak = pt.th14.gap_peak.max(v.abs());
                } else if in_zero {
                    pt.th14.zero_peak = pt.th14.zero_peak.max(v.abs());
                }
                if in_zero {
                    let g = dc * f64::from(level) / fl;
                    let excess = v.abs() - g * (1.0 + OVERSHOOT);
                    pt.th14.zero_excess = pt.th14.zero_excess.max(excess);
                    if level >= 10 {
                        pt.th14.zero_ratio = pt.th14.zero_ratio.max(v.abs() / g);
                    }
                }
                if rendered && !in_gap && !in_zero && level > 0 && f64::from(level) < fl {
                    let e = (v - dc * f64::from(level) / fl).abs();
                    pt.th14.align_err = pt.th14.align_err.max(e);
                    pt.th14.align_frames += 1;
                }
                let st = in_gap || in_zero;
                if st {
                    pt.th14.straddled += 1;
                    pt.th14.straddled_peak = pt.th14.straddled_peak.max(v.abs());
                }
                // The step bound skips only pairs touching a window over
                // zeroed history (an ASRC reset, `zero_from`), where the
                // kernel's step response is bounded separately. Gap windows
                // stay in: their frames are silent, so the pairs that enter
                // and leave a gap are the envelope's own fade edges.
                if let Some((p, pzero)) = prev
                    && !in_zero
                    && !pzero
                {
                    pt.th14.max_step = pt.th14.max_step.max((v - p).abs());
                }
                prev = Some((v, in_zero));
            }
        }
        if pc.record {
            let (frames, _) = out.as_chunks::<2>();
            pt.out.extend_from_slice(frames);
            pt.gr.push(gr);
            pt.reps.push(rep);
            pt.tel.push(tel);
        }
        j += 1;
    }
    pt.gaps.extend(open_gap);
    pt.zero_runs.extend(open_zero.filter(|z| z.1 >= zero_min));
    let ren = mixer.renderer(0).expect("slot 0");
    let tel = ren.telemetry();
    pt.underrun = tel.underrun;
    pt.rebuffers = tel.rebuffers;
    pt.reacquires = tel.reacquires;
    pt.render_faults = tel.render_faults;
    pt.counters = ing.counters();
    pt.tr.counters = pt.counters;
    pt.tr.holds.clone_from(&timing.client.applied);
    pt.tr.episodes.clone_from(&timing.client.applied_episodes);
    pt.tr.last_burst = shared.clock().load_burst();
    pt.drop_applied = drop_before.zip(drop_after);
    pt.tr.lost_frames = pt.losses.iter().map(|l| u64::from(l.frames)).sum();
    pt.written = ing.write_index() - w0.unwrap_or(0);
    pt.w0 = w0.unwrap_or(0);
    pt.gr_published = pt
        .gr_published
        .max(control.global_telemetry().limiter_gr_db);
    pt
}
