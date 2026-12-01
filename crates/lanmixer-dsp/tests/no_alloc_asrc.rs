use std::hint::black_box;

use lanmixer_dsp::asrc::{Asrc, AsrcError, AsrcKernel, MAX_RHO};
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
        let other = if fi == 48_000 && fo == 48_000 {
            AsrcKernel::new(44_100, 48_000).unwrap()
        } else {
            AsrcKernel::new(48_000, 48_000).unwrap()
        };
        let mut unbound = Asrc::new(BLOCK);
        let mut big = vec![[0.0f32; 2]; BLOCK + 1];
        assert_no_alloc(|| {
            // Every error path.
            let e = unbound.process(&k, nom, &input[..1], None, &mut out);
            assert!(e == Err(AsrcError::NotBound));
            assert!(unbound.seek(1, 0.0) == Err(AsrcError::NotBound));
            a.reset(&k, 1000, 0.0);
            assert!(a.seek(999, 0.0).is_err());
            assert!(a.process(&other, nom, &input[..1], None, &mut out).is_err());
            assert!(a.process(&k, nom, &input[..1], None, &mut big).is_err());
            let need = a.input_needed(BLOCK, nom);
            assert!(
                a.process(&k, nom, &input[..need + 1], None, &mut out)
                    .is_err()
            );
            assert!(
                a.process(&k, nom, &input[..need - 1], None, &mut out)
                    .is_err()
            );
            // A short input under zero_from.
            let at = a.next_input() + need as u64 - 20;
            a.process(&k, nom, &input[..need - 20], Some(at), &mut out)
                .unwrap();
            // A far seek: nothing buffered survives (d ≥ fill).
            let (r, phi) = a.position();
            a.seek(r + 100_000, phi).unwrap();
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
