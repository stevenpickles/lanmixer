//! Tests for the audio traits and the mock backend.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lanmixer_audio::mock::{
    BlockSizes, DriverDelays, MockCapture, MockCaptureParams, MockPlayback, MockPlaybackParams,
    Pacing, StopDelays, VirtualClock, WAV_SINK_STOP_RECORDS, WavSink, WavSinkParams,
    inject_wav_sink_stall, reset_wav_sink_delays, wav_sink_delays, wav_sink_stop_delays,
};
use lanmixer_audio::thread_priority::Priority;
use lanmixer_audio::{
    AudioCapture, AudioError, AudioPlayback, BlockInfo, DeviceInfo, StreamFormat, monotonic_ns,
};
use lanmixer_testkit::no_alloc::assert_no_alloc;

const SECOND: u64 = 1_000_000_000;

type Log = Arc<Mutex<Vec<(u64, Vec<f32>)>>>;

/// Starts a capture whose callback records `(timestamp, samples)`.
fn recording_capture(params: &MockCaptureParams, clock: &VirtualClock) -> (MockCapture, Log) {
    let mut cap = MockCapture::new(params, &Pacing::Virtual(clock.clone())).unwrap();
    let log: Log = Arc::default();
    let l = Arc::clone(&log);
    cap.start(Box::new(move |s, info| {
        l.lock().unwrap().push((info.timestamp_ns, s.to_vec()));
    }))
    .unwrap();
    (cap, log)
}

fn run_capture(params: &MockCaptureParams, duration_ns: u64) -> Vec<(u64, Vec<f32>)> {
    let clock = VirtualClock::new();
    let (_cap, log) = recording_capture(params, &clock);
    clock.run_for(duration_ns);
    log.lock().unwrap().clone()
}

fn ns_per_frame(rate: u32, drift_ppm: f64) -> f64 {
    1e9 / (f64::from(rate) * (1.0 + drift_ppm * 1e-6))
}

fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("lanmixer-audio-tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("{name}-{}.wav", std::process::id()))
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}

// ---- Traits and types -------------------------------------------------------

#[test]
fn trait_objects_and_types() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let cap: Box<dyn AudioCapture + Send> =
        Box::new(MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap());
    let play: Box<dyn AudioPlayback + Send> =
        Box::new(MockPlayback::new(&MockPlaybackParams::default(), &pacing).unwrap());
    assert_eq!(
        cap.format(),
        StreamFormat {
            sample_rate: 48_000,
            channels: 2
        }
    );
    assert_eq!(cap.period_frames(), 480);
    assert_eq!(play.period_frames(), 480);
    assert!(cap.is_default());
    assert!(!cap.name().is_empty() && !cap.id().is_empty());
    assert_eq!(BlockInfo::new(7).timestamp_ns, 7);

    let e = MockCaptureParams {
        block_frames: 2000,
        ..Default::default()
    }
    .validate()
    .unwrap_err();
    assert!(matches!(
        e,
        AudioError::InvalidParameter {
            name: "block_frames",
            ..
        }
    ));
    assert!(
        e.to_string()
            .starts_with("block_frames: 2000 is outside 16..=1920")
    );
}

#[test]
fn lifecycle_start_stop_drop() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let mut cap = MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap();
    let count = Arc::new(AtomicU64::new(0));

    // Stopping a never-started stream is fine; it is then single-use.
    let mut idle = MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap();
    idle.stop().unwrap();
    assert!(matches!(
        idle.start(Box::new(|_, _| {})),
        Err(AudioError::Stopped)
    ));

    let c = Arc::clone(&count);
    cap.start(Box::new(move |_, _| {
        c.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    assert!(matches!(
        cap.start(Box::new(|_, _| {})),
        Err(AudioError::AlreadyStarted)
    ));
    clock.run_for(SECOND / 10);
    assert_eq!(count.load(Ordering::Relaxed), 10);

    cap.stop().unwrap();
    // The callback has been dropped: only the test holds `count` now.
    assert_eq!(Arc::strong_count(&count), 1);
    assert_eq!(clock.run_for(SECOND), 0);
    assert_eq!(count.load(Ordering::Relaxed), 10);
    cap.stop().unwrap();
    assert!(matches!(
        cap.start(Box::new(|_, _| {})),
        Err(AudioError::Stopped)
    ));

    // Drop while running: no further callbacks.
    let mut play = MockPlayback::new(&MockPlaybackParams::default(), &pacing).unwrap();
    let c = Arc::clone(&count);
    play.start(Box::new(move |out, _| {
        out.fill(0.0);
        c.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    clock.run_for(SECOND / 100);
    let before = count.load(Ordering::Relaxed);
    assert!(before > 10);
    drop(play);
    assert_eq!(Arc::strong_count(&count), 1);
    assert_eq!(clock.run_for(SECOND), 0);
    assert_eq!(count.load(Ordering::Relaxed), before);
}

#[test]
fn stop_from_another_callback() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let cap = Arc::new(Mutex::new(
        MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap(),
    ));
    let count = Arc::new(AtomicU64::new(0));
    let c = Arc::clone(&count);
    cap.lock()
        .unwrap()
        .start(Box::new(move |_, _| {
            c.fetch_add(1, Ordering::Relaxed);
        }))
        .unwrap();
    let mut play = MockPlayback::new(&MockPlaybackParams::default(), &pacing).unwrap();
    let cap2 = Arc::clone(&cap);
    play.start(Box::new(move |out, info| {
        out.fill(0.0);
        if info.timestamp_ns == 50_000_000 {
            cap2.lock().unwrap().stop().unwrap();
        }
    }))
    .unwrap();
    clock.run_for(SECOND / 10);
    // Captures at 10..=50 ms fire (capture before playback at 50 ms).
    assert_eq!(count.load(Ordering::Relaxed), 5);
}

#[test]
#[should_panic(expected = "stop() called from inside the stream's own callback")]
fn stop_from_own_callback_panics_instead_of_hanging() {
    let clock = VirtualClock::new();
    let cap = Arc::new(Mutex::new(
        MockCapture::new(
            &MockCaptureParams::default(),
            &Pacing::Virtual(clock.clone()),
        )
        .unwrap(),
    ));
    let me = Arc::clone(&cap);
    cap.lock()
        .unwrap()
        .start(Box::new(move |_, _| {
            let _ = me.lock().unwrap().stop();
        }))
        .unwrap();
    clock.run_for(SECOND);
}

#[test]
#[should_panic(expected = "start() called from inside the stream's own callback")]
fn start_from_own_callback_panics_instead_of_hanging() {
    let clock = VirtualClock::new();
    let cap = Arc::new(Mutex::new(
        MockCapture::new(
            &MockCaptureParams::default(),
            &Pacing::Virtual(clock.clone()),
        )
        .unwrap(),
    ));
    let me = Arc::clone(&cap);
    cap.lock()
        .unwrap()
        .start(Box::new(move |_, _| {
            let _ = me.lock().unwrap().start(Box::new(|_, _| {}));
        }))
        .unwrap();
    clock.run_for(SECOND);
}

#[test]
#[should_panic(expected = "set_output_tap() called from inside the stream's own callback")]
fn set_tap_from_own_callback_panics_instead_of_hanging() {
    let clock = VirtualClock::new();
    let play = Arc::new(Mutex::new(
        MockPlayback::new(
            &MockPlaybackParams::default(),
            &Pacing::Virtual(clock.clone()),
        )
        .unwrap(),
    ));
    let me = Arc::clone(&play);
    play.lock()
        .unwrap()
        .start(Box::new(move |out, _| {
            out.fill(0.0);
            me.lock().unwrap().set_output_tap(Box::new(|_, _| {}));
        }))
        .unwrap();
    clock.run_for(SECOND);
}

#[test]
fn playback_started_at_now_fires_on_run_until_now() {
    let clock = VirtualClock::new();
    clock.run_until(1234);
    let mut play = MockPlayback::new(
        &MockPlaybackParams::default(),
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    let stamps = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&stamps);
    play.start(Box::new(move |out, i| {
        out.fill(0.0);
        s.lock().unwrap().push(i.timestamp_ns);
    }))
    .unwrap();
    assert_eq!(clock.run_until(clock.now_ns()), 1, "block due at now fires");
    assert_eq!(*stamps.lock().unwrap(), vec![1234]);
    assert_eq!(clock.run_until(clock.now_ns()), 0, "and only once");
    assert_eq!(clock.run_until(0), 0, "an earlier target fires nothing");
    assert_eq!(clock.now_ns(), 1234, "and does not move time backwards");
}

#[test]
#[should_panic(expected = "re-entrantly")]
fn reentrant_run_panics() {
    let clock = VirtualClock::new();
    let inner = clock.clone();
    let mut cap = MockCapture::new(
        &MockCaptureParams::default(),
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    cap.start(Box::new(move |_, _| {
        inner.run_for(1);
    }))
    .unwrap();
    clock.run_for(SECOND);
}

// ---- Parameter validation ---------------------------------------------------

#[test]
fn capture_params_ranges() {
    let ok = MockCaptureParams::default();
    assert!(ok.validate().is_ok());
    let bad = |p: MockCaptureParams, name: &str| match p.validate() {
        Err(AudioError::InvalidParameter { name: n, .. }) => assert_eq!(n, name, "{p:?}"),
        other => panic!("{p:?}: expected {name} error, got {other:?}"),
    };
    let good = |p: MockCaptureParams| assert!(p.validate().is_ok(), "{p:?}");

    for rate in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000] {
        good(MockCaptureParams {
            sample_rate: rate,
            ..ok
        });
    }
    for rate in [0, 8_000, 32_000, 47_999, 384_000] {
        bad(
            MockCaptureParams {
                sample_rate: rate,
                ..ok
            },
            "sample_rate",
        );
    }
    good(MockCaptureParams { channels: 1, ..ok });
    bad(MockCaptureParams { channels: 0, ..ok }, "channels");
    bad(MockCaptureParams { channels: 3, ..ok }, "channels");
    for f in [1.0, 20_000.0] {
        good(MockCaptureParams {
            frequency_hz: f,
            ..ok
        });
    }
    for f in [0.99, 20_000.1, f64::NAN, f64::INFINITY] {
        bad(
            MockCaptureParams {
                frequency_hz: f,
                ..ok
            },
            "frequency_hz",
        );
    }
    for l in [-120.0, 0.0] {
        good(MockCaptureParams {
            level_dbfs: l,
            ..ok
        });
    }
    for l in [-120.1, 0.1, f64::NAN] {
        bad(
            MockCaptureParams {
                level_dbfs: l,
                ..ok
            },
            "level_dbfs",
        );
    }
    for d in [-1000.0, 1000.0] {
        good(MockCaptureParams { drift_ppm: d, ..ok });
    }
    for d in [-1000.1, 1000.1, f64::NAN] {
        bad(MockCaptureParams { drift_ppm: d, ..ok }, "drift_ppm");
    }
    // block_frames: 16-4096 and <= 40 ms.
    for (rate, max) in [
        (44_100, 1764),
        (48_000, 1920),
        (88_200, 3528),
        (96_000, 3840),
        (176_400, 4096),
        (192_000, 4096),
    ] {
        good(MockCaptureParams {
            sample_rate: rate,
            block_frames: 16,
            ..ok
        });
        good(MockCaptureParams {
            sample_rate: rate,
            block_frames: max,
            ..ok
        });
        bad(
            MockCaptureParams {
                sample_rate: rate,
                block_frames: max + 1,
                ..ok
            },
            "block_frames",
        );
        bad(
            MockCaptureParams {
                sample_rate: rate,
                block_frames: 15,
                ..ok
            },
            "block_frames",
        );
    }
    good(MockCaptureParams {
        jitter_ns: 40_000_000,
        ..ok
    });
    bad(
        MockCaptureParams {
            jitter_ns: 40_000_001,
            ..ok
        },
        "jitter_ns",
    );
    // Constructors reject too.
    let clock = Pacing::Virtual(VirtualClock::new());
    assert!(
        MockCapture::new(
            &MockCaptureParams {
                block_frames: 4097,
                ..ok
            },
            &clock
        )
        .is_err()
    );
}

#[test]
fn playback_and_wav_params_ranges() {
    let pacing = Pacing::Virtual(VirtualClock::new());
    let ok = MockPlaybackParams::default();
    for ch in [1, 32] {
        assert!(MockPlayback::new(&MockPlaybackParams { channels: ch, ..ok }, &pacing).is_ok());
    }
    for p in [
        MockPlaybackParams { channels: 0, ..ok },
        MockPlaybackParams { channels: 33, ..ok },
        MockPlaybackParams {
            sample_rate: 22_050,
            ..ok
        },
        MockPlaybackParams {
            block_frames: 1921,
            ..ok
        },
        MockPlaybackParams {
            block_frames: 15,
            ..ok
        },
        MockPlaybackParams {
            drift_ppm: 2000.0,
            ..ok
        },
        MockPlaybackParams {
            jitter_ns: u64::MAX,
            ..ok
        },
    ] {
        assert!(MockPlayback::new(&p, &pacing).is_err(), "{p:?}");
    }

    let path = temp_path("invalid-params");
    let _ = std::fs::remove_file(&path);
    for (rate, frames) in [(48_000, 1921), (44_100, 1765), (48_000, 15), (12_345, 480)] {
        let r = WavSink::open(
            WavSinkParams {
                path: path.clone(),
                sample_rate: rate,
                block_frames: frames,
            },
            &pacing,
        );
        assert!(
            matches!(r, Err(AudioError::InvalidParameter { .. })),
            "{rate} {frames}"
        );
    }
    assert!(!path.exists(), "invalid params must not create the file");
    assert!(
        WavSink::open(
            WavSinkParams {
                path: PathBuf::new(),
                sample_rate: 48_000,
                block_frames: 480
            },
            &pacing
        )
        .is_err()
    );
}

// ---- Virtual clock and scheduler --------------------------------------------

#[test]
fn virtual_clock_basics() {
    let clock = VirtualClock::new();
    assert_eq!(clock.now_ns(), 0);
    assert_eq!(clock.run_for(5), 0);
    assert_eq!(clock.now_ns(), 5);
    clock.run_until(3);
    assert_eq!(clock.now_ns(), 5, "time never moves backwards");
    let other = clock.clone();
    other.run_until(100);
    assert_eq!(clock.now_ns(), 100, "clones share one timeline");

    // A stream started later is scheduled from the current time, and
    // `now_ns` inside a callback equals the block timestamp.
    let (_cap, log) = recording_capture(&MockCaptureParams::default(), &clock);
    let inner = clock.clone();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    let mut cap2 = MockCapture::new(
        &MockCaptureParams::default(),
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    cap2.start(Box::new(move |_, info| {
        s.lock().unwrap().push((info.timestamp_ns, inner.now_ns()));
    }))
    .unwrap();
    assert_eq!(clock.run_until(100 + 10_000_000), 2);
    assert_eq!(log.lock().unwrap()[0].0, 10_000_100);
    assert_eq!(*seen.lock().unwrap(), vec![(10_000_100, 10_000_100)]);
    assert_eq!(clock.now_ns(), 10_000_100);
}

#[test]
fn tie_break_is_capture_first_then_creation_order() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let order = Arc::new(Mutex::new(Vec::new()));
    // Created in the order: playback, capture A, capture B. All 480 frames
    // at 48 kHz: captures at (k+1)*10 ms, playback at k*10 ms.
    let mut play = MockPlayback::new(&MockPlaybackParams::default(), &pacing).unwrap();
    let mut a = MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap();
    let mut b = MockCapture::new(&MockCaptureParams::default(), &pacing).unwrap();
    let o = Arc::clone(&order);
    play.start(Box::new(move |out, i| {
        out.fill(0.0);
        o.lock().unwrap().push(("P", i.timestamp_ns));
    }))
    .unwrap();
    // Start B before A: creation order, not start order, breaks ties.
    let o = Arc::clone(&order);
    b.start(Box::new(move |_, i| {
        o.lock().unwrap().push(("B", i.timestamp_ns))
    }))
    .unwrap();
    let o = Arc::clone(&order);
    a.start(Box::new(move |_, i| {
        o.lock().unwrap().push(("A", i.timestamp_ns))
    }))
    .unwrap();
    clock.run_until(20_000_000);
    let ms = 1_000_000;
    assert_eq!(
        *order.lock().unwrap(),
        vec![
            ("P", 0),
            ("A", 10 * ms),
            ("B", 10 * ms),
            ("P", 10 * ms),
            ("A", 20 * ms),
            ("B", 20 * ms),
            ("P", 20 * ms),
        ]
    );
}

/// Records the order of capture and render events and compares it with an
/// independent merge of the expected schedules.
fn check_interleave(capture_frames: u32, render_frames: u32) {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            block_frames: capture_frames,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    let mut play = MockPlayback::new(
        &MockPlaybackParams {
            block_frames: render_frames,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    // Capture counts frames; render checks it sees every capture due at or
    // before its own instant.
    let captured = Arc::new(AtomicU64::new(0));
    let (e, c) = (Arc::clone(&events), Arc::clone(&captured));
    play.start(Box::new(move |out, i| {
        assert_eq!(out.len(), render_frames as usize * 2);
        out.fill(0.0);
        e.lock()
            .unwrap()
            .push((i.timestamp_ns, 1u8, c.load(Ordering::Relaxed)));
    }))
    .unwrap();
    let (e, c) = (Arc::clone(&events), Arc::clone(&captured));
    cap.start(Box::new(move |s, i| {
        assert_eq!(s.len(), capture_frames as usize * 2);
        let n = c.fetch_add(s.len() as u64 / 2, Ordering::Relaxed) + s.len() as u64 / 2;
        e.lock().unwrap().push((i.timestamp_ns, 0u8, n));
    }))
    .unwrap();

    let horizon = SECOND / 2;
    clock.run_until(horizon);

    // Independent expectation in integer math (48 kHz, no drift).
    let at = |frames: u64| (frames * SECOND + 24_000) / 48_000;
    let mut expected = Vec::new();
    for k in 0.. {
        let t = at((k + 1) * u64::from(capture_frames));
        if t > horizon {
            break;
        }
        expected.push((t, 0u8));
    }
    for k in 0.. {
        let t = at(k * u64::from(render_frames));
        if t > horizon {
            break;
        }
        expected.push((t, 1u8));
    }
    expected.sort_unstable();
    let got = events.lock().unwrap().clone();
    let got_order: Vec<(u64, u8)> = got.iter().map(|&(t, kind, _)| (t, kind)).collect();
    assert_eq!(got_order, expected);
    // Each render sees exactly the frames captured at or before it.
    for &(t, kind, n) in &got {
        if kind == 1 {
            let due = expected
                .iter()
                .filter(|&&(tc, k)| k == 0 && tc <= t)
                .count() as u64;
            assert_eq!(n, due * u64::from(capture_frames), "render at {t}");
        }
    }
}

#[test]
fn interleave_capture_480_render_128() {
    check_interleave(480, 128);
}

#[test]
fn interleave_capture_48_render_1024() {
    check_interleave(48, 1024);
}

// ---- Determinism, timing and samples ----------------------------------------

#[test]
fn same_seed_is_bit_identical_and_seed_changes_jitter() {
    let p = MockCaptureParams {
        jitter_ns: 3_000_000,
        drift_ppm: 37.5,
        block_frames: 128,
        seed: 1234,
        ..Default::default()
    };
    let a = run_capture(&p, SECOND);
    let b = run_capture(&p, SECOND);
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len());
    for ((ta, sa), (tb, sb)) in a.iter().zip(&b) {
        assert_eq!(ta, tb);
        let bits = |s: &[f32]| s.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(sa), bits(sb));
    }
    let c = run_capture(&MockCaptureParams { seed: 1235, ..p }, SECOND);
    let ta: Vec<u64> = a.iter().map(|x| x.0).collect();
    let tc: Vec<u64> = c.iter().map(|x| x.0).collect();
    assert_ne!(ta, tc, "different seed with jitter must change timestamps");
}

#[test]
fn drift_60s_frame_count_is_computed_not_accumulated() {
    let p = MockCaptureParams {
        drift_ppm: 100.0,
        block_frames: 480,
        ..Default::default()
    };
    let clock = VirtualClock::new();
    let mut cap = MockCapture::new(&p, &Pacing::Virtual(clock.clone())).unwrap();
    let frames = Arc::new(AtomicU64::new(0));
    let stamps = Arc::new(Mutex::new(Vec::with_capacity(7000)));
    let (f, s) = (Arc::clone(&frames), Arc::clone(&stamps));
    cap.start(Box::new(move |x, i| {
        f.fetch_add(x.len() as u64 / 2, Ordering::Relaxed);
        s.lock().unwrap().push(i.timestamp_ns);
    }))
    .unwrap();
    clock.run_for(60 * SECOND);
    let n = frames.load(Ordering::Relaxed);
    let expected: u64 = 2_880_288; // 48000 * 60 * 1.0001
    assert!(n.abs_diff(expected) <= 480, "{n} frames");

    // Every timestamp is exactly the closed-form ideal for its block.
    let npf = ns_per_frame(48_000, 100.0);
    for (k, &t) in stamps.lock().unwrap().iter().enumerate() {
        let ideal = ((k as f64 + 1.0) * 480.0 * npf).round() as u64;
        assert_eq!(t, ideal, "block {k}");
    }
}

#[test]
fn drift_60s_at_block_48_is_exact() {
    // 48 kHz at +100 ppm is exactly 48,004.8 frames/s, so 60 s is exactly
    // 2,880,288 frames = 60,006 blocks of 48, the last one completing at
    // exactly 60 s (fired, since run_until includes its target).
    let p = MockCaptureParams {
        drift_ppm: 100.0,
        block_frames: 48,
        ..Default::default()
    };
    let clock = VirtualClock::new();
    let mut cap = MockCapture::new(&p, &Pacing::Virtual(clock.clone())).unwrap();
    let frames = Arc::new(AtomicU64::new(0));
    let last = Arc::new(AtomicU64::new(0));
    let (f, l) = (Arc::clone(&frames), Arc::clone(&last));
    cap.start(Box::new(move |x, i| {
        f.fetch_add(x.len() as u64 / 2, Ordering::Relaxed);
        l.store(i.timestamp_ns, Ordering::Relaxed);
    }))
    .unwrap();
    assert_eq!(clock.run_for(60 * SECOND), 60_006);
    assert_eq!(frames.load(Ordering::Relaxed), 2_880_288);
    assert_eq!(last.load(Ordering::Relaxed), 60 * SECOND);
}

#[test]
fn variable_capture_blocks() {
    let fixed = MockCaptureParams {
        drift_ppm: 20.0,
        seed: 11,
        ..Default::default()
    };
    let p = MockCaptureParams {
        block_sizes: BlockSizes::Variable {
            min_frames: 1,
            max_frames: 6000,
        },
        ..fixed
    };
    let clock = VirtualClock::new();
    let (cap, log) = recording_capture(&p, &clock);
    assert_eq!(cap.period_frames(), 480, "nominal period is unchanged");
    clock.run_for(10 * SECOND);
    let blocks = log.lock().unwrap().clone();

    // Lengths vary, include short and over-long blocks (> 4096 frames), and
    // timestamps follow the closed form over the cumulative frame position.
    let npf = ns_per_frame(48_000, 20.0);
    let (mut frame, mut short, mut long) = (0u64, 0, 0);
    for (t, s) in &blocks {
        assert!(!s.is_empty() && s.len().is_multiple_of(2));
        let len = s.len() as u64 / 2;
        assert!((1..=6000).contains(&len), "{len}");
        short += usize::from(len < 480);
        long += usize::from(len > 4096);
        frame += len;
        assert_eq!(*t, (frame as f64 * npf).round() as u64);
    }
    assert!(short > 0 && long > 0, "short {short}, long {long}");

    // Samples are continuous across blocks: the same seed gives the same
    // sine as a fixed-block run.
    let bits = |b: &[(u64, Vec<f32>)]| -> Vec<u32> {
        b.iter()
            .flat_map(|(_, s)| s.iter().map(|x| x.to_bits()))
            .collect()
    };
    let var = bits(&blocks);
    let reference = bits(&run_capture(&fixed, 11 * SECOND));
    assert!(reference.len() >= var.len());
    assert_eq!(var[..], reference[..var.len()]);

    // Deterministic.
    assert_eq!(run_capture(&p, 10 * SECOND), blocks);
    // Out-of-range variable sizes are rejected.
    for (min_frames, max_frames) in [(0, 10), (11, 10), (1, 16_385)] {
        let bad = MockCaptureParams {
            block_sizes: BlockSizes::Variable {
                min_frames,
                max_frames,
            },
            ..fixed
        };
        assert!(
            matches!(
                bad.validate(),
                Err(AudioError::InvalidParameter {
                    name: "block_sizes",
                    ..
                })
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn variable_playback_blocks_are_allocation_free() {
    let jitter = 200_000;
    let clock = VirtualClock::new();
    let mut play = MockPlayback::new(
        &MockPlaybackParams {
            channels: 3,
            block_frames: 128,
            block_sizes: BlockSizes::Variable {
                min_frames: 16,
                max_frames: 6000,
            },
            jitter_ns: jitter,
            seed: 3,
            ..Default::default()
        },
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    assert_eq!(play.period_frames(), 128);
    let log = Arc::new(Mutex::new(Vec::with_capacity(10_000)));
    let unwritten = Arc::new(AtomicU64::new(0));
    let (l, u) = (Arc::clone(&log), Arc::clone(&unwritten));
    play.set_output_tap(Box::new(move |x, i| {
        u.fetch_add(
            x.iter().filter(|v| v.to_bits() != 0.5f32.to_bits()).count() as u64,
            Ordering::Relaxed,
        );
        l.lock().unwrap().push((i.timestamp_ns, x.len()));
    }));
    play.start(Box::new(|out, _| out.fill(0.5))).unwrap();
    clock.run_for(SECOND / 10); // warm-up
    let fired = assert_no_alloc(|| clock.run_for(5 * SECOND));
    assert!(fired > 20, "{fired}");
    assert_eq!(unwritten.load(Ordering::Relaxed), 0);

    let npf = ns_per_frame(48_000, 0.0);
    let (mut frame, mut prev, mut short, mut long) = (0u64, 0, 0, 0);
    for &(t, len) in log.lock().unwrap().iter() {
        assert!(len.is_multiple_of(3));
        let len = len as u64 / 3;
        assert!((16..=6000).contains(&len), "{len}");
        short += usize::from(len < 128);
        long += usize::from(len > 4096);
        let ideal = (frame as f64 * npf).round() as u64;
        assert!(
            t >= ideal && t <= ideal + jitter && t >= prev,
            "block at {t}"
        );
        prev = t;
        frame += len;
    }
    assert!(short > 0 && long > 0, "short {short}, long {long}");
}

#[test]
fn virtual_playback_buffer_is_prefilled_with_nan() {
    let clock = VirtualClock::new();
    let mut play = MockPlayback::new(
        &MockPlaybackParams::default(),
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    let all_nan_on_entry = Arc::new(AtomicBool::new(true));
    let nan_in_tap = Arc::new(AtomicU64::new(0));
    let (e, n) = (Arc::clone(&all_nan_on_entry), Arc::clone(&nan_in_tap));
    play.set_output_tap(Box::new(move |x, _| {
        n.fetch_add(
            x.iter().filter(|v| v.is_nan()).count() as u64,
            Ordering::Relaxed,
        );
    }));
    // An under-filling render callback: writes only the first half.
    play.start(Box::new(move |out, _| {
        if !out.iter().all(|v| v.is_nan()) {
            e.store(false, Ordering::Relaxed);
        }
        let half = out.len() / 2;
        out[..half].fill(0.0);
    }))
    .unwrap();
    assert_eq!(clock.run_until(0), 1);
    assert!(all_nan_on_entry.load(Ordering::Relaxed));
    assert_eq!(nan_in_tap.load(Ordering::Relaxed), 480, "unwritten half");
}

#[test]
fn jitter_moves_timestamps_only() {
    let base = MockCaptureParams {
        block_frames: 64,
        drift_ppm: -250.0,
        seed: 99,
        ..Default::default()
    };
    let jitter = 2_000_000; // > one 64-frame block (1.33 ms): forces clamping
    let plain = run_capture(&base, 2 * SECOND);
    let jittered = run_capture(
        &MockCaptureParams {
            jitter_ns: jitter,
            ..base
        },
        2 * SECOND + jitter,
    );
    assert!(jittered.len() >= plain.len());
    let npf = ns_per_frame(48_000, -250.0);
    let mut prev = 0;
    let mut moved = 0;
    for (k, ((tp, sp), (tj, sj))) in plain.iter().zip(&jittered).enumerate() {
        let ideal = ((k as f64 + 1.0) * 64.0 * npf).round() as u64;
        assert_eq!(*tp, ideal);
        assert!(*tj >= ideal && *tj <= ideal + jitter, "block {k}");
        assert!(*tj >= prev, "monotone");
        prev = *tj;
        moved += usize::from(tj != tp);
        assert_eq!(sp, sj, "samples unchanged by jitter");
    }
    assert!(moved > plain.len() / 2);
}

#[test]
fn sine_samples_match_formula() {
    let p = MockCaptureParams {
        channels: 2,
        frequency_hz: 1000.0,
        level_dbfs: -6.0,
        block_frames: 100,
        seed: 5,
        ..Default::default()
    };
    let blocks = run_capture(&p, SECOND / 10);
    let samples: Vec<f32> = blocks.iter().flat_map(|b| b.1.iter().copied()).collect();
    assert_eq!(samples.len(), 4800 * 2);
    let amp = 10f64.powf(-6.0 / 20.0);
    // 1 kHz at 48 kHz has a 48-frame period.
    let (frames, rest) = samples.as_chunks::<2>();
    assert!(rest.is_empty());
    for (n, [l, r]) in frames.iter().enumerate() {
        assert_eq!(l.to_bits(), r.to_bits(), "channels identical");
        assert!(f64::from(*l).abs() <= amp + 1e-6);
        if n >= 48 {
            assert!((l - frames[n - 48][0]).abs() < 1e-5);
        }
    }
    let peak = samples.iter().fold(0f32, |m, x| m.max(x.abs()));
    assert!((f64::from(peak) - amp).abs() < 0.01);
}

// ---- Performance and RT ------------------------------------------------------

#[test]
fn sixty_virtual_seconds_run_fast() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            block_frames: 48,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    let mut play = MockPlayback::new(
        &MockPlaybackParams {
            block_frames: 128,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    let sum = Arc::new(AtomicU64::new(0));
    let s = Arc::clone(&sum);
    cap.start(Box::new(move |x, _| {
        s.fetch_add(x.len() as u64, Ordering::Relaxed);
    }))
    .unwrap();
    play.start(Box::new(|out, _| out.fill(0.25))).unwrap();
    let t = Instant::now();
    let fired = clock.run_for(60 * SECOND);
    let elapsed = t.elapsed();
    assert_eq!(fired, 60_000 + 22_501);
    assert_eq!(sum.load(Ordering::Relaxed), 2_880_000 * 2);
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
}

#[test]
fn steady_state_stepping_is_allocation_free() {
    let clock = VirtualClock::new();
    let pacing = Pacing::Virtual(clock.clone());
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            jitter_ns: 500_000,
            drift_ppm: 50.0,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    let mut play = MockPlayback::new(
        &MockPlaybackParams {
            block_frames: 128,
            channels: 8,
            jitter_ns: 100_000,
            ..Default::default()
        },
        &pacing,
    )
    .unwrap();
    let wav_path = temp_path("no-alloc");
    let mut wav = WavSink::open(
        WavSinkParams {
            path: wav_path.clone(),
            sample_rate: 48_000,
            block_frames: 256,
        },
        &pacing,
    )
    .unwrap();
    let level = Arc::new(AtomicU64::new(0));
    let l = Arc::clone(&level);
    cap.start(Box::new(move |x, _| {
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        l.store(u64::from(peak.to_bits()), Ordering::Relaxed);
    }))
    .unwrap();
    let taps = Arc::new(AtomicU64::new(0));
    let t = Arc::clone(&taps);
    play.set_output_tap(Box::new(move |x, _| {
        t.fetch_add(x.len() as u64, Ordering::Relaxed);
    }));
    play.start(Box::new(|out, _| out.fill(0.1))).unwrap();
    wav.start(Box::new(|out, _| out.fill(-0.1))).unwrap();

    clock.run_for(SECOND / 10); // warm-up
    let fired = assert_no_alloc(|| clock.run_for(SECOND));
    assert!(fired > 500);
    assert!(taps.load(Ordering::Relaxed) > 0);
    assert_ne!(level.load(Ordering::Relaxed), 0);
    wav.stop().unwrap();
    let _ = std::fs::remove_file(wav_path);
}

// ---- WAV sink ----------------------------------------------------------------

#[test]
fn wav_sink_writes_and_finalizes_header() {
    let path = temp_path("virtual");
    let clock = VirtualClock::new();
    let mut sink = WavSink::open(
        WavSinkParams {
            path: path.clone(),
            sample_rate: 44_100,
            block_frames: 441,
        },
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    assert_eq!(
        sink.format(),
        StreamFormat {
            sample_rate: 44_100,
            channels: 2
        }
    );
    assert_eq!(sink.period_frames(), 441);
    assert_eq!(sink.id(), path.display().to_string());

    // Header on open, with placeholder sizes.
    let header = std::fs::read(&path).unwrap();
    assert_eq!(header.len(), 58);
    assert_eq!(&header[0..4], b"RIFF");
    assert_eq!(u32_at(&header, 54), 0);

    let mut block = 0u32;
    sink.start(Box::new(move |out, _| {
        for (i, [l, r]) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            *l = block as f32;
            *r = -(i as f32);
        }
        block += 1;
    }))
    .unwrap();
    // Blocks at 0, 10, ..., 90 ms: 10 blocks.
    clock.run_until(95_000_000);
    sink.stop().unwrap();

    let b = std::fs::read(&path).unwrap();
    let frames = 10 * 441;
    let data = frames * 2 * 4;
    assert_eq!(b.len(), 58 + data);
    assert_eq!(&b[0..4], b"RIFF");
    assert_eq!(u32_at(&b, 4) as usize, b.len() - 8);
    assert_eq!(&b[8..16], b"WAVEfmt ");
    assert_eq!(u32_at(&b, 16), 18);
    assert_eq!(u16_at(&b, 20), 3, "IEEE float");
    assert_eq!(u16_at(&b, 22), 2, "channels");
    assert_eq!(u32_at(&b, 24), 44_100);
    assert_eq!(u32_at(&b, 28), 44_100 * 8, "byte rate");
    assert_eq!(u16_at(&b, 32), 8, "block align");
    assert_eq!(u16_at(&b, 34), 32, "bits");
    assert_eq!(u16_at(&b, 36), 0, "cbSize");
    assert_eq!(&b[38..42], b"fact");
    assert_eq!(u32_at(&b, 42), 4);
    assert_eq!(u32_at(&b, 46) as usize, frames);
    assert_eq!(&b[50..54], b"data");
    assert_eq!(u32_at(&b, 54) as usize, data);
    let sample = |i: usize| f32::from_le_bytes(b[58 + i * 4..62 + i * 4].try_into().unwrap());
    assert_eq!(sample(0), 0.0);
    assert_eq!(sample(3), -1.0);
    let last_frame = frames - 1;
    assert_eq!(sample(last_frame * 2), 9.0);
    assert_eq!(sample(last_frame * 2 + 1), -440.0);
    let _ = std::fs::remove_file(path);
}

#[test]
fn wav_sink_drop_finalizes() {
    let path = temp_path("drop");
    let clock = VirtualClock::new();
    let mut sink = WavSink::open(
        WavSinkParams {
            path: path.clone(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    sink.start(Box::new(|out, _| out.fill(0.5))).unwrap();
    clock.run_until(5_000_000); // one block at t = 0
    drop(sink);
    let b = std::fs::read(&path).unwrap();
    assert_eq!(u32_at(&b, 54), 480 * 8);
    assert_eq!(u32_at(&b, 4) as usize, b.len() - 8);
    let _ = std::fs::remove_file(path);
}

// ---- Wall-clock driver (smoke) ----------------------------------------------

/// Generous bound for the wall-clock smoke tests. They wait for a condition
/// instead of sleeping a fixed time, so a loaded machine that starves the
/// driver thread only makes them slower; the bound only stops a broken
/// driver from hanging the run.
const WALL_DEADLINE: Duration = Duration::from_secs(30);

/// Polls `cond` every 2 ms until it holds; panics after [`WALL_DEADLINE`].
fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(
            start.elapsed() < WALL_DEADLINE,
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn wall_clock_variable_blocks() {
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            block_sizes: BlockSizes::Variable {
                min_frames: 16,
                max_frames: 480,
            },
            seed: 5,
            ..Default::default()
        },
        &Pacing::WallClock,
    )
    .unwrap();
    let blocks = Arc::new(Mutex::new(Vec::new()));
    let b = Arc::clone(&blocks);
    cap.start(Box::new(move |x, i| {
        b.lock().unwrap().push((i.timestamp_ns, x.len() / 2));
    }))
    .unwrap();
    wait_until("three blocks of varying length", || {
        let b = blocks.lock().unwrap();
        b.len() >= 3 && b.iter().any(|&(_, n)| n != b[0].1)
    });
    cap.stop().unwrap();

    let blocks = blocks.lock().unwrap();
    assert!(blocks.len() >= 3, "{} blocks", blocks.len());
    assert!(blocks.iter().all(|&(_, n)| (16..=480).contains(&n)));
    assert!(
        blocks.iter().any(|&(_, n)| n != blocks[0].1),
        "lengths vary"
    );
    assert!(blocks.is_sorted_by_key(|&(t, _)| t));
}

#[test]
fn wall_clock_driver_smoke() {
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            block_frames: 240,
            drift_ppm: 1000.0,
            ..Default::default()
        },
        &Pacing::WallClock,
    )
    .unwrap();
    let path = temp_path("wall");
    let mut sink = WavSink::open(
        WavSinkParams {
            path: path.clone(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::WallClock,
    )
    .unwrap();

    let stamps = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&stamps);
    let thread = Arc::new(Mutex::new(None));
    let th = Arc::clone(&thread);
    let started = Instant::now();
    cap.start(Box::new(move |x, i| {
        assert_eq!(x.len(), 480);
        s.lock().unwrap().push(i.timestamp_ns);
        *th.lock().unwrap() = Some(std::thread::current().id());
    }))
    .unwrap();
    let sink_blocks = Arc::new(AtomicU64::new(0));
    let sb = Arc::clone(&sink_blocks);
    sink.start(Box::new(move |out, _| {
        out.fill(0.25);
        sb.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    wait_until("capture and sink blocks", || {
        stamps.lock().unwrap().len() >= 3 && sink_blocks.load(Ordering::Relaxed) >= 1
    });
    cap.stop().unwrap();
    let elapsed = started.elapsed();
    sink.stop().unwrap();

    let n = stamps.lock().unwrap().len();
    // The driver never fires a block before its deadline (a late wake-up
    // only delivers the overdue ones), so the count is bounded by the
    // elapsed time: 240-frame blocks at 48 kHz + 1000 ppm are 4.995 ms
    // apart. This holds however loaded the machine is.
    let max = elapsed.as_nanos() / 4_990_000 + 1;
    assert!(n >= 3 && n as u128 <= max, "{n} blocks in {elapsed:?}");
    assert!(stamps.lock().unwrap().is_sorted());
    assert_ne!(
        thread.lock().unwrap().unwrap(),
        std::thread::current().id(),
        "callbacks run on the driver thread"
    );
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(stamps.lock().unwrap().len(), n, "no callbacks after stop");

    let b = std::fs::read(&path).unwrap();
    let data = u32_at(&b, 54) as usize;
    assert!(data > 0 && data.is_multiple_of(480 * 8), "{data}");
    assert_eq!(b.len(), 58 + data);
    assert_eq!(f32::from_le_bytes(b[58..62].try_into().unwrap()), 0.25);
    let _ = std::fs::remove_file(path);
}

/// Story 36c322: a wall-clock capture with `elevate: true` (the client's
/// mock capture) delivers like one without: at least 20 blocks in 400 ms,
/// never before a block's deadline, timestamps non-decreasing, on a thread
/// of its own. The default stays `false`, so no other test's timing changes.
#[test]
fn mock_capture_elevate_flag_keeps_delivery() {
    assert!(!MockCaptureParams::default().elevate);
    let mut cap = MockCapture::new(
        &MockCaptureParams {
            elevate: true,
            ..Default::default()
        },
        &Pacing::WallClock,
    )
    .unwrap();
    let stamps = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&stamps);
    let thread = Arc::new(Mutex::new(None));
    let th = Arc::clone(&thread);
    let started = Instant::now();
    cap.start(Box::new(move |x, i| {
        assert_eq!(x.len(), 960);
        s.lock().unwrap().push(i.timestamp_ns);
        *th.lock().unwrap() = Some(std::thread::current().id());
    }))
    .unwrap();
    // Story a567ca: `start` returned only after the driver thread stored
    // its outcome, so the read cannot race it.
    let outcome = cap.driver_priority();
    if cfg!(windows) {
        assert!(
            matches!(outcome, Some(Priority::Elevated | Priority::Failed(_))),
            "{outcome:?}"
        );
    } else {
        assert_eq!(outcome, Some(Priority::Unsupported));
    }
    // 400 ms owe 40 blocks of 10 ms; half of them is the floor.
    std::thread::sleep(Duration::from_millis(400));
    cap.stop().unwrap();
    let elapsed = started.elapsed();

    let stamps = stamps.lock().unwrap();
    let n = stamps.len();
    // Same upper bound as `wall_clock_driver_smoke`: 480-frame blocks at
    // 48 kHz are 10 ms apart and none fires before its deadline.
    let max = elapsed.as_nanos() / 9_990_000 + 1;
    assert!(n >= 20 && n as u128 <= max, "{n} blocks in {elapsed:?}");
    assert!(stamps.is_sorted());
    assert_ne!(
        thread.lock().unwrap().unwrap(),
        std::thread::current().id(),
        "callbacks run on the driver thread"
    );

    // Default params (wall clock, no elevation): no outcome, before or
    // after `start`.
    let mut plain = MockCapture::new(&MockCaptureParams::default(), &Pacing::WallClock).unwrap();
    assert_eq!(plain.driver_priority(), None);
    plain.start(Box::new(|_, _| {})).unwrap();
    assert_eq!(plain.driver_priority(), None);
    plain.stop().unwrap();
    assert_eq!(plain.driver_priority(), None);
}

/// Story 8e80f2: the wall-clock WAV driver times its own blocks, and a stall
/// injected after a file write lands in `output`, while a slow render
/// callback lands in `callback`; neither is mistaken for the other. The
/// overdue blocks after the stall are delivered back to back, so the file
/// still has every frame.
#[test]
fn wav_sink_driver_records_its_delays_by_kind() {
    wav_sink_delays_by_kind("delays", Duration::from_millis(60));
}

/// Story 359f19: the same body with a callback slow enough that the catch-up
/// after it passes block 60 before the test thread can reset the record (as a
/// 460 ms host write did on a CI runner). The wait for the injected stall must
/// count blocks from after the injection, so this passes; with a fixed count
/// of 60 the sink usually stops before any block runs after the reset and
/// `output` is empty (Gate 2: 18 of 20 runs failed that way).
#[test]
fn wav_sink_driver_records_a_stall_after_a_long_catch_up() {
    wav_sink_delays_by_kind("delays-long", Duration::from_millis(550));
}

fn wav_sink_delays_by_kind(tag: &str, slow_callback: Duration) {
    const STALL: Duration = Duration::from_millis(150);
    let path = temp_path(tag);
    let mut sink = WavSink::open(
        WavSinkParams {
            path: path.clone(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::WallClock,
    )
    .unwrap();
    assert_eq!(wav_sink_delays(&path), Some(DriverDelays::default()));
    let blocks = Arc::new(AtomicU64::new(0));
    let b = Arc::clone(&blocks);
    sink.start(Box::new(move |out, _| {
        out.fill(0.25);
        // Block 10 is slow: the server's code, not the host.
        if b.fetch_add(1, Ordering::Relaxed) == 10 {
            std::thread::sleep(slow_callback);
        }
    }))
    .unwrap();
    let t0 = monotonic_ns();
    let until = |n: u64| {
        let t = Instant::now();
        while blocks.load(Ordering::Relaxed) < n {
            assert!(
                t.elapsed() < Duration::from_secs(10),
                "blocks stopped at {n}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    until(30);
    // Block 10 has ended. Read the callback record now: the reset below
    // clears every kind, and a slow callback after the injection must not
    // move `at_ns` out of the range.
    let early = sink.delays();
    let t_read = monotonic_ns();
    let start = t0 - 1;
    eprintln!("{early:?}");
    assert!(early.callback.duration >= slow_callback, "{early:?}");
    assert!((start..t_read).contains(&early.callback.at_ns), "{early:?}");
    // The record keeps only the worst `output`, and a host write of over
    // 150 ms before the injection would hide the stall. Reset after the time
    // stamp, so any `output` that survives was written after it, and the
    // injected block's own `output` is at least `STALL`. One window stays: a
    // `record` racing the reset "may keep its value", so a write longer than
    // the stall that ended just before `injected_at` and is stored just
    // after the reset still fails `at_ns > injected_at`. That needs a host
    // write over 150 ms and a preemption of the driver thread between its
    // clock read and its store at once; accepted, as fixing it needs a
    // driver change.
    let injected_at = monotonic_ns();
    assert!(reset_wav_sink_delays(&path));
    assert!(inject_wav_sink_stall(&path, STALL));
    // Count from after the injection (story 359f19): the callback counts a
    // block before its write and before the driver checks the injection, so
    // any block counted after this read sees it, and the stalled block
    // records after the reset. A fixed count can already be passed by a
    // catch-up after a long write or callback.
    let at_inject = blocks.load(Ordering::Relaxed);
    until(at_inject + 30);
    // Stop first: a running driver can record a new worst `wake` between
    // two readings.
    sink.stop().unwrap();
    let d = sink.delays();
    assert_eq!(wav_sink_delays(&path), Some(d));
    eprintln!("{d:?}");
    assert!(d.output.duration >= STALL, "{d:?}");
    assert!(d.output.at_ns > injected_at, "{d:?}");
    assert!(reset_wav_sink_delays(&path));
    assert_eq!(sink.delays().output, Default::default());
    // No sink after the drop.
    drop(sink);
    assert_eq!(wav_sink_delays(&path), None);
    assert!(!inject_wav_sink_stall(&path, STALL));
    let frames = (std::fs::read(&path).unwrap().len() - 58) / 8;
    assert!(frames >= 60 * 480, "{frames} frames");
    let _ = std::fs::remove_file(path);
}

/// On the virtual clock nothing is recorded or injected.
#[test]
fn virtual_wav_sink_records_no_delays() {
    let path = temp_path("virtual-delays");
    let clock = VirtualClock::new();
    let mut sink = WavSink::open(
        WavSinkParams {
            path: path.clone(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    assert_eq!(wav_sink_delays(&path), None);
    assert!(!inject_wav_sink_stall(&path, Duration::from_secs(1)));
    sink.start(Box::new(|out, _| {
        out.fill(0.0);
        std::thread::sleep(Duration::from_millis(1));
    }))
    .unwrap();
    clock.run_for(SECOND / 10);
    assert_eq!(sink.delays(), DriverDelays::default());
    sink.stop().unwrap();
    let _ = std::fs::remove_file(path);
}

// ---- Stop record (story 11a734) ----------------------------------------------

/// Serializes the tests that read a dropped sink's stop record by path
/// against the one that opens more sinks than the registry keeps records
/// of, which would push those records out.
static STOP_RECORDS: Mutex<()> = Mutex::new(());

fn wall_sink(path: &std::path::Path) -> WavSink {
    WavSink::open(
        WavSinkParams {
            path: path.to_path_buf(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::WallClock,
    )
    .unwrap()
}

/// Polls `blocks` every millisecond until it reaches `n`.
fn wait_blocks(blocks: &AtomicU64, n: u64) {
    wait_until("blocks", || blocks.load(Ordering::Relaxed) >= n);
}

/// The stop record splits the driver join from the finalize, is read the
/// same way from the sink and by path, outlives the sink, and is replaced
/// by a new sink at the same path. The virtual clock records nothing.
#[test]
fn wav_sink_stop_record_splits_join_and_finalize() {
    let _serial = STOP_RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let path = temp_path("stop-record");
    let mut sink = wall_sink(&path);
    assert_eq!(sink.stop_delays(), None);
    assert_eq!(wav_sink_stop_delays(&path), None);
    let blocks = Arc::new(AtomicU64::new(0));
    let b = Arc::clone(&blocks);
    sink.start(Box::new(move |out, _| {
        out.fill(0.25);
        b.fetch_add(1, Ordering::Relaxed);
    }))
    .unwrap();
    wait_blocks(&blocks, 5);
    assert_eq!(sink.stop_delays(), None, "none before the stop");
    let before = monotonic_ns();
    sink.stop().unwrap();
    let after = monotonic_ns();
    let r = sink.stop_delays().expect("a record after the stop");
    eprintln!("stop in {:?}: {r}", Duration::from_nanos(after - before));
    assert_eq!(wav_sink_stop_delays(&path), Some(r));
    assert!((before..=after).contains(&r.requested_ns), "{r:?}");
    assert!(r.join > Duration::ZERO, "{r}");
    assert!(r.driver_exit <= r.join, "{r}");
    let parts = r.join + r.lock + r.flush + r.close;
    assert!(
        parts <= Duration::from_nanos(after - before),
        "{parts:?} of {:?}: {r}",
        Duration::from_nanos(after - before)
    );
    let last = r.last_block.expect("the driver fired blocks");
    assert!(last.start_ns <= last.end_ns, "{r}");
    assert!(
        last.end_ns <= r.requested_ns + r.join.as_nanos() as u64,
        "{r}"
    );
    assert_eq!(
        r.driver,
        sink.delays(),
        "the driver's record, read after the join"
    );
    // A second stop (the drop) leaves the record, and it outlives the sink.
    sink.stop().unwrap();
    assert_eq!(sink.stop_delays(), Some(r));
    drop(sink);
    assert_eq!(wav_sink_stop_delays(&path), Some(r), "kept after the drop");

    // A new sink at the same path replaces it.
    let mut second = wall_sink(&path);
    assert_eq!(wav_sink_stop_delays(&path), None, "replaced at the open");
    second.stop().unwrap();
    let r2 = second.stop_delays().expect("a record");
    assert_ne!(r2, r);
    assert_eq!(r2.last_block, None, "never started: no block");
    assert_eq!(wav_sink_stop_delays(&path), Some(r2));
    drop(second);
    let _ = std::fs::remove_file(&path);

    // The virtual clock records nothing.
    let vpath = temp_path("stop-record-virtual");
    let clock = VirtualClock::new();
    let mut sink = WavSink::open(
        WavSinkParams {
            path: vpath.clone(),
            sample_rate: 48_000,
            block_frames: 480,
        },
        &Pacing::Virtual(clock.clone()),
    )
    .unwrap();
    sink.start(Box::new(|out, _| out.fill(0.0))).unwrap();
    clock.run_for(SECOND / 10);
    sink.stop().unwrap();
    assert_eq!(sink.stop_delays(), None);
    drop(sink);
    assert_eq!(wav_sink_stop_delays(&vpath), None);
    let _ = std::fs::remove_file(vpath);
}

/// A render callback that is still running when the stop is asked shows in
/// the record as a last block that ended after the request, with its
/// callback covering the wait; the join waited for it, not the finalize.
/// Lower bounds only.
#[test]
fn wav_sink_stop_record_names_a_long_callback() {
    const HOLD: Duration = Duration::from_millis(300);
    let path = temp_path("stop-long-callback");
    let mut sink = wall_sink(&path);
    let blocks = Arc::new(AtomicU64::new(0));
    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (b, e, rel) = (
        Arc::clone(&blocks),
        Arc::clone(&entered),
        Arc::clone(&release),
    );
    sink.start(Box::new(move |out, _| {
        out.fill(0.25);
        if b.fetch_add(1, Ordering::Relaxed) == 5 {
            e.store(true, Ordering::Release);
            while !rel.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }))
    .unwrap();
    wait_until("the held callback", || entered.load(Ordering::Acquire));
    let stop_called = monotonic_ns();
    let released_at = Arc::new(AtomicU64::new(0));
    let (rel, at) = (Arc::clone(&release), Arc::clone(&released_at));
    let helper = std::thread::spawn(move || {
        let due = stop_called + HOLD.as_nanos() as u64;
        while monotonic_ns() < due {
            std::thread::sleep(Duration::from_millis(5));
        }
        at.store(monotonic_ns(), Ordering::Release);
        rel.store(true, Ordering::Release);
    });
    sink.stop().unwrap();
    helper.join().unwrap();
    let released = released_at.load(Ordering::Acquire);
    let r = sink.stop_delays().expect("a record");
    eprintln!("{r}");
    let ns = |d: Duration| d.as_nanos() as u64;
    if released >= r.requested_ns {
        let last = r.last_block.expect("the held block");
        assert!(last.end_ns > r.requested_ns, "{r}");
        assert!(last.end_ns >= released, "{r}");
        assert!(
            last.callback >= Duration::from_nanos(released - last.start_ns),
            "{r}"
        );
        assert!(r.requested_ns + ns(r.driver_exit) >= released, "{r}");
        assert!(r.requested_ns + ns(r.join) >= released, "{r}");
    } else {
        eprintln!("the stop came after the release (host stall): block asserts skipped");
    }
    drop(sink);
    let _ = std::fs::remove_file(path);
}

/// A file write that blocks (an injected stall on the block the stop
/// lands in) shows in the record as the last block's write.
#[test]
fn wav_sink_stop_record_names_a_long_write() {
    const STALL: Duration = Duration::from_millis(300);
    let path = temp_path("stop-long-write");
    let mut sink = wall_sink(&path);
    let blocks = Arc::new(AtomicU64::new(0));
    // The timestamp of the stalled block.
    let stalled_start = Arc::new(AtomicU64::new(0));
    let (b, st, p) = (
        Arc::clone(&blocks),
        Arc::clone(&stalled_start),
        path.clone(),
    );
    sink.start(Box::new(move |out, info| {
        out.fill(0.25);
        if b.load(Ordering::Relaxed) == 5 {
            // Injected from this block's own callback, so this block's
            // write is the one that stalls.
            assert!(inject_wav_sink_stall(&p, STALL));
            st.store(info.timestamp_ns, Ordering::Release);
        }
        b.fetch_add(1, Ordering::Release);
    }))
    .unwrap();
    wait_blocks(&blocks, 6);
    sink.stop().unwrap();
    let r = sink.stop_delays().expect("a record");
    eprintln!("{r}");
    assert!(r.driver.output.duration >= STALL, "{r}");
    let last = r.last_block.expect("blocks fired");
    if last.end_ns > r.requested_ns {
        assert!(
            r.requested_ns + r.driver_exit.as_nanos() as u64 >= last.end_ns,
            "{r}"
        );
        // The stop landed in the stalled block unless the test thread was
        // held up past the stall and a later block was running.
        if last.start_ns == stalled_start.load(Ordering::Acquire) {
            assert!(last.write >= STALL, "{r}");
        }
    }
    drop(sink);
    let _ = std::fs::remove_file(path);
}

/// The registry keeps at most `WAV_SINK_STOP_RECORDS` records of dropped
/// sinks: the oldest goes first.
#[test]
fn wav_sink_stop_records_are_bounded() {
    let _serial = STOP_RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    let paths: Vec<PathBuf> = (0..WAV_SINK_STOP_RECORDS + 2)
        .map(|i| temp_path(&format!("stop-retained-{i}")))
        .collect();
    let mut records: Vec<StopDelays> = Vec::new();
    for path in &paths {
        let mut sink = wall_sink(path);
        sink.stop().unwrap();
        records.push(sink.stop_delays().expect("a record"));
    }
    assert_eq!(wav_sink_stop_delays(&paths[0]), None, "the oldest is gone");
    let n = paths.len();
    for i in [n - 2, n - 1] {
        assert_eq!(wav_sink_stop_delays(&paths[i]), Some(records[i]), "{i}");
    }
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}
