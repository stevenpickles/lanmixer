use std::time::{Duration, Instant};

use lanmixer_dsp::limiter::{FS_OUT_MAX, MasterBus, mix_into};
use lanmixer_dsp::ringbuf::Frame;
use lanmixer_testkit::analysis::{sine, to_f64, tone_level_db};

const RATES: [u32; 3] = [44_100, 48_000, 192_000];

fn ceiling_f64(c: f32) -> f64 {
    10f64.powf(f64::from(c) / 20.0)
}

fn lin(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

/// SPEC 5.9 static curve, f64 reference.
fn curve_ref(x: f64, c: f64) -> f64 {
    let k = 4.0;
    if x < c - k / 2.0 {
        x
    } else if x <= c + k / 2.0 {
        x - (x - c + k / 2.0).powi(2) / (2.0 * k)
    } else {
        c
    }
}

fn assert_bounded(bus: &MasterBus, out: &[Frame], what: &str) {
    let ceil = ceiling_f64(bus.ceiling_db());
    for (i, f) in out.iter().enumerate() {
        for &s in f {
            assert!(s.is_finite(), "{what}: frame {i} non-finite {s}");
            assert!(
                f64::from(s.abs()) <= ceil,
                "{what}: frame {i} |{s}| > {ceil}"
            );
        }
    }
    let g = bus.gain_db();
    assert!(g.is_finite() && g <= 0.0, "{what}: gain state {g}");
    assert!(g == 0.0 || g.is_normal(), "{what}: subnormal gain {g}");
    assert!(bus.gain_reduction_db().is_finite());
}

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        ((self.next() >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }

    fn sample(&mut self) -> f32 {
        match self.next() % 16 {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => f32::NEG_INFINITY,
            3 => f32::MAX,
            4 => -f32::MAX,
            5 => f32::from_bits(self.next() as u32), // any bit pattern
            6 => 0.0,
            7 => f32::MIN_POSITIVE / 4.0,
            8..=10 => self.unit() * 4.0,
            _ => self.unit() * 10f32.powf(self.unit() * 3.0),
        }
    }
}

#[test]
fn eight_summed_full_scale_sines_are_bounded() {
    for fs in RATES {
        for c in [-0.3, 0.0, -6.0, -20.0] {
            let n = fs as usize / 2;
            let mut bus = vec![[0.0f32; 2]; n];
            for k in 0..8 {
                let f = 110.0 * (k as f64 + 1.0) * 1.37;
                let s = sine(f64::from(fs), f, 1.0, n);
                let src: Vec<Frame> = s
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| {
                        [
                            v as f32,
                            if (i + k) % 2 == 0 {
                                v as f32
                            } else {
                                -v as f32
                            },
                        ]
                    })
                    .collect();
                mix_into(&mut bus, &src);
            }
            let mut m = MasterBus::new(fs, c, 6.0);
            for chunk in bus.chunks_mut(480) {
                m.process(chunk);
                assert_bounded(&m, chunk, "8 sines");
            }
        }
    }
}

#[test]
fn steps_extremes_and_non_finite_are_bounded() {
    for fs in RATES {
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        let specials = [
            4.0f32,
            -4.0,
            f32::MAX,
            -f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            0.0,
        ];
        for &a in &specials {
            for &b in &specials {
                let mut block = vec![[a, b]; 64];
                block.extend(vec![[0.1f32, -0.1]; 64]);
                block.extend(vec![[-a, b]; 64]);
                m.process(&mut block);
                assert_bounded(&m, &block, "specials");
            }
        }
        // NaN in a channel is silence, not a carrier of state.
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        let mut b = [[f32::NAN, f32::NAN]; 4];
        m.process(&mut b);
        assert_eq!(b, [[0.0, 0.0]; 4]);
        assert_eq!(m.gain_db(), 0.0);
        // ±4.0 steps.
        let mut m = MasterBus::new(fs, -0.3, 6.0);
        let mut b: Vec<Frame> = (0..fs as usize)
            .map(|i| {
                if (i / 100) % 2 == 0 {
                    [4.0, 4.0]
                } else {
                    [-4.0, 0.0]
                }
            })
            .collect();
        m.process(&mut b);
        assert_bounded(&m, &b, "steps");
    }
}

#[test]
fn seeded_random_loop_is_bounded() {
    for fs in RATES {
        let mut rng = Rng(u64::from(fs) ^ 0x5EED);
        for c in [-0.3f32, 0.0, -20.0, -7.5] {
            let mg = [0.0f32, 6.0, -60.0, 3.3][(rng.next() % 4) as usize];
            let mut m = MasterBus::new(fs, c, mg);
            let mut block = vec![[0.0f32; 2]; 256];
            for _ in 0..200 {
                let len = (rng.next() % 257) as usize;
                for f in block.iter_mut().take(len) {
                    *f = [rng.sample(), rng.sample()];
                }
                m.process(&mut block[..len]);
                assert_bounded(&m, &block[..len], "random");
            }
        }
    }
}

#[test]
fn mix_into_adds_over_the_shorter_length() {
    let mut bus = vec![[1.0f32, 2.0]; 4];
    mix_into(&mut bus, &[[0.5, -0.5]; 2]);
    assert_eq!(bus, vec![[1.5, 1.5], [1.5, 1.5], [1.0, 2.0], [1.0, 2.0]]);
    mix_into(&mut bus[..1], &[[1.0, 1.0]; 8]);
    assert_eq!(bus[0], [2.5, 2.5]);
    mix_into(&mut [], &[[1.0, 1.0]]);
    let mut big = [[f32::MAX, -f32::MAX]];
    mix_into(&mut big, &[[f32::MAX, -f32::MAX]]);
    let mut m = MasterBus::new(48_000, -0.3, 0.0);
    m.process(&mut big);
    assert!(big[0][0] > 0.0 && big[0][1] < 0.0);
    assert_bounded(&m, &big, "overflowed sum");
}

#[test]
fn static_curve_matches_reference() {
    let mut worst = 0.0f64;
    for c in [-0.3f32, 0.0, -6.0, -20.0] {
        let cf = f64::from(c);
        let mut i = 0;
        loop {
            let x = cf - 6.0 + 0.1 * f64::from(i);
            if x > cf + 40.0 + 1e-9 {
                break;
            }
            i += 1;
            let v = lin(x);
            let xin = 20.0 * f64::from(v).log10();
            let mut m = MasterBus::new(48_000, c, 0.0);
            let mut b = [[v, -v]];
            m.process(&mut b);
            let y = 20.0 * f64::from(b[0][0]).log10();
            assert_eq!(b[0][0], -b[0][1]);
            let err = (y - curve_ref(xin, cf)).abs();
            worst = worst.max(err);
            assert!(
                err <= 0.01,
                "C {c} x {xin}: y {y} vs {}",
                curve_ref(xin, cf)
            );
            let gr = f64::from(m.gain_reduction_db());
            assert!(
                (gr - (xin - curve_ref(xin, cf))).abs() <= 0.01,
                "C {c} x {xin} gr {gr}"
            );
        }
    }
    println!("static curve worst error: {worst:.3e} dB");
    // Zero peak: no reduction.
    let mut m = MasterBus::new(48_000, -0.3, 0.0);
    let mut b = [[0.0f32, 0.0]];
    m.process(&mut b);
    assert_eq!(b, [[0.0, 0.0]]);
    assert_eq!(m.gain_reduction_db(), 0.0);
    assert_eq!(m.gain_db(), 0.0);
}

#[test]
fn master_gain_applies_before_the_limiter() {
    let mut m = MasterBus::new(48_000, -0.3, -6.0);
    let mut b = [[0.5f32, -0.25]];
    m.process(&mut b);
    let k = lin(-6.0);
    assert!((b[0][0] - 0.5 * k).abs() < 1e-6);
    assert!((b[0][1] + 0.25 * k).abs() < 1e-6);
    assert_eq!(m.gain_reduction_db(), 0.0);
    // +6 dB pushes 0.9 into the limiter.
    let mut m = MasterBus::new(48_000, -0.3, 6.0);
    let mut b = [[0.9f32, 0.0]];
    m.process(&mut b);
    let x = 20.0 * (0.9f64 * f64::from(lin(6.0))).log10();
    let y = 20.0 * f64::from(b[0][0]).log10();
    assert!((y - curve_ref(x, -0.3)).abs() <= 0.01);
}

#[test]
fn constructor_sanitizes_config() {
    let m = MasterBus::new(0, f32::NAN, f32::INFINITY);
    assert_eq!(m.ceiling_db(), -0.3);
    assert_eq!(m.master_gain_db(), 0.0);
    let m = MasterBus::new(48_000, 3.0, 20.0);
    assert_eq!(m.ceiling_db(), 0.0);
    assert_eq!(m.master_gain_db(), 6.0);
    let m = MasterBus::new(48_000, -99.0, -99.0);
    assert_eq!(m.ceiling_db(), -20.0);
    assert_eq!(m.master_gain_db(), -60.0);
    // fs_out 0 still processes.
    let mut m = MasterBus::new(0, -0.3, 0.0);
    let mut b = [[4.0f32, 4.0], [0.0, 0.0]];
    m.process(&mut b);
    assert_bounded(&m, &b, "fs 0");
}

#[test]
fn transparent_below_knee_and_after_burst() {
    let fs = 48_000u32;
    let n = 1 << 16;
    let amp = 10f64.powf(-6.0 / 20.0);
    let tone: Vec<f32> = sine(f64::from(fs), 997.0, amp, n)
        .iter()
        .map(|&v| v as f32)
        .collect();
    let input: Vec<Frame> = tone.iter().map(|&v| [v, v]).collect();
    let level_in = tone_level_db(&to_f64(&tone), f64::from(fs), 997.0);
    assert!((level_in + 6.0).abs() < 0.01, "input level {level_in}");

    // Fresh limiter: bit-exact.
    let mut m = MasterBus::new(fs, -0.3, 0.0);
    let mut out = input.clone();
    for chunk in out.chunks_mut(480) {
        m.process(chunk);
        assert_eq!(m.gain_reduction_db(), 0.0);
    }
    for (o, i) in out.iter().zip(&input) {
        assert_eq!(o[0].to_bits(), i[0].to_bits());
        assert_eq!(o[1].to_bits(), i[1].to_bits());
    }
    let l: Vec<f32> = out.iter().map(|f| f[0]).collect();
    let d0 = tone_level_db(&to_f64(&l), f64::from(fs), 997.0) - level_in;
    assert!(d0.abs() <= 0.01, "fresh diff {d0}");

    // +18 dBFS burst (0.1 s), then quiet until 1.0 s after it, then the tone.
    let mut m = MasterBus::new(fs, -0.3, 0.0);
    let hot = lin(18.0);
    let mut burst: Vec<Frame> = sine(f64::from(fs), 440.0, 1.0, fs as usize / 10)
        .iter()
        .map(|&v| [v as f32 * hot, v as f32 * hot])
        .collect();
    m.process(&mut burst);
    assert!(m.gain_db() < -17.0, "burst gain {}", m.gain_db());
    let mut pre = input[..fs as usize].to_vec();
    for chunk in pre.chunks_mut(480) {
        m.process(chunk);
    }
    let mut out = input.clone();
    for chunk in out.chunks_mut(480) {
        m.process(chunk);
    }
    let l: Vec<f32> = out.iter().map(|f| f[0]).collect();
    let d1 = tone_level_db(&to_f64(&l), f64::from(fs), 997.0) - level_in;
    println!("transparency: fresh {d0:.3e} dB, 1.0 s after +18 dBFS burst {d1:.3e} dB");
    assert!(d1.abs() <= 0.01, "post-burst diff {d1}");
}

#[test]
fn release_constant_and_instant_attack() {
    for fs in RATES {
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        // Attack: the first hot frame is limited in that frame.
        let v = lin(10.0);
        let mut b = [[v, v]];
        m.process(&mut b);
        let g0 = m.gain_db();
        assert!(
            (f64::from(g0) - (-0.3 - 10.0)).abs() < 0.01,
            "attack gain {g0}"
        );
        assert!(f64::from(b[0][0]) <= ceiling_f64(-0.3));
        assert!((m.gain_reduction_db() + g0).abs() < 1e-6);
        // Release: 0.1 * fs frames of silence.
        let frames = fs / 10;
        for _ in 0..frames {
            m.process(&mut [[0.0, 0.0]]);
        }
        let ratio = f64::from(m.gain_db()) / f64::from(g0);
        let rel = ratio / (-1f64).exp() - 1.0;
        println!(
            "release fs {fs}: g/g0 after {frames} frames = {ratio:.6} ({:+.4} %)",
            rel * 100.0
        );
        assert!(rel.abs() <= 0.02, "fs {fs}: ratio {ratio}");
        // Re-attack is again instant.
        let mut b = [[v, 0.0]];
        m.process(&mut b);
        assert_eq!(m.gain_db(), g0);
    }
}

#[test]
fn stereo_link_same_gain_both_channels() {
    for c in [-0.3f32, -6.0] {
        let mut m = MasterBus::new(48_000, c, 0.0);
        let r_in = lin(-20.0);
        let mut worst = 0.0f64;
        for i in 0..20_000 {
            // L sweeps hot levels, including releases between them.
            let l_db = f64::from(c) - 3.0 + 25.0 * ((i as f64) * 0.001).sin().abs();
            let l_in = lin(l_db) * if i % 3 == 0 { -1.0 } else { 1.0 };
            let mut b = [[l_in, r_in]];
            m.process(&mut b);
            let gl = f64::from(b[0][0]) / f64::from(l_in);
            let gr = f64::from(b[0][1]) / f64::from(r_in);
            let err = (gl - gr).abs();
            worst = worst.max(err);
            assert!(err <= 1e-6, "frame {i}: {gl} vs {gr}");
        }
        println!("stereo link C {c}: worst |gL - gR| = {worst:.3e}");
    }
}

fn burst(m: &mut MasterBus, fs: u32) {
    let hot = lin(18.0);
    let mut b: Vec<Frame> = (0..fs as usize / 10)
        .map(|i| if i % 2 == 0 { [hot, -hot] } else { [-hot, hot] })
        .collect();
    m.process(&mut b);
    assert!(m.gain_db() < -17.0);
}

#[test]
fn denormal_free_release_to_exact_zero() {
    for fs in [48_000u32, 44_100] {
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        burst(&mut m, fs);
        let mut zero_at = None;
        for i in 0..30 * fs as usize {
            let mut b = [[0.0f32, 0.0]];
            m.process(&mut b);
            assert!(b[0][0] == 0.0 && b[0][1] == 0.0, "frame {i}: {b:?}");
            let g = m.gain_db();
            assert!(g == 0.0 || g.is_normal(), "frame {i}: gain {g:e}");
            if g == 0.0 && zero_at.is_none() {
                zero_at = Some(i);
            }
            if g != 0.0 {
                assert!(zero_at.is_none(), "frame {i}: gain left 0");
            }
        }
        let z = zero_at.expect("gain never reached 0");
        println!(
            "fs {fs}: gain exactly 0.0 after {z} frames ({:.3} s)",
            z as f64 / f64::from(fs)
        );
        assert!(z <= 3 * fs as usize);
    }
}

fn time_zeros(m: &mut MasterBus, frames: usize) -> Duration {
    time_const(m, frames, 0.0)
}

fn time_const(m: &mut MasterBus, frames: usize, v: f32) -> Duration {
    let mut block = [[v; 2]; 480];
    let start = Instant::now();
    let mut done = 0;
    while done < frames {
        let len = (frames - done).min(block.len());
        block[..len].fill([v, v]);
        m.process(std::hint::black_box(&mut block[..len]));
        done += len;
    }
    start.elapsed()
}

#[test]
#[ignore = "timed; run in release with --ignored"]
fn timed_denormal_tail_is_not_slow() {
    let fs = 48_000u32;
    let tail = 20 * fs as usize;
    let mut best_burst = Duration::MAX;
    let mut best_fresh = Duration::MAX;
    let rel = (1.7 * fs as f64) as usize;
    let mut best_rel = Duration::MAX;
    let mut best_rel_fresh = Duration::MAX; // fresh, at rest (fast path)
    let mut best_rel_full = Duration::MAX; // fresh, full log/pow path, no subnormals
    for _ in 0..5 {
        let mut r = MasterBus::new(fs, -0.3, 0.0);
        burst(&mut r, fs);
        best_rel = best_rel.min(time_zeros(&mut r, rel)); // seconds 0-1.7, releasing
        let mut rf = MasterBus::new(fs, -0.3, 0.0);
        best_rel_fresh = best_rel_fresh.min(time_zeros(&mut rf, rel));
        // A fresh limiter at rest takes the log/pow-free fast path, so it is
        // not a like-for-like baseline for a releasing limiter. Constant
        // +6 dBFS keeps a fresh limiter on the full path the whole time.
        let mut ff = MasterBus::new(fs, -0.3, 0.0);
        best_rel_full = best_rel_full.min(time_const(&mut ff, rel, 2.0));
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        burst(&mut m, fs);
        time_zeros(&mut m, 5 * fs as usize); // seconds 0-5, untimed
        best_burst = best_burst.min(time_zeros(&mut m, tail)); // seconds 5-25
        let mut f = MasterBus::new(fs, -0.3, 0.0);
        best_fresh = best_fresh.min(time_zeros(&mut f, tail));
    }
    let ratio = best_burst.as_secs_f64() / best_fresh.as_secs_f64();
    println!("timed denormal: tail 5-25 s {best_burst:?}, fresh {best_fresh:?}, ratio {ratio:.3}");
    assert!(ratio <= 2.0, "ratio {ratio}");
    let rest_ratio = best_rel.as_secs_f64() / best_rel_fresh.as_secs_f64();
    let rel_ratio = best_rel.as_secs_f64() / best_rel_full.as_secs_f64();
    println!(
        "timed denormal: releasing 0-1.7 s {best_rel:?}, fresh at rest {best_rel_fresh:?} (ratio {rest_ratio:.3}, informational), fresh full path {best_rel_full:?} (ratio {rel_ratio:.3})"
    );
    // The bound is 1.0, not 2.0: the full-path baseline does log + pow per
    // sample while the releasing path does only a pow, so a clean run sits
    // near 0.55. Forcing a subnormal gain state through the release segment
    // measures ~1.6 (about 3x slower in absolute terms), which a 2.0 bound
    // would let through.
    assert!(rel_ratio <= 1.0, "releasing ratio {rel_ratio}");
}

#[test]
fn absurd_fs_out_still_releases() {
    for fs in [u32::MAX, 1_000_000_000, FS_OUT_MAX + 1] {
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        let mut b = [[lin(18.0), -lin(18.0)]; 4];
        m.process(&mut b);
        let g0 = m.gain_db();
        assert!(g0 < -17.0);
        let mut z = vec![[0.0f32; 2]; 100_000];
        m.process(&mut z);
        assert!(m.gain_db() > g0, "fs {fs}: gain froze at {}", m.gain_db());
    }
    // The clamp is pinned: u32::MAX behaves bit-identically to FS_OUT_MAX.
    let run = |fs: u32| {
        let mut m = MasterBus::new(fs, -0.3, 0.0);
        let mut b: Vec<Frame> = (0..2000)
            .map(|i| [lin(18.0) * (i as f32).sin(), lin(12.0)])
            .collect();
        b.extend(vec![[0.1f32, -0.1]; 50_000]);
        m.process(&mut b);
        b.iter()
            .flat_map(|f| f.map(f32::to_bits))
            .collect::<Vec<u32>>()
    };
    assert_eq!(run(u32::MAX), run(FS_OUT_MAX));
}
