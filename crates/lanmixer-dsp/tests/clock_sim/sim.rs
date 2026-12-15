//! One closed-loop run: a drifting client capture clock and packetizer with
//! jittered arrivals, the real `SlotIngest` (+ `poll`) with the real
//! `ArrivalClock::hook`, `ClockShared`, `RenderDll`, `SlotClock` and
//! `PlcCore`, wired exactly as `tests/clock_ingest.rs` does. Only the ASRC
//! is modelled: the read position `R + φ` advances by `plan.rho ×
//! render_frames` per block, as in `spikes/s4-clock-asrc/src/sim.rs`.
//!
//! Time is one virtual `u64` ns timeline. Jitter is drawn in `f64`
//! seconds and rounded to ns (aa635f decision 4). Nothing here reads a
//! wall clock, spawns a thread or iterates a hash map, so a run is a pure
//! function of its [`Config`] on one platform.

use std::collections::VecDeque;
use std::net::Ipv4Addr;

use lanmixer_dsp::clock::{
    ArrivalClock, ArrivalHook, ClockShared, DLL_RATE_BOUND, Mode, PostBlockInput, PreBlockInput,
    RebufferRule, RenderDll, SlotClock, TimelineAction,
};
use lanmixer_dsp::ingest::{
    Arrival, ArrivalPre, ArrivalSink, IngestCounters, IngestOutcome, SlotIngest, SlotSnapshot,
    SlotState, StreamShared,
};
use lanmixer_dsp::plc::{BlockInput, Cause, PlcCore, StreamState, out_frames_until, prime_skip};
use lanmixer_dsp::ringbuf::{SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue, frame_ring};
use lanmixer_protocol::packet::{FLAG_END_OF_STREAM, FLAG_RESET_STREAM, Header};

use crate::rng::{Rng, hash_str};

/// Output rate of every run.
pub const FS_OUT: u32 = 48_000;
/// ASRC look-ahead `H`, input frames (aa635f decision 6).
pub const H: u32 = 32;
/// Arrival jitter p99 per capture block, s (§5.11 budget).
pub const ARR_P99_S: f64 = 0.6e-3;
/// Render-timestamp jitter p99 per render block, s (§5.11 budget).
pub const REN_P99_S: f64 = 0.1e-3;
/// Fixed capture-to-arrival delay, s (as in the spike).
const FIXED_DELAY_S: f64 = 0.0003;
/// Spacing of the datagrams of one capture block, s (as in the spike).
const DGRAM_SPACING_S: f64 = 5e-6;
/// Largest stereo datagram, frames (§4.B.6).
pub const MAX_DGRAM: u32 = 172;
/// Network-thread receive timeout: `poll` runs at least this often.
pub const POLL_NS: u64 = 5_000_000;
/// Warm-up, s (§5.11).
pub const WARMUP_S: f64 = 10.0;
/// Default nominal render start, s: the first render block's device time
/// is this plus a uniform draw over one render period (as in the spike).
pub const RENDER_START_S: f64 = 0.05;
/// A DLL rate this close to its bound counts as at the bound, ppm.
const AT_BOUND_PPM: f64 = DLL_RATE_BOUND * 1e6 * (1.0 - 1e-9);

/// The client's source address.
pub const PEER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
/// The client's `session_id`.
pub const SESSION: u32 = 0x5EED_0001;
const GENERATION: u32 = 1;
/// The client's channel count.
pub const CHANNELS: u8 = 2;

/// One static zero payload, sliced to each datagram's length.
static ZERO_PAYLOAD: [u8; MAX_DGRAM as usize * 8] = [0; MAX_DGRAM as usize * 8];

/// The client-side event of a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Loss-free.
    None,
    /// The capture block becomes `frames` once the client clock passes
    /// `at_s` (the spike's rule).
    CaptureStep { at_s: f64, frames: u32 },
    /// Every datagram of a capture block completing in `[at_s, at_s +
    /// dur_s)` is lost; the sender keeps capturing (`seq` and
    /// `frame_index` advance).
    Dropout { at_s: f64, dur_s: f64 },
    /// The first capture block completing at or after `at_s` has
    /// `frame_index += fs_in`, with no time gap.
    Jump { at_s: f64 },
    /// The capture block completing at or after `at_s` is the last one: its
    /// last datagram carries `END_OF_STREAM`, followed by the 3 EOS-marker
    /// copies (§4.B.4). Nothing is sent until a block completes at or after
    /// `resume_s`, which starts a new timeline at `frame_index = 0`.
    Eos { at_s: f64, resume_s: f64 },
    /// The first datagram of the capture block completing at or after
    /// `at_s` carries `RESET_STREAM` with `frame_index` restarting at 0.
    Reset { at_s: f64 },
}

/// One network hold (c11f29): from the arrival of the last datagram
/// delivered before the first datagram at or after `at_s` that starts a new
/// burst (at least 0.5 ms after the previous one), every datagram that
/// would arrive within `gap_ns` is delayed to the end of the hold, in
/// order. The first datagram after the hold therefore arrives exactly
/// `gap_ns` after the last one before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    pub at_s: f64,
    pub gap_ns: u64,
}

/// A scripted episode of consecutive late bursts (story efd07a): from the
/// first datagram at or after `at_s` that starts a new burst (at least
/// 0.5 ms after the previous one in the unmodified timing), burst `i` of
/// the episode is delivered whole (every datagram of it at the same
/// instant) `intervals_ns[i]` after the last datagram delivered before
/// it. Unlike [`Hold`], overdue bursts are not released together: each
/// waits for its own interval. Datagrams after the episode keep their
/// timing but never arrive before the last one delivered. It has its own
/// state and draws nothing from an RNG.
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub at_s: f64,
    pub intervals_ns: Vec<u64>,
}

/// A hold as it was applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedHold {
    /// Index into `Config::holds`.
    pub index: usize,
    /// Arrival of the last datagram before the hold, ns.
    pub from_ns: u64,
    /// End of the hold (arrival of the first datagram after it), ns.
    pub to_ns: u64,
}

/// How the render side comes back from a stall (a00397).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StallPattern {
    /// The wall-clock WAV sink (SPEC §3.6): every block due during the
    /// stall (or during the catch-up) fires on waking, `spacing_ns` apart,
    /// each stamped with its wake time; `Y` is continuous, so the device
    /// line does not move.
    CatchUp { spacing_ns: u64 },
    /// The catch-up of [`Self::CatchUp`] with one pause (9d75c4): after
    /// `after_blocks` overdue blocks the next one comes `pause_ns` after its
    /// predecessor, then `spacing_ns` again; with `second` (87c19f,
    /// `(after_blocks, pause_ns)`), a second pause the same way. It draws
    /// from the RNG exactly as `CatchUp` does.
    CatchUpPause {
        spacing_ns: u64,
        pause_ns: u64,
        after_blocks: u64,
        second: Option<(u64, u64)>,
    },
    /// A WASAPI-style render loop: one block at the end of the stall, then
    /// the period from there. `Y` carries on from the same count, so the
    /// device line moves by the stalled frames.
    FramesLost,
}

/// A stall of the render side (a00397): no render block from the first
/// one due at or after `at_s` until `at_s + len_s`, then `pattern`. It
/// changes no RNG draw. A run may have several (9a7ea3), in time order,
/// each starting after the previous one's catch-up has ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderStall {
    pub at_s: f64,
    pub len_s: f64,
    pub pattern: StallPattern,
}

/// A step of the render line (story 66ca91): from the first render block
/// whose device time is at or after `at_s`, every wake moves by `shift_s`
/// (negative: earlier) while `Y` carries on with the same frames per
/// block, so the device line moves by `shift_s` too. `shift_s = −0.001` is
/// the Mesh Card's step (one wake 1 ms early, padding unchanged); `+0.001`
/// takes it back. `|shift_s|` is below one render period and the step must
/// not make a wake earlier than the one before (both asserted). It draws
/// nothing from an RNG.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderStep {
    pub at_s: f64,
    pub shift_s: f64,
}

/// Datagrams closer than this belong to the same burst (as the arrival
/// DLL's merge, §5.6.2): a hold starts only between bursts.
const HOLD_BURST_GAP_NS: u64 = 500_000;

/// One run.
#[derive(Debug, Clone)]
pub struct Config {
    /// Scenario name; the RNG seed is `seed ^ FNV-1a(name)`.
    pub name: String,
    pub seed: u64,
    pub fs_in: u32,
    /// Capture block, input frames (also the `capture_block_frames` hint).
    pub capture: u32,
    /// Render block `B`, output frames.
    pub render: u32,
    pub drift_ppm: f64,
    pub ramp_ppm_s: f64,
    pub duration_s: f64,
    pub event: Event,
    /// Nominal render start, s ([`RENDER_START_S`] unless a sweep sets
    /// it): the first render block is at this plus a uniform draw over one
    /// render period. It changes no RNG draw.
    pub render_start_s: f64,
    /// Network holds, in time order (c11f29); empty for none. They change
    /// no RNG draw of the client or the render clock.
    pub holds: Vec<Hold>,
    /// Episodes of consecutive late bursts (efd07a), in time order and
    /// apart from the holds; empty for none. They change no RNG draw.
    pub episodes: Vec<Episode>,
    /// Burst seed of the generation, ns (§5.6.4; c11f29 D9); 0 for none.
    pub burst_seed_ns: u32,
    /// `server.max_target_ms` (§3.3; c11f29 D7); `None` for no cap.
    pub max_target_ms: Option<f64>,
    /// Render-side stalls (a00397; a list since 9a7ea3), in time order;
    /// empty for none.
    pub render_stalls: Vec<RenderStall>,
    /// Render line steps (story 66ca91), in time order; empty for none.
    pub render_steps: Vec<RenderStep>,
    /// The pre-lock refill request (§5.5.2; story dcf2fb) is on: `true`
    /// everywhere except in the rule-off runs of the before/after tables
    /// (`SlotClock::with_prelock_refill`).
    pub prelock_refill: bool,
}

impl Config {
    /// True drift at `t_s`, ppm.
    pub fn drift_at(&self, t_s: f64) -> f64 {
        self.drift_ppm + self.ramp_ppm_s * t_s
    }

    /// Render period `T_block`, s.
    pub fn tb_s(&self) -> f64 {
        f64::from(self.render) / f64::from(FS_OUT)
    }
}

/// What a datagram means for the run's measurements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    /// The last datagram of the timeline (`END_OF_STREAM`).
    EosLast,
    /// The first datagram of the resumed timeline (after the pause, or the
    /// `RESET_STREAM` datagram itself).
    Resume,
    /// The first delivered datagram after a dropout.
    AfterLoss,
    /// The first datagram after the `frame_index` jump.
    Jump,
}

/// One datagram as the client sends it.
#[derive(Debug, Clone, Copy)]
pub struct Dgram {
    /// Arrival time, ns.
    pub t_ns: u64,
    pub header: Header,
    pub mark: Mark,
}

fn to_ns(t_s: f64) -> u64 {
    (t_s * 1e9).round() as u64
}

/// The client: capture clock with drift, packetizer and arrival jitter,
/// as `Client` in the spike's `sim.rs`.
pub struct Client {
    fs: f64,
    c: u32,
    p: u32,
    d0: f64,
    a: f64,
    f0: f64,
    cum: u64,
    t_prev: f64,
    rng: Rng,
    jit_mean: f64,
    last_arrival: f64,
    seq: u32,
    frame_index: u32,
    event: Event,
    event_done: bool,
    eos_sent: bool,
    loss_seen: bool,
    /// Frames carried by lost datagrams.
    lost_frames: u64,
    pending: VecDeque<Dgram>,
    holds: Vec<Hold>,
    hold_next: usize,
    hold_end: Option<u64>,
    /// The front of `pending` has had the holds applied.
    front_ready: bool,
    last_delivered: Option<u64>,
    /// The holds as applied.
    pub applied: Vec<AppliedHold>,
    episodes: Vec<Episode>,
    /// Index into `episodes` of the next (or the active) episode.
    ep_next: usize,
    /// The active episode's current burst and its delivery time, ns.
    ep_burst: Option<(usize, u64)>,
    /// Unmodified arrival time of the front datagram, and of the last
    /// delivered one, ns.
    front_orig: u64,
    orig_prev: Option<u64>,
    /// Each episode as applied: `(index, first burst's delivery, ns)`.
    pub applied_episodes: Vec<(usize, u64)>,
}

impl Client {
    fn frames_at(&self, t: f64) -> f64 {
        self.fs * (t + self.d0 * t + 0.5 * self.a * t * t) + self.f0
    }

    fn header(&self, flags: u8, frame_count: u32) -> Header {
        Header {
            flags,
            client_id: 0,
            channels: CHANNELS,
            session_id: SESSION,
            seq: self.seq,
            frame_index: self.frame_index,
            frame_count: frame_count as u16,
            stream_epoch: 0,
        }
    }

    fn next_block(&mut self) {
        if let Event::CaptureStep { at_s, frames } = self.event
            && !self.event_done
            && self.t_prev >= at_s
        {
            self.c = frames;
            self.event_done = true;
        }
        self.cum += u64::from(self.c);
        let target = self.cum as f64;
        let mut t = self.t_prev + f64::from(self.c) / self.fs;
        for _ in 0..3 {
            let fx = self.frames_at(t) - target;
            let d = self.fs * (1.0 + self.d0 + self.a * t);
            t -= fx / d;
        }
        self.t_prev = t;
        let n = self.c;
        let kd = n.div_ceil(self.p);
        let q = n / kd;
        let r = n % kd;
        let jit = self.rng.exponential(self.jit_mean);

        let mut lost = false;
        let mut first_flags = 0u8;
        let mut first_mark = Mark::None;
        let mut eos_here = false;
        match self.event {
            Event::None | Event::CaptureStep { .. } => {}
            Event::Dropout { at_s, dur_s } => {
                lost = t >= at_s && t < at_s + dur_s;
                if lost {
                    self.loss_seen = true;
                } else if self.loss_seen && !self.event_done {
                    self.event_done = true;
                    first_mark = Mark::AfterLoss;
                }
            }
            Event::Jump { at_s } => {
                if !self.event_done && t >= at_s {
                    self.event_done = true;
                    self.frame_index = self.frame_index.wrapping_add(self.fs as u32);
                    first_mark = Mark::Jump;
                }
            }
            Event::Reset { at_s } => {
                if !self.event_done && t >= at_s {
                    self.event_done = true;
                    self.frame_index = 0;
                    first_flags = FLAG_RESET_STREAM;
                    first_mark = Mark::Resume;
                }
            }
            Event::Eos { at_s, resume_s } => {
                if !self.eos_sent && t >= at_s {
                    self.eos_sent = true;
                    eos_here = true;
                } else if self.eos_sent && !self.event_done {
                    if t < resume_s {
                        // Paused: the capture source delivers nothing.
                        return;
                    }
                    self.event_done = true;
                    self.frame_index = 0;
                    first_mark = Mark::Resume;
                }
            }
        }

        let arrival = |i: u32, last: f64| {
            (t + FIXED_DELAY_S + jit + f64::from(i) * DGRAM_SPACING_S).max(last)
        };
        for i in 0..kd {
            let sz = if i < r { q + 1 } else { q };
            let ta = arrival(i, self.last_arrival);
            let mut flags = if i == 0 { first_flags } else { 0 };
            let mut mark = if i == 0 { first_mark } else { Mark::None };
            if eos_here && i == kd - 1 {
                flags |= FLAG_END_OF_STREAM;
                mark = Mark::EosLast;
            }
            if lost {
                self.lost_frames += u64::from(sz);
            } else {
                self.last_arrival = ta;
                self.pending.push_back(Dgram {
                    t_ns: to_ns(ta),
                    header: self.header(flags, sz),
                    mark,
                });
            }
            self.seq = self.seq.wrapping_add(1);
            self.frame_index = self.frame_index.wrapping_add(sz);
        }
        if eos_here {
            // The EOS marker: one zero frame, END_OF_STREAM, 3 identical
            // copies back to back (same seq), continuing frame_index.
            for i in 0..3 {
                let ta = arrival(kd + i, self.last_arrival);
                self.last_arrival = ta;
                self.pending.push_back(Dgram {
                    t_ns: to_ns(ta),
                    header: self.header(FLAG_END_OF_STREAM, 1),
                    mark: Mark::None,
                });
            }
            self.seq = self.seq.wrapping_add(1);
            self.frame_index = self.frame_index.wrapping_add(1);
        }
    }

    /// The next datagram to arrive (generating capture blocks as needed),
    /// with the holds applied.
    pub fn peek(&mut self) -> Dgram {
        while self.pending.is_empty() {
            self.next_block();
        }
        if !self.front_ready {
            self.front_ready = true;
            if self.episodes.is_empty() || !self.apply_episode() {
                self.apply_holds();
            }
        }
        self.pending.front().copied().expect("a datagram")
    }

    /// Applies an active hold, or starts the next one, on the front
    /// datagram.
    fn apply_holds(&mut self) {
        let Some(d) = self.pending.front_mut() else {
            return;
        };
        if let Some(end) = self.hold_end {
            if d.t_ns < end {
                d.t_ns = end;
                return;
            }
            self.hold_end = None;
        }
        let (Some(h), Some(last)) = (self.holds.get(self.hold_next), self.last_delivered) else {
            return;
        };
        if d.t_ns >= to_ns(h.at_s) && d.t_ns.saturating_sub(last) >= HOLD_BURST_GAP_NS {
            let end = last + h.gap_ns;
            if end > d.t_ns {
                self.applied.push(AppliedHold {
                    index: self.hold_next,
                    from_ns: last,
                    to_ns: end,
                });
                self.hold_end = Some(end);
                d.t_ns = end;
            }
            self.hold_next += 1;
        }
    }

    /// Applies the active episode, or starts the next one, on the front
    /// datagram; `true` if it did (the holds are then not applied). Called
    /// only when the run has episodes.
    fn apply_episode(&mut self) -> bool {
        let last = self.last_delivered;
        let orig_prev = self.orig_prev;
        let Some(d) = self.pending.front_mut() else {
            return false;
        };
        let o = d.t_ns;
        self.front_orig = o;
        let new_burst = orig_prev.is_none_or(|p| o.saturating_sub(p) >= HOLD_BURST_GAP_NS);
        if let Some((i, t)) = self.ep_burst {
            if !new_burst {
                d.t_ns = t;
                return true;
            }
            let next = self
                .episodes
                .get(self.ep_next)
                .and_then(|e| e.intervals_ns.get(i + 1))
                .copied();
            if let (Some(iv), Some(last)) = (next, last) {
                let t = last + iv;
                self.ep_burst = Some((i + 1, t));
                d.t_ns = t;
                return true;
            }
            self.ep_burst = None;
            self.ep_next += 1;
        }
        if let Some(last) = last {
            d.t_ns = d.t_ns.max(last);
        }
        let (Some(e), Some(last)) = (self.episodes.get(self.ep_next), last) else {
            return false;
        };
        if new_burst
            && o >= to_ns(e.at_s)
            && let Some(&iv) = e.intervals_ns.first()
        {
            let t = last + iv;
            self.ep_burst = Some((0, t));
            self.applied_episodes.push((self.ep_next, t));
            d.t_ns = t;
            return true;
        }
        false
    }

    /// Removes the datagram [`Self::peek`] returned.
    pub fn pop(&mut self) {
        if let Some(d) = self.pending.pop_front() {
            self.last_delivered = Some(d.t_ns);
            if !self.episodes.is_empty() {
                self.orig_prev = Some(self.front_orig);
            }
        }
        self.front_ready = false;
    }
}

/// The timing generator of a run: the client and the render wake-ups, with
/// the RNG streams drawn in the spike's order (capture phase, client RNG,
/// render RNG, render start offset). Shared with the `pipeline_sim`
/// harness (story 2bacdb), so both see the same timing for a config.
pub struct Timing {
    pub client: Client,
    ren_rng: Rng,
    ren_mean: f64,
    t_r0: f64,
    tb: f64,
    duration_s: f64,
    last_wake: u64,
    stalls: Vec<RenderStall>,
    /// Index into `stalls` of the next stall not yet over.
    stall_next: usize,
    /// That stall has begun (its first block was taken).
    stall_begun: bool,
    /// Blocks taken since that stall began (9d75c4).
    stall_taken: u64,
    /// The true end of each catch-up (9d75c4): the index `j` of the first
    /// block that fires at its own wake time instead of being held back by
    /// the backlog.
    pub catch_up_ends: Vec<u64>,
    /// How far the device line has moved (frames-lost pattern), s.
    shift_s: f64,
    /// `(at_s, shift_s)` from each frames-lost stall or render step on,
    /// in time order.
    shifts: Vec<(f64, f64)>,
    steps: Vec<RenderStep>,
    /// Index into `steps` of the next render step not yet applied.
    step_next: usize,
    /// Each applied render step (story 66ca91): the block index `j` it
    /// landed on and the device line's total shift from there, s.
    pub applied_steps: Vec<(u64, f64)>,
}

impl Timing {
    pub fn new(cfg: &Config) -> Self {
        let fs_in = f64::from(cfg.fs_in);
        let tb = cfg.tb_s();
        let ln100 = 100f64.ln();
        let mut rng = Rng::new(cfg.seed ^ hash_str(&cfg.name));
        let f0 = rng.uniform() * f64::from(cfg.capture);
        let client_rng = Rng::new(rng.next_u64());
        let ren_rng = Rng::new(rng.next_u64());
        let t_r0 = cfg.render_start_s + rng.uniform() * tb;
        let client = Client {
            fs: fs_in,
            c: cfg.capture,
            p: ((cfg.fs_in + 500) / 1000).min(MAX_DGRAM),
            d0: cfg.drift_ppm * 1e-6,
            a: cfg.ramp_ppm_s * 1e-6,
            f0,
            cum: 0,
            t_prev: 0.0,
            rng: client_rng,
            jit_mean: ARR_P99_S / ln100,
            last_arrival: 0.0,
            seq: 0,
            frame_index: 0,
            event: cfg.event,
            event_done: false,
            eos_sent: false,
            loss_seen: false,
            lost_frames: 0,
            pending: VecDeque::new(),
            holds: cfg.holds.clone(),
            hold_next: 0,
            hold_end: None,
            front_ready: false,
            last_delivered: None,
            applied: Vec::new(),
            episodes: cfg.episodes.clone(),
            ep_next: 0,
            ep_burst: None,
            front_orig: 0,
            orig_prev: None,
            applied_episodes: Vec::new(),
        };
        Self {
            client,
            ren_rng,
            ren_mean: REN_P99_S / ln100,
            t_r0,
            tb,
            duration_s: cfg.duration_s,
            last_wake: 0,
            stalls: cfg.render_stalls.clone(),
            stall_next: 0,
            stall_begun: false,
            stall_taken: 0,
            catch_up_ends: Vec::new(),
            shift_s: 0.0,
            shifts: Vec::new(),
            steps: cfg.render_steps.clone(),
            step_next: 0,
            applied_steps: Vec::new(),
        }
    }

    /// Wake-up time `t_w` of render block `j` (blocks are taken in order),
    /// ns; `None` once the block's nominal time is past the run.
    pub fn wake(&mut self, j: u64) -> Option<u64> {
        let mut t_dev = self.t_r0 + j as f64 * self.tb + self.shift_s;
        if let Some(step) = self
            .steps
            .get(self.step_next)
            .copied()
            .filter(|s| t_dev >= s.at_s)
        {
            assert!(
                step.shift_s.abs() < self.tb,
                "render step {} s is not below one render period",
                step.shift_s
            );
            self.shift_s += step.shift_s;
            t_dev += step.shift_s;
            assert!(
                to_ns(t_dev) > self.last_wake,
                "render step at {} s makes a wake earlier than the one before",
                step.at_s
            );
            self.shifts.push((t_dev, self.shift_s));
            self.applied_steps.push((j, self.shift_s));
            self.step_next += 1;
        }
        let Some(st) = self
            .stalls
            .get(self.stall_next)
            .copied()
            .filter(|st| t_dev >= st.at_s)
        else {
            if t_dev > self.duration_s {
                return None;
            }
            let t_w = to_ns(t_dev + self.ren_rng.exponential(self.ren_mean)).max(self.last_wake);
            self.last_wake = t_w;
            return Some(t_w);
        };
        let end = st.at_s + st.len_s;
        match st.pattern {
            StallPattern::CatchUp { spacing_ns } => {
                if t_dev > self.duration_s {
                    return None;
                }
                let normal = to_ns(t_dev + self.ren_rng.exponential(self.ren_mean));
                let due = if self.stall_begun {
                    self.last_wake + spacing_ns
                } else {
                    to_ns(end)
                };
                self.stall_begun = true;
                let t_w = if normal < due {
                    due
                } else {
                    self.stall_next += 1;
                    self.stall_begun = false;
                    let t_w = normal.max(self.last_wake);
                    self.catch_up_ends.push(j);
                    t_w
                };
                self.last_wake = t_w;
                Some(t_w)
            }
            StallPattern::CatchUpPause {
                spacing_ns,
                pause_ns,
                after_blocks,
                second,
            } => {
                if t_dev > self.duration_s {
                    return None;
                }
                let normal = to_ns(t_dev + self.ren_rng.exponential(self.ren_mean));
                let due = if self.stall_begun {
                    let gap = if self.stall_taken == after_blocks {
                        pause_ns
                    } else if let Some((_, p)) = second.filter(|&(a, _)| self.stall_taken == a) {
                        p
                    } else {
                        spacing_ns
                    };
                    self.last_wake + gap
                } else {
                    to_ns(end)
                };
                self.stall_begun = true;
                let t_w = if normal < due {
                    self.stall_taken += 1;
                    due
                } else {
                    self.stall_next += 1;
                    self.stall_begun = false;
                    self.stall_taken = 0;
                    let t_w = normal.max(self.last_wake);
                    self.catch_up_ends.push(j);
                    t_w
                };
                self.last_wake = t_w;
                Some(t_w)
            }
            StallPattern::FramesLost => {
                // The first block after the stall is at its end; the device
                // line moves by the time it lost.
                self.shift_s += end - t_dev;
                t_dev = end;
                self.shifts.push((st.at_s, self.shift_s));
                self.stall_next += 1;
                if t_dev > self.duration_s {
                    return None;
                }
                let t_w =
                    to_ns(t_dev + self.ren_rng.exponential(self.ren_mean)).max(self.last_wake);
                self.last_wake = t_w;
                Some(t_w)
            }
        }
    }

    /// The device line at `t_ns`: the output frames the device had played
    /// by then, which `Ŷ` estimates (a00397). Render blocks are due at
    /// `t_r0 + j·T_block`, moved by the frames-lost shift from its stall on.
    pub fn device_frames(&self, t_ns: u64) -> f64 {
        let t = t_ns as f64 / 1e9;
        let shift = self
            .shifts
            .iter()
            .rev()
            .find(|&&(at_s, _)| t >= at_s)
            .map_or(0.0, |&(_, s)| s);
        (t - self.t_r0 - shift) * f64::from(FS_OUT)
    }
}

/// One render block, recorded after `post_block`.
#[derive(Debug, Clone, Copy)]
pub struct Blk {
    /// Block timestamp `t_j` (the render wake-up), ns.
    pub t_ns: u64,
    pub before: StreamState,
    pub after: StreamState,
    pub cause: Option<Cause>,
    pub underrun: bool,
    pub rebuffered: bool,
    /// `SlotClock::delta()` after `post_block`: the `δ` step 7 left, which
    /// the next block renders with (§5.5 one-block `δ` lag) and on which
    /// TH-8 and TH-9 are judged.
    pub delta: f64,
    pub tracking: bool,
    pub locked_once: bool,
    /// `fill_ms() − setpoint_ms()` after `post_block` (TH-10 is measured
    /// against the setpoint, §5.11; c11f29).
    pub fill_err_ms: Option<f64>,
    /// `pi().filtered_error()`, ms.
    pub e_f_ms: f64,
    pub target_frames: u64,
    pub target_ms: f64,
    /// The PI setpoint, frames and ms (§5.6.3).
    pub setpoint_frames: f64,
    pub setpoint_ms: f64,
    /// The applied target is below the uncapped one.
    pub target_capped: bool,
    /// The loop updated in this block (Streaming, no final segment
    /// pending, both DLLs with a point).
    pub pi_updated: bool,
    /// `W − (R + φ) − ρ·B`, input frames, at a Streaming block start with
    /// no final segment pending (TH-11).
    pub raw_margin: Option<f64>,
    /// `W − (R + φ) − W_low`, input frames, at the same blocks: the raw
    /// fill above the low watermark.
    pub raw_above_wlow: Option<f64>,
    pub reacquires: u64,
    /// `BlockInput::rho`.
    pub rho_in: f64,
    /// `BlockPlan::rho`.
    pub rho_plan: f64,
    /// The `ρ` that advanced `R + φ` in this block.
    pub rho_adv: f64,
    /// `PlcCore::fs_in` as passed to `pre_block`, Hz.
    pub fs_in: u32,
    /// The burst word loaded in this block.
    pub burst: (u32, u32),
    /// `Ŷ(t_j)` minus the device line at `t_j`, output frames (a00397);
    /// `None` while the render DLL has no point.
    pub yhat_err: Option<f64>,
    /// The render DLL's rate deviation `r_Y/fs_out − 1` after its
    /// `on_block`, ppm (story 66ca91).
    pub ren_rate_ppm: f64,
    /// The lock-criterion inputs after `post_block` (story 1b66e7): the
    /// PI loop's hold, s, time in mode, s, and error average `ē`, ms
    /// (`PiLoop::hold_s`, `time_in_mode_s`, `error_average`), and the lock
    /// statistic and `d̂` its update of this block checked (fractions).
    /// Read only by the `clock_sim_startup` target.
    #[allow(dead_code)]
    pub pi_hold_s: f64,
    #[allow(dead_code)]
    pub pi_t_mode_s: f64,
    #[allow(dead_code)]
    pub pi_e_avg_ms: Option<f64>,
    #[allow(dead_code)]
    pub lock_sigma: f64,
    #[allow(dead_code)]
    pub d_hat: f64,
    /// `SlotClock::ring_excess_ms()` after `post_block`: the raw ring above
    /// the applied target, `W − (R + φ) − target_frames`, ms (story d0e2a9).
    pub ring_excess_ms: f64,
    /// `SlotClock::fill_bound_hold_s()` after `post_block`, s: the
    /// post-lock fill-bound hold, or before the first lock the pre-lock
    /// backlog bound's hold (d0e2a9).
    pub hold_s: f64,
    /// The rule of this block's re-buffer request
    /// (`SlotClock::rebuffer_rule`); with `rebuffered`, the rule whose
    /// request the block applied.
    pub rebuffer_rule: Option<RebufferRule>,
    /// At a Primed block: the start-of-Streaming skip applied and the skip
    /// the fill asked for (`fill − target_frames`), input frames (d0e2a9:
    /// the skip is limited only by `W_low`); the `skip` and `excess` of
    /// 10ae96's [`PrimeSkip`] for the same block. `None` elsewhere, and in
    /// the `pipeline_sim` harness.
    pub prime_skip: Option<(f64, f64)>,
}

/// What the fill reading of one block saw (story 10ae96), in step with
/// `Trace::blocks`; returned by [`run_with_readings`] only, so that the
/// `pipeline_sim` harness, which builds its own `Blk`s, is unchanged.
#[derive(Debug, Clone, Copy)]
pub struct Reading {
    /// The DLL fill `PreBlock::fill_frames` of step 4 (at the block-start
    /// position), input frames (story 10ae96); `None` while either DLL has
    /// no point.
    pub fill_frames: Option<f64>,
    /// The ring fill `W − (R + φ)` at the block start, input frames (story
    /// 10ae96): what the DLL fill estimates.
    pub ring_frames: f64,
    /// `SlotClock::fill_bound_hold_s()` as `pre_block` read it, s (story
    /// 10ae96): at or above `FILL_BOUND_HOLD_S` in a block with a re-buffer
    /// request, the request is the fill bound's.
    pub fill_bound_hold_s: f64,
    /// At a Primed block (story 10ae96): the start-of-Streaming skip's
    /// inputs `fill − target_frames` and `avail − W_low` (input frames;
    /// the second may be negative) and the skip taken.
    pub prime: Option<PrimeSkip>,
}

/// The start-of-Streaming skip of one Primed block (story 10ae96).
#[derive(Debug, Clone, Copy)]
pub struct PrimeSkip {
    /// `fill − target_frames`, input frames.
    pub excess: f64,
    /// `avail − W_low`, input frames.
    pub room: f64,
    /// The skip `prime_skip` returned, input frames.
    pub skip: f64,
}

/// A marked datagram.
#[derive(Debug, Clone, Copy)]
pub struct MarkRec {
    pub mark: Mark,
    pub t_ns: u64,
    /// The burst word published by this datagram.
    pub burst: (u32, u32),
    /// The timeline action, if this datagram started a timeline.
    pub action: Option<TimelineAction>,
}

/// The provisional phase of a re-phase was overwritten (§5.6.2).
#[derive(Debug, Clone, Copy)]
pub struct Overwrite {
    pub t_ns: u64,
    /// Step of `Ŵ` at the overwrite, ms (positive: the fill steps up).
    pub step_ms: f64,
}

/// One arrival-DLL loop step.
#[derive(Debug, Clone, Copy)]
pub struct DllStep {
    pub t_ns: u64,
    /// The step's `Δt` (the growth of the DLL age `T`), s.
    pub dt_s: f64,
    /// Rate change, ppm of `fs_in`.
    pub dr_ppm: f64,
}

/// Everything a run produced.
#[derive(Debug, Clone)]
pub struct Trace {
    pub cfg: Config,
    pub blocks: Vec<Blk>,
    pub marks: Vec<MarkRec>,
    pub overwrites: Vec<Overwrite>,
    pub steps: Vec<DllStep>,
    /// Arrival times of overrun or event-overflow drops, ns.
    pub overruns: Vec<u64>,
    /// Largest ring occupancy right after a write, frames.
    pub max_occupancy: usize,
    /// Largest ring occupancy right after a write, per whole second of
    /// arrival time (index `t_s.floor()`), frames (a00397).
    pub occupancy_by_s: Vec<usize>,
    pub counters: IngestCounters,
    pub last_action: Option<TimelineAction>,
    /// `Reset.at` of the resumed timeline.
    pub resume_at: Option<u64>,
    /// Output time of the first audible frame of the resumed timeline, ns,
    /// and `target_ms + 2·T` at its Primed block.
    pub resume_audible_ns: Option<u64>,
    pub resume_bound_ms: Option<f64>,
    /// Every `δ`, `ρ` and fill seen was finite.
    pub finite: bool,
    /// Frames carried by the datagrams a dropout lost (the expected `fd`).
    pub lost_frames: u64,
    /// Largest `|r_W/fs_in − 1|` after an arrival-DLL loop step, ppm (0
    /// where not measured).
    pub arr_rate_peak_ppm: f64,
    /// Each applied render step (story 66ca91): the block index and the
    /// device line's total shift from there, s ([`Timing::applied_steps`]).
    pub render_steps: Vec<(u64, f64)>,
    /// Largest `|r_Y/fs_out − 1|` over the render blocks, ppm (0 where not
    /// measured).
    pub ren_rate_peak_ppm: f64,
    /// Last arrival-DLL loop step and last render block with the rate at
    /// its bound (`DLL_RATE_BOUND`), ns.
    pub arr_at_bound_ns: Option<u64>,
    pub ren_at_bound_ns: Option<u64>,
    /// The holds as applied.
    pub holds: Vec<AppliedHold>,
    /// The episodes as applied: `(index, first burst's delivery, ns)`.
    pub episodes: Vec<(usize, u64)>,
    /// Per configured episode (efd07a), the lowest raw fill above `W_low`
    /// just before a datagram arrives in `[at_s, at_s + 1 s)`, input
    /// frames: `W` before the write minus the read position of the last
    /// block start in Streaming carried forward at the nominal rate to the
    /// arrival. Unlike the block-start reading it sees the whole dip
    /// before a late burst. `INFINITY` if no reading.
    pub episode_min_raw: Vec<f64>,
    /// The burst word published last (`observed_burst`, `period`), ns.
    pub last_burst: (u32, u32),
    /// `W_low`, input frames, at the run's rates.
    pub w_low: u64,
    /// The true end of each catch-up: the index into `blocks` of its first
    /// block not held back by the backlog ([`Timing::catch_up_ends`]).
    pub catch_up_ends: Vec<u64>,
    /// Arrival time of the last write that left the ring at capacity
    /// (`SLOT_RING_FRAMES`), ns (9d75c4): TH-11 from an exact instant.
    pub last_full_ns: Option<u64>,
}

/// Raises the per-second occupancy peak of the second holding `t_ns`.
pub fn note_occupancy(by_s: &mut Vec<usize>, t_ns: u64, occ: usize) {
    let s = (t_ns / 1_000_000_000) as usize;
    if by_s.len() <= s {
        by_s.resize(s + 1, 0);
    }
    by_s[s] = by_s[s].max(occ);
}

/// Records the classification of each accepted datagram, then forwards to
/// the clock hook (the `Probe` of `clock_ingest.rs`).
struct Probe<'a> {
    inner: ArrivalHook<'a>,
    pre: Option<ArrivalPre>,
}

impl ArrivalSink for Probe<'_> {
    fn pre(&mut self, pre: &ArrivalPre) {
        self.inner.pre(pre);
        self.pre = Some(*pre);
    }

    fn post(&mut self, arrival: &Arrival) {
        self.inner.post(arrival);
    }
}

/// Runs one scenario.
pub fn run(cfg: &Config) -> Trace {
    run_with_readings(cfg).0
}

/// Runs one scenario and returns the per-block [`Reading`]s too.
#[allow(clippy::too_many_lines)]
pub fn run_with_readings(cfg: &Config) -> (Trace, Vec<Reading>) {
    let fs_in = f64::from(cfg.fs_in);
    let b = cfg.render;
    let tb = cfg.tb_s();

    // RNG streams in the spike's order (`Timing::new`).
    let mut timing = Timing::new(cfg);

    // The slot, wired as in clock_ingest.rs.
    let (fp, mut fc) = frame_ring(SLOT_RING_FRAMES);
    let (ep, mut ec) = event_queue(SLOT_EVENT_CAPACITY);
    let mut ing = SlotIngest::new(fp, ep);
    let stream = StreamShared::new();
    let clock = ClockShared::new();
    let mut arrival = ArrivalClock::new();
    arrival.set_capture_block_frames(cfg.capture);
    arrival.set_burst_seed(cfg.burst_seed_ns);
    let slot_snap = SlotSnapshot {
        state: SlotState::Active,
        generation: GENERATION,
        session_id: SESSION,
        peer_ip: PEER,
        fs_in: cfg.fs_in,
        channels: CHANNELS,
        epoch: 0,
    };
    let mut render = RenderDll::new(FS_OUT);
    let mut slot = SlotClock::new(FS_OUT, None)
        .with_max_target_ms(cfg.max_target_ms)
        .with_prelock_refill(cfg.prelock_refill);
    let mut plc = PlcCore::new(FS_OUT);

    let mut tr = Trace {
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
        episode_min_raw: vec![f64::INFINITY; cfg.episodes.len()],
        last_burst: (0, 0),
        w_low: 0,
        catch_up_ends: Vec::new(),
        last_full_ns: None,
        render_steps: Vec::new(),
    };

    let (mut y, mut read, mut phi) = (0u64, 0u64, 0.0f64);
    let mut next_poll = 0u64;
    let mut resume_primed = false;
    let mut readings: Vec<Reading> = Vec::new();
    // The last block start in Streaming (not a final segment): its wake
    // time and read position `R + φ` (efd07a episode readings).
    let mut streaming_start: Option<(u64, f64)> = None;
    let episode_windows: Vec<(u64, u64)> = cfg
        .episodes
        .iter()
        .map(|e| (to_ns(e.at_s), to_ns(e.at_s + 1.0)))
        .collect();
    let mut j: u64 = 0;
    while let Some(t_w) = timing.wake(j) {
        // ---- network thread: every datagram that arrived by t_w, and the
        // stall poll on every pass (after each datagram, and every 5 ms).
        loop {
            let d = timing.client.peek();
            if d.t_ns > t_w {
                break;
            }
            timing.client.pop();
            while next_poll <= d.t_ns {
                ing.poll(&stream, &slot_snap, next_poll);
                next_poll += POLL_NS;
            }
            let dll = arrival.dll();
            let (prov0, snap0, rate0, age0, pts0) = (
                dll.is_provisional(),
                dll.snapshot(),
                dll.rate(),
                dll.age_s(),
                dll.points(),
            );
            let w_before = ing.write_index();
            if let Some((t0, pos0)) = streaming_start {
                for (k, &(a, z)) in episode_windows.iter().enumerate() {
                    if (a..z).contains(&d.t_ns) {
                        let pos = pos0 + d.t_ns.saturating_sub(t0) as f64 * fs_in / 1e9;
                        let raw = w_before as f64 - pos - plc.w_low(b, H) as f64;
                        if let Some(m) = tr.episode_min_raw.get_mut(k) {
                            *m = m.min(raw);
                        }
                    }
                }
            }
            let payload = ZERO_PAYLOAD
                .get(..usize::from(d.header.frame_count) * usize::from(CHANNELS) * 4)
                .unwrap_or(&[]);
            let mut probe = Probe {
                inner: arrival.hook(&clock),
                pre: None,
            };
            let o = ing.on_datagram(
                &stream, &slot_snap, PEER, &d.header, payload, d.t_ns, &mut probe,
            );
            let pre = probe.pre;
            ing.poll(&stream, &slot_snap, d.t_ns);

            if matches!(
                o,
                IngestOutcome::Overrun(_) | IngestOutcome::EventOverflow(_)
            ) {
                tr.overruns.push(d.t_ns);
            }
            let started = pre.is_some_and(|p| p.timeline_start);
            let action = if started {
                arrival.last_timeline_action()
            } else {
                None
            };
            if d.mark != Mark::None && o.arrival().is_some() {
                tr.marks.push(MarkRec {
                    mark: d.mark,
                    t_ns: d.t_ns,
                    burst: clock.load_burst(),
                    action,
                });
                if d.mark == Mark::Resume && started {
                    tr.resume_at = Some(w_before);
                }
            }
            let dll = arrival.dll();
            if prov0 && !dll.is_provisional() && dll.has_point() {
                let s1 = dll.snapshot();
                if let Some(old) = snap0.eval(s1.t_p_ns) {
                    tr.overwrites.push(Overwrite {
                        t_ns: d.t_ns,
                        step_ms: (s1.p - old) / fs_in * 1000.0,
                    });
                }
            }
            if dll.points() > pts0 {
                tr.steps.push(DllStep {
                    t_ns: d.t_ns,
                    dt_s: dll.age_s() - age0,
                    dr_ppm: (dll.rate() - rate0) / fs_in * 1e6,
                });
                let off = (dll.rate() / fs_in - 1.0).abs() * 1e6;
                tr.arr_rate_peak_ppm = tr.arr_rate_peak_ppm.max(off);
                if off >= AT_BOUND_PPM {
                    tr.arr_at_bound_ns = Some(d.t_ns);
                }
            }
            tr.max_occupancy = tr.max_occupancy.max(fc.available_frames());
            note_occupancy(&mut tr.occupancy_by_s, d.t_ns, fc.available_frames());
            if fc.available_frames() >= SLOT_RING_FRAMES {
                tr.last_full_ns = Some(d.t_ns);
            }
            // Keep the ring drained up to the read index.
            let avail = fc.available_frames() as u64;
            let ring_start = stream.load_write_index() - avail;
            if read > ring_start {
                fc.skip((read - ring_start) as usize);
            }
        }
        while next_poll <= t_w {
            ing.poll(&stream, &slot_snap, next_poll);
            next_poll += POLL_NS;
        }

        // ---- render thread, as in clock_ingest.rs.
        render.on_block(t_w, y);
        let off = (render.rate() / f64::from(FS_OUT) - 1.0).abs() * 1e6;
        tr.ren_rate_peak_ppm = tr.ren_rate_peak_ppm.max(off);
        if off >= AT_BOUND_PPM {
            tr.ren_at_bound_ns = Some(t_w);
        }
        let w = stream.load_write_index();
        while let Some(ev) = ec.pop() {
            let _ = plc.push_event(ev);
        }
        let state0 = plc.state();
        let fsp0 = plc.final_segment_pending();
        let (r0, phi0) = (read, phi);
        let fs_in_pre = plc.fs_in();
        let pre = slot.pre_block(
            &clock,
            &render,
            &PreBlockInput {
                t_ns: t_w,
                y,
                state: plc.state(),
                generation: plc.generation(),
                fs_in: fs_in_pre,
                b,
                h: H,
                r: read,
                phi,
                w,
            },
        );
        let burst = clock.load_burst();
        let fill_bound_hold_s = slot.fill_bound_hold_s();
        let plan = plc.block(&BlockInput {
            w,
            r: read,
            phi,
            rho: pre.rho,
            b,
            target_frames: pre.target_frames,
            h: H,
            clocks_ready: pre.clocks_ready,
            rebuffer: pre.rebuffer,
        });
        let raw_margin = (state0 == StreamState::Streaming && !fsp0)
            .then(|| w as f64 - (r0 as f64 + phi0) - plan.rho * f64::from(b));
        let w_low = plc.w_low(b, H);
        let raw_above_wlow = (state0 == StreamState::Streaming && !fsp0)
            .then_some(w as f64 - (r0 as f64 + phi0) - w_low as f64);
        // Not from a block that re-buffers (it ends in Priming, where the
        // read position stops).
        streaming_start =
            (state0 == StreamState::Streaming && !fsp0 && plc.state() != StreamState::Priming)
                .then_some((t_w, r0 as f64 + phi0));
        if let Some(s) = plan.discard_to {
            read = s.to;
            phi = s.phi;
        }
        let mut prime = None;
        if plan.cause == Some(Cause::Primed) {
            let avail = w.saturating_sub(read);
            let excess = pre.fill_frames.unwrap_or(0.0) - pre.target_frames as f64;
            let skip = prime_skip(excess, avail, plc.w_low(b, H));
            prime = Some(PrimeSkip {
                excess,
                room: avail as f64 - plc.w_low(b, H) as f64,
                skip,
            });
            let s = phi + skip;
            read += s.floor() as u64;
            phi = s - s.floor();
        }
        let (r_render, phi_render) = (read, phi);
        slot.post_block(&PostBlockInput {
            after: plan.after,
            cause: plan.cause,
            rebuffered: plan.rebuffered,
            r: read,
            phi,
            final_segment_pending: plc.final_segment_pending(),
        });
        // Mirrors `SlotClock::post_block`'s update condition (clock.rs,
        // `frozen = out.after != Streaming || out.final_segment_pending ||
        // !blk.arrival_ok || !blk.render_ok`, then `!frozen && fill.is_some()`):
        // `pre.clocks_ready` is `arrival_ok && render_ok`, and the fill is
        // finite whenever both DLLs have a point.
        let pi_updated = plan.after == StreamState::Streaming
            && !plc.final_segment_pending()
            && pre.clocks_ready;
        // The ASRC model: R + φ advances by this block's (lagged) ρ.
        let rho_adv = plan.rho;
        let consumed = phi + rho_adv * f64::from(plan.render_frames);
        read += consumed.floor() as u64;
        phi = consumed - consumed.floor();
        if let Some(a) = plan.discard_after
            && read < a
        {
            read = a;
            phi = 0.0;
        }
        if let Some(g) = plan.restart_request {
            stream.request_restart(g);
        }

        // First audible frame of the resumed timeline.
        if let Some(at) = tr.resume_at
            && tr.resume_audible_ns.is_none()
        {
            if plan.cause == Some(Cause::Primed) && !resume_primed {
                resume_primed = true;
                tr.resume_bound_ms = Some(slot.target_ms() + 2.0 * tb * 1000.0);
            }
            let k0 = out_frames_until(r_render, phi_render, plan.rho, at);
            let mut k = k0;
            while k < u64::from(plan.render_frames) {
                if plan.gain(k) > 0.0 {
                    tr.resume_audible_ns = Some(t_w + to_ns(k as f64 / f64::from(FS_OUT)));
                    break;
                }
                k += 1;
            }
        }

        let delta = slot.delta();
        let fill_err_ms = slot.fill_ms().map(|f| f - slot.setpoint_ms());
        let e_f_ms = slot.pi().filtered_error();
        if !(delta.is_finite()
            && pre.rho.is_finite()
            && e_f_ms.is_finite()
            && fill_err_ms.is_none_or(f64::is_finite))
        {
            tr.finite = false;
        }
        tr.blocks.push(Blk {
            t_ns: t_w,
            before: plan.before,
            after: plan.after,
            cause: plan.cause,
            underrun: plan.underrun,
            rebuffered: plan.rebuffered,
            delta,
            tracking: slot.mode() == Mode::Tracking,
            locked_once: slot.locked_once(),
            fill_err_ms,
            e_f_ms,
            target_frames: slot.target_frames(),
            target_ms: slot.target_ms(),
            setpoint_frames: slot.setpoint_frames(),
            setpoint_ms: slot.setpoint_ms(),
            target_capped: slot.target_capped(),
            pi_updated,
            raw_margin,
            raw_above_wlow,
            reacquires: slot.reacquires(),
            rho_in: pre.rho,
            rho_plan: plan.rho,
            rho_adv,
            fs_in: fs_in_pre,
            burst,
            yhat_err: render.eval(t_w).map(|v| v - timing.device_frames(t_w)),
            ren_rate_ppm: (render.rate() / f64::from(FS_OUT) - 1.0) * 1e6,
            pi_hold_s: slot.pi().hold_s(),
            pi_t_mode_s: slot.pi().time_in_mode_s(),
            pi_e_avg_ms: slot.pi().error_average(),
            lock_sigma: slot.lock_statistic(),
            d_hat: slot.drift_estimate(),
            ring_excess_ms: slot.ring_excess_ms(),
            hold_s: slot.fill_bound_hold_s(),
            rebuffer_rule: slot.rebuffer_rule(),
            prime_skip: prime.map(|p| (p.skip, p.excess)),
        });
        readings.push(Reading {
            fill_frames: pre.fill_frames,
            ring_frames: w as f64 - (r0 as f64 + phi0),
            fill_bound_hold_s,
            prime,
        });
        y += u64::from(b);
        j += 1;

        // Keep the ring drained up to the read index.
        let avail = fc.available_frames() as u64;
        let ring_start = stream.load_write_index() - avail;
        if read > ring_start {
            fc.skip((read - ring_start) as usize);
        }
    }
    tr.counters = ing.counters();
    tr.lost_frames = timing.client.lost_frames;
    tr.last_action = arrival.last_timeline_action();
    tr.holds.clone_from(&timing.client.applied);
    tr.episodes.clone_from(&timing.client.applied_episodes);
    tr.last_burst = clock.load_burst();
    tr.w_low = plc.w_low(b, H);
    tr.catch_up_ends.clone_from(&timing.catch_up_ends);
    tr.render_steps.clone_from(&timing.applied_steps);
    (tr, readings)
}
