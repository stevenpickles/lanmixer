use std::hint::black_box;

use lanmixer_dsp::asrc::{Asrc, AsrcKernel, MAX_RHO};
use lanmixer_dsp::ringbuf::Frame;
use lanmixer_testkit::no_alloc::assert_no_alloc;

const BLOCK: usize = 480;

#[test]
fn process_seek_reset_do_not_allocate() {
    for (fi, fo) in [
        (48_000, 48_000),
        (44_100, 48_000),
        (96_000, 48_000),
        (192_000, 44_100),
    ] {
        // Everything that allocates or drops is outside the scope.
        let k = AsrcKernel::new(fi, fo).unwrap();
        let mut a = Asrc::new(BLOCK);
        let input: Vec<Frame> = (0..(MAX_RHO * BLOCK as f64) as usize + 512)
            .map(|i| {
                let v = (i as f32 * 0.01).sin() * 0.5;
                [v, -v]
            })
            .collect();
        let mut out = vec![[0.0f32; 2]; BLOCK];
        let nom = k.nominal_rho();
        assert_no_alloc(|| {
            a.reset(&k, 0, 0.0);
            for b in 0..1000u32 {
                let rho = nom * (1.0 + 300e-6 * (f64::from(b) * 0.1).sin());
                if b % 100 == 50 {
                    let (r, phi) = a.position();
                    a.seek(r + u64::from(b % 7), phi).unwrap();
                }
                if b == 700 {
                    a.reset(&k, 1_000_000, 0.5);
                }
                let need = a.input_needed(BLOCK, rho);
                let zero_from = (b % 10 == 3).then(|| a.next_input() + 10);
                a.process(&k, rho, black_box(&input[..need]), zero_from, &mut out)
                    .unwrap();
                black_box(&out);
            }
        });
        assert!(out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
        assert!(a.position().0 > 1_000_000, "{fi}->{fo}");
    }
}
