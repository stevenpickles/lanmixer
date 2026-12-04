//! End-to-end rig for `SlotRenderer` (6e253b): encoded datagrams →
//! `SlotIngest::on_datagram` (with `ArrivalClock::hook`) → ring and events →
//! `SlotRenderer::render` → output frames. Single-threaded, virtual ns
//! clock, deterministic. Every `render` and `on_device_open` call runs
//! inside `assert_no_alloc`.
//!
//! The default signal is a slow stereo phasor, `L = cos θ`, `R = sin θ`
//! with `θ = 2π·c/65536` for content index `c` (the sender's frame
//! counter). Its phase gives the content position of an output frame
//! independently of the gain, and its magnitude gives the gain.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::net::Ipv4Addr;

use lanmixer_dsp::asrc::lookahead_frames;
use lanmixer_dsp::clock::{ArrivalClock, ArrivalHook, ClockShared, RenderDll};
use lanmixer_dsp::ingest::{
    Arrival, ArrivalPre, ArrivalSink, IngestOutcome, SlotIngest, SlotSnapshot, SlotState,
    StreamShared,
};
use lanmixer_dsp::render::{
    BlockCtx, BlockReport, KernelSet, RenderScratch, SlotRenderer, SlotTelemetry,
};
use lanmixer_dsp::ringbuf::{
    Frame, SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue, frame_ring,
};
use lanmixer_protocol::packet::{FLAG_END_OF_STREAM, FLAG_RESET_STREAM, Header, decode, encode};
use lanmixer_testkit::no_alloc::assert_no_alloc;

pub const PEER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
pub const SESSION: u32 = 0x5EED_0001;
pub const MS: u64 = 1_000_000;
/// Phasor period in content frames.
pub const PD: u64 = 65_536;

/// The default signal: unit phasor at content index `c`.
pub fn phasor(c: u64) -> Frame {
    let th = std::f64::consts::TAU * (c % PD) as f64 / PD as f64;
    [th.cos() as f32, th.sin() as f32]
}

/// Content position (mod `PD`) decoded from a phasor frame.
pub fn decode_phasor(f: Frame) -> f64 {
    let th = f64::from(f[1]).atan2(f64::from(f[0]));
    th.rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU * PD as f64
}

/// Signed distance between two positions mod `PD`.
pub fn mod_diff(a: f64, b: f64) -> f64 {
    let p = PD as f64;
    (a - b + p / 2.0).rem_euclid(p) - p / 2.0
}

/// Ring frames `[start, start + len)`: content `content + i`, or zero
/// fill (`None`), on timeline `timeline`.
#[derive(Debug, Clone, Copy)]
pub struct Seg {
    pub start: u64,
    pub len: u64,
    pub content: Option<u64>,
    pub timeline: u32,
}

/// One block as rendered.
#[derive(Debug, Clone, Copy)]
pub struct BlockRec {
    pub t_ns: u64,
    pub y: u64,
    pub b: usize,
    /// Index of the block's first frame in `Rig::out`.
    pub start: usize,
    pub rep: BlockReport,
    /// `SlotClock::delta()` after the block.
    pub delta: f64,
    /// PI filtered error `e_f` (ms) after the block.
    pub e_f: f64,
    /// Loop mode after the block.
    pub mode: lanmixer_dsp::clock::Mode,
    /// Generation and `fs_in` bound at the block start.
    pub gen_start: Option<u32>,
    pub fs_in_start: u32,
    pub tel: SlotTelemetry,
    /// Ring read index after the block.
    pub read_index: u64,
    /// `Asrc::next_input()` after the block.
    pub next_input: u64,
    pub fs_out: u32,
    /// The device was (re)opened just before this block.
    pub reopened: bool,
    /// The latest ASRC reset point at this block: frames below it read as
    /// zero.
    pub zero_below: u64,
}

struct Dg {
    header: Header,
    payload: Vec<u8>,
    content: u64,
    frames: u64,
}

/// Probe around the arrival hook: records whether `pre` saw a timeline
/// start that is carried out.
struct Probe<'a> {
    inner: ArrivalHook<'a>,
    start: bool,
}

impl ArrivalSink for Probe<'_> {
    fn pre(&mut self, pre: &ArrivalPre) {
        self.start |= pre.timeline_start;
        self.inner.pre(pre);
    }

    fn post(&mut self, arrival: &Arrival) {
        self.inner.post(arrival);
    }
}

pub struct Config {
    pub fs_in: u32,
    pub fs_out: u32,
    pub b: usize,
    pub max_block: usize,
    /// Frames per datagram.
    pub fc: u16,
    pub target_latency_ms: Option<f64>,
    pub kernel_rates: Option<Vec<u32>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            fs_in: 48_000,
            fs_out: 48_000,
            b: 480,
            max_block: 1920,
            fc: 48,
            target_latency_ms: None,
            kernel_rates: None,
        }
    }
}

pub struct Rig {
    pub ing: SlotIngest,
    pub stream: StreamShared,
    pub shared: ClockShared,
    pub arrival: ArrivalClock,
    pub slot: SlotSnapshot,
    pub ren: SlotRenderer,
    pub dll: RenderDll,
    pub kernels: KernelSet,
    pub scratch: RenderScratch,
    pub fs_out: u32,
    pub b: usize,
    pub y: u64,
    /// Start of the next render block, ns (fractional).
    pub t_block: f64,
    buf: Vec<Frame>,
    // Sender.
    pub fs_in: u32,
    pub fc: u16,
    pub ppm: f64,
    pub seq: u32,
    pub fi: u32,
    pub content: u64,
    pub t_send: f64,
    pub sending: bool,
    pub flags_next: u8,
    pub stop_after_flags: bool,
    pub signal: Box<dyn FnMut(u64) -> Frame>,
    // Network.
    queue: VecDeque<(u64, Dg)>,
    pub hold_until: Option<u64>,
    pub lose_next: u32,
    /// Lose every `n`-th datagram (deterministic loss pattern), with
    /// offset.
    pub lose_every: Option<(u64, u64)>,
    pub sent: u64,
    /// Burst word forced after every delivery pass (observed, period ns).
    pub burst_override: Option<(u32, u32)>,
    // Records.
    pub segs: Vec<Seg>,
    pub timeline: u32,
    pub out: Vec<Frame>,
    pub levels: Vec<u32>,
    pub blocks: Vec<BlockRec>,
    reopened: bool,
    zero_below: u64,
    /// The live `state_gen` generation the renderer's filter sees;
    /// `slot.generation` when `None`.
    pub live_override: Option<u32>,
}

impl Rig {
    pub fn new(cfg: Config) -> Self {
        let (fp, fc) = frame_ring(SLOT_RING_FRAMES);
        let (ep, ec) = event_queue(SLOT_EVENT_CAPACITY);
        let mut arrival = ArrivalClock::new();
        arrival.set_capture_block_frames(u32::from(cfg.fc));
        let kernels = match &cfg.kernel_rates {
            Some(r) => KernelSet::with_rates(cfg.fs_out, r),
            None => KernelSet::new(cfg.fs_out),
        };
        Self {
            ing: SlotIngest::new(fp, ep),
            stream: StreamShared::new(),
            shared: ClockShared::new(),
            arrival,
            slot: SlotSnapshot {
                state: SlotState::Active,
                generation: 1,
                session_id: SESSION,
                peer_ip: PEER,
                fs_in: cfg.fs_in,
                channels: 2,
                epoch: 0,
            },
            ren: {
                // Bound to generation 1, as the mixer does on the gate's
                // Bind(1).
                let mut ren =
                    SlotRenderer::new(fc, ec, cfg.fs_out, cfg.max_block, cfg.target_latency_ms);
                ren.bind(1);
                ren
            },
            dll: RenderDll::new(cfg.fs_out),
            kernels,
            scratch: RenderScratch::new(cfg.max_block),
            fs_out: cfg.fs_out,
            b: cfg.b,
            y: 0,
            t_block: 0.0,
            buf: vec![[0.0; 2]; cfg.max_block.max(cfg.b)],
            fs_in: cfg.fs_in,
            fc: cfg.fc,
            ppm: 0.0,
            seq: 0,
            fi: 0,
            content: 0,
            t_send: 0.0,
            sending: true,
            flags_next: 0,
            stop_after_flags: false,
            signal: Box::new(phasor),
            queue: VecDeque::new(),
            hold_until: None,
            lose_next: 0,
            lose_every: None,
            sent: 0,
            burst_override: None,
            segs: Vec::new(),
            timeline: 0,
            out: Vec::new(),
            levels: Vec::new(),
            blocks: Vec::new(),
            reopened: false,
            zero_below: 0,
            live_override: None,
        }
    }

    pub fn now(&self) -> u64 {
        self.t_block as u64
    }

    /// Builds the datagrams sent up to `t`.
    pub fn send_until(&mut self, t: u64) {
        while self.sending && self.t_send <= t as f64 {
            let fc = self.fc;
            let flags = std::mem::take(&mut self.flags_next);
            let header = Header {
                flags,
                client_id: 0,
                channels: 2,
                session_id: SESSION,
                seq: self.seq,
                frame_index: self.fi,
                frame_count: fc,
                stream_epoch: self.slot.epoch,
            };
            let mut samples = Vec::with_capacity(usize::from(fc) * 2);
            for i in 0..u64::from(fc) {
                let f = (self.signal)(self.content + i);
                samples.extend_from_slice(&f);
            }
            let mut buf = vec![0u8; 1500];
            let n = encode(&header, &samples, &mut buf).expect("encode");
            let (h, p) = decode(&buf[..n]).expect("decode");
            let send_ns = self.t_send as u64;
            let mut arrive = send_ns;
            if let Some(hu) = self.hold_until {
                if send_ns < hu {
                    arrive = hu;
                } else {
                    self.hold_until = None;
                }
            }
            let lost = if self.lose_next > 0 {
                self.lose_next -= 1;
                true
            } else if let Some((n, off)) = self.lose_every {
                self.sent % n == off
            } else {
                false
            };
            if !lost {
                self.queue.push_back((
                    arrive,
                    Dg {
                        header: h,
                        payload: p.to_vec(),
                        content: self.content,
                        frames: u64::from(fc),
                    },
                ));
            }
            self.sent += 1;
            self.seq = self.seq.wrapping_add(1);
            self.fi = self.fi.wrapping_add(u32::from(fc));
            self.content += u64::from(fc);
            let rate = f64::from(self.fs_in) * (1.0 + self.ppm * 1e-6);
            self.t_send += f64::from(fc) / rate * 1e9;
            if flags != 0 && self.stop_after_flags {
                self.sending = false;
                self.stop_after_flags = false;
            }
        }
    }

    /// Delivers the datagrams that arrived by `t`, in order.
    pub fn deliver_until(&mut self, t: u64) {
        while let Some((arrive, _)) = self.queue.front() {
            if *arrive > t {
                break;
            }
            let (arrive, d) = self.queue.pop_front().unwrap();
            self.deliver(&d, arrive);
        }
        self.ing.poll(&self.stream, &self.slot, t);
    }

    fn deliver(&mut self, d: &Dg, now: u64) {
        let w0 = self.ing.write_index();
        let Self {
            ing,
            stream,
            shared,
            arrival,
            slot,
            ..
        } = self;
        let mut probe = Probe {
            inner: arrival.hook(shared),
            start: false,
        };
        let o = ing.on_datagram(stream, slot, PEER, &d.header, &d.payload, now, &mut probe);
        if probe.start {
            self.timeline += 1;
        }
        if let IngestOutcome::Written(_) = o {
            let w1 = self.ing.write_index();
            let zeros = w1 - w0 - d.frames;
            if zeros > 0 {
                self.segs.push(Seg {
                    start: w0,
                    len: zeros,
                    content: None,
                    timeline: self.timeline,
                });
            }
            self.segs.push(Seg {
                start: w1 - d.frames,
                len: d.frames,
                content: Some(d.content),
                timeline: self.timeline,
            });
        }
        self.ing.poll(&self.stream, &self.slot, now);
    }

    /// Delivers a raw datagram right now (outside the sender model).
    pub fn deliver_now(&mut self, header: Header, samples: &[f32]) {
        let mut buf = vec![0u8; 1500];
        let n = encode(&header, samples, &mut buf).expect("encode");
        let (h, p) = decode(&buf[..n]).expect("decode");
        let d = Dg {
            header: h,
            payload: p.to_vec(),
            content: u64::MAX / 2,
            frames: u64::from(header.frame_count),
        };
        let now = self.now();
        self.deliver(&d, now);
    }

    /// One render block at the current block time.
    pub fn step(&mut self) -> BlockReport {
        let t = self.now();
        self.send_until(t);
        self.deliver_until(t);
        if let Some((o, p)) = self.burst_override {
            self.shared.publish_burst(o, p);
        }
        self.render_block(t)
    }

    /// Renders one block at `t` without moving the sender or network.
    pub fn render_block(&mut self, t: u64) -> BlockReport {
        let b = self.b;
        let gen_start = self.ren.plc().generation();
        let fs_in_start = self.ren.plc().fs_in();
        self.dll.on_block(t, self.y);
        let ctx = BlockCtx {
            t_ns: t,
            y: self.y,
            render: &self.dll,
            kernels: &self.kernels,
        };
        let ren = &mut self.ren;
        let stream = &self.stream;
        let shared = &self.shared;
        let scratch = &mut self.scratch;
        let out = &mut self.buf[..b];
        let live = self.live_override.unwrap_or(self.slot.generation);
        let rep = assert_no_alloc(|| ren.render(&ctx, stream, shared, &move || live, scratch, out));
        if let Some(z) = rep.asrc_reset {
            self.zero_below = z;
        }
        let start = self.out.len();
        self.out.extend_from_slice(&self.buf[..b]);
        self.levels.extend_from_slice(&self.scratch.levels()[..b]);
        self.blocks.push(BlockRec {
            t_ns: t,
            y: self.y,
            b,
            start,
            rep,
            delta: self.ren.clock().delta(),
            e_f: self.ren.clock().pi().filtered_error(),
            mode: self.ren.clock().mode(),
            gen_start,
            fs_in_start,
            tel: self.ren.telemetry(),
            read_index: self.ren.read_index(),
            next_input: self.ren.asrc().next_input(),
            fs_out: self.fs_out,
            reopened: std::mem::take(&mut self.reopened),
            zero_below: self.zero_below,
        });
        self.y += b as u64;
        self.t_block += b as f64 / f64::from(self.fs_out) * 1e9;
        rep
    }

    pub fn run_blocks(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    pub fn run_ms(&mut self, ms: u64) {
        let end = self.t_block + ms as f64 * 1e6;
        while self.t_block < end - 1.0 {
            self.step();
        }
    }

    /// Runs until `pred` holds for the last block (at most `max` blocks).
    pub fn run_until(
        &mut self,
        max: usize,
        mut pred: impl FnMut(&BlockReport, &Rig) -> bool,
    ) -> bool {
        for _ in 0..max {
            let rep = self.step();
            if pred(&rep, self) {
                return true;
            }
        }
        false
    }

    /// Holds every datagram sent in the next `ms` until the end of it (a
    /// late burst).
    pub fn stall_ms(&mut self, ms: u64) {
        self.hold_until = Some(self.now() + ms * MS);
    }

    /// No device for `ms`: datagrams keep arriving, nothing renders.
    pub fn idle_ms(&mut self, ms: u64) {
        self.t_block += ms as f64 * 1e6;
        let t = self.now();
        self.send_until(t);
        self.deliver_until(t);
    }

    /// The output device is reopened at `fs_out` with block `b`.
    pub fn reopen(&mut self, fs_out: u32, b: usize) {
        self.dll.on_device_open(fs_out);
        self.kernels = KernelSet::new(fs_out);
        let ren = &mut self.ren;
        assert_no_alloc(|| ren.on_device_open(fs_out));
        self.fs_out = fs_out;
        self.b = b;
        if self.buf.len() < b {
            self.buf.resize(b, [0.0; 2]);
        }
        self.reopened = true;
    }

    /// A new session in the slot through the path the mixer takes with a
    /// device open: the slot goes Releasing (ingest drops every datagram),
    /// the renderer fades out from its current level and parks (the
    /// mixer's ack), then generation + 1 goes Active and the renderer is
    /// bound to it (the gate's `Bind`). Fresh sender state.
    pub fn new_session(&mut self) {
        self.slot.state = SlotState::Releasing;
        self.ren.release();
        let mut n = 0;
        while !self.ren.is_parked() {
            self.step();
            n += 1;
            assert!(n < 1000, "the release never parked");
        }
        self.slot.state = SlotState::Active;
        self.slot.generation += 1;
        self.ren.bind(self.slot.generation);
        self.slot.epoch = 0;
        self.seq = 0;
        self.fi = 0;
        self.sending = true;
    }

    /// The next generation goes Active with no release seen by the
    /// renderer (the valve path, or a race): the sender starts a fresh
    /// session. `bind` says whether the renderer is bound to it now (the
    /// gate's `Bind`) or left to meet its `Reset` unbound.
    pub fn next_generation(&mut self, bind: bool) {
        self.slot.state = SlotState::Active;
        self.slot.generation += 1;
        if bind {
            self.ren.bind(self.slot.generation);
        }
        self.slot.epoch = 0;
        self.seq = 0;
        self.fi = 0;
        self.sending = true;
    }

    /// Format change within the generation (§4.B.5): `END_OF_STREAM` on
    /// the next datagram, then the new format and epoch.
    pub fn format_change(&mut self, fs_in: u32) {
        self.flags_next = FLAG_END_OF_STREAM;
        let t = self.t_send as u64;
        self.send_until(t);
        self.slot.fs_in = fs_in;
        self.slot.epoch = self.slot.epoch.wrapping_add(1);
        self.fs_in = fs_in;
        self.fi = 0;
        self.arrival.set_capture_block_frames(u32::from(self.fc));
    }

    pub fn reset_stream_next(&mut self) {
        self.flags_next = FLAG_RESET_STREAM;
    }

    pub fn eos_next(&mut self, stop: bool) {
        self.flags_next = FLAG_END_OF_STREAM;
        self.stop_after_flags = stop;
    }

    // ------------------------------------------------------------ checks

    pub fn seg_at(&self, idx: u64) -> Option<Seg> {
        let i = self.segs.partition_point(|s| s.start + s.len <= idx);
        self.segs.get(i).copied().filter(|s| s.start <= idx)
    }

    /// Content offset `content − index` if every frame in `[lo, hi]` is
    /// content of one timeline with one offset.
    pub fn clean_offset(&self, lo: u64, hi: u64) -> Option<i64> {
        let mut off: Option<(i64, u32)> = None;
        let mut idx = lo;
        while idx <= hi {
            let s = self.seg_at(idx)?;
            let c = s.content? as i64 - s.start as i64;
            match off {
                None => off = Some((c, s.timeline)),
                Some((o, tl)) if o == c && tl == s.timeline => {}
                Some(_) => return None,
            }
            idx = s.start + s.len;
        }
        off.map(|(o, _)| o)
    }

    /// Whether any frame in `[lo, hi]` is gap zero fill.
    pub fn window_has_gap(&self, lo: u64, hi: u64) -> bool {
        let mut idx = lo;
        while idx <= hi {
            let Some(s) = self.seg_at(idx) else {
                return false;
            };
            if s.content.is_none() {
                return true;
            }
            idx = s.start + s.len;
        }
        false
    }

    /// Canonical position of output frame `k` of block `blk`.
    pub fn pos(&self, blk: &BlockRec, k: usize) -> f64 {
        blk.rep.r as f64 + blk.rep.phi + blk.rep.rho * k as f64
    }

    /// `floor(P_k)` computed as the ASRC does: `R + floor(φ + ρ·k)`.
    pub fn pos_floor(&self, blk: &BlockRec, k: usize) -> u64 {
        blk.rep.r + (blk.rep.phi + blk.rep.rho * k as f64).floor() as u64
    }

    /// Window `[floor(P) − H + 1, floor(P) + H]` of output frame `k`.
    pub fn window(&self, blk: &BlockRec, k: usize) -> (u64, u64) {
        let fl = (blk.rep.phi + blk.rep.rho * k as f64).floor() as u64 + blk.rep.r;
        let h = u64::from(blk.rep.h);
        (fl.saturating_add(1).saturating_sub(h), fl + h)
    }

    /// Checks every rendered frame whose window is clean content: the
    /// decoded phasor position equals the content at the canonical
    /// position (within `tol` frames) and the magnitude equals the applied
    /// gain. Returns the number of frames checked.
    pub fn check_phasor(&self, from_block: usize, tol: f64) -> usize {
        let mut checked = 0;
        for blk in &self.blocks[from_block..] {
            let f = blk.rep.fade_len as f64;
            for k in 0..blk.b {
                let o = self.out[blk.start + k];
                let lvl = self.levels[blk.start + k];
                let g = lvl as f64 / f;
                let mag = (f64::from(o[0]).powi(2) + f64::from(o[1]).powi(2)).sqrt();
                if k >= blk.rep.render_frames as usize || blk.rep.fault {
                    assert_eq!(mag, 0.0, "silent frame {k} at y {}", blk.y);
                    continue;
                }
                let (lo, hi) = self.window(blk, k);
                let zf = blk.rep.zero_from.unwrap_or(u64::MAX);
                if hi >= zf || lo < blk.zero_below {
                    continue;
                }
                let Some(off) = self.clean_offset(lo, hi) else {
                    continue;
                };
                assert!(
                    (mag - g).abs() < 2e-4,
                    "magnitude {mag} vs gain {g} at y {} k {k}",
                    blk.y
                );
                if lvl < 4 {
                    continue;
                }
                let p = self.pos(blk, k);
                let want = (p + off as f64).rem_euclid(PD as f64);
                let got = decode_phasor(o);
                let d = mod_diff(got, want);
                assert!(
                    d.abs() < tol,
                    "position: got {got} want {want} (d {d}) at y {} k {k}",
                    blk.y
                );
                checked += 1;
            }
        }
        checked
    }

    /// TH-14 on the applied levels: consecutive gains differ by at most
    /// `1/F` across the whole run (a reopen starts silent).
    pub fn check_levels(&self) {
        let mut prev: Option<f64> = None;
        for blk in &self.blocks {
            let f = f64::from(blk.rep.fade_len);
            if blk.reopened {
                // The new device starts silent: the first frame is at most
                // one step above 0.
                assert!(self.levels[blk.start] <= 1, "reopen at y {}", blk.y);
            }
            for k in 0..blk.b {
                let g = f64::from(self.levels[blk.start + k]) / f;
                if let Some(p) = prev
                    && !blk.reopened
                {
                    assert!(
                        (g - p).abs() <= 1.0 / f + 1e-12,
                        "TH-14 level step {p} -> {g} at y {} k {k}",
                        blk.y
                    );
                }
                prev = Some(g);
            }
        }
    }

    /// Asserts that the ring read index equals the ASRC's next input after
    /// every block that ended in Streaming.
    pub fn check_ring_probe(&self) {
        for blk in &self.blocks {
            if blk.rep.after == lanmixer_dsp::plc::StreamState::Streaming && !blk.rep.fault {
                assert_eq!(
                    blk.read_index, blk.next_input,
                    "ring vs ASRC at y {}",
                    blk.y
                );
            }
        }
    }

    pub fn faults(&self) -> u64 {
        self.ren.telemetry().render_faults
    }

    pub fn h(&self) -> u32 {
        lookahead_frames(self.fs_in, self.fs_out)
    }

    /// Output frames of block `i`.
    pub fn block_out(&self, i: usize) -> &[Frame] {
        let b = &self.blocks[i];
        &self.out[b.start..b.start + b.b]
    }

    pub fn block_levels(&self, i: usize) -> &[u32] {
        let b = &self.blocks[i];
        &self.levels[b.start..b.start + b.b]
    }
}
