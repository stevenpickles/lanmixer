//! `SlotRenderer` continuity and threshold tests (6e253b): TH-11 to TH-14
//! on the output, the one-block `δ` lag, missing kernels, render faults,
//! pending-list overflow, and hand-fed ring cases that ingest cannot
//! produce on demand (an event drained with `W_snapshot < at`, an event
//! during a latched fade, a lying write index).

mod render_rig;

use lanmixer_dsp::clock::{ClockShared, DllSnapshot, RenderDll};
use lanmixer_dsp::ingest::{IngestEvent, StreamShared};
use lanmixer_dsp::plc::{Cause, StreamState};
use lanmixer_dsp::render::{BlockCtx, BlockReport, KernelSet, RenderScratch, SlotRenderer};
use lanmixer_dsp::ringbuf::{
    EventProducer, Frame, FrameProducer, SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue,
    frame_ring,
};
use lanmixer_testkit::no_alloc::assert_no_alloc;
use render_rig::*;

// ------------------------------------------------------------ TH-11/12

fn loss_free(fs_in: u32, b: usize, ppm: f64) {
    let mut rig = Rig::new(Config {
        fs_in,
        b,
        fc: if fs_in == 44_100 { 44 } else { 48 },
        ..Config::default()
    });
    rig.ppm = ppm;
    rig.run_ms(10_500);
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
    assert!(rig.check_phasor(0, 0.02) > 400_000);
    let first = rig
        .blocks
        .iter()
        .position(|b| b.rep.cause == Some(Cause::Primed))
        .unwrap();
    let mut streaming = 0;
    for blk in &rig.blocks {
        // Occupancy never reaches the ring capacity.
        assert!(blk.rep.w - blk.read_index < SLOT_RING_FRAMES as u64);
        if blk.rep.before == StreamState::Streaming {
            // TH-11: raw fill at the block start covers one block.
            let fill = blk.rep.w as f64 - (blk.rep.r as f64 + blk.rep.phi);
            assert!(
                fill >= blk.rep.rho * blk.b as f64,
                "TH-11 fill {fill} at y {}",
                blk.y
            );
            streaming += 1;
        }
    }
    assert_eq!(
        streaming,
        rig.blocks.len() - first - 1,
        "Streaming throughout"
    );
    // TH-12 (and no re-buffer or re-acquire), over the whole run.
    let t = rig.ren.telemetry();
    assert_eq!((t.underrun, t.rebuffers, t.reacquires), (0, 0, 0), "{t:?}");
    assert_eq!(rig.ing.counters().overrun, 0);
    assert!(rig.ren.clock().locked_once());
    assert!((t.delta_ppm - ppm).abs() < 20.0, "{t:?}");
}

#[test]
fn th11_th12_48_to_48_b480() {
    loss_free(48_000, 480, 30.0);
}

#[test]
fn th11_th12_48_to_48_b48() {
    loss_free(48_000, 48, -30.0);
}

#[test]
fn th11_th12_44k1_to_48_b480() {
    loss_free(44_100, 480, 30.0);
}

#[test]
fn th11_th12_44k1_to_48_b48() {
    loss_free(44_100, 48, -30.0);
}

// ------------------------------------------------------------ TH-13

#[test]
fn th13_non_finite_and_huge_payloads_with_loss_stay_bounded() {
    let mut rig = Rig::new(Config::default());
    rig.signal = Box::new(|c| match c % 997 {
        100 => [f32::NAN, f32::INFINITY],
        400 => [f32::NEG_INFINITY, f32::NAN],
        700 => [1e30, -1e30],
        _ => phasor(c),
    });
    rig.lose_every = Some((50, 7)); // 2 % loss
    rig.run_ms(3000);
    rig.check_levels();
    rig.check_ring_probe();
    assert_eq!(rig.faults(), 0);
    let mut peak = 0.0f32;
    for f in &rig.out {
        assert!(f[0].is_finite() && f[1].is_finite());
        peak = peak.max(f[0].abs()).max(f[1].abs());
    }
    assert!(peak <= 4.0, "peak {peak}");
    assert!(peak > 1.5, "the clamped spikes reach the output: {peak}");
    assert!(rig.ing.counters().lost > 50);
}

// ------------------------------------------------------------ TH-14 on DC

/// Window of output frame `k` holds zeroed input: history below the last
/// ASRC reset, input at or after `zero_from`, or gap fill.
fn straddles(rig: &Rig, blk: &BlockRec, k: usize) -> bool {
    let (lo, hi) = rig.window(blk, k);
    lo < blk.zero_below || blk.rep.zero_from.is_some_and(|z| hi >= z) || rig.window_has_gap(lo, hi)
}

/// Largest deviation of a kernel phase's DC gain from 1.
fn kernel_dc_dev() -> f64 {
    // Every conversion the DC runs use (48 kHz and 44.1 kHz out; 48, 44.1
    // and 96 kHz in).
    let mut dev = 0.0f64;
    for fs_out in [48_000, 44_100] {
        for fs_in in [48_000, 44_100, 96_000] {
            let k = lanmixer_dsp::asrc::AsrcKernel::new(fs_in, fs_out).unwrap();
            for q in 0..=256 {
                let s: f64 = k.row(q).unwrap().iter().map(|&c| f64::from(c)).sum();
                dev = dev.max((s - 1.0).abs());
            }
        }
    }
    dev
}

/// TH-14 on DC audio: returns (largest step excess in clean windows over
/// `1/F`, largest step-response overshoot where a window straddles zeroed
/// input).
fn th14_dc(rig: &Rig) -> (f64, f64) {
    let dev = kernel_dc_dev();
    let mut excess = 0.0f64;
    let mut overshoot = 0.0f64;
    let mut prev: Option<(f64, bool)> = None;
    for blk in &rig.blocks {
        let f = f64::from(blk.rep.fade_len);
        if blk.reopened {
            prev = None;
        }
        for k in 0..blk.b {
            let v = f64::from(rig.out[blk.start + k][0]);
            let lvl = rig.levels[blk.start + k];
            let rendered = k < blk.rep.render_frames as usize && !blk.rep.fault;
            let st = rendered && straddles(rig, blk, k);
            if st && lvl >= 10 {
                overshoot = overshoot.max(v / (f64::from(lvl) / f) - 1.0);
            }
            if let Some((p, pst)) = prev {
                let d = (v - p).abs();
                if !st && !pst {
                    let bound = 1.0 / f + 1e-6 + 2.0 * dev;
                    assert!(
                        d <= bound,
                        "TH-14 DC step {d} > {bound} at y {} k {k}",
                        blk.y
                    );
                    excess = excess.max(d - 1.0 / f);
                }
            }
            prev = Some((v, st));
        }
    }
    (excess, overshoot)
}

fn dc_rig(cfg: Config) -> Rig {
    let mut rig = Rig::new(cfg);
    rig.signal = Box::new(|_| [1.0, 1.0]);
    rig
}

#[test]
fn th14_dc_across_scenarios() {
    let mut worst_overshoot = 0.0f64;
    for b in [480usize, 48] {
        for fs_in in [48_000u32, 44_100] {
            let fc = if fs_in == 44_100 { 44 } else { 48 };
            let cfg = || Config {
                fs_in,
                b,
                fc,
                ..Config::default()
            };
            // First prime, a gap, a watermark and resume, a same-session
            // reset, a foreign reset and an end of stream.
            let mut rig = dc_rig(cfg());
            rig.run_ms(300);
            rig.lose_next = 2;
            rig.run_ms(100);
            // The burst word is held across the stall so that the target
            // does not rise: the stream resumes by the debt-covered rule
            // instead of the pre-lock refill's re-buffer (story dcf2fb),
            // and the resume fade-in stays covered.
            rig.burst_override = Some(rig.shared.load_burst());
            rig.stall_ms(30);
            rig.run_ms(200);
            rig.burst_override = None;
            rig.reset_stream_next();
            rig.run_ms(200);
            rig.new_session();
            rig.run_ms(200);
            rig.eos_next(true);
            rig.run_ms(100);
            rig.check_levels();
            assert_eq!(rig.faults(), 0);
            let causes: Vec<_> = rig.blocks.iter().filter_map(|b| b.rep.cause).collect();
            for c in [
                Cause::Primed,
                Cause::LowWatermark,
                Cause::Resumed,
                Cause::Reset,
            ] {
                assert!(causes.contains(&c), "{c:?} in {causes:?}");
            }
            let (excess, overshoot) = th14_dc(&rig);
            eprintln!(
                "B {b} {fs_in}->48000: DC step excess {excess:.3e}, overshoot {:.2} %",
                overshoot * 100.0,
            );
            worst_overshoot = worst_overshoot.max(overshoot);

            // Gaps landing on the fade-in of the first prime (overlapping
            // ramps), at several offsets.
            for lose in 1..6u32 {
                let mut rig = dc_rig(cfg());
                rig.lose_every = Some((1000, u64::from(lose)));
                rig.run_ms(150);
                rig.check_levels();
                assert_eq!(rig.faults(), 0);
                let (_, o) = th14_dc(&rig);
                worst_overshoot = worst_overshoot.max(o);
            }
        }
    }
    // Re-buffer, final segment, Stalled, reopen at another rate and a
    // format change, on DC.
    {
        let mut rig = dc_rig(Config::default());
        rig.run_ms(1500);
        rig.burst_override = Some((10_000_000, 1_000_000));
        // c11f29: a rise in Streaming no longer re-buffers through the
        // clock; the PLC path is requested through the test hook.
        rig.ren.request_rebuffer();
        assert!(rig.run_until(10, |r, _| r.cause == Some(Cause::Rebuffer)));
        rig.eos_next(true);
        rig.run_ms(150);
        rig.burst_override = None;
        rig.sending = true;
        rig.run_ms(400);
        rig.stall_ms(200);
        rig.run_ms(500);
        rig.reopen(44_100, 441);
        rig.run_ms(400);
        rig.format_change(96_000);
        rig.fc = 96;
        rig.run_ms(400);
        rig.check_levels();
        assert_eq!(rig.faults(), 0);
        let causes: Vec<_> = rig.blocks.iter().filter_map(|b| b.rep.cause).collect();
        for c in [
            Cause::Rebuffer,
            Cause::FinalSegment,
            Cause::EndOfStream,
            Cause::DebtLimit,
            Cause::Primed,
        ] {
            assert!(causes.contains(&c), "{c:?} in {causes:?}");
        }
        // 96 kHz into the 44.1 kHz device: H = 70.
        assert!(
            rig.blocks
                .iter()
                .any(|b| b.rep.h == 70 && b.rep.cause == Some(Cause::Primed))
        );
        assert!(rig.blocks.iter().any(|b| b.reopened));
        let (excess, overshoot) = th14_dc(&rig);
        eprintln!(
            "re-buffer/final segment/stall/reopen/format run: DC step excess {excess:.3e}, overshoot {:.2} %",
            overshoot * 100.0
        );
        worst_overshoot = worst_overshoot.max(overshoot);
    }
    eprintln!(
        "worst step-response overshoot {:.2} %",
        worst_overshoot * 100.0
    );
    assert!(worst_overshoot < 0.15, "overshoot {worst_overshoot}");
}

// ------------------------------------------------------------ δ lag

#[test]
fn delta_lag_and_nominal_ratio_points() {
    let mut rig = Rig::new(Config::default());
    rig.ppm = 120.0;
    rig.run_ms(2000);
    rig.lose_next = 1;
    rig.run_ms(300);
    rig.new_session();
    let gen_block = rig.blocks.len();
    rig.run_ms(1500);
    let reopen_block = rig.blocks.len();
    rig.reopen(44_100, 441);
    rig.run_ms(1500);
    assert_eq!(rig.faults(), 0);
    // ρ_nom before the first PI update.
    assert_eq!(rig.blocks[0].rep.rho, 1.0);
    let mut lagged = 0;
    for j in 1..rig.blocks.len() {
        let (a, b) = (&rig.blocks[j - 1], &rig.blocks[j]);
        let nom = f64::from(b.fs_in_start) / f64::from(b.fs_out);
        if b.rep.draining || b.gen_start.is_none() {
            // Parked between the sessions (no clock step), or the block
            // that hands the new session's Reset to the parked core (no
            // Priming exit in a rebind block): nothing rendered, so the
            // ratio is unused.
            assert_eq!(b.rep.render_frames, 0);
            continue;
        }
        if b.reopened {
            assert_eq!(b.rep.rho, nom, "ρ_nom after a reopen");
            continue;
        }
        if b.gen_start != a.gen_start {
            assert_eq!(b.rep.rho, nom, "ρ_nom after a new generation");
            continue;
        }
        // Block j renders with ρ_nom·(1 + δ) from block j−1's step 7.
        assert_eq!(b.rep.rho, nom * (1.0 + a.delta), "lag at block {j}");
        if a.delta != 0.0 {
            lagged += 1;
        }
    }
    assert!(lagged > 300, "{lagged}");
    // The PI error of a Primed block with a skip is computed after it.
    for b in &rig.blocks {
        if b.rep.cause == Some(Cause::Primed) && b.rep.skip > 0.0 {
            assert!(b.e_f.abs() < 1e-9, "e_f {} at y {}", b.e_f, b.y);
        }
    }
    assert!(
        rig.blocks[gen_block..reopen_block]
            .iter()
            .any(|b| b.rep.cause == Some(Cause::Primed))
    );
}

// ------------------------------------------------------------ kernels

#[test]
fn missing_kernel_is_silent_counts_only_rendering_blocks_and_never_panics() {
    let mut rig = Rig::new(Config {
        kernel_rates: Some(vec![44_100]),
        ..Config::default()
    });
    rig.run_ms(400);
    let rendering = rig
        .blocks
        .iter()
        .filter(|b| b.rep.render_frames > 0 || b.rep.refill_history)
        .count() as u64;
    assert!(rendering > 20);
    assert_eq!(rig.faults(), rendering);
    assert!(rig.out.iter().all(|f| *f == [0.0, 0.0]));
    // No fault while Idle (unbound: fs_in() is fs_out, also missing) or
    // Priming.
    let p = rig
        .blocks
        .iter()
        .position(|b| b.rep.cause == Some(Cause::Primed))
        .unwrap();
    assert!(p > 0);
    assert_eq!(rig.blocks[p - 1].tel.render_faults, 0);
    assert!(rig.blocks[p].rep.fault);
    // The stream keeps its timeline: the read index follows the plan.
    let last = rig.blocks.last().unwrap();
    assert!(last.rep.w - last.read_index < 2_000);
}

#[test]
fn kernel_set_covers_six_rates_under_a_mebibyte() {
    for fs_out in [44_100, 48_000, 96_000, 192_000] {
        let k = KernelSet::new(fs_out);
        assert_eq!(k.fs_out(), fs_out);
        for fs_in in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] {
            let kern = k.get(fs_in).unwrap();
            assert_eq!(kern.design().fs_out, fs_out);
        }
        assert!(k.get(32_000).is_none());
        eprintln!("KernelSet({fs_out}): {} KiB", k.table_bytes() / 1024);
        assert!(k.table_bytes() < 1 << 20);
    }
}

// ------------------------------------------------------------ hand-fed ring

const FS: u32 = 48_000;

/// A renderer fed by hand: frames, events and `W` are written directly,
/// and the arrival DLL is published as an exact line through `W`.
struct Hand {
    fp: FrameProducer,
    ep: EventProducer<IngestEvent>,
    stream: StreamShared,
    shared: ClockShared,
    ren: SlotRenderer,
    dll: RenderDll,
    kernels: KernelSet,
    scratch: RenderScratch,
    b: usize,
    /// Frames pushed.
    w: u64,
    y: u64,
    buf: Vec<Frame>,
    out: Vec<Frame>,
    levels: Vec<u32>,
    reps: Vec<BlockReport>,
    /// Ring read index after each block.
    read_after: Vec<u64>,
}

impl Hand {
    fn new(b: usize) -> Self {
        let (fp, fc) = frame_ring(SLOT_RING_FRAMES);
        let (ep, ec) = event_queue(SLOT_EVENT_CAPACITY);
        let shared = ClockShared::new();
        shared.publish_burst(1_000_000, 1_000_000);
        Self {
            fp,
            ep,
            stream: StreamShared::new(),
            shared,
            ren: {
                let mut ren = SlotRenderer::new(fc, ec, FS, 1920, None);
                ren.bind(1);
                ren
            },
            dll: RenderDll::new(FS),
            kernels: KernelSet::with_rates(FS, &[FS]),
            scratch: RenderScratch::new(1920),
            b,
            w: 0,
            y: 0,
            buf: vec![[0.0; 2]; 1920],
            out: Vec::new(),
            levels: Vec::new(),
            reps: Vec::new(),
            read_after: Vec::new(),
        }
    }

    fn t(&self) -> u64 {
        self.y * 1_000_000_000 / u64::from(FS)
    }

    fn push(&mut self, n: u64, f: impl Fn(u64) -> Frame) {
        let w = self.w;
        assert!(self.fp.push_with(n as usize, |i| f(w + i as u64)));
        self.w += n;
    }

    fn event(&mut self, ev: IngestEvent) {
        assert!(self.ep.push(ev));
    }

    fn reset(&mut self) {
        let at = self.w;
        self.event(IngestEvent::Reset {
            at,
            generation: 1,
            fs_in: FS,
            channels: 2,
            epoch: 0,
        });
    }

    /// Publishes `W = w` and an arrival line through it at the block time.
    fn publish(&mut self, w: u64) {
        self.stream
            .write_index
            .store(w, std::sync::atomic::Ordering::Release);
        self.shared.publish_dll(&DllSnapshot {
            has_point: true,
            p: w as f64,
            r: f64::from(FS),
            t_p_ns: self.t(),
            sigma_r: 0.0,
        });
    }

    fn block(&mut self) -> BlockReport {
        let t = self.t();
        self.dll.on_block(t, self.y);
        let ctx = BlockCtx {
            t_ns: t,
            y: self.y,
            render: &self.dll,
            kernels: &self.kernels,
        };
        let (ren, stream, shared, scratch) =
            (&mut self.ren, &self.stream, &self.shared, &mut self.scratch);
        let out = &mut self.buf[..self.b];
        let rep = assert_no_alloc(|| ren.render(&ctx, stream, shared, &|| 1, scratch, out));
        self.out.extend_from_slice(&self.buf[..self.b]);
        self.levels
            .extend_from_slice(&self.scratch.levels()[..self.b]);
        self.reps.push(rep);
        self.read_after.push(self.ren.read_index());
        self.y += self.b as u64;
        rep
    }

    /// Streams `blocks` blocks, pushing `B` frames of `f` before each.
    fn stream_for(&mut self, blocks: usize, f: impl Fn(u64) -> Frame + Copy) {
        for _ in 0..blocks {
            self.push(self.b as u64, f);
            self.publish(self.w);
            self.block();
        }
    }

    /// Starts a timeline and streams until it plays.
    fn start(&mut self, f: impl Fn(u64) -> Frame + Copy) {
        self.reset();
        self.stream_for(60, f);
        assert_eq!(self.ren.plc().state(), StreamState::Streaming);
    }
}

fn dc(_: u64) -> Frame {
    [1.0, 1.0]
}

#[test]
fn eos_drained_with_snapshot_below_at_plays_out_without_fault() {
    let mut h = Hand::new(480);
    h.start(phasor);
    // No new frames before the next block: it starts below W_low (611).
    let (r, _) = h.ren.position();
    assert!(h.w - r < 611, "at the watermark: {}", h.w - r);
    assert!(
        h.w - r < 480 + 64,
        "the block needs frames above the snapshot"
    );
    // Ingest has pushed the tail and the EOS but not yet stored W: this
    // block's snapshot is below `at`.
    let w_old = h.w;
    h.push(400, phasor);
    let at = h.w;
    h.event(IngestEvent::EndOfStream { at });
    let rep = h.block();
    assert!(rep.w < at);
    assert_eq!(rep.zero_from, Some(at));
    assert_eq!(rep.w, w_old);
    assert!(!rep.fault, "frames below `at` above the snapshot are read");
    assert_eq!(rep.render_frames, 480);
    h.publish(h.w);
    let i = h.reps.len() - 1;
    for _ in 0..4 {
        h.block();
    }
    assert_eq!(h.ren.plc().state(), StreamState::Idle);
    assert_eq!(h.ren.telemetry().render_faults, 0);
    assert_eq!(h.ren.telemetry().underrun, 0);
    // Played out to `at`: the zero falls on the first frame at or past it.
    check_zero_at(&h, i, at, 480);
}

/// The play-out fade reaches 0 at `x`: every frame from block `i` on whose
/// position is at or after `x` is silent, and the zero comes at most one
/// frame early (the fade is latched in output frames from the position of
/// the block that drained the event, where `φ + ρ·k` can round to the next
/// integer), after a full ramp.
fn check_zero_at(h: &Hand, i: usize, x: u64, b: usize) {
    let z = first_frame_at(h, i, x, b);
    assert!(h.levels[z..(z / b + 1) * b].iter().all(|&l| l == 0));
    let z0 = (i * b..=z).find(|&g| h.levels[g] == 0).unwrap();
    assert!(z - z0 <= 1, "zero at {z0}, P reaches {x} at {z}");
    for d in 1..=96 {
        assert_eq!(h.levels[z0 - d], d as u32);
    }
}

/// Global index of the first output frame from block `i` on whose position
/// `R + floor(φ + ρ·k)` is at or after `x`.
fn first_frame_at(h: &Hand, i: usize, x: u64, b: usize) -> usize {
    for (j, rep) in h.reps.iter().enumerate().skip(i) {
        if let Some(k) =
            (0..b).find(|&k| rep.r + (rep.phi + rep.rho * k as f64).floor() as u64 >= x)
        {
            return j * b + k;
        }
    }
    panic!("position never reached {x}");
}

/// Streams B = 48 blocks, then lets the buffer drain so a watermark fade
/// latches with `X − R = 80`; frames `[X, W)` are a different signal
/// (`next`), and a same-generation `Reset{at = X}` arrives after the latch.
fn late_event_run(next: fn(u64) -> Frame) -> (Hand, u64, usize) {
    let mut h = Hand::new(48);
    h.start(phasor);
    // From here no more frames arrive; R advances about 48 per block. Old
    // content runs to X and 84 frames of the next timeline follow, chosen
    // so that the watermark (W_low = 178) latches at the block j with
    // X − R_j ≈ 88: block j's windows (up to R_j + 47 + 32) stay below X,
    // and the latched fade's second block takes R past X.
    let (r, _) = h.ren.position();
    let d = h.w - r;
    let blocks = (d - 88).div_ceil(48);
    let x = r + 48 * blocks + 88;
    h.push(x - h.w, phasor);
    h.push(84, next);
    h.publish(h.w);
    let mut latch = None;
    for _ in 0..=blocks {
        h.block();
        if latch.is_none() && h.levels.last().copied() < Some(96) {
            latch = Some(h.reps.len() - 1);
        }
    }
    let j = latch.expect("watermark fade latched");
    let dj = x - h.reps[j].r;
    assert!((80..96).contains(&dj), "X − R_j = {dj}");
    h.event(IngestEvent::Reset {
        at: x,
        generation: 1,
        fs_in: FS,
        channels: 2,
        epoch: 0,
    });
    for _ in 0..6 {
        h.block();
    }
    (h, x, j)
}

#[test]
fn event_during_a_latched_watermark_fade_never_plays_the_next_timeline() {
    let (a, x, j) = late_event_run(|_| [3.0, -3.0]);
    let (b, _, _) = late_event_run(|_| [0.0, 0.0]);
    // The drained Reset sets zero_from late; the fade keeps its timing and
    // R passes `at`.
    let rep = a.reps[j + 1];
    assert_eq!(rep.zero_from, Some(x));
    assert!(!rep.fault);
    // Nothing at or after zero_from was popped.
    assert!(a.read_after[j + 1] <= x, "{} > {x}", a.read_after[j + 1]);
    let end = rep.r + (rep.phi + rep.rho * f64::from(rep.render_frames)).floor() as u64;
    assert!(end > x, "R passes at: {end} vs {x}");
    // Nothing of the next timeline is audible: the output is identical to
    // a run where those frames are silent.
    assert_eq!(a.out, b.out);
    assert_eq!(a.ren.telemetry().render_faults, 0);
    // The latched fade ran on without a step.
    for w in a.levels.windows(2) {
        assert!(w[0].abs_diff(w[1]) <= 1);
    }
    assert_eq!(a.levels[(j + 2) * 48 - 1], 1);
    assert_eq!(a.levels[(j + 2) * 48], 0);
}

/// Streams, then plays a final segment ending at `X` with the next
/// timeline's frames (from `next`) already behind it in the ring.
fn zero_from_run(next: fn(u64) -> Frame) -> (Hand, u64) {
    let mut h = Hand::new(480);
    h.start(phasor);
    let x = h.w + 300;
    h.push(300, phasor);
    h.event(IngestEvent::EndOfStream { at: x });
    h.reset();
    h.push(2000, next);
    h.publish(h.w);
    for _ in 0..4 {
        h.block();
    }
    (h, x)
}

#[test]
fn zero_from_masks_the_next_timeline_and_zeroes_the_gain_at_at() {
    // An impulse of the next timeline placed exactly at `at`.
    let (a, x) = zero_from_run(|i| {
        if i % 2000 == 0 {
            [4.0, 4.0]
        } else {
            [0.5, 0.5]
        }
    });
    let (b, _) = zero_from_run(|_| [0.0, 0.0]);
    let n = a.out.len() - 3 * 480;
    assert_eq!(&a.out[..n], &b.out[..n], "frames ≥ at contributed");
    // Gain 0 from the first frame with P_k ≥ at.
    let i = a.reps.len() - 4;
    assert_eq!(a.reps[i].zero_from, Some(x));
    assert!(a.read_after[i] <= x && a.read_after[i + 1] <= x);
    check_zero_at(&a, i, x, 480);
    assert_eq!(a.ren.telemetry().render_faults, 0);
}

#[test]
fn short_input_fault_is_silent_counted_reset_and_faded_in() {
    let mut h = Hand::new(480);
    h.start(dc);
    // A producer whose W runs ahead of the frames it pushed.
    let lie = 3000;
    let mut faulted = None;
    for i in 0..6 {
        h.publish(h.w + lie);
        let rep = h.block();
        if rep.fault && faulted.is_none() {
            faulted = Some(i);
        }
    }
    let i0 = faulted.expect("a short-input fault");
    let t = h.ren.telemetry();
    assert!(t.render_faults >= 1);
    // The faulted blocks are silent.
    for (rep, out) in h.reps.iter().zip(h.out.chunks(480)) {
        if rep.fault {
            assert!(out.iter().all(|f| *f == [0.0, 0.0]));
        }
    }
    // Catch up: the frames arrive; the next render resets the ASRC and
    // fades in from silence.
    let faults = t.render_faults;
    h.push(lie + 3000, dc);
    h.publish(h.w);
    let rep = h.block();
    assert!(!rep.fault, "{rep:?}");
    assert!(rep.asrc_reset.is_some());
    let l = &h.levels[h.levels.len() - 480..];
    for (k, &v) in l.iter().take(96).enumerate() {
        assert_eq!(v, k as u32 + 1);
    }
    assert_eq!(h.ren.telemetry().render_faults, faults);
    assert!(i0 <= 2);
    // A fault cuts (there is no input to fade); the recovery is TH-14
    // clean.
    let from = h.levels.len() - 480;
    for w in h.levels[from - 1..].windows(2) {
        assert!(w[0].abs_diff(w[1]) <= 1);
    }
}

#[test]
fn gap_list_overflow_counts_pending_overflow() {
    let mut h = Hand::new(480);
    h.reset();
    for round in 0..2u64 {
        for i in 0..200 {
            h.event(IngestEvent::Gap {
                at: 100_000 + round * 10_000 + i * 10,
                len: 1,
            });
        }
        h.block();
    }
    assert_eq!(h.ren.plc().state(), StreamState::Priming);
    assert_eq!(h.ren.telemetry().pending_overflow, 400 - 256);
    assert!(h.out.iter().all(|f| *f == [0.0, 0.0]));
}

#[test]
fn oversized_block_is_silent_and_counted() {
    let mut h = Hand::new(480);
    h.start(dc);
    let mut big = vec![[1.0f32; 2]; 1921];
    let t = h.t();
    h.dll.on_block(t, h.y);
    let ctx = BlockCtx {
        t_ns: t,
        y: h.y,
        render: &h.dll,
        kernels: &h.kernels,
    };
    let (ren, stream, shared, scratch) = (&mut h.ren, &h.stream, &h.shared, &mut h.scratch);
    let rep = assert_no_alloc(|| ren.render(&ctx, stream, shared, &|| 1, scratch, &mut big));
    assert!(rep.fault);
    assert!(big.iter().all(|f| *f == [0.0, 0.0]));
    assert_eq!(h.ren.telemetry().render_faults, 1);
}

#[test]
fn resume_from_concealing_discards_the_debt_and_takes_no_skip() {
    let mut h = Hand::new(480);
    h.start(dc);
    // No more frames: the watermark fades out into Concealing.
    for _ in 0..4 {
        h.publish(h.w);
        h.block();
    }
    assert_eq!(h.ren.plc().state(), StreamState::Concealing);
    // A large late burst: the debt is covered with far more than the
    // target in hand, so a (wrong) start-of-Streaming skip would move R.
    let (r0, phi0) = h.ren.position();
    let debt = h.ren.plc().debt();
    h.push(6000, dc);
    h.publish(h.w);
    let rep = h.block();
    assert_eq!(rep.cause, Some(Cause::Resumed));
    assert_eq!(rep.skip, 0.0);
    let p = rep.r as f64 + rep.phi;
    assert!(
        (p - (r0 as f64 + phi0 + debt)).abs() < 1e-9,
        "{p} vs {r0}+{phi0}+{debt}"
    );
    assert_eq!(h.ren.telemetry().underrun, 1);
}

#[test]
fn priming_exit_skip_counts_the_discard_of_the_same_block() {
    // A Reset drained in a block whose snapshot is below its `at` (ingest
    // pushed it, and the new timeline's frames, before storing W) leaves
    // the discard to `at` for the next block, which also takes the Priming
    // exit: the skip must subtract that discard from the block-start fill.
    let mut h = Hand::new(480);
    h.reset();
    h.push(2500, dc);
    h.event(IngestEvent::Reset {
        at: 2500,
        generation: 1,
        fs_in: FS,
        channels: 2,
        epoch: 0,
    });
    h.push(3000, dc);
    h.publish(2000);
    let rep = h.block();
    assert_eq!(
        (rep.cause, rep.after),
        (Some(Cause::Reset), StreamState::Priming)
    );
    h.publish(h.w);
    let rep = h.block();
    assert_eq!(rep.cause, Some(Cause::Primed));
    assert!(rep.skip > 100.0, "{rep:?}");
    assert!(rep.r >= 2500 + 100);
    // Aligned: the first PI update sees zero error.
    let e = h.ren.clock().pi().filtered_error();
    assert!(e.abs() < 1e-9, "e_f {e}");
    let tel = h.ren.telemetry();
    assert!(
        (tel.fill_ms.unwrap() - tel.target_ms).abs() < 1e-9,
        "{tel:?}"
    );
}
