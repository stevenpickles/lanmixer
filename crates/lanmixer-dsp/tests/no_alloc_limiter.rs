use std::hint::black_box;

use lanmixer_dsp::limiter::{MasterBus, mix_into};
use lanmixer_testkit::no_alloc::assert_no_alloc;

#[test]
fn mix_and_limit_do_not_allocate_in_any_state() {
    let mut m = MasterBus::new(48_000, -0.3, 0.0);
    let hot = [[3.0f32, -2.5]; 480];
    let quiet = [[0.1f32, -0.1]; 480];
    let zeros = [[0.0f32; 2]; 480];
    let mut bus = [[0.0f32; 2]; 480];

    // Limiting.
    assert_no_alloc(|| {
        for _ in 0..10 {
            bus.fill([0.0, 0.0]);
            mix_into(&mut bus, black_box(&hot));
            mix_into(&mut bus, black_box(&quiet));
            m.process(black_box(&mut bus));
        }
    });
    assert!(m.gain_reduction_db() > 1.0, "not limiting");

    // Releasing.
    assert_no_alloc(|| {
        for _ in 0..10 {
            bus.fill([0.0, 0.0]);
            mix_into(&mut bus, black_box(&quiet));
            m.process(black_box(&mut bus));
        }
    });
    assert!(m.gain_db() < 0.0, "not releasing");

    // Idle (gain at rest, fast path).
    m.reset();
    assert_no_alloc(|| {
        for _ in 0..10 {
            bus.fill([0.0, 0.0]);
            mix_into(&mut bus, black_box(&quiet));
            mix_into(&mut bus, black_box(&zeros));
            m.process(black_box(&mut bus));
        }
    });
    assert_eq!(m.gain_db(), 0.0);
    assert_eq!(m.gain_reduction_db(), 0.0);
}
