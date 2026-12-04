use lanmixer_dsp::channel::{
    ChannelStrip, MeterReader, MeterReading, StripCommand, StripCommandCell, StripParams,
    db_to_lin, lin_to_db, pan_gains, ramp_frames,
};
use lanmixer_testkit::no_alloc::assert_no_alloc;

const FS: u32 = 48_000;

fn params(gain_db: f32, pan: f32, muted: bool) -> StripParams {
    StripParams {
        gain_db,
        pan,
        muted,
    }
}

fn ones(n: usize) -> Vec<[f32; 2]> {
    vec![[1.0, 1.0]; n]
}

#[test]
fn ramp_lengths() {
    assert_eq!(ramp_frames(44_100), 221);
    assert_eq!(ramp_frames(48_000), 240);
    assert_eq!(ramp_frames(96_000), 480);
    assert_eq!(ramp_frames(192_000), 960);
}

#[test]
fn ramp_is_exact_linear_monotonic_and_lands() {
    for fs in [44_100, 48_000, 96_000, 192_000] {
        let n = ramp_frames(fs) as usize;
        let mut s = ChannelStrip::new(fs);
        assert_eq!(s.ramp_frames() as usize, n);
        s.set_params(params(-20.0, 0.0, false));
        let target = db_to_lin(-20.0);
        let mut b = ones(n + 50);
        s.process(&mut b);
        // Strictly decreasing for n-1 frames, landing exactly on frame n.
        let mut prev = 1.0f32;
        for (i, f) in b.iter().enumerate() {
            if i < n - 1 {
                assert!(f[0] < prev, "fs {fs} frame {i}");
                assert!(f[0] > target);
            } else {
                assert_eq!(f[0].to_bits(), target.to_bits(), "fs {fs} frame {i}");
            }
            assert_eq!(f[0].to_bits(), f[1].to_bits());
            prev = f[0];
        }
        // Linear: every frame sits on the ideal line, every step is equal.
        let step = (target - 1.0) / n as f32;
        for (i, f) in b.iter().take(n).enumerate() {
            let ideal = 1.0 + step * (i + 1) as f32;
            assert!((f[0] - ideal).abs() < 2e-6, "fs {fs} frame {i}");
        }
        let mut prev = 1.0f32;
        for (i, f) in b.iter().take(n).enumerate() {
            assert!((f[0] - prev - step).abs() < 2e-6, "fs {fs} step {i}");
            prev = f[0];
        }
    }
}

#[test]
fn ramp_across_block_boundaries_matches_single_block() {
    let n = ramp_frames(FS) as usize;
    let mut a = ChannelStrip::new(FS);
    let mut b = ChannelStrip::new(FS);
    a.set_params(params(6.0, 0.3, false));
    b.set_params(params(6.0, 0.3, false));
    let mut x = ones(n + 10);
    a.process(&mut x);
    let mut y = ones(n + 10);
    for chunk in y.chunks_mut(7) {
        b.process(chunk);
    }
    assert_eq!(x, y);
}

#[test]
fn retarget_mid_ramp_starts_full_new_ramp() {
    let n = ramp_frames(FS) as usize;
    let mut s = ChannelStrip::new(FS);
    s.set_params(params(-60.0, 0.0, false));
    let mut b = ones(n / 2);
    s.process(&mut b);
    let mid = s.current_gain()[0];
    assert!(mid < 1.0 && mid > db_to_lin(-60.0));
    // Same target again: no restart.
    s.set_params(params(-60.0, 0.0, false));
    let mut b = ones(1);
    s.process(&mut b);
    assert!(b[0][0] < mid);
    let cur = s.current_gain()[0];
    // New target: full ramp from the current value.
    s.set_params(params(6.0, 0.0, false));
    let t = db_to_lin(6.0);
    let mut b = ones(n);
    s.process(&mut b);
    for f in &b[..n - 1] {
        assert!(f[0] > cur && f[0] < t);
    }
    assert_eq!(b[n - 1][0].to_bits(), t.to_bits());
    assert!(b[0][0] > cur);
}

#[test]
fn mute_and_unmute_are_ramps() {
    let n = ramp_frames(FS) as usize;
    let mut s = ChannelStrip::new(FS);
    s.set_params(params(0.0, 0.0, true));
    let mut b = ones(n + 2);
    s.process(&mut b);
    assert!(b[0][0] < 1.0 && b[0][0] > 0.0);
    assert_eq!(b[n - 1], [0.0, 0.0]);
    assert_eq!(b[n + 1], [0.0, 0.0]);
    s.set_params(params(0.0, 0.0, false));
    let mut b = ones(n + 2);
    s.process(&mut b);
    assert!(b[0][0] > 0.0 && b[0][0] < 1.0);
    assert!(b[n - 2][0] < 1.0);
    assert_eq!(b[n - 1], [1.0, 1.0]);
    for w in b[..n].windows(2) {
        assert!(w[1][0] > w[0][0]);
    }
}

#[test]
fn pan_law_values() {
    for (p, l, r) in [
        (-1.0, 1.0, 0.0),
        (-0.5, 1.0, 0.5),
        (0.0, 1.0, 1.0),
        (0.5, 0.5, 1.0),
        (1.0, 0.0, 1.0),
    ] {
        assert_eq!(pan_gains(p), (l, r), "pan {p}");
        let mut s = ChannelStrip::new(FS);
        s.reset_to(params(0.0, p, false));
        let mut b = ones(4);
        s.process(&mut b);
        assert_eq!(b[3], [l, r], "pan {p}");
    }
}

#[test]
fn clamps_and_non_finite() {
    let mut s = ChannelStrip::new(FS);
    s.set_params(params(100.0, 5.0, false));
    assert_eq!(s.params().gain_db, 12.0);
    assert_eq!(s.params().pan, 1.0);
    s.set_params(params(-500.0, -5.0, false));
    assert_eq!(s.params().gain_db, -60.0);
    assert_eq!(s.params().pan, -1.0);
    let before = s.target_gain();
    s.set_params(params(f32::NAN, f32::INFINITY, false));
    assert_eq!(s.target_gain(), before);
    assert_eq!(s.params().gain_db, -60.0);
    assert_eq!(s.params().pan, -1.0);
}

#[test]
fn db_helpers() {
    assert_eq!(lin_to_db(0.0), f32::NEG_INFINITY);
    assert_eq!(lin_to_db(1.0), 0.0);
    assert!((lin_to_db(0.5) + 6.0206).abs() < 1e-3);
    assert!((db_to_lin(-6.0206) - 0.5).abs() < 1e-4);
    assert_eq!(db_to_lin(0.0), 1.0);
    for db in [-60.0f32, -12.0, 0.0, 12.0] {
        assert!((lin_to_db(db_to_lin(db)) - db).abs() < 1e-3);
    }
}

fn db_err(a: f32, b: f32) -> f32 {
    (lin_to_db(a) - lin_to_db(b)).abs()
}

fn read_window(s: &mut ChannelStrip, r: &mut MeterReader, block: &mut [[f32; 2]]) -> MeterReading {
    // Arm a request (a pending answer from an earlier window may be
    // returned here; it is discarded), then process and read the answer.
    let _ = r.read();
    s.process(block);
    r.read().expect("published")
}

#[test]
fn meters_sine_dc_square_per_channel() {
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    let a = 0.5f32;
    // L: 1 kHz sine (48 samples/cycle, 10 cycles); R: DC.
    let mut b: Vec<[f32; 2]> = (0..480)
        .map(|i| {
            let ph = 2.0 * std::f32::consts::PI * (i % 48) as f32 / 48.0;
            [a * ph.sin(), 0.25]
        })
        .collect();
    let m = read_window(&mut s, &mut r, &mut b);
    assert!(db_err(m.peak[0], a) < 0.1, "{m:?}");
    assert!(db_err(m.rms[0], a / 2f32.sqrt()) < 0.1, "{m:?}");
    assert!(db_err(m.peak[1], 0.25) < 0.1);
    assert!(db_err(m.rms[1], 0.25) < 0.1);
    // L: square, R: negative DC.
    let mut b: Vec<[f32; 2]> = (0..480)
        .map(|i| [if i % 20 < 10 { 0.4 } else { -0.4 }, -0.1])
        .collect();
    let m = read_window(&mut s, &mut r, &mut b);
    assert!(db_err(m.peak[0], 0.4) < 0.1);
    assert!(db_err(m.rms[0], 0.4) < 0.1);
    assert!(db_err(m.peak[1], 0.1) < 0.1);
    assert!(db_err(m.rms[1], 0.1) < 0.1);
}

#[test]
fn meters_are_post_strip() {
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    s.reset_to(params(-6.0, 1.0, false));
    let mut b = vec![[1.0f32, 1.0]; 100];
    let m = read_window(&mut s, &mut r, &mut b);
    assert!(db_err(m.peak[1], db_to_lin(-6.0)) < 0.01);
    assert_eq!(m.peak[0], 0.0);
    assert_eq!(m.rms[0], 0.0);
}

#[test]
fn meter_window_resets_and_empty_reads_zero() {
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    assert!(r.read().is_none()); // first call only arms
    let mut b = vec![[0.8f32, 0.8]; 64];
    s.process(&mut b);
    let m = r.read().expect("published");
    assert!(m.peak[0] > 0.79);
    // Silence window: peak and rms back to 0 (no hold).
    let mut b = vec![[0.0f32, 0.0]; 64];
    s.process(&mut b);
    let m = r.read().expect("published");
    assert_eq!(m.peak, [0.0, 0.0]);
    assert_eq!(m.rms, [0.0, 0.0]);
    // Empty window.
    s.process(&mut []);
    let m = r.read().expect("published");
    assert_eq!(m.peak, [0.0, 0.0]);
    assert_eq!(m.rms, [0.0, 0.0]);
    // Unanswered request: nothing new.
    assert!(r.read().is_none());
}

#[test]
fn meter_thread_smoke() {
    use std::sync::atomic::{AtomicU32, Ordering};
    // The writer runs until the reader has counted MIN_READINGS, so the floor
    // holds by construction, not by scheduling luck. The cap keeps the
    // increasing signal below 2^24 (exact in f32): 16 frames per block.
    const MIN_READINGS: u32 = 50;
    const MAX_BLOCKS: u32 = 1_000_000;
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    let readings = AtomicU32::new(0);
    std::thread::scope(|sc| {
        let h = sc.spawn(|| {
            // Strictly increasing signal 1, 2, 3, ... so consecutive windows
            // are ordered and a torn or stale read (peak and rms from
            // different windows) breaks the ordering.
            let mut next = 1u32;
            for blk in 0..MAX_BLOCKS {
                if readings.load(Ordering::Acquire) >= MIN_READINGS {
                    return;
                }
                let mut b = [[0.0f32; 2]; 16];
                for f in &mut b {
                    *f = [next as f32; 2];
                    next += 1;
                }
                s.process(&mut b);
                if blk % 64 == 0 {
                    std::thread::yield_now();
                }
            }
            panic!(
                "block cap hit with only {} of {MIN_READINGS} readings",
                readings.load(Ordering::Acquire)
            );
        });
        let mut prev_peak = [0.0f32; 2];
        while !h.is_finished() {
            if let Some(m) = r.read() {
                // Identical channels must read identically.
                assert_eq!(m.peak[0], m.peak[1], "{m:?}");
                for c in 0..2 {
                    // Every sample of this window exceeds the previous
                    // window's peak, so rms > prev_peak; and rms <= peak.
                    assert!(prev_peak[c] < m.rms[c], "{prev_peak:?} {m:?}");
                    assert!(m.rms[c] <= m.peak[c] * (1.0 + 1e-6), "{m:?}");
                }
                prev_peak = m.peak;
                readings.fetch_add(1, Ordering::Release);
            } else {
                std::thread::yield_now();
            }
        }
    });
    assert!(readings.load(Ordering::Acquire) >= MIN_READINGS);
}

#[test]
fn command_word_round_trips_exhaustively() {
    let cell = StripCommandCell::new();
    // Every centi-dB step.
    for cdb in -6000i32..=1200 {
        let gain = cdb as f32 / 100.0;
        cell.publish(&StripCommand {
            generation: 1,
            params: params(gain, 0.0, false),
        });
        assert_eq!(
            cell.load().params.gain_db.to_bits(),
            gain.to_bits(),
            "{cdb}"
        );
    }
    // Every Q15 pan value.
    for q in -32767i32..=32767 {
        let pan = q as f32 / 32767.0;
        cell.publish(&StripCommand {
            generation: 1,
            params: params(0.0, pan, false),
        });
        assert_eq!(cell.load().params.pan.to_bits(), pan.to_bits(), "{q}");
    }
}

#[test]
fn command_word_round_trips() {
    let cell = StripCommandCell::new();
    let c0 = cell.load();
    assert_eq!(c0.generation, 0);
    assert_eq!(c0.params, StripParams::default());
    for gen_id in [1u32, 0x8000_0001, u32::MAX] {
        for muted in [false, true] {
            for gain in [-60.0f32, -12.34, 0.0, 0.01, 12.0] {
                for pan in [-1.0f32, -0.5, 0.0, 0.123, 1.0] {
                    let cmd = StripCommand {
                        generation: gen_id,
                        params: params(gain, pan, muted),
                    };
                    cell.publish(&cmd);
                    let got = cell.load();
                    assert_eq!(got.generation, gen_id);
                    assert_eq!(got.params.muted, muted);
                    assert!((got.params.gain_db - gain).abs() <= 0.005 + 1e-4);
                    assert!((got.params.pan - pan).abs() <= 1.0 / 65534.0 + 1e-6);
                }
            }
        }
    }
    // Extremes are exact; out-of-range input is clamped; non-finite -> neutral.
    cell.publish(&StripCommand {
        generation: 7,
        params: params(-60.0, -1.0, true),
    });
    assert_eq!(cell.load().params, params(-60.0, -1.0, true));
    cell.publish(&StripCommand {
        generation: 7,
        params: params(99.0, -9.0, false),
    });
    assert_eq!(cell.load().params, params(12.0, -1.0, false));
    cell.publish(&StripCommand {
        generation: 8,
        params: params(f32::NAN, f32::NAN, false),
    });
    assert_eq!(cell.load().params, params(0.0, 0.0, false));
}

const NASTY: [f32; 5] = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, 1.0, -0.5];

fn nasty_block() -> Vec<[f32; 2]> {
    (0..50)
        .map(|i| [NASTY[i % 5], NASTY[(i + 2) % 5]])
        .collect()
}

#[test]
fn muted_output_is_exactly_zero_for_any_input() {
    // Muted from reset, and muted after a completed ramp.
    let mut a = ChannelStrip::new(FS);
    a.reset_to(params(0.0, 0.0, true));
    let mut b = ChannelStrip::new(FS);
    b.set_params(params(0.0, 0.0, true));
    b.process(&mut ones(ramp_frames(FS) as usize + 1));
    for s in [&mut a, &mut b] {
        for _ in 0..3 {
            let mut blk = nasty_block();
            s.process(&mut blk);
            assert!(blk.iter().flatten().all(|x| x.to_bits() == 0), "{blk:?}");
        }
    }
    // A fully panned-away side is silent too.
    let mut s = ChannelStrip::new(FS);
    s.reset_to(params(0.0, 1.0, false));
    let mut blk = nasty_block();
    s.process(&mut blk);
    assert!(blk.iter().all(|f| f[0].to_bits() == 0));
}

#[test]
fn non_finite_input_passes_through_until_mute_ramp_ends() {
    // Documented behaviour: while the mute ramp is running the gain is
    // non-zero, so Inf/NaN input passes through (scaled Inf stays Inf, NaN
    // stays NaN). Only on the final ramp frame does the gain reach exactly
    // 0, from which point the output is exactly 0 whatever the input.
    let n = ramp_frames(FS) as usize;
    for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let mut s = ChannelStrip::new(FS);
        s.reset_to(params(0.0, 0.0, false));
        s.set_params(params(0.0, 0.0, true));
        let mut b = vec![[bad; 2]; n + 20];
        s.process(&mut b);
        for (i, f) in b.iter().enumerate() {
            for x in f {
                if i + 1 < n {
                    assert!(!x.is_finite() && x.is_nan() == bad.is_nan(), "{i}: {x}");
                    assert!(bad.is_nan() || x.is_sign_negative() == bad.is_sign_negative());
                } else {
                    assert_eq!(x.to_bits(), 0, "{i}: {x}");
                }
            }
        }
    }
}

#[test]
fn non_finite_samples_do_not_corrupt_meter_windows() {
    // Muted metered strip: window reads exactly 0.
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    s.reset_to(params(0.0, 0.0, true));
    let m = read_window(&mut s, &mut r, &mut nasty_block());
    assert_eq!(m.peak, [0.0, 0.0]);
    assert_eq!(m.rms, [0.0, 0.0]);

    // Unmuted: non-finite samples pass through but are ignored by the meter
    // (counted as silence), and the next window is unaffected.
    let (mut s, mut r) = ChannelStrip::new_metered(FS);
    let mut blk = vec![[f32::NAN, f32::INFINITY], [0.5, f32::NEG_INFINITY]];
    let m = read_window(&mut s, &mut r, &mut blk);
    assert!(m.peak.iter().chain(&m.rms).all(|x| x.is_finite()), "{m:?}");
    assert_eq!(m.peak, [0.5, 0.0]);
    let want = (0.25f32 / 2.0).sqrt();
    assert!((m.rms[0] - want).abs() < 1e-6, "{m:?}");
    assert_eq!(m.rms[1], 0.0);
    let m = read_window(&mut s, &mut r, &mut [[0.25f32, 0.25]; 8]);
    assert_eq!(m.peak, [0.25, 0.25]);
    assert!((m.rms[0] - 0.25).abs() < 1e-6);
}

#[test]
fn on_device_open_follows_the_rate_and_snaps_a_ramp_to_its_target() {
    let mut s = ChannelStrip::new(48_000);
    assert_eq!(s.ramp_frames(), 240);
    s.set_params(params(-6.0, 0.5, false));
    let mut block = ones(10);
    s.process(&mut block);
    let target = s.target_gain();
    assert_ne!(s.current_gain(), target, "mid-ramp");
    assert_no_alloc(|| s.on_device_open(44_100));
    assert_eq!(s.ramp_frames(), 221);
    assert_eq!(s.current_gain(), target);
    assert_eq!(s.params(), params(-6.0, 0.5, false));
    // No ramp left: the first block on the new device is at the target.
    let mut block = ones(4);
    s.process(&mut block);
    assert_eq!(block[0], [target[0], target[1]]);
    // A later change ramps over the new length, landing on frame 221.
    s.set_params(params(0.0, 0.0, false));
    let mut block = ones(221);
    s.process(&mut block);
    assert_ne!(block[219], [1.0, 1.0]);
    assert_eq!(block[220], [1.0, 1.0]);
}
