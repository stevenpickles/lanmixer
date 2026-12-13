//! `Mixer` end to end (c2fa21): sessions, leaks, releases, device loss and
//! reopen, the bus, the output mapping, block splitting and telemetry.
//! Everything asserts on output samples where it can.

mod mixer_rig;

use lanmixer_dsp::channel::StripParams;
use lanmixer_dsp::clock::{DllPhase, RenderDll};
use lanmixer_dsp::ingest::SlotState;
use lanmixer_dsp::limiter::MasterBus;
use lanmixer_dsp::mixer::{MIXER_MAX_BLOCK, MixerConfig};
use lanmixer_dsp::plc::{Cause, StreamState};
use lanmixer_dsp::slot::GateAction;
use lanmixer_protocol::packet::{FLAG_END_OF_STREAM, FLAG_RESET_STREAM};
use lanmixer_testkit::no_alloc::assert_no_alloc;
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

/// a00397: the render gap of SPEC §5.6.2 on the real `Mixer` path, without
/// allocation. After a 2 s stall the overdue blocks fire 100 µs apart
/// (the wall-clock WAV sink), then the period resumes. The gap block, every
/// catch-up block and the block that sets the phase again run
/// `Mixer::process` under `assert_no_alloc`.
#[test]
fn render_gap_under_no_alloc() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(3000.0);
    assert!(w.mixer.render_dll().has_point(), "locked before the stall");
    let mut raw = vec![f32::NAN; 480 * 2];
    let mut block = |w: &mut World, t: u64| {
        w.pump(t);
        let mixer = &mut w.mixer;
        assert_no_alloc(|| mixer.process(t, &mut raw));
        assert!(raw.iter().all(|x| x.is_finite()));
        w.mixer.render_dll().has_point()
    };
    // The stall: the senders keep sending, no callback for 2 s.
    let due = w.now();
    let mut t = due + 2_000_000_000;
    assert!(!block(&mut w, t), "the gap block: no point");
    // The catch-up: the overdue blocks back to back, 100 µs apart, until
    // the next one is due after the wake.
    let mut next_due = due + 10_000_000;
    let mut catch_up = 0;
    while next_due <= t + 100_000 {
        t += 100_000;
        next_due += 10_000_000;
        assert!(!block(&mut w, t), "catch-up block {catch_up}: no point");
        catch_up += 1;
    }
    assert!(catch_up >= 199, "{catch_up} catch-up blocks");
    // Back on the period: the window after the catch-up closes within
    // 0.25 s and sets the phase.
    let end = next_due;
    let mut again = None;
    while next_due < end + 300_000_000 {
        if block(&mut w, next_due) {
            again = Some(next_due);
            break;
        }
        next_due += 10_000_000;
    }
    let again = again.expect("a point again");
    assert!(again - end <= 250_000_000, "{} ns", again - end);
    // One more block under the ordinary rule, then the rig takes over.
    next_due += 10_000_000;
    assert!(block(&mut w, next_due));
    assert_eq!(w.render_faults(i), 0);
}

/// 709261: the fill bound of SPEC §5.6.3 on the real `Mixer` path, without
/// allocation. After the first lock the device stops for 300 ms and its
/// frames are lost (a WASAPI-style loop: the next callback comes at the
/// end of the stall, the period follows from there), leaving a backlog of
/// about 300 ms. Every callback runs `Mixer::process` under
/// `assert_no_alloc` (`World::callback`); the clock re-primes the slot once
/// (one `rebuffers`, no `underrun`) and resumes in tracking.
#[test]
fn render_fill_bound_under_no_alloc() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(5000.0);
    let tel = |w: &World| w.mixer.renderer(i).unwrap().telemetry();
    let clock = |w: &World| w.mixer.renderer(i).unwrap().clock().clone();
    assert!(clock(&w).locked_once(), "locked before the stall");
    assert_eq!((tel(&w).rebuffers, tel(&w).underrun), (0, 0));
    w.idle_ms(300.0);
    let mut reprime = None;
    for k in 0..300 {
        w.callback();
        if reprime.is_none() && tel(&w).rebuffers > 0 {
            reprime = Some(k);
        }
    }
    let k = reprime.expect("a fill-bound re-prime");
    assert!(k <= 150, "re-primed {k} callbacks after the stall");
    let t = tel(&w);
    assert_eq!((t.rebuffers, t.underrun, t.render_faults), (1, 0, 0));
    assert_eq!(t.state, Some(StreamState::Streaming));
    let c = clock(&w);
    assert_eq!(c.mode(), lanmixer_dsp::clock::Mode::Tracking);
    assert!(c.pi().filtered_error().abs() < 1.0, "back on the setpoint");
}

/// 9d75c4: as [`render_gap_under_no_alloc`], with a catch-up that pauses.
/// After a 2 s stall the overdue blocks fire 1000 µs apart, with one 6 ms
/// pause after 100 of them (half of those overdue at the end of the stall).
/// Every block runs `Mixer::process` under `assert_no_alloc`; the render
/// DLL has no point before the true end of the catch-up (the first block
/// that fires at its own due time) and a point again at most 0.25 s after
/// it.
#[test]
fn render_gap_with_a_pause_under_no_alloc() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(3000.0);
    assert!(w.mixer.render_dll().has_point(), "locked before the stall");
    let mut raw = vec![f32::NAN; 480 * 2];
    let mut block = |w: &mut World, t: u64| {
        w.pump(t);
        let mixer = &mut w.mixer;
        assert_no_alloc(|| mixer.process(t, &mut raw));
        assert!(raw.iter().all(|x| x.is_finite()));
        w.mixer.render_dll().has_point()
    };
    // The stall: the senders keep sending, no callback for 2 s.
    let due = w.now();
    let mut t = due + 2_000_000_000;
    assert!(!block(&mut w, t), "the gap block: no point");
    // The catch-up: each overdue block 1000 µs after its predecessor, the
    // one after the 100th 6 ms after it, until the next one is due after
    // that.
    let mut next_due = due + 10_000_000;
    let mut taken = 1u64;
    loop {
        let spacing = if taken == 100 { 6_000_000 } else { 1_000_000 };
        if next_due > t + spacing {
            break;
        }
        t += spacing;
        next_due += 10_000_000;
        assert!(!block(&mut w, t), "catch-up block {taken}: no point");
        taken += 1;
    }
    assert!(taken >= 200, "{taken} catch-up blocks");
    // The true end: back on the period. The window closes within 0.25 s
    // and sets the phase.
    let end = next_due;
    let mut again = None;
    while next_due < end + 300_000_000 {
        if block(&mut w, next_due) {
            again = Some(next_due);
            break;
        }
        next_due += 10_000_000;
    }
    let again = again.expect("a point again");
    assert!(again - end <= 250_000_000, "{} ns", again - end);
    next_due += 10_000_000;
    assert!(block(&mut w, next_due));
    assert_eq!(w.render_faults(i), 0);
}

#[test]
fn long_callbacks_split_and_short_ones_work() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(300.0);
    // 2.2 × MIXER_MAX_BLOCK in one callback: split, no fault, one DLL
    // measurement at the callback's timestamp. (A callback this long, 188 ms,
    // is a render gap of SPEC §5.6.2 since a00397, so it no longer steps the
    // loop; real devices are limited to 40 ms periods, §6.1.)
    let n = 2 * MIXER_MAX_BLOCK + MIXER_MAX_BLOCK / 5;
    for _ in 0..4 {
        let y = w.mixer.frames_rendered();
        let t = w.now();
        w.callback_n(n);
        assert_eq!(w.mixer.render_dll().dll().last_measurement(), Some(t));
        assert_eq!(w.mixer.frames_rendered(), y + n as u64);
    }
    assert_eq!(w.render_faults(i), 0);
    // Back on the 10 ms period: the render DLL has a point again.
    w.run_ms(1000.0);
    assert!(w.mixer.render_dll().has_point());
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

/// A long callback is one render DLL point, not one per sub-block (story
/// 3bb75e, PR #109 Gate 2). At 192 kHz 2.2 × `MIXER_MAX_BLOCK` frames last
/// 88 ms, below the render gap, so the loop steps on the ordinary path.
#[test]
fn long_callback_is_one_render_dll_point_at_192k() {
    let mut w = World::new(1, 192_000, 2, 1920);
    let (i, _) = w.admit(antiphase(0.25));
    w.run_ms(300.0);
    let n = 2 * MIXER_MAX_BLOCK + MIXER_MAX_BLOCK / 5;
    assert_eq!(n, 16_896);
    // The reference gets one point per callback, as `process` documents.
    let mut reference = RenderDll::new(192_000);
    let mut fed = 0;
    let mut check = |w: &World, what: &str| {
        for cb in &w.cbs[fed..] {
            reference.on_block(cb.t_ns, cb.start as u64);
        }
        fed = w.cbs.len();
        let (a, b) = (w.mixer.render_dll().dll(), reference.dll());
        let t = w.now();
        assert_eq!(a.points(), b.points(), "points {what}");
        assert_eq!(a.age_s(), b.age_s(), "age {what}");
        assert_eq!(a.spacing_s(), b.spacing_s(), "spacing {what}");
        assert_eq!(a.rate(), b.rate(), "rate {what}");
        assert_eq!(a.last_measurement(), b.last_measurement(), "last {what}");
        assert_eq!(a.eval(t), b.eval(t), "eval {what}");
    };
    check(&w, "after 300 ms");
    let points = w.mixer.render_dll().dll().points();
    for k in 0..20 {
        let y = w.mixer.frames_rendered();
        w.callback_n(n);
        assert_eq!(w.mixer.frames_rendered(), y + n as u64);
        assert_eq!(w.mixer.render_dll().dll().phase(), DllPhase::Live);
        check(&w, &format!("after long callback {k}"));
    }
    let grown = w.mixer.render_dll().dll().points() - points;
    assert!(grown >= 5, "the loop steps during long callbacks: {grown}");
    assert_eq!(w.render_faults(i), 0);
    w.run_ms(1000.0);
    check(&w, "at the end");
    assert_eq!(w.mixer.render_dll().dll().phase(), DllPhase::Live);
    assert_eq!(w.render_faults(i), 0);
}

#[test]
fn telemetry_publishes_after_the_gate_and_starts_each_generation_at_zero() {
    let mut w = World::new(2, 48_000, 2, 480);
    // Off slot 1 publishes with gate_off, but at generation 0, which is
    // never reported (§5.12: an absent part is never zero counts). The
    // gate_off encoding is checked in `src/mixer.rs`
    // (`release_with_no_bind_publishes_gate_off_under_the_old_tag`).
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

// ------------------------------------------------ format change (fc1f21)

/// A client sender of the format-change test: one epoch's format, `seq`
/// continuous across epochs (§4.B.4), a 997 Hz tone at −20 dBFS.
struct EpochSender {
    fs: u32,
    ch: u8,
    /// Frames per datagram (one 10 ms capture block split by the
    /// packetizer: 48 at 48 kHz, 44 or 45 at 44.1 kHz, 96 at 96 kHz).
    sizes: Vec<u16>,
    next_size: usize,
    epoch: u8,
    seq: u32,
    fi: u32,
    content: u64,
    t_send: f64,
}

impl EpochSender {
    fn samples(&self, frames: u16) -> Vec<f32> {
        let mut out = Vec::with_capacity(usize::from(frames) * usize::from(self.ch));
        for k in 0..u64::from(frames) {
            let c = self.content + k;
            let x = (std::f64::consts::TAU * 997.0 * c as f64 / f64::from(self.fs)).sin() * 0.1;
            for _ in 0..self.ch {
                out.push(x as f32);
            }
        }
        out
    }

    /// The next datagram, encoded with `flags`: a frame datagram, or with
    /// `marker` the EOS marker's one zero frame. Advances `seq` and the
    /// timeline.
    fn encode(&mut self, session: u32, flags: u8, marker: bool) -> Vec<u8> {
        let fc = if marker {
            1
        } else {
            self.sizes[self.next_size % self.sizes.len()]
        };
        let samples = if marker {
            vec![0.0; usize::from(self.ch)]
        } else {
            self.samples(fc)
        };
        let header = lanmixer_protocol::packet::Header {
            flags,
            client_id: 0,
            channels: self.ch,
            session_id: session,
            seq: self.seq,
            frame_index: self.fi,
            frame_count: fc,
            stream_epoch: self.epoch,
        };
        let mut buf = vec![0u8; 1500];
        let n = lanmixer_protocol::packet::encode(&header, &samples, &mut buf).expect("encode");
        buf.truncate(n);
        self.seq = self.seq.wrapping_add(1);
        self.fi = self.fi.wrapping_add(u32::from(fc));
        if !marker {
            self.next_size += 1;
            self.content += u64::from(fc);
            self.t_send += f64::from(fc) / f64::from(self.fs) * 1e9;
        }
        buf
    }

    /// Starts epoch `epoch` at `fs` / `ch`: a new timeline at 0, `seq`
    /// continues.
    fn switch(&mut self, epoch: u8, fs: u32, ch: u8, sizes: &[u16], t: f64) {
        self.epoch = epoch;
        self.fs = fs;
        self.ch = ch;
        self.sizes = sizes.to_vec();
        self.next_size = 0;
        self.fi = 0;
        self.content = 0;
        self.t_send = t;
    }
}

/// Delivers one encoded datagram to slot `i` with the ingest call inside
/// `assert_no_alloc` (decoding included).
fn feed(w: &mut World, i: usize, peer: std::net::Ipv4Addr, d: &[u8], now: u64) {
    let side = &mut w.net[i];
    assert_no_alloc(|| {
        let (h, p) = lanmixer_protocol::packet::decode(d).expect("decode");
        let snap = side.shared.snapshot();
        let mut hook = side.arrival.hook(side.shared.clock());
        let _ = side
            .ing
            .on_datagram(side.shared.stream(), &snap, peer, &h, p, now, &mut hook);
        let snap = side.shared.snapshot();
        side.ing.poll(side.shared.stream(), &snap, now);
    });
}

/// One device callback after feeding every datagram due by its start.
fn step(w: &mut World, i: usize, peer: std::net::Ipv4Addr, s: &mut EpochSender, session: u32) {
    let t = w.now() as f64;
    while s.t_send <= t {
        let now = s.t_send as u64;
        let d = s.encode(session, 0, false);
        feed(w, i, peer, &d, now);
    }
    w.callback();
}

/// Story fc1f21: the §4.B.5 sequence with real encoded datagrams, 48 kHz
/// stereo → 44.1 kHz stereo → 96 kHz mono, in one session, with every
/// ingest call and every `process` inside `assert_no_alloc`.
#[test]
fn format_change_under_no_alloc() {
    let mut w = World::new(1, 48_000, 2, 480);
    let (i, generation) = w.admit(tone(997.0, 0.1, 48_000));
    // The rig's own sender is replaced by the epoch sender (its encode
    // allocates); the rig's callbacks then feed nothing themselves.
    let old = w.net[i].sender.take().expect("rig sender");
    let (session, peer) = (old.session, old.peer);
    let mut s = EpochSender {
        fs: 48_000,
        ch: 2,
        sizes: vec![48],
        next_size: 0,
        epoch: 0,
        seq: 0,
        fi: 0,
        content: 0,
        t_send: w.t_ns,
    };
    let state = |w: &World, cb: usize| w.cbs[cb].reps[i].map(|r| r.after);
    let run = |w: &mut World, s: &mut EpochSender, ms: f64| {
        let end = w.t_ns + ms * MS;
        while w.t_ns < end - 1.0 {
            step(w, i, peer, s, session);
        }
    };
    run(&mut w, &mut s, 1500.0);
    assert_eq!(state(&w, w.cbs.len() - 1), Some(StreamState::Streaming));

    let changes: [(u8, u32, u8, &[u16]); 2] = [
        (1, 44_100, 2, &[45, 44, 44, 44, 44, 44, 44, 44, 44, 44]),
        (2, 96_000, 1, &[96]),
    ];
    let mut wrong_epoch = 0;
    for (epoch, fs, ch, sizes) in changes {
        // 1. The capture-lost ending: the last frames with END_OF_STREAM,
        //    the EOS marker's first copy (in order).
        let now = w.now();
        let d = s.encode(session, FLAG_END_OF_STREAM, false);
        feed(&mut w, i, peer, &d, now);
        let marker = s.encode(session, FLAG_END_OF_STREAM, true);
        feed(&mut w, i, peer, &marker, now);
        // 2. format_update applied (control thread).
        w.control
            .format_update(i, generation, fs, ch, epoch)
            .expect("format_update");
        // Old-epoch datagrams after the switch: copies 2 and 3 of the
        // marker arrive after the format_update was applied.
        feed(&mut w, i, peer, &marker, now);
        feed(&mut w, i, peer, &marker, now);
        wrong_epoch += 2;
        // 3. New-epoch datagrams: a new timeline at 0, seq continues.
        let t_change = w.t_ns;
        s.switch(epoch, fs, ch, sizes, t_change);
        let from = w.cbs.len();
        run(&mut w, &mut s, 1500.0);
        // The old timeline plays out its buffer, goes Idle, and the new one
        // primes: the first Streaming block after the first other state.
        let left = (from..w.cbs.len())
            .find(|&c| state(&w, c) != Some(StreamState::Streaming))
            .unwrap_or_else(|| panic!("epoch {epoch}: the old timeline never ended"));
        let back = (left..w.cbs.len())
            .find(|&c| state(&w, c) == Some(StreamState::Streaming))
            .unwrap_or_else(|| panic!("epoch {epoch}: never Streaming again"));
        eprintln!(
            "epoch {epoch}: {:?} at {:.1} ms",
            state(&w, left),
            (w.cbs[left].t_ns as f64 - t_change) / MS
        );
        let after_ms = (w.cbs[back].t_ns as f64 - t_change) / MS;
        eprintln!("epoch {epoch} ({fs} Hz, {ch} ch): Streaming again after {after_ms:.1} ms");
        assert!(after_ms <= 500.0, "epoch {epoch}: {after_ms} ms");
        assert!(
            (back..w.cbs.len()).all(|c| state(&w, c) == Some(StreamState::Streaming)),
            "epoch {epoch}: stays Streaming"
        );
        let status = w.control.status(i).expect("status");
        assert_eq!(
            (status.state, status.generation),
            (SlotState::Active, generation)
        );
        assert_eq!(w.net[i].ing.counters().wrong_epoch, wrong_epoch);
    }
    assert_eq!(w.render_faults(i), 0);
    // The output is the tone again at the end (997 Hz from zero crossings
    // of the last second).
    let tail = &w.frames[w.frames.len() - 48_000..];
    let ups: Vec<usize> = (1..tail.len())
        .filter(|&k| tail[k - 1][0] < 0.0 && tail[k][0] >= 0.0)
        .collect();
    let hz = (ups.len() - 1) as f64 * 48_000.0 / (ups[ups.len() - 1] - ups[0]) as f64;
    assert!((hz - 997.0).abs() < 1.0, "pitch {hz} Hz");
}
