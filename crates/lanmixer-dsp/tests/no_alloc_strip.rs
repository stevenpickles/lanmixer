use std::hint::black_box;

use lanmixer_dsp::channel::{ChannelStrip, StripCommand, StripCommandCell, StripParams};
use lanmixer_dsp::ringbuf::{event_queue, frame_ring};
use lanmixer_testkit::no_alloc::assert_no_alloc;

#[test]
fn ring_paths_do_not_allocate() {
    let (mut p, mut c) = frame_ring(64);
    let src = [[0.25f32, -0.25]; 40];
    let mut out = [[0.0f32; 2]; 40];
    assert_no_alloc(|| {
        for _ in 0..10 {
            assert!(p.push_frames(black_box(&src)));
            assert_eq!(p.free_frames(), 24);
            assert!(!p.push_frames(&src[..30]));
            assert_eq!(c.available_frames(), 40);
            assert_eq!(c.pop_frames(&mut out[..25]), 25);
            assert_eq!(c.skip(10), 10);
            assert!(p.push_with(50, |i| [i as f32; 2]));
            assert!(p.push_zeros(0));
            assert!(p.push_zeros(5));
            assert_eq!(c.skip(1000), 60);
        }
    });
}

#[test]
fn event_paths_do_not_allocate() {
    let (mut p, mut c) = event_queue::<(u32, u64)>(8);
    assert_no_alloc(|| {
        for i in 0..100u32 {
            assert!(p.push((i, u64::from(i))));
            assert_eq!(c.len(), 1);
            assert_eq!(c.pop(), Some((i, u64::from(i))));
        }
        assert_eq!(c.pop(), None);
    });
}

#[test]
fn strip_command_and_meter_paths_do_not_allocate() {
    let (mut s, mut r) = ChannelStrip::new_metered(48_000);
    let cell = StripCommandCell::new();
    let mut block = [[0.5f32, -0.5]; 480];
    assert_no_alloc(|| {
        for i in 0..20u32 {
            cell.publish(&StripCommand {
                generation: i + 1,
                params: StripParams {
                    gain_db: -(i as f32),
                    pan: 0.1 * (i as f32 - 10.0),
                    muted: i % 5 == 0,
                },
            });
            let cmd = cell.load();
            s.set_params(cmd.params);
            let _ = black_box(r.read());
            s.process(black_box(&mut block));
        }
        let _ = black_box(r.read());
    });
    // Unmetered strip too.
    let mut s = ChannelStrip::new(44_100);
    assert_no_alloc(|| {
        s.set_params(StripParams {
            gain_db: 3.0,
            pan: -0.5,
            muted: false,
        });
        s.process(black_box(&mut block));
    });
}
