//! ASRC behaviour and quality tests (story 0b18ec, SPEC §5.7).
//!
//! Signals are deterministic: tones computed in `f64` at −1 dBFS and cast to
//! `f32`, the first 4096 output frames discarded, band 20 Hz–20 kHz,
//! `process` in blocks of 480 unless stated. The quality tests print their
//! figures (`--nocapture` shows them).

use std::f64::consts::PI;

use lanmixer_dsp::asrc::{Asrc, AsrcError, AsrcKernel, MAX_RHO, lookahead_frames};
use lanmixer_dsp::plc::out_frames_until;
use lanmixer_dsp::ringbuf::Frame;
use lanmixer_testkit::analysis::{band_power_db, max_spur_db, sine_fit, thd_n_db, tone_level_db};

/// −1 dBFS.
const AMP: f64 = 0.891_250_938_133_745_6;
const SETTLE: usize = 4096;
const BLOCK: usize = 480;
const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-300).log10()
}

/// `amp·sin(2π·inc·m)` for absolute input frame `m`, cast to `f32`.
fn tone(inc: f64, amp: f64) -> impl Fn(u64) -> f64 {
    move |m| amp * (2.0 * PI * (inc * m as f64).fract()).sin()
}

/// Output of a driven run.
struct Run {
    /// Left channel.
    y: Vec<f64>,
    /// Absolute read position `R + φ + ρ·k` of each output frame, as the
    /// decision-6 rule gives it (tracked independently of the ASRC).
    pos: Vec<(u64, f64)>,
}

/// Renders `n_out` frames in blocks of `block` from `src` (absolute input
/// index → sample), starting with `reset(kernel, 0, 0)`. Checks after every
/// block that `position()` follows `R += floor(φ + ρ·n)`.
fn drive(
    kernel: &AsrcKernel,
    src: &dyn Fn(u64) -> f64,
    n_out: usize,
    block: usize,
    mut rho_of: impl FnMut(usize) -> f64,
) -> Run {
    let mut a = Asrc::new(block);
    a.reset(kernel, 0, 0.0);
    let mut input: Vec<Frame> = Vec::new();
    let mut out = vec![[0.0f32; 2]; block];
    let mut y = Vec::with_capacity(n_out + block);
    let mut pos = Vec::with_capacity(n_out + block);
    let (mut r, mut phi) = (0u64, 0.0f64);
    let mut b = 0;
    while y.len() < n_out {
        let rho = kernel.guard_rho(rho_of(b));
        let need = a.input_needed(block, rho);
        let first = a.next_input();
        input.clear();
        input.extend((0..need as u64).map(|i| {
            let v = src(first + i) as f32;
            [v, v]
        }));
        a.process(kernel, rho, &input, None, &mut out).unwrap();
        for (k, f) in out.iter().enumerate() {
            assert_eq!(f[0], f[1]);
            y.push(f64::from(f[0]));
            pos.push((r, phi + rho * k as f64));
        }
        let end = phi + rho * block as f64;
        r += end.floor() as u64;
        phi = end - end.floor();
        assert_eq!(a.position(), (r, phi), "block {b}");
        b += 1;
    }
    y.truncate(n_out);
    pos.truncate(n_out);
    Run { y, pos }
}

/// Fixed-ratio run of a tone at `f0` Hz in output terms: the input rate
/// is `fs_in_true` (`ρ = fs_in_true / fs_out`). Returns the analysed
/// segment (after `SETTLE`).
fn tone_run(kernel: &AsrcKernel, fs_in_true: f64, f0: f64, n: usize) -> Vec<f64> {
    let fs_out = f64::from(kernel.design().fs_out);
    let rho = fs_in_true / fs_out;
    let src = tone(f0 / fs_in_true, AMP);
    let run = drive(kernel, &src, SETTLE + n, BLOCK, |_| rho);
    let seg = run.y[SETTLE..].to_vec();
    assert!(seg.iter().all(|v| v.is_finite()));
    seg
}

/// Largest |y − A·sin(2π·inc·P)| over `range` of a run.
fn resid_vs_ideal(run: &Run, inc: f64, range: std::ops::Range<usize>) -> f64 {
    range
        .map(|i| {
            let (r, p) = run.pos[i];
            let ph = (inc * r as f64).fract() + inc * p;
            (run.y[i] - AMP * (2.0 * PI * ph).sin()).abs()
        })
        .fold(0.0, f64::max)
}

// ---------------------------------------------------------------- quality

#[test]
fn th1_th2_fixed_ratio_thd_n() {
    let k48 = AsrcKernel::new(48_000, 48_000).unwrap();
    let k44 = AsrcKernel::new(44_100, 48_000).unwrap();
    let cases: [(&str, &AsrcKernel, f64, usize); 2] = [
        ("48k+100ppm->48k", &k48, 48_000.0 * 1.0001, 1 << 20),
        ("44.1k->48k", &k44, 44_100.0, 1 << 18),
    ];
    for (label, k, fs_in, n) in cases {
        for (f0, limit, s4) in [(997.0, -100.0, 0), (19_000.0, -90.0, 1)] {
            let seg = tone_run(k, fs_in, f0, n);
            let v = thd_n_db(&seg, 48_000.0, f0, 20.0, 20_000.0);
            let s4v = match (label, s4) {
                ("48k+100ppm->48k", 0) => -141.5,
                ("48k+100ppm->48k", _) => -112.0,
                (_, 0) => -118.9,
                _ => -106.2,
            };
            println!(
                "TH-1/2 {label} {f0} Hz N_fft 2^{}: THD+N {v:.1} dB (S4 {s4v})",
                n.trailing_zeros()
            );
            assert!(v <= limit, "{label} {f0} Hz: {v}");
        }
    }
}

/// The 31 base-10 one-third-octave centres from 20 Hz to 20 kHz.
fn third_octaves() -> Vec<f64> {
    (0..31)
        .map(|i| 1000.0 * 10f64.powf((f64::from(i) - 17.0) / 10.0))
        .collect()
}

#[test]
fn th3_passband_gain_flatness() {
    let convs: [(&str, u32, f64, u32); 4] = [
        ("48k+100ppm->48k", 48_000, 48_000.0 * 1.0001, 48_000),
        ("44.1k->48k", 44_100, 44_100.0, 48_000),
        ("96k->48k", 96_000, 96_000.0, 48_000),
        ("48k->44.1k", 48_000, 48_000.0, 44_100),
    ];
    let fcs = third_octaves();
    assert_eq!(fcs.len(), 31);
    for (label, fi, fs_in, fo) in convs {
        let k = AsrcKernel::new(fi, fo).unwrap();
        let fs_out = f64::from(fo);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &f in &fcs {
            let seg = tone_run(&k, fs_in, f, fo as usize);
            let g = db(sine_fit(&seg, fs_out, f).amplitude / AMP);
            lo = lo.min(g);
            hi = hi.max(g);
        }
        println!(
            "TH-3 {label}: gain min {lo:.4} dB, max {hi:.4} dB, ripple {:.4} dB",
            hi - lo
        );
        assert!(hi - lo <= 0.1, "{label}: {}", hi - lo);
    }
}

#[test]
fn th4_downsampling_alias_rejection() {
    let k = AsrcKernel::new(96_000, 48_000).unwrap();
    let n = 1 << 16;
    let pilot_amp = 0.1; // −20 dBFS
    // 3 kHz is never fs_out − f_tone for the tone set (1 kHz was: 47 kHz
    // aliases onto it and would hide in the pilot's exclusion zone).
    let pilot_hz = 3_000.0;
    let mut worst = f64::NEG_INFINITY;
    for ft in [
        24_500.0, 25_000.0, 26_000.0, 28_000.0, 30_000.0, 34_000.0, 40_000.0, 47_000.0,
    ] {
        let t = tone(ft / 96_000.0, AMP);
        assert!(
            (48_000.0 - ft - pilot_hz).abs() > 100.0,
            "{ft}: alias at the pilot"
        );
        let p = tone(pilot_hz / 96_000.0, pilot_amp);
        let src = move |m| t(m) + p(m);
        let run = drive(&k, &src, SETTLE + n, BLOCK, |_| 2.0);
        let seg = &run.y[SETTLE..];
        assert!(seg.iter().all(|v| v.is_finite()));
        let tone_db = db(AMP);
        let spur = max_spur_db(seg, 48_000.0, 20.0, 20_000.0, &[pilot_hz]) - tone_db;
        let pilot = tone_level_db(seg, 48_000.0, pilot_hz);
        let upper = band_power_db(seg, 48_000.0, 20_000.0, 24_000.0) - tone_db;
        println!(
            "TH-4 96k->48k tone {:.1} kHz: max spur 20 Hz-20 kHz {spur:.1} dB re tone, \
             20-24 kHz {upper:.1} dB re tone, pilot {pilot:.4} dBFS",
            ft / 1000.0
        );
        worst = worst.max(spur);
        assert!(spur <= -90.0, "{ft}: {spur}");
        assert!((pilot - db(pilot_amp)).abs() <= 0.01, "{ft}: pilot {pilot}");
    }
    println!("TH-4 worst in-band spur {worst:.1} dB re tone");
}

#[test]
fn rate_matrix_all_36_pairs() {
    let n = 1 << 16;
    for fi in RATES {
        for fo in RATES {
            let k = AsrcKernel::new(fi, fo).unwrap();
            let seg = tone_run(&k, f64::from(fi), 997.0, n);
            let fs_out = f64::from(fo);
            let thdn = thd_n_db(&seg, fs_out, 997.0, 20.0, 20_000.0);
            let gain = tone_level_db(&seg, fs_out, 997.0) - db(AMP);
            println!(
                "matrix {fi}->{fo}: H {}, taps {}, THD+N {thdn:.1} dB, gain {gain:+.5} dB",
                k.lookahead(),
                k.taps()
            );
            assert!(thdn <= -90.0, "{fi}->{fo}: {thdn}");
            assert!(gain.abs() <= 0.01, "{fi}->{fo}: {gain}");
        }
    }
}

// --------------------------------------------------------- ratio changes

const RHO_48P: f64 = 1.0001;

fn inc_48p() -> f64 {
    997.0 / (48_000.0 * RHO_48P)
}

#[test]
fn ratio_step_has_no_click() {
    let k = AsrcKernel::new(48_000, 48_000).unwrap();
    let src = tone(inc_48p(), AMP);
    let total = SETTLE + 32_768;
    let step_block = (SETTLE + 16_384) / BLOCK;
    let step_at = step_block * BLOCK;
    let flat = drive(&k, &src, total, BLOCK, |_| RHO_48P);
    let far = resid_vs_ideal(&flat, inc_48p(), SETTLE..total);
    println!("step: constant-ratio residual {:.1} dBFS", db(far));
    for step in [500e-6, 2000e-6, -2000e-6] {
        let run = drive(&k, &src, total, BLOCK, |b| {
            if b >= step_block {
                RHO_48P * (1.0 + step)
            } else {
                RHO_48P
            }
        });
        let near = resid_vs_ideal(&run, inc_48p(), step_at - 2048..step_at + 2048);
        let away = resid_vs_ideal(&run, inc_48p(), SETTLE..SETTLE + 4096);
        println!(
            "step {:+.0} ppm: residual near step {:.1} dBFS, away {:.1} dBFS",
            step * 1e6,
            db(near),
            db(away)
        );
        assert!(db(near) <= -120.0, "{step}: {}", db(near));
        assert!(
            db(near) <= db(away) + 3.0,
            "{step}: {} vs {}",
            db(near),
            db(away)
        );
    }
}

#[test]
fn per_block_ratio_change_has_no_click() {
    let k = AsrcKernel::new(48_000, 48_000).unwrap();
    let src = tone(inc_48p(), AMP);
    // Triangle ±5 ppm at 8 ppm/s: period 2.5 s; run one period.
    let total = SETTLE + 120_000;
    for block in [48usize, 128, 480, 1024] {
        let flat = drive(&k, &src, total, block, |_| RHO_48P);
        let base = resid_vs_ideal(&flat, inc_48p(), SETTLE..total);
        let tri = |b: usize| {
            let t = (b * block) as f64 / 48_000.0;
            let x = (8e-6 * t + 5e-6).rem_euclid(20e-6); // 0..20 ppm
            let v = if x < 10e-6 { x } else { 20e-6 - x }; // 0..10 ppm
            RHO_48P * (1.0 + v - 5e-6)
        };
        let run = drive(&k, &src, total, block, tri);
        let res = resid_vs_ideal(&run, inc_48p(), SETTLE..total);
        println!(
            "per-block ratio, block {block}: residual {:.1} dBFS (constant ratio {:.1})",
            db(res),
            db(base)
        );
        assert!(db(res) <= -120.0, "{block}: {}", db(res));
        assert!(
            db(res) <= db(base) + 3.0,
            "{block}: {} vs {}",
            db(res),
            db(base)
        );
    }
}

// --------------------------------------------------- position and state

/// splitmix64, for deterministic property cases.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn position_agrees_with_plc_mapping() {
    let kernels: Vec<AsrcKernel> = [
        (48_000, 48_000),
        (44_100, 48_000),
        (96_000, 48_000),
        (192_000, 44_100),
    ]
    .iter()
    .map(|&(i, o)| AsrcKernel::new(i, o).unwrap())
    .collect();
    let mut rng = Rng(0x0b18ec);
    let mut a = Asrc::new(4096);
    let mut input: Vec<Frame> = Vec::new();
    let mut out = vec![[0.0f32; 2]; 4096];
    for case in 0..450 {
        let k = &kernels[case % kernels.len()];
        // Thirds: small R, R ≥ 2^53, and R near u64::MAX with room for the
        // block (n·ρ + H + 2 < 40 000), so no position saturates.
        let r = match case % 3 {
            0 => rng.below(1 << 40),
            1 => (1 << 53) + rng.below(1 << 62),
            _ => u64::MAX - 40_000 - rng.below(1 << 20),
        };
        let phi = rng.unit();
        let rho = k.nominal_rho() * 2f64.powf(rng.unit() * 2.0 - 1.0);
        let n = rng.below(4097) as usize;
        a.reset(k, r, phi);
        let need = a.input_needed(n, rho);
        let expect_end = if n == 0 {
            r
        } else {
            r + (phi + rho * (n - 1) as f64).floor() as u64 + u64::from(k.lookahead()) + 1
        };
        assert_eq!(
            a.next_input() + need as u64,
            expect_end.max(r),
            "case {case}"
        );
        input.clear();
        input.resize(need, [0.25, -0.25]);
        a.process(k, rho, &input, None, &mut out[..n]).unwrap();
        let (r2, phi2) = a.position();
        assert_eq!(r2 - r, (phi + rho * n as f64).floor() as u64, "case {case}");
        assert!(out_frames_until(r, phi, rho, r2) <= n as u64, "case {case}");
        assert!(
            (n as u64) < out_frames_until(r, phi, rho, r2 + 1),
            "case {case}"
        );
        assert!((0.0..1.0).contains(&phi2), "case {case}: {phi2}");
    }
}

/// Feeds `a` the frames it asks for from `src` and renders one block.
fn step(
    a: &mut Asrc,
    k: &AsrcKernel,
    src: &dyn Fn(u64) -> f64,
    rho: f64,
    zero_from: Option<u64>,
    out: &mut [Frame],
) {
    let need = a.input_needed(out.len(), rho);
    let first = a.next_input();
    let input: Vec<Frame> = (0..need as u64)
        .map(|i| {
            let v = src(first + i) as f32;
            [v, -v]
        })
        .collect();
    a.process(k, rho, &input, zero_from, out).unwrap();
}

#[test]
fn noop_seek_is_bit_identical() {
    for (fi, fo) in [(44_100, 48_000), (96_000, 44_100)] {
        let k = AsrcKernel::new(fi, fo).unwrap();
        let src = tone(1234.5 / f64::from(fi), AMP);
        let rho = k.nominal_rho() * 1.00003;
        let mut a = Asrc::new(BLOCK);
        let mut b = Asrc::new(BLOCK);
        a.reset(&k, 0, 0.0);
        b.reset(&k, 0, 0.0);
        let mut oa = [[0.0f32; 2]; BLOCK];
        let mut ob = [[0.0f32; 2]; BLOCK];
        for _ in 0..40 {
            step(&mut a, &k, &src, rho, None, &mut oa);
            let (r, phi) = b.position();
            b.seek(r, phi).unwrap();
            step(&mut b, &k, &src, rho, None, &mut ob);
            assert_eq!(oa, ob);
            assert_eq!(a.position(), b.position());
            assert_eq!(a.next_input(), b.next_input());
        }
    }
}

#[test]
fn forward_seek_equals_fresh_instance() {
    let k = AsrcKernel::new(48_000, 44_100).unwrap();
    let h = u64::from(k.lookahead());
    let src = tone(997.0 / 48_000.0, AMP);
    let rho = k.nominal_rho();
    for d in [1u64, 7, 34, 35, 100, 5000] {
        let mut a = Asrc::new(BLOCK);
        a.reset(&k, 1000, 0.25);
        let mut oa = [[0.0f32; 2]; BLOCK];
        for _ in 0..5 {
            step(&mut a, &k, &src, rho, None, &mut oa);
        }
        let (r, _) = a.position();
        let to = r + d;
        a.seek(to, 0.6).unwrap();
        assert!(a.next_input() >= to + 1 - h);
        // Fresh instance whose window starts at the same absolute frames.
        let mut f = Asrc::new(BLOCK);
        f.reset(&k, to + 1 - h, 0.0);
        f.seek(to, 0.6).unwrap();
        assert_eq!(f.position(), a.position());
        let mut of = [[0.0f32; 2]; BLOCK];
        for blk in 0..5 {
            step(&mut a, &k, &src, rho * 1.0002, None, &mut oa);
            step(&mut f, &k, &src, rho * 1.0002, None, &mut of);
            assert_eq!(oa, of, "d {d} block {blk}");
        }
    }
}

#[test]
fn reset_zeroes_history() {
    let k = AsrcKernel::new(44_100, 48_000).unwrap();
    let src = tone(997.0 / 44_100.0, AMP);
    let zero = |_| 0.0;
    let mut a = Asrc::new(BLOCK);
    a.reset(&k, 0, 0.0);
    let mut o = [[0.0f32; 2]; BLOCK];
    for _ in 0..10 {
        step(&mut a, &k, &src, k.nominal_rho(), None, &mut o);
    }
    a.reset(&k, 777, 0.5);
    assert_eq!(a.position(), (777, 0.5));
    assert_eq!(a.next_input(), 777);
    step(&mut a, &k, &zero, k.nominal_rho(), None, &mut o);
    assert!(o.iter().all(|f| *f == [0.0, 0.0]));
    // After a reset the output equals a brand-new instance.
    a.reset(&k, 50_000, 0.125);
    let mut f = Asrc::new(BLOCK);
    f.reset(&k, 50_000, 0.125);
    let mut of = [[0.0f32; 2]; BLOCK];
    for _ in 0..5 {
        step(&mut a, &k, &src, k.nominal_rho(), None, &mut o);
        step(&mut f, &k, &src, k.nominal_rho(), None, &mut of);
        assert_eq!(o, of);
    }
}

#[test]
fn zero_from_matches_zeroed_input() {
    let k = AsrcKernel::new(44_100, 48_000).unwrap();
    let rho = k.nominal_rho();
    let src = tone(997.0 / 44_100.0, AMP);
    let mut worst = 0.0f32;
    for at_off in [0u64, 1, 31, 32, 200, 440, 600] {
        let mut a = Asrc::new(BLOCK);
        a.reset(&k, 0, 0.0);
        let mut oa = [[0.0f32; 2]; BLOCK];
        for _ in 0..4 {
            step(&mut a, &k, &src, rho, None, &mut oa);
        }
        let at = a.position().0 + at_off;
        step(&mut a, &k, &src, rho, Some(at), &mut oa);
        // Reference: the same history and input, with every frame from
        // `at` on (some already buffered) set to zero.
        let zeroed = |m: u64| if m >= at { 0.0 } else { src(m) };
        let mut z = Asrc::new(BLOCK);
        z.reset(&k, 0, 0.0);
        let mut oz = [[0.0f32; 2]; BLOCK];
        for _ in 0..5 {
            step(&mut z, &k, &zeroed, rho, None, &mut oz);
        }
        let diff = oa
            .iter()
            .zip(&oz)
            .flat_map(|(x, y)| [(x[0] - y[0]).abs(), (x[1] - y[1]).abs()])
            .fold(0.0f32, f32::max);
        worst = worst.max(diff);
        assert!(diff <= 1e-6, "at +{at_off}: {diff}");
        if at_off >= 512 {
            assert_eq!(oa, oz, "no frame masked");
        }
    }
    println!("zero_from vs zeroed input: max |diff| {worst:e}");
}

#[test]
fn zero_from_short_input_rules() {
    let k = AsrcKernel::new(48_000, 48_000).unwrap();
    let mut a = Asrc::new(BLOCK);
    a.reset(&k, 100, 0.0);
    let need = a.input_needed(BLOCK, 1.0);
    assert_eq!(need, 480 + 32);
    let ni = a.next_input();
    let input = vec![[0.5f32, 0.5]; need];
    let mut o = [[0.0f32; 2]; BLOCK];
    let short = &input[..need - 5];
    let at_ok = ni + (need - 5) as u64;
    let err = AsrcError::InputLength {
        needed: need,
        got: need - 5,
    };
    let state = |a: &Asrc| (a.position(), a.next_input(), a.input_needed(BLOCK, 1.0));
    let before = state(&a);
    let mut long = input.clone();
    long.push([0.0; 2]);
    let other = AsrcKernel::new(44_100, 48_000).unwrap();
    let mut big = vec![[7.0f32; 2]; BLOCK + 1];
    o.fill([7.0; 2]);
    let cases: [(Result<(), AsrcError>, AsrcError); 6] = [
        (a.process(&k, 1.0, short, None, &mut o), err),
        (a.process(&k, 1.0, short, Some(at_ok + 1), &mut o), err),
        (
            a.process(&k, 1.0, &long, None, &mut o),
            AsrcError::InputLength {
                needed: need,
                got: need + 1,
            },
        ),
        (
            a.process(&other, 1.0, &input, None, &mut o),
            AsrcError::KernelMismatch,
        ),
        (
            a.process(&k, 1.0, &input, None, &mut big),
            AsrcError::BlockTooLong {
                len: BLOCK + 1,
                max: BLOCK,
            },
        ),
        (a.seek(99, 0.5), AsrcError::SeekBackward { to: 99, r: 100 }),
    ];
    for (i, (got, want)) in cases.into_iter().enumerate() {
        assert_eq!(got, Err(want), "case {i}");
        assert_eq!(state(&a), before, "case {i} changed the state");
    }
    assert!(
        o.iter().all(|f| *f == [7.0; 2]),
        "failed calls must not write"
    );
    assert!(
        big.iter().all(|f| *f == [7.0; 2]),
        "failed calls must not write"
    );
    let mut b = a.clone();
    b.process(&k, 1.0, short, Some(at_ok), &mut o).unwrap();
    assert_eq!(b.next_input(), at_ok);
    assert!(o.iter().all(|f| f[0].is_finite()));
    // The missing frames are owed: the next call asks for them again.
    assert_eq!(b.input_needed(BLOCK, 1.0), 480 + 5);
}

#[test]
fn zero_from_mask_is_not_destructive() {
    let k = AsrcKernel::new(44_100, 48_000).unwrap();
    let rho = k.nominal_rho();
    let src = tone(997.0 / 44_100.0, AMP);
    let mut a = Asrc::new(BLOCK);
    let mut r = Asrc::new(BLOCK);
    a.reset(&k, 0, 0.0);
    r.reset(&k, 0, 0.0);
    let mut oa = [[0.0f32; 2]; BLOCK];
    let mut or = [[0.0f32; 2]; BLOCK];
    for _ in 0..3 {
        step(&mut a, &k, &src, rho, None, &mut oa);
        step(&mut r, &k, &src, rho, None, &mut or);
    }
    // Mask from a frame that stays in the window after the block.
    let at = a.position().0 + 430;
    step(&mut a, &k, &src, rho, Some(at), &mut oa);
    step(&mut r, &k, &src, rho, None, &mut or);
    assert_ne!(oa, or);
    assert_eq!(a.position(), r.position());
    assert_eq!(a.next_input(), r.next_input());
    // The masked frames are intact: a seek and the next blocks match.
    let (pr, _) = a.position();
    a.seek(pr + 3, 0.5).unwrap();
    r.seek(pr + 3, 0.5).unwrap();
    for _ in 0..3 {
        step(&mut a, &k, &src, rho, None, &mut oa);
        step(&mut r, &k, &src, rho, None, &mut or);
        assert_eq!(oa, or);
    }
}

#[test]
fn rho_guard_and_hot_input() {
    let k = AsrcKernel::new(96_000, 48_000).unwrap();
    let nom = k.nominal_rho();
    let mut a = Asrc::new(BLOCK);
    a.reset(&k, 0, 0.0);
    let mut o = [[0.0f32; 2]; BLOCK];
    // Full-scale ±4.0 alternating input, the worst case for the sum.
    let hot = |m: u64| if m.is_multiple_of(2) { 4.0 } else { -4.0 };
    let mut peak = 0.0f32;
    for (rho, used) in [
        (f64::NAN, nom),
        (f64::INFINITY, nom),
        (f64::NEG_INFINITY, nom),
        (-3.0, nom),
        (0.0, nom),
        (1e-300, nom * 0.5),
        (1e300, nom * 2.0),
        (f64::MAX, nom * 2.0),
        (nom * 1.5, nom * 1.5),
    ] {
        assert_eq!(k.guard_rho(rho), used);
        let (r0, phi0) = a.position();
        assert_eq!(a.input_needed(BLOCK, rho), a.input_needed(BLOCK, used));
        step(&mut a, &k, &hot, rho, None, &mut o);
        let end = phi0 + used * BLOCK as f64;
        assert_eq!(a.position(), (r0 + end.floor() as u64, end - end.floor()));
        for f in &o {
            assert!(f[0].is_finite() && f[1].is_finite());
            peak = peak.max(f[0].abs()).max(f[1].abs());
        }
    }
    println!("rho guard: peak |out| for ±4.0 alternating input {peak}");
    // A square wave at Nyquist is in the stopband; the bound is loose.
    assert!(peak <= 16.0, "{peak}");
    let k2 = AsrcKernel::new(192_000, 44_100).unwrap();
    assert!(k2.guard_rho(1e300) <= MAX_RHO);
}

#[test]
fn errors_change_nothing() {
    let k = AsrcKernel::new(48_000, 48_000).unwrap();
    let other = AsrcKernel::new(44_100, 48_000).unwrap();
    let mut a = Asrc::new(BLOCK);
    let mut o = vec![[0.0f32; 2]; BLOCK + 1];
    assert_eq!(
        a.process(&k, 1.0, &[], None, &mut o[..1]),
        Err(AsrcError::NotBound)
    );
    assert_eq!(a.seek(5, 0.0), Err(AsrcError::NotBound));
    assert_eq!(a.input_needed(BLOCK, 1.0), 0);
    a.reset(&k, 10, 0.0);
    assert_eq!(
        a.process(&other, 1.0, &[], None, &mut o[..1]),
        Err(AsrcError::KernelMismatch)
    );
    assert_eq!(
        a.process(&k, 1.0, &[], None, &mut o),
        Err(AsrcError::BlockTooLong {
            len: BLOCK + 1,
            max: BLOCK
        })
    );
    assert_eq!(
        a.seek(9, 0.0),
        Err(AsrcError::SeekBackward { to: 9, r: 10 })
    );
    assert_eq!(a.position(), (10, 0.0));
    assert_eq!(a.next_input(), 10);
    // A zero-length block is fine and moves nothing.
    a.process(&k, 1.0, &[], None, &mut o[..0]).unwrap();
    assert_eq!(a.position(), (10, 0.0));
    // A reset with the other kernel rebinds.
    a.reset(&other, 0, 0.0);
    assert_eq!(a.input_needed(1, other.nominal_rho()), 33);
    assert_eq!(lookahead_frames(44_100, 48_000), 32);
}

#[test]
fn startup_reads_zeros_before_reset_index() {
    // reset(to) with to < H − 1: the window reaches below index 0, and
    // everything below `to` reads as zero.
    let k = AsrcKernel::new(96_000, 48_000).unwrap();
    let ones = |m: u64| if m >= 3 { 1.0 } else { 0.0 };
    let mut a = Asrc::new(BLOCK);
    a.reset(&k, 3, 0.0);
    assert_eq!(a.input_needed(BLOCK, 2.0), 2 * (BLOCK - 1) + 64 + 1);
    let mut b = Asrc::new(BLOCK);
    b.reset(&k, 0, 0.0);
    b.seek(3, 0.0).unwrap();
    assert_eq!(b.next_input(), 0);
    let mut oa = [[0.0f32; 2]; BLOCK];
    let mut ob = [[0.0f32; 2]; BLOCK];
    for _ in 0..3 {
        step(&mut a, &k, &ones, 2.0, None, &mut oa);
        step(&mut b, &k, &ones, 2.0, None, &mut ob);
        assert_eq!(oa, ob);
    }
    assert!((oa[BLOCK - 1][0] - 1.0).abs() < 1e-4, "{:?}", oa[BLOCK - 1]);
}

#[test]
fn positions_near_u64_max_saturate_without_panic() {
    let k = AsrcKernel::new(96_000, 48_000).unwrap();
    let h = u64::from(k.lookahead());
    let input = vec![[0.5f32, -0.5]; 4096];
    let mut o = [[0.0f32; 2]; BLOCK];
    // `next_input` never decreases within one `Asrc`; `last` is the value
    // at the previous check.
    let check = |a: &Asrc, last: &mut u64, what: &str| {
        assert!(a.next_input() >= *last, "{what}: next_input went back");
        *last = a.next_input();
        let (r, phi) = a.position();
        assert!(a.next_input() <= r.saturating_add(h + 1), "{what}");
        assert!((0.0..1.0).contains(&phi), "{what}");
        // Never stuck: the next block asks for a bounded number of frames.
        assert!(
            a.input_needed(BLOCK, 2.0) <= 2 * BLOCK + 2 * h as usize,
            "{what}"
        );
    };
    let mut run = |a: &mut Asrc, last: &mut u64, blocks: usize, what: &str| {
        for _ in 0..blocks {
            let need = a.input_needed(BLOCK, 2.0);
            a.process(&k, 2.0, &input[..need], None, &mut o).unwrap();
            assert!(o.iter().all(|f| f[0].is_finite()), "{what}");
            check(a, last, what);
        }
    };
    // At R = u64::MAX the position no longer advances, no more input is
    // wanted, and a block rendered then is exactly silent; only `reset`
    // leaves the state, and it works as usual. Checked on a clone, so the
    // monotonic `next_input` check of the caller is not disturbed.
    let saturated = |a: &Asrc, what: &str| {
        let mut a = a.clone();
        assert_eq!(a.position().0, u64::MAX, "{what}");
        assert_eq!(a.input_needed(BLOCK, 2.0), 0, "{what}");
        let mut out = [[9.0f32; 2]; BLOCK];
        a.process(&k, 2.0, &[], None, &mut out).unwrap();
        assert!(out.iter().all(|f| *f == [0.0, 0.0]), "{what}: not silent");
        assert_eq!(a.position().0, u64::MAX, "{what}");
        a.reset(&k, 1000, 0.0);
        assert_eq!(a.position(), (1000, 0.0), "{what}");
        let need = a.input_needed(BLOCK, 2.0);
        assert!(need > 0, "{what}");
        a.process(&k, 2.0, &input[..need], None, &mut out).unwrap();
        assert!(out.iter().all(|f| f[0].is_finite()), "{what}");
    };
    let mut a = Asrc::new(BLOCK);
    let mut last = 0;
    a.reset(&k, 0, 0.0);
    a.seek(u64::MAX, 0.0).unwrap();
    // The window starts at R - H + 1 even at R = u64::MAX.
    assert_eq!(a.next_input(), u64::MAX - h + 1);
    check(&a, &mut last, "seek to MAX");
    // The window is not yet full: one more block takes input (H - 1
    // frames) and may render signal; from the next one on, nothing is
    // needed and the output is silent.
    assert!(a.input_needed(BLOCK, 2.0) > 0, "seek to MAX");
    run(&mut a, &mut last, 1, "first block at MAX");
    saturated(&a, "first block at MAX");
    run(&mut a, &mut last, 2, "blocks at MAX");
    saturated(&a, "blocks at MAX");
    for start in [u64::MAX - 10, u64::MAX - 600, u64::MAX - 2000] {
        let mut a = Asrc::new(BLOCK);
        let mut last = 0;
        a.reset(&k, start, 0.0);
        check(&a, &mut last, "reset");
        run(&mut a, &mut last, 3, "blocks from near MAX");
        assert_eq!(a.position().0, u64::MAX);
        saturated(&a, "blocks from near MAX");
        a.seek(u64::MAX, 0.25).unwrap();
        check(&a, &mut last, "final seek");
    }
}

// ------------------------------------------------------------- timing

#[test]
#[ignore = "timed; run in release with --ignored --nocapture"]
fn timed_ns_per_output_frame() {
    let n_out = 480_000usize;
    for (fi, fo) in [
        (48_000, 48_000),
        (44_100, 48_000),
        (48_000, 44_100),
        (96_000, 48_000),
        (192_000, 48_000),
        (192_000, 44_100),
    ] {
        let k = AsrcKernel::new(fi, fo).unwrap();
        let rho = k.nominal_rho() * 1.0001;
        let mut best = f64::INFINITY;
        for _ in 0..5 {
            let mut a = Asrc::new(BLOCK);
            a.reset(&k, 0, 0.0);
            let input = vec![[0.25f32, -0.25]; a.input_needed(BLOCK, rho) + 64];
            let mut o = [[0.0f32; 2]; BLOCK];
            let t0 = std::time::Instant::now();
            for _ in 0..n_out / BLOCK {
                let need = a.input_needed(BLOCK, rho);
                a.process(&k, rho, std::hint::black_box(&input[..need]), None, &mut o)
                    .unwrap();
                std::hint::black_box(&o);
            }
            best = best.min(t0.elapsed().as_secs_f64());
        }
        let ns = best / n_out as f64 * 1e9;
        println!(
            "timed {fi}->{fo}: {} taps, {ns:.1} ns per stereo output frame, {:.3} ns per tap",
            k.taps(),
            ns / k.taps() as f64
        );
    }
}
