//! End-to-end rig for the [`Mixer`] (c2fa21), built on the 6e253b render
//! rig's approach: a [`SlotTable`] split three ways, the control bundle
//! driven by the test, one `SlotIngest` + `ArrivalClock` per slot fed with
//! encoded datagrams from a per-slot sender, and the mixer on the render
//! bundle. Single-threaded, virtual ns clock, deterministic. Every
//! `process`, `service`, `on_device_open` and `on_device_lost` call runs
//! inside `assert_no_alloc`.

#![allow(dead_code)]

use std::net::Ipv4Addr;
use std::sync::Arc;

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::clock::ArrivalClock;
use lanmixer_dsp::ingest::{IngestOutcome, SlotIngest};
use lanmixer_dsp::mixer::{Mixer, MixerConfig};
use lanmixer_dsp::render::{BlockReport, KernelSet};
use lanmixer_dsp::ringbuf::Frame;
use lanmixer_dsp::slot::{ControlSlots, GateAction, SlotShared, SlotTable};
use lanmixer_protocol::packet::{Header, decode, encode};
use lanmixer_testkit::no_alloc::assert_no_alloc;

pub const MS: f64 = 1e6;

pub type Signal = Box<dyn Fn(u64) -> Frame>;

/// `amp · sin(2π·freq·c/fs)` on both channels (`L = R`).
pub fn tone(freq: f64, amp: f32, fs: u32) -> Signal {
    Box::new(move |c| {
        let x = (std::f64::consts::TAU * freq * c as f64 / f64::from(fs)).sin() as f32 * amp;
        [x, x]
    })
}

/// The leak marker of a previous session: a 1 kHz tone, `L = R`.
pub fn marker() -> Signal {
    tone(1000.0, 0.5, 48_000)
}

/// The next session's signal: antiphase DC, `L = a`, `R = −a`. Every
/// stage after ingest treats both channels alike (same ASRC taps, same
/// gains, a stereo-linked limiter with a symmetric clamp) and IEEE
/// rounding is sign-symmetric, so its output has `L + R == 0` exactly.
/// Any leaked marker sample (`L = R ≠ 0`) breaks that.
pub fn antiphase(a: f32) -> Signal {
    Box::new(move |_| [a, -a])
}

pub struct Sender {
    pub session: u32,
    pub peer: Ipv4Addr,
    pub fs_in: u32,
    pub fc: u16,
    pub seq: u32,
    pub fi: u32,
    pub content: u64,
    pub t_send: f64,
    pub sending: bool,
    pub flags_next: u8,
    /// Lose this many next datagrams (sent, never delivered).
    pub lose_next: u32,
    /// Stop sending after the datagram that carries `flags_next`.
    pub stop_after_flags: bool,
    pub epoch: u8,
    pub signal: Signal,
    /// Ring index of the first frame of the first accepted datagram (the
    /// session's first `Reset.at`).
    pub first_at: Option<u64>,
    pub accepted: u64,
}

pub struct NetSide {
    pub ing: SlotIngest,
    pub arrival: ArrivalClock,
    pub shared: Arc<SlotShared>,
    pub sender: Option<Sender>,
}

/// One device callback as rendered.
#[derive(Debug, Clone)]
pub struct Cb {
    pub t_ns: u64,
    /// First frame in `World::frames`.
    pub start: usize,
    pub n: usize,
    pub actions: Vec<Option<GateAction>>,
    pub reps: Vec<Option<BlockReport>>,
    /// `render_ack` of every slot after the callback.
    pub acks: Vec<u32>,
}

pub struct World {
    pub control: ControlSlots,
    pub net: Vec<NetSide>,
    pub mixer: Mixer,
    pub t_ns: f64,
    pub b: usize,
    pub ch: usize,
    /// `(L, R)` of every output frame (channels 0 and 1; for one channel
    /// both are the mono sample).
    pub frames: Vec<Frame>,
    /// The raw interleaved buffer of the last callback.
    pub raw: Vec<f32>,
    pub cbs: Vec<Cb>,
    pub next_session: u32,
}

impl World {
    /// `slots` slots, a device open at `fs_out` with `ch` channels and
    /// callbacks of `b` frames.
    pub fn new(slots: usize, fs_out: u32, ch: usize, b: usize) -> Self {
        Self::with_config(
            slots,
            MixerConfig {
                fs_out,
                ..MixerConfig::default()
            },
            ch,
            b,
        )
    }

    pub fn with_config(slots: usize, cfg: MixerConfig, ch: usize, b: usize) -> Self {
        let (mut control, net, render) = SlotTable::new(slots).unwrap().split();
        let (mut mixer, readers) = Mixer::new(render, cfg);
        assert_eq!(readers.len(), slots);
        for (i, r) in readers.into_iter().enumerate() {
            control.set_meter_reader(i, r).unwrap();
        }
        let net = net
            .into_parts()
            .0
            .into_vec()
            .into_iter()
            .map(|s| {
                let (fp, ep, shared, _tel) = s.into_parts();
                NetSide {
                    ing: SlotIngest::new(fp, ep),
                    arrival: ArrivalClock::new(),
                    shared,
                    sender: None,
                }
            })
            .collect();
        assert!(!control.device_open());
        let ks = KernelSet::new(cfg.fs_out);
        let old = assert_no_alloc(|| mixer.on_device_open(cfg.fs_out, ch, ks));
        assert!(old.is_none());
        Self {
            control,
            net,
            mixer,
            t_ns: 0.0,
            b,
            ch,
            frames: Vec::new(),
            raw: Vec::new(),
            cbs: Vec::new(),
            next_session: 0x5EED_0001,
        }
    }

    pub fn now(&self) -> u64 {
        self.t_ns as u64
    }

    pub fn now_ms(&self) -> u32 {
        (self.t_ns / MS) as u32
    }

    /// Admits a session sending `signal` at `fs_in` (stereo, 48-frame
    /// datagrams, starting now). Returns `(slot, generation)`.
    pub fn admit(&mut self, signal: Signal) -> (usize, u32) {
        self.admit_with(signal, StripParams::default())
    }

    pub fn admit_with(&mut self, signal: Signal, strip: StripParams) -> (usize, u32) {
        let session = self.next_session;
        self.next_session += 1;
        let peer = Ipv4Addr::from(0x0A00_0000 | (session & 0xFFFF));
        let a = self.control.admit(session, peer, 48_000, 2, strip).unwrap();
        let t = self.t_ns;
        let side = &mut self.net[a.index];
        side.arrival = ArrivalClock::new();
        side.arrival.set_capture_block_frames(48);
        side.sender = Some(Sender {
            session,
            peer,
            fs_in: 48_000,
            fc: 48,
            seq: 0,
            fi: 0,
            content: 0,
            t_send: t,
            sending: true,
            flags_next: 0,
            stop_after_flags: false,
            lose_next: 0,
            epoch: 0,
            signal,
            first_at: None,
            accepted: 0,
        });
        (a.index, a.generation)
    }

    /// Control release of slot `i` now.
    pub fn release(&mut self, i: usize) {
        let g = self.control.status(i).unwrap().generation;
        let now = self.now_ms();
        self.control.release(i, g, now).unwrap();
    }

    pub fn sender(&mut self, i: usize) -> &mut Sender {
        self.net[i].sender.as_mut().unwrap()
    }

    /// Sends and delivers every datagram due by `t` (no network delay),
    /// then runs the ingest stall poll and the control release poll.
    pub fn pump(&mut self, t: u64) {
        for side in &mut self.net {
            let Some(s) = side.sender.as_mut() else {
                continue;
            };
            while s.sending && s.t_send <= t as f64 {
                let flags = std::mem::take(&mut s.flags_next);
                let header = Header {
                    flags,
                    client_id: 0,
                    channels: 2,
                    session_id: s.session,
                    seq: s.seq,
                    frame_index: s.fi,
                    frame_count: s.fc,
                    stream_epoch: s.epoch,
                };
                let mut samples = Vec::with_capacity(usize::from(s.fc) * 2);
                for k in 0..u64::from(s.fc) {
                    samples.extend_from_slice(&(s.signal)(s.content + k));
                }
                let mut buf = vec![0u8; 1500];
                let n = encode(&header, &samples, &mut buf).expect("encode");
                let (h, p) = decode(&buf[..n]).expect("decode");
                let now = s.t_send as u64;
                let lost = s.lose_next > 0;
                s.lose_next = s.lose_next.saturating_sub(1);
                if !lost {
                    let snap = side.shared.snapshot();
                    let w0 = side.ing.write_index();
                    let mut hook = side.arrival.hook(side.shared.clock());
                    let o = side.ing.on_datagram(
                        side.shared.stream(),
                        &snap,
                        s.peer,
                        &h,
                        p,
                        now,
                        &mut hook,
                    );
                    if let IngestOutcome::Written(_) = o {
                        s.accepted += 1;
                        s.first_at.get_or_insert(w0);
                    }
                    let snap = side.shared.snapshot();
                    side.ing.poll(side.shared.stream(), &snap, now);
                }
                s.seq = s.seq.wrapping_add(1);
                s.fi = s.fi.wrapping_add(u32::from(s.fc));
                s.content += u64::from(s.fc);
                s.t_send += f64::from(s.fc) / f64::from(s.fs_in) * 1e9;
                if flags != 0 && s.stop_after_flags {
                    s.sending = false;
                }
            }
            let snap = side.shared.snapshot();
            side.ing.poll(side.shared.stream(), &snap, t);
        }
        let now = (t as f64 / MS) as u32;
        self.control.poll_releases(now);
    }

    /// One device callback of `b` frames.
    pub fn callback(&mut self) -> &[f32] {
        let b = self.b;
        self.callback_n(b)
    }

    /// One device callback of `n` frames.
    pub fn callback_n(&mut self, n: usize) -> &[f32] {
        let t = self.now();
        self.pump(t);
        let mut raw = vec![f32::NAN; n * self.ch];
        let mixer = &mut self.mixer;
        assert_no_alloc(|| mixer.process(t, &mut raw));
        self.record(t, n, &raw);
        self.raw = raw;
        self.t_ns += n as f64 / f64::from(self.mixer.fs_out()) * 1e9;
        let t = self.now();
        self.pump(t);
        &self.raw
    }

    fn record(&mut self, t: u64, n: usize, raw: &[f32]) {
        assert!(raw.iter().all(|x| x.is_finite()), "every sample written");
        let start = self.frames.len();
        for f in raw.chunks_exact(self.ch) {
            match f {
                [m] => self.frames.push([*m, *m]),
                [l, r, ..] => self.frames.push([*l, *r]),
                [] => {}
            }
        }
        let slots = self.mixer.len();
        self.cbs.push(Cb {
            t_ns: t,
            start,
            n,
            actions: (0..slots).map(|i| self.mixer.last_action(i)).collect(),
            reps: (0..slots).map(|i| self.mixer.last_report(i)).collect(),
            acks: self
                .net
                .iter()
                .map(|s| s.shared.load_render_ack())
                .collect(),
        });
    }

    pub fn run_ms(&mut self, ms: f64) {
        let end = self.t_ns + ms * MS;
        while self.t_ns < end - 1.0 {
            self.callback();
        }
    }

    /// No device for `ms`: datagrams keep arriving, nothing renders, no
    /// service pass.
    pub fn idle_ms(&mut self, ms: f64) {
        self.t_ns += ms * MS;
        let t = self.now();
        self.pump(t);
    }

    /// One service pass 10 ms after the previous one.
    pub fn service(&mut self) {
        self.t_ns += 10.0 * MS;
        let t = self.now();
        self.pump(t);
        let mixer = &mut self.mixer;
        assert_no_alloc(|| mixer.service());
        let now = self.now_ms();
        self.control.poll_releases(now);
    }

    pub fn device_lost(&mut self) {
        let mixer = &mut self.mixer;
        assert_no_alloc(|| mixer.on_device_lost());
    }

    /// Reopens the device; returns the previous kernel set.
    pub fn reopen(&mut self, fs_out: u32, ch: usize, b: usize) -> Option<KernelSet> {
        let ks = KernelSet::new(fs_out);
        let mixer = &mut self.mixer;
        let old = assert_no_alloc(|| mixer.on_device_open(fs_out, ch, ks));
        self.ch = ch;
        self.b = b;
        old
    }

    /// Frames from callback `from` on.
    pub fn frames_from(&self, cb: usize) -> &[Frame] {
        &self.frames[self.cbs[cb].start..]
    }

    /// Index of the first callback at or after `from` whose report for
    /// slot `i` satisfies `pred`.
    pub fn find_cb(
        &self,
        from: usize,
        i: usize,
        pred: impl Fn(&BlockReport) -> bool,
    ) -> Option<usize> {
        (from..self.cbs.len()).find(|&c| self.cbs[c].reps[i].as_ref().is_some_and(&pred))
    }

    pub fn render_faults(&mut self, i: usize) -> u64 {
        self.mixer.renderer(i).unwrap().telemetry().render_faults
    }
}
