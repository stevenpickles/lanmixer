//! Clock recovery wired to real ingest (a24577): publication order and the
//! no-allocation rule on the per-datagram and per-block paths.

use std::net::Ipv4Addr;

use lanmixer_dsp::clock::{
    ArrivalClock, ArrivalHook, ClockShared, DllSnapshot, PostBlockInput, PreBlockInput, RenderDll,
    SlotClock, TimelineAction,
};
use lanmixer_dsp::ingest::{
    Arrival, ArrivalPre, ArrivalSink, IngestEvent, IngestOutcome, SlotIngest, SlotSnapshot,
    SlotState, StreamShared,
};
use lanmixer_dsp::plc::{BlockInput, PlcCore, prime_skip};
use lanmixer_dsp::ringbuf::{
    EventConsumer, FrameConsumer, SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue, frame_ring,
};
use lanmixer_protocol::packet::{FLAG_END_OF_STREAM, FLAG_RESET_STREAM, Header, decode, encode};
use lanmixer_testkit::no_alloc::assert_no_alloc;

const PEER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 2);
const SESSION: u32 = 0x5EED_0001;
const MS: u64 = 1_000_000;

struct Dg {
    header: Header,
    payload: Vec<u8>,
}

fn dg(seq: u32, fi: u32, fc: u16, flags: u8) -> Dg {
    let header = Header {
        flags,
        client_id: 0,
        channels: 2,
        session_id: SESSION,
        seq,
        frame_index: fi,
        frame_count: fc,
        stream_epoch: 0,
    };
    let samples = vec![0.25f32; usize::from(fc) * 2];
    let mut buf = vec![0u8; 1500];
    let n = encode(&header, &samples, &mut buf).expect("encode");
    let (h, p) = decode(&buf[..n]).expect("decode");
    Dg {
        header: h,
        payload: p.to_vec(),
    }
}

/// What the render side could observe while the hook ran.
#[derive(Debug, Default, Clone, Copy)]
struct Log {
    /// After the clock's `pre`: queued events and the published DLL.
    pre_events: usize,
    pre_dll: Option<DllSnapshot>,
    /// After the clock's `post`: the published `W` and burst word.
    post_w: u64,
    post_burst: (u32, u32),
}

struct Probe<'a> {
    inner: ArrivalHook<'a>,
    ec: &'a EventConsumer<IngestEvent>,
    stream: &'a StreamShared,
    clock: &'a ClockShared,
    log: &'a mut Log,
}

impl ArrivalSink for Probe<'_> {
    fn pre(&mut self, pre: &ArrivalPre) {
        self.inner.pre(pre);
        self.log.pre_events = self.ec.len();
        self.log.pre_dll = self.clock.read_dll();
    }

    fn post(&mut self, arrival: &Arrival) {
        self.inner.post(arrival);
        self.log.post_w = self.stream.load_write_index();
        self.log.post_burst = self.clock.load_burst();
    }
}

struct Rig {
    ing: SlotIngest,
    fc: FrameConsumer,
    ec: EventConsumer<IngestEvent>,
    stream: StreamShared,
    clock: ClockShared,
    arrival: ArrivalClock,
    slot: SlotSnapshot,
}

impl Rig {
    fn new() -> Self {
        let (fp, fc) = frame_ring(SLOT_RING_FRAMES);
        let (ep, ec) = event_queue(SLOT_EVENT_CAPACITY);
        let mut arrival = ArrivalClock::new();
        arrival.set_capture_block_frames(48);
        Self {
            ing: SlotIngest::new(fp, ep),
            fc,
            ec,
            stream: StreamShared::new(),
            clock: ClockShared::new(),
            arrival,
            slot: SlotSnapshot {
                state: SlotState::Active,
                generation: 1,
                session_id: SESSION,
                peer_ip: PEER,
                fs_in: 48_000,
                channels: 2,
                epoch: 0,
            },
        }
    }

    fn feed(&mut self, d: &Dg, now: u64) -> (IngestOutcome, Log) {
        let mut log = Log::default();
        let Self {
            ing,
            ec,
            stream,
            clock,
            arrival,
            slot,
            ..
        } = self;
        let mut probe = Probe {
            inner: arrival.hook(clock),
            ec,
            stream,
            clock,
            log: &mut log,
        };
        let o = ing.on_datagram(stream, slot, PEER, &d.header, &d.payload, now, &mut probe);
        (o, log)
    }

    /// `n` contiguous 48-frame datagrams, 1 ms apart from `t0`.
    fn run(&mut self, seq0: u32, fi0: u32, n: u32, t0: u64) {
        for k in 0..n {
            let (o, _) = self.feed(&dg(seq0 + k, fi0 + 48 * k, 48, 0), t0 + u64::from(k) * MS);
            assert!(matches!(o, IngestOutcome::Written(_)));
        }
        self.fc.skip(usize::MAX);
        while self.ec.pop().is_some() {}
    }
}

#[test]
fn dll_is_published_before_the_reset_is_pushed() {
    let mut r = Rig::new();
    r.run(0, 0, 200, 0);
    assert!(r.clock.read_dll().unwrap().has_point);

    // RESET_STREAM: re-phase, has_point = false published before the push.
    let (_, log) = r.feed(&dg(200, 0, 48, FLAG_RESET_STREAM), 200 * MS);
    assert_eq!(
        r.arrival.last_timeline_action(),
        Some(TimelineAction::Rephase)
    );
    assert_eq!(log.pre_events, 0, "Reset not yet visible");
    assert_eq!(log.pre_dll.map(|s| s.has_point), Some(false));
    // A render thread that pops the Reset sees the cleared DLL.
    assert!(matches!(r.ec.pop(), Some(IngestEvent::Reset { .. })));
    assert!(!r.clock.read_dll().unwrap().has_point);
}

#[test]
fn shifted_phase_is_published_before_the_reset_is_pushed() {
    let mut r = Rig::new();
    r.run(0, 0, 200, 0);
    let before = r.clock.read_dll().unwrap();
    // A 60 ms network stall; the sender kept capturing.
    assert!(r.ing.poll(&r.stream, &r.slot, 259 * MS));
    let fi = 200 * 48 + 60 * 48;
    let (_, log) = r.feed(&dg(260, fi, 48, 0), 260 * MS);
    let Some(TimelineAction::Shift(fd)) = r.arrival.last_timeline_action() else {
        panic!(
            "expected a shift, got {:?}",
            r.arrival.last_timeline_action()
        );
    };
    assert_eq!(fd, 60 * 48);
    assert_eq!(log.pre_events, 0);
    let pre = log.pre_dll.unwrap();
    assert!(pre.has_point);
    assert_eq!(pre.p, before.p - f64::from(fd));
    assert!(matches!(r.ec.pop(), Some(IngestEvent::Reset { .. })));
}

#[test]
fn burst_word_is_stored_before_w() {
    let mut r = Rig::new();
    r.run(0, 0, 20, 0);
    let w0 = r.stream.load_write_index();
    let (o, log) = r.feed(&dg(20, 20 * 48, 48, 0), 21 * MS);
    let IngestOutcome::Written(a) = o else {
        panic!("{o:?}")
    };
    // During `post` the burst word was already the new one and W the old.
    assert_eq!(log.post_w, w0);
    assert_eq!(log.post_burst, r.clock.load_burst());
    assert_eq!(log.post_burst, (2_000_000, 1_000_000));
    assert_eq!(r.stream.load_write_index(), a.w_after);
    assert_eq!(a.w_after, w0 + 48);
}

#[test]
fn per_datagram_and_per_block_paths_do_not_allocate() {
    let mut r = Rig::new();
    // A stream with contiguous datagrams, a late episode (efd07a: three
    // consecutive long intervals, then the backlog in one go, so the burst
    // estimator carries lateness), a stall, an EOS and a resume with
    // RESET_STREAM; all built before the checked scope.
    let mut dgs = Vec::new();
    let mut fi = 0u32;
    let mut t = 0u64;
    let mut late = 0u64;
    for seq in 0..8000u32 {
        match seq {
            1000 => late += 14 * MS,
            1001 => late += 20 * MS,
            1002 => late += 13 * MS,
            _ => late = late.saturating_sub(MS),
        }
        let mut flags = 0;
        if seq == 3000 {
            t += 70 * MS; // stall
            fi += 70 * 48;
        }
        if seq == 5500 {
            flags = FLAG_END_OF_STREAM;
        }
        if seq == 5501 {
            t += 5000 * MS; // pause
            flags = FLAG_RESET_STREAM;
        }
        dgs.push((dg(seq, fi, 48, flags), t + late));
        fi += 48;
        t += MS;
    }
    let mut render = RenderDll::new(48_000);
    let mut slot = SlotClock::new(48_000, None);
    let mut plc = PlcCore::new(48_000);
    let (mut y, mut read, mut phi) = (0u64, 0u64, 0.0f64);
    let mut next_block = 0u64;
    let mut blocks = 0u32;
    let mut primed = 0u32;
    assert_no_alloc(|| {
        for (d, now) in &dgs {
            let (o, _) = r.feed(d, *now);
            assert!(o.arrival().is_some());
            // Render blocks of 480 frames every 10 ms of the same clock.
            while next_block <= *now {
                render.on_block(next_block, y);
                let w = r.stream.load_write_index();
                while let Some(ev) = r.ec.pop() {
                    let _ = plc.push_event(ev);
                }
                let pre = slot.pre_block(
                    &r.clock,
                    &render,
                    &PreBlockInput {
                        t_ns: next_block,
                        y,
                        state: plc.state(),
                        generation: plc.generation(),
                        fs_in: plc.fs_in(),
                        b: 480,
                        h: 32,
                        r: read,
                        phi,
                        w,
                    },
                );
                let plan = plc.block(&BlockInput {
                    w,
                    r: read,
                    phi,
                    rho: pre.rho,
                    b: 480,
                    target_frames: pre.target_frames,
                    h: 32,
                    clocks_ready: pre.clocks_ready,
                    rebuffer: pre.rebuffer,
                });
                if let Some(s) = plan.discard_to {
                    read = s.to;
                    phi = s.phi;
                }
                if plan.cause == Some(lanmixer_dsp::plc::Cause::Primed) {
                    primed += 1;
                    let avail = w.saturating_sub(read);
                    let skip = prime_skip(
                        pre.fill_frames.unwrap_or(0.0) - pre.target_frames as f64,
                        avail,
                        plc.w_low(480, 32),
                    );
                    let s = phi + skip;
                    read += s.floor() as u64;
                    phi = s - s.floor();
                }
                slot.post_block(&PostBlockInput {
                    after: plan.after,
                    cause: plan.cause,
                    rebuffered: plan.rebuffered,
                    r: read,
                    phi,
                    final_segment_pending: plc.final_segment_pending(),
                });
                let consumed = phi + plan.rho * f64::from(plan.render_frames);
                read += consumed.floor() as u64;
                phi = consumed - consumed.floor();
                if let Some(a) = plan.discard_after
                    && read < a
                {
                    read = a;
                    phi = 0.0;
                }
                y += 480;
                next_block += 10 * MS;
                blocks += 1;
            }
            // Keep the ring drained up to the read index.
            let avail = r.fc.available_frames() as u64;
            let ring_start = r.stream.load_write_index() - avail;
            if read > ring_start {
                r.fc.skip((read - ring_start) as usize);
            }
        }
    });
    assert!(blocks > 500);
    assert!(primed >= 2, "primed {primed} times");
    let rho = slot.rho();
    assert!(rho.is_finite() && (rho - 1.0).abs() < 0.01);
    // Sanity of the wiring (not a closed-loop validation, which is aa635f):
    // the loop locked, and the stall and the pause/RESET resume did not
    // re-acquire.
    assert!(slot.locked_once());
    assert_eq!(slot.reacquires(), 0);
    assert_eq!(slot.mode(), lanmixer_dsp::clock::Mode::Tracking);
}
