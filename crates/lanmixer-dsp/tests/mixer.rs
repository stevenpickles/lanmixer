//! `Mixer` end to end (c2fa21): sessions, leaks, releases, device loss and
//! reopen, the bus, the output mapping, block splitting and telemetry.
//! Everything asserts on output samples where it can.

mod mixer_rig;

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::ingest::SlotState;
use lanmixer_dsp::limiter::MasterBus;
use lanmixer_dsp::mixer::{MIXER_MAX_BLOCK, MixerConfig};
use lanmixer_dsp::plc::{Cause, StreamState};
use lanmixer_dsp::slot::GateAction;
use lanmixer_protocol::packet::{FLAG_END_OF_STREAM, FLAG_RESET_STREAM};
use mixer_rig::*;

/// The leak checks after the bind of the next session (`bind_cb`): every
/// frame is silent until the session's `Primed` block, every frame has
/// `L + R == 0` (no marker), and the session plays. The Primed block
/// renders from `Reset.at` plus its own skip, so the filter discarded
/// nothing at or after `at`. Returns the Primed callback.
fn assert_no_leak(w: &World, i: usize, bind_cb: usize, g: u32, at: u64) -> usize {
    let p = w
        .find_cb(bind_cb, i, |r| r.cause == Some(Cause::Primed))
        .expect("the next session primes");
    let pstart = w.cbs[p].start;
    for (k, f) in w.frames[w.cbs[bind_cb].start..pstart].iter().enumerate() {
        assert_eq!(
            *f,
            [0.0, 0.0],
            "silent before Reset{{{g}}} primes, frame {k}"
        );
    }
    for (k, f) in w.frames_from(bind_cb).iter().enumerate() {
        assert_eq!(
            f[0] + f[1],
            0.0,
            "marker leaked at frame {k} after the bind: {f:?}"
        );
    }
    let rep = w.cbs[p].reps[i].unwrap();
    assert!(!rep.fault);
    assert_eq!(
        rep.r,
        at + rep.skip.floor() as u64,
        "start = Reset.at + skip: {rep:?}"
    );
    assert!(rep.asrc_reset.is_some_and(|z| z >= at));
    let rebind = (bind_cb..=p)
        .find_map(|c| w.cbs[c].reps[i].and_then(|r| r.rebind))
        .expect("rebind");
    assert_eq!(rebind.generation, g);
    assert!(rebind.new_session);
    // The new session is audible: 0.25 antiphase at full level.
    let last = w.frames.last().unwrap();
    assert!(
        (last[0] - 0.25).abs() < 1e-3 && last[0] + last[1] == 0.0,
        "{last:?}"
    );
    p
}

#[test]
fn leak_valve_path_stale_frames_and_stale_reset_never_play() {
    // `late`: the new session starts sending only 200 ms after the device
    // is back, so the stale Reset{g1} is drained alone, in blocks before
    // Reset{g2} exists.
    for late in [false, true] {
        let mut w = World::new(1, 48_000, 2, 480);
        let (i, g1) = w.admit(marker());
        w.run_ms(1000.0);
        assert!(
            w.frames.iter().rev().take(480).any(|f| f[0] != 0.0),
            "g1 plays"
        );
        // The device goes away; nobody runs a service pass. The old
        // session keeps sending: frames, a lost datagram (a stale Gap), an
        // END_OF_STREAM (a stale EndOfStream; the next datagram starts a
        // timeline: Reset{g1}), a same-session Reset{g1}, more frames.
        w.device_lost();
        assert!(!w.control.device_open());
        w.idle_ms(10.0);
        w.sender(i).lose_next = 2;
        w.idle_ms(10.0);
        w.sender(i).flags_next = FLAG_END_OF_STREAM;
        w.idle_ms(10.0);
        w.sender(i).flags_next = FLAG_RESET_STREAM;
        w.idle_ms(10.0);
        // Release; the valve frees the slot 100 ms later (device closed).
        w.release(i);
        w.idle_ms(50.0);
        assert_eq!(w.control.status(i).unwrap().state, SlotState::Releasing);
        w.idle_ms(60.0);
        assert_eq!(w.control.status(i).unwrap().state, SlotState::Free, "valve");
        assert_eq!(w.net[i].shared.load_render_ack(), 0, "never acked");
        // Re-admit: generation g1 + 1 in the same slot, antiphase DC.
        let (j, g2) = w.admit(antiphase(0.25));
        assert_eq!((j, g2), (i, g1 + 1));
        if late {
            w.sender(i).sending = false;
        } else {
            // Some of it queued before the device comes back.
            w.idle_ms(30.0);
        }
        let old = w.reopen(48_000, 2, 480);
        assert_eq!(old.unwrap().fs_out(), 48_000, "the old set is returned");
        assert!(w.control.device_open());
        let bind_cb = w.cbs.len();
        if late {
            w.run_ms(200.0);
            let t = w.t_ns;
            let s = w.sender(i);
            s.sending = true;
            s.t_send = t;
        }
        w.run_ms(1000.0);
        let at = w.sender(i).first_at.unwrap();
        assert_eq!(w.cbs[bind_cb].actions[i], Some(GateAction::Bind(g2)));
        assert_no_leak(&w, i, bind_cb, g2, at);
        assert_eq!(w.render_faults(i), 0);
    }
}

#[test]
fn leak_ack_path_leftover_ring_frames_never_play() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, g1) = w.admit(marker());
    w.run_ms(1000.0);
    // Release with the ring full of buffered marker frames.
    let fill = w.mixer.renderer(i).unwrap().telemetry().fill_ms.unwrap();
    assert!(fill > 1.0, "frames left in the ring: {fill} ms");
    w.release(i);
    let rel_cb = w.cbs.len();
    while w.control.status(i).unwrap().state != SlotState::Free {
        w.callback();
        assert!(w.cbs.len() < rel_cb + 10, "never acked");
    }
    assert_eq!(w.net[i].shared.load_render_ack(), g1);
    // Ring frames of g1 are still there.
    let ren = w.mixer.renderer(i).unwrap();
    assert!(ren.is_parked());
    assert!(w.net[i].ing.write_index() > ren.read_index());
    let (j, g2) = w.admit(antiphase(0.25));
    assert_eq!((j, g2), (i, g1 + 1));
    let bind_cb = w.cbs.len();
    w.run_ms(1000.0);
    assert_eq!(w.cbs[bind_cb].actions[i], Some(GateAction::Bind(g2)));
    let at = w.sender(i).first_at.unwrap();
    assert_no_leak(&w, i, bind_cb, g2, at);
    assert_eq!(w.render_faults(i), 0);
}

/// Streams antiphase DC at `amp` in a 48-frame-callback world and returns
/// it with the slot and generation.
fn dc_world(amp: f32) -> (World, usize, u32) {
    let mut w = World::new(1, 48_000, 2, 48);
    let (i, g) = w.admit(antiphase(amp));
    w.run_ms(1000.0);
    (w, i, g)
}

#[test]
fn release_fade_acks_in_the_block_of_its_zero_frame() {
    let (mut w, i, g) = dc_world(0.25);
    assert!((w.frames.last().unwrap()[0] - 0.25).abs() < 1e-3);
    w.release(i);
    let rel = w.cbs.len();
    for _ in 0..6 {
        w.callback();
    }
    // The fade: from 0.25 down by ≤ 1/F per frame, then exactly 0.
    let f = 96.0;
    let mut prev = w.frames[w.cbs[rel].start - 1][0];
    let mut zero = None;
    for (k, fr) in w.frames_from(rel).iter().enumerate() {
        let x = fr[0];
        assert!(
            x <= prev + 1e-6 && prev - x <= 0.25 / f + 1e-4,
            "step at {k}"
        );
        if x == 0.0 && zero.is_none() {
            zero = Some(k);
        }
        if zero.is_some() {
            assert_eq!(x, 0.0, "silent after the zero frame");
        }
        prev = x;
    }
    let zero = w.cbs[rel].start + zero.expect("fade reaches 0");
    assert!(zero - w.cbs[rel].start >= 95, "a full 2 ms fade");
    // render_ack == g is stored in the callback holding the zero frame,
    // not earlier.
    let zcb = (rel..w.cbs.len())
        .find(|&c| w.cbs[c].start <= zero && zero < w.cbs[c].start + w.cbs[c].n)
        .unwrap();
    assert!(zcb > rel, "B = 48 < F: the fade spans blocks");
    for (c, cb) in w.cbs.iter().enumerate().take(zcb).skip(rel) {
        assert_eq!(cb.acks[i], 0, "acked before the zero frame (cb {c})");
        assert_eq!(cb.actions[i], Some(GateAction::Release(g)));
    }
    assert_eq!(w.cbs[zcb].acks[i], g);
    assert_eq!(w.control.status(i).unwrap().state, SlotState::Free);
    assert_eq!(w.cbs[zcb + 1].actions[i], Some(GateAction::Off));
}

#[test]
fn silent_release_acks_in_the_first_block_and_release_without_bind_acks() {
    // Admitted but nothing sent: Priming, silent.
    let mut w = World::new(2, 48_000, 2, 48);
    let (i, g) = w.admit(antiphase(0.25));
    w.sender(i).sending = false;
    w.run_ms(20.0);
    assert_eq!(w.cbs.last().unwrap().actions[i], Some(GateAction::Run(g)));
    w.release(i);
    w.callback();
    assert_eq!(
        w.cbs.last().unwrap().actions[i],
        Some(GateAction::Release(g))
    );
    assert_eq!(w.cbs.last().unwrap().acks[i], g);
    // Admitted and released before the render thread ever saw it: the
    // first gate poll is Release(g) with no Bind(g).
    let (j, g2) = w.admit(antiphase(0.25));
    w.release(j);
    w.callback();
    assert_eq!(
        w.cbs.last().unwrap().actions[j],
        Some(GateAction::Release(g2))
    );
    assert!(w.mixer.renderer(j).unwrap().is_parked());
    assert_eq!(w.cbs.last().unwrap().acks[j], g2);
    assert!(w.frames.iter().all(|f| *f == [0.0, 0.0]));
}

#[test]
fn bind_jumps_to_the_new_strip_and_later_changes_ramp() {
    let loud = StripParams {
        gain_db: -6.0,
        pan: 0.0,
        muted: false,
    };
    let mut w = World::new(1, 48_000, 2, 48);
    let (i, g1) = w.admit_with(antiphase(0.25), loud);
    w.run_ms(10.0);
    assert_eq!(w.mixer.strip(i).unwrap().params(), loud);
    // Release and re-admit with other defaults: the bind jumps (no ramp
    // from the previous client's gain).
    w.release(i);
    w.run_ms(10.0);
    let quiet = StripParams {
        gain_db: -20.0,
        pan: -1.0,
        muted: false,
    };
    let (_, g2) = w.admit_with(antiphase(0.25), quiet);
    w.callback();
    assert_eq!(w.cbs.last().unwrap().actions[i], Some(GateAction::Bind(g2)));
    let s = w.mixer.strip(i).unwrap();
    assert_eq!(s.params(), quiet);
    assert_eq!(s.current_gain(), s.target_gain(), "bind: reset_to, no ramp");
    // A later change ramps.
    w.control
        .set_strip(
            i,
            g2,
            StripParams {
                gain_db: 0.0,
                ..quiet
            },
        )
        .unwrap();
    w.callback();
    let s = w.mixer.strip(i).unwrap();
    assert_ne!(s.current_gain(), s.target_gain(), "set_params ramps");
    assert!(g2 > g1);
}

#[test]
fn device_loss_service_passes_drain_apply_and_never_leave_priming() {
    let (mut w, i, g) = dc_world(0.25);
    w.device_lost();
    assert!(!w.control.device_open());
    assert!(!w.mixer.device_open());
    assert_eq!(
        w.mixer.renderer(i).unwrap().plc().state(),
        StreamState::Priming
    );
    for pass in 0..30 {
        if pass == 10 {
            w.sender(i).flags_next = FLAG_RESET_STREAM;
        }
        if pass == 20 {
            // The client goes quiet after its END_OF_STREAM.
            w.sender(i).flags_next = FLAG_END_OF_STREAM;
            w.sender(i).stop_after_flags = true;
        }
        w.service();
        let ren = w.mixer.renderer(i).unwrap();
        let state = ren.plc().state();
        assert!(
            matches!(state, StreamState::Priming | StreamState::Idle),
            "pass {pass}: {state:?}"
        );
        assert_eq!(ren.read_index(), w.net[i].ing.write_index(), "ring empty");
        assert_eq!(ren.position().0, w.net[i].ing.write_index());
        assert_eq!(ren.plc().pending_events(), 0);
        if (11..20).contains(&pass) {
            assert_eq!(state, StreamState::Priming);
        }
        if pass >= 20 {
            assert_eq!(state, StreamState::Idle, "EndOfStream applied");
        }
    }
    let tel = w.mixer.renderer(i).unwrap().telemetry();
    assert_eq!((tel.underrun, tel.rebuffers, tel.render_faults), (0, 0, 0));
    // A releasing slot is acked by a service pass.
    w.release(i);
    w.service();
    assert_eq!(w.net[i].shared.load_render_ack(), g);
    assert_eq!(w.control.status(i).unwrap().state, SlotState::Free);
}

#[test]
fn reopen_48_to_44k1_returns_the_kernels_and_follows_the_new_rate() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(tone(1000.0, 0.25, 48_000));
    w.run_ms(1000.0);
    w.device_lost();
    w.service();
    let old = w.reopen(44_100, 2, 441);
    let old = old.expect("the old set is returned, not dropped");
    assert_eq!(old.fs_out(), 48_000);
    assert!(old.table_bytes() > 0);
    assert!(
        w.control.device_open(),
        "device_open before the first block"
    );
    assert_eq!(w.mixer.kernels().unwrap().fs_out(), 44_100);
    assert_eq!(w.mixer.frames_rendered(), 0);
    assert_eq!(
        w.mixer.renderer(i).unwrap().plc().state(),
        StreamState::Priming
    );
    assert_eq!(w.mixer.strip(i).unwrap().ramp_frames(), 221);
    assert_eq!(
        format!("{:?}", w.mixer.master()),
        format!("{:?}", MasterBus::new(44_100, -0.3, 0.0)),
        "limiter rebuilt at 44.1 kHz"
    );
    let from = w.cbs.len();
    w.run_ms(1500.0);
    let p = w
        .find_cb(from, i, |r| r.cause == Some(Cause::Primed))
        .expect("re-primes");
    assert_eq!(w.cbs[p].reps[i].unwrap().fade_len, 88);
    assert_eq!(w.render_faults(i), 0);
    // Pitch: 1 kHz at the new rate, from the upward zero crossings of the
    // last second.
    let tail = &w.frames[w.frames.len() - 44_100..];
    let ups: Vec<usize> = (1..tail.len())
        .filter(|&k| tail[k - 1][0] < 0.0 && tail[k][0] >= 0.0)
        .collect();
    let periods = (ups.len() - 1) as f64;
    let hz = periods * 44_100.0 / (ups[ups.len() - 1] - ups[0]) as f64;
    assert!((hz - 1000.0).abs() < 1.0, "pitch {hz} Hz");
}

#[test]
fn two_slots_sum_sample_exactly() {
    let run = |a: bool, b: bool| {
        let mut w = World::new(2, 48_000, 2, 480);
        let (i, _) = w.admit(tone(440.0, 0.2, 48_000));
        let (j, _) = w.admit(tone(1250.0, 0.3, 48_000));
        assert_eq!((i, j), (0, 1));
        w.sender(0).sending = a;
        w.sender(1).sending = b;
        w.run_ms(800.0);
        w.frames
    };
    let both = run(true, true);
    let a = run(true, false);
    let b = run(false, true);
    let mut audible = 0;
    for k in 0..both.len() {
        assert_eq!(both[k][0], a[k][0] + b[k][0], "L at {k}");
        assert_eq!(both[k][1], a[k][1] + b[k][1], "R at {k}");
        if a[k][0] != 0.0 && b[k][0] != 0.0 {
            audible += 1;
        }
    }
    assert!(audible > 10_000);
}

#[test]
fn hot_payloads_stay_under_the_ceiling_and_publish_the_block_max() {
    let cfg = MixerConfig {
        master_gain_db: 6.0,
        ceiling_db: -1.0,
        ..MixerConfig::default()
    };
    let hot = StripParams {
        gain_db: 12.0,
        pan: 0.0,
        muted: false,
    };
    let mut w = World::with_config(3, cfg, 2, 480);
    let nasty: [f32; 6] = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, 3.9];
    w.admit_with(
        Box::new(move |c| [nasty[(c % 6) as usize], nasty[(c % 5) as usize]]),
        hot,
    );
    w.admit_with(
        Box::new(|c| {
            if c % 2 == 0 {
                [1e30, -1e30]
            } else {
                [4.0, 4.0]
            }
        }),
        hot,
    );
    w.admit_with(tone(50.0, 4.0, 48_000), hot);
    let ceil = 10f64.powf(-1.0 / 20.0);
    let mut limited = 0;
    for _ in 0..200 {
        w.callback();
        let gr = w.control.global_telemetry().limiter_gr_db;
        assert_eq!(
            gr,
            w.mixer.master().gain_reduction_db(),
            "block max published"
        );
        if gr > 0.0 {
            limited += 1;
        }
    }
    assert!(limited > 100);
    for f in &w.frames {
        for x in f {
            assert!(x.is_finite() && f64::from(x.abs()) <= ceil, "{x}");
        }
    }
    assert!(w.frames.iter().any(|f| f64::from(f[0].abs()) > ceil * 0.9));
}

#[test]
fn output_mapping_mono_stereo_and_wide_overwrites_every_sample() {
    let run = |ch: usize, extra: usize| {
        let mut w = World::new(1, 48_000, ch, 480);
        w.admit(Box::new(|c| {
            let x = (c as f32 * 0.01).sin();
            [0.3 * x, 0.1 * x + 0.05]
        }));
        let mut raws = Vec::new();
        for _ in 0..80 {
            let t = w.now();
            w.pump(t);
            let mut raw = vec![f32::NAN; 480 * ch + extra];
            let mixer = &mut w.mixer;
            lanmixer_testkit::no_alloc::assert_no_alloc(|| mixer.process(t, &mut raw));
            assert!(raw.iter().all(|x| !x.is_nan()), "every sample overwritten");
            raws.push(raw);
            w.t_ns += 1e7;
        }
        raws
    };
    let st = run(2, 0);
    assert!(st.last().unwrap().iter().any(|&x| x != 0.0));
    let mono = run(1, 0);
    let wide = run(4, 3);
    for (c, s) in st.iter().enumerate() {
        for k in 0..480 {
            let (l, r) = (s[2 * k], s[2 * k + 1]);
            assert_eq!(mono[c][k], (l + r) / 2.0);
            assert_eq!(&wide[c][4 * k..4 * k + 4], &[l, r, 0.0, 0.0]);
        }
        assert_eq!(&wide[c][1920..], &[0.0; 3], "partial frame zeroed");
    }
}

#[test]
fn long_callbacks_split_and_short_ones_work() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(300.0);
    // 2.2 × MIXER_MAX_BLOCK in one callback: split, no fault, one DLL
    // point.
    let n = 2 * MIXER_MAX_BLOCK + MIXER_MAX_BLOCK / 5;
    for _ in 0..4 {
        let pts = w.mixer.render_dll().dll().points();
        let y = w.mixer.frames_rendered();
        w.callback_n(n);
        assert_eq!(w.mixer.render_dll().dll().points(), pts + 1);
        assert_eq!(w.mixer.frames_rendered(), y + n as u64);
    }
    assert_eq!(w.render_faults(i), 0);
    // Variable short blocks.
    let sizes = [1usize, 7, 48, 33, 480, 2, 127];
    for k in 0..400 {
        w.callback_n(sizes[k % sizes.len()]);
    }
    assert_eq!(w.render_faults(i), 0);
    assert_eq!(
        w.mixer.renderer(i).unwrap().plc().state(),
        StreamState::Streaming
    );
    let tail = &w.frames[w.frames.len() - 200..];
    assert!(
        tail.iter()
            .all(|f| (f[0] - 0.25).abs() < 1e-3 && f[0] + f[1] == 0.0)
    );
}

#[test]
fn telemetry_publishes_after_the_gate_and_starts_each_generation_at_zero() {
    let mut w = World::new(2, 48_000, 2, 480);
    // Off slot 1 publishes with gate_off, but at generation 0, which is
    // never reported (§5.12: an absent part is never zero counts). The
    // gate_off encoding is checked in `mixer.rs`'s unit tests.
    w.callback();
    let t1 = w.control.telemetry(1).unwrap();
    assert_eq!((t1.generation, t1.render), (0, None));
    let (i, g1) = w.admit(marker());
    w.run_ms(500.0);
    // Lose datagrams: underruns and pending events in g1.
    for _ in 0..5 {
        w.sender(i).sending = false;
        w.run_ms(60.0);
        w.sender(i).sending = true;
        let t = w.now() as f64;
        w.sender(i).t_send = t;
        w.run_ms(200.0);
    }
    let r = w.control.telemetry(i).unwrap().render.unwrap();
    assert!(r.underrun > 0 || r.rebuffers > 0, "{r:?}");
    // Release: the Release blocks publish, the last one after the park.
    w.release(i);
    while w.control.status(i).unwrap().state != SlotState::Free {
        w.callback();
        let r = w.control.telemetry(i);
        if let Some(t) = r {
            assert_eq!(t.generation, g1);
            assert!(t.render.is_some(), "Release blocks publish for g1");
        }
    }
    assert_eq!(
        w.control.telemetry(i).unwrap().render.unwrap().state,
        Some(StreamState::Idle),
        "published after the park"
    );
    let (j, g2) = w.admit(antiphase(0.25));
    assert_eq!(j, i);
    w.callback();
    assert_eq!(w.cbs.last().unwrap().actions[i], Some(GateAction::Bind(g2)));
    let t = w.control.telemetry(i).unwrap();
    assert_eq!(t.generation, g2);
    let r = t.render.expect("the bind block publishes for g2");
    assert_eq!(
        (
            r.underrun,
            r.rebuffers,
            r.reacquires,
            r.pending_overflow,
            r.render_faults
        ),
        (0, 0, 0, 0, 0)
    );
    assert!(r.state.is_some());
}

/// g1 streams the marker, the device goes away with no service pass, g1
/// keeps sending for 40 ms, then the valve frees the slot.
fn valve_freed_world() -> (World, usize, u32) {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, g1) = w.admit(marker());
    w.run_ms(1000.0);
    w.device_lost();
    w.idle_ms(40.0);
    w.release(i);
    w.idle_ms(110.0);
    assert_eq!(w.control.status(i).unwrap().state, SlotState::Free, "valve");
    assert!(
        w.mixer.renderer(i).unwrap().is_synced(),
        "still bound to g1"
    );
    (w, i, g1)
}

#[test]
fn release_without_bind_after_the_valve_never_primes_on_stale_frames() {
    // Gate 2 B1: the renderer is still synced to g1 (re-primed, ring full
    // of stale g1 frames) when the first gate poll on the new device is
    // Release(g2): it must park, not release or render g1.
    let (mut w, i, g1) = valve_freed_world();
    let (j, g2) = w.admit(antiphase(0.25));
    assert_eq!((j, g2), (i, g1 + 1));
    w.sender(i).sending = false;
    w.release(i);
    w.reopen(48_000, 2, 480).unwrap();
    let from = w.cbs.len();
    w.callback();
    assert_eq!(w.cbs[from].actions[i], Some(GateAction::Release(g2)));
    assert_eq!(w.cbs[from].acks[i], g2, "acked in the first callback");
    assert!(w.mixer.renderer(i).unwrap().is_parked());
    w.run_ms(500.0);
    assert!(
        w.frames_from(from).iter().all(|f| *f == [0.0, 0.0]),
        "no g1 frame after the reopen"
    );
    assert_eq!(w.control.status(i).unwrap().state, SlotState::Free);
}

#[test]
fn off_after_the_valve_parks() {
    // Gate 2 N3: freed by the valve, nothing admitted: the first gate poll
    // on the new device is Off, which drops the g1 binding.
    let (mut w, i, _) = valve_freed_world();
    w.reopen(48_000, 2, 480).unwrap();
    let from = w.cbs.len();
    w.callback();
    assert_eq!(w.cbs[from].actions[i], Some(GateAction::Off));
    let ren = w.mixer.renderer(i).unwrap();
    assert!(ren.is_parked() && !ren.is_synced());
    assert_eq!(ren.plc().generation(), None);
    assert_eq!(w.cbs[from].acks[i], 0, "never acked");
    w.run_ms(200.0);
    assert!(w.frames_from(from).iter().all(|f| *f == [0.0, 0.0]));
}

#[test]
fn device_loss_mid_release_fade_is_acked_by_the_next_service_pass() {
    // Gate 2 N2.
    let (mut w, i, g) = dc_world(0.25);
    w.release(i);
    w.callback();
    let ren = w.mixer.renderer(i).unwrap();
    assert!(
        ren.is_releasing() && !ren.is_parked(),
        "mid fade (B = 48 < F)"
    );
    assert_eq!(w.net[i].shared.load_render_ack(), 0);
    w.device_lost();
    assert!(w.mixer.renderer(i).unwrap().is_parked());
    w.service();
    assert_eq!(w.net[i].shared.load_render_ack(), g);
    assert_eq!(w.control.status(i).unwrap().state, SlotState::Free);
}
