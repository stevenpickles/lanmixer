use std::hint::black_box;

use lanmixer_testkit::no_alloc::assert_no_alloc;

#[test]
fn harness_works_from_dsp() {
    let mut v: Vec<f32> = Vec::with_capacity(4);
    let v = assert_no_alloc(|| {
        v.push(black_box(0.5));
        v
    });
    assert_eq!(v, [0.5]);
}
