use lanmixer_dsp::ringbuf::{SLOT_EVENT_CAPACITY, SLOT_RING_FRAMES, event_queue, frame_ring};

fn fr(i: usize) -> [f32; 2] {
    [i as f32, -(i as f32)]
}

#[test]
fn capacity_is_exact() {
    assert_eq!(SLOT_RING_FRAMES, 38_400);
    assert_eq!(SLOT_EVENT_CAPACITY, 256);
    let (mut p, c) = frame_ring(SLOT_RING_FRAMES);
    assert_eq!(p.capacity(), 38_400);
    assert_eq!(c.capacity(), 38_400);
    assert_eq!(p.free_frames(), 38_400);
    assert!(p.push_zeros(38_400));
    assert_eq!(p.free_frames(), 0);
    assert_eq!(c.available_frames(), 38_400);
    assert!(!p.push_zeros(1));
}

#[test]
fn empty_pop_and_skip() {
    let (_p, mut c) = frame_ring(8);
    let mut out = [[9.0; 2]; 4];
    assert_eq!(c.pop_frames(&mut out), 0);
    assert_eq!(out, [[9.0; 2]; 4]);
    assert_eq!(c.skip(3), 0);
}

#[test]
fn full_is_all_or_nothing() {
    let (mut p, mut c) = frame_ring(8);
    let a: Vec<_> = (0..6).map(fr).collect();
    assert!(p.push_frames(&a));
    let b: Vec<_> = (6..9).map(fr).collect();
    assert!(!p.push_frames(&b));
    let mut calls = 0;
    assert!(!p.push_with(3, |_| {
        calls += 1;
        [0.0; 2]
    }));
    assert_eq!(calls, 0);
    assert_eq!(c.available_frames(), 6);
    assert!(p.push_frames(&b[..2]));
    assert_eq!(c.available_frames(), 8);
    let mut out = [[0.0; 2]; 8];
    assert_eq!(c.pop_frames(&mut out), 8);
    assert_eq!(out.to_vec(), (0..8).map(fr).collect::<Vec<_>>());
}

#[test]
fn wrap_around_preserves_order() {
    let (mut p, mut c) = frame_ring(8);
    let mut next = 0usize;
    let mut expect = 0usize;
    for round in 0..50 {
        let n = (1 + round % 7).min(p.free_frames());
        assert!(p.push_with(n, |i| fr(next + i)));
        next += n;
        let mut out = [[0.0; 2]; 5];
        let got = c.pop_frames(&mut out[..(round % 5) + 1]);
        for f in &out[..got] {
            assert_eq!(*f, fr(expect));
            expect += 1;
        }
        // Drain fully every few rounds so free space varies.
        if round % 3 == 0 {
            let s = c.available_frames();
            assert_eq!(c.skip(s), s);
            expect = next;
        }
    }
}

#[test]
fn skip_discards_oldest_and_clamps() {
    let (mut p, mut c) = frame_ring(8);
    assert!(p.push_with(8, fr));
    assert_eq!(c.skip(3), 3);
    assert_eq!(c.available_frames(), 5);
    let mut out = [[0.0; 2]; 1];
    assert_eq!(c.pop_frames(&mut out), 1);
    assert_eq!(out[0], fr(3));
    assert_eq!(c.skip(100), 4);
    assert_eq!(c.available_frames(), 0);
}

#[test]
fn event_queue_fifo_and_full() {
    let (mut p, mut c) = event_queue::<u32>(SLOT_EVENT_CAPACITY);
    assert!(c.is_empty());
    for i in 0..256 {
        assert!(p.push(i));
    }
    assert!(!p.push(999));
    assert_eq!(c.len(), 256);
    for i in 0..256 {
        assert_eq!(c.pop(), Some(i));
    }
    assert_eq!(c.pop(), None);
    assert_eq!(p.free(), 256);
}

#[test]
fn two_thread_ordered_sequence() {
    const TOTAL: usize = 2_000_000;
    let (mut p, mut c) = frame_ring(1000);
    std::thread::scope(|s| {
        s.spawn(move || {
            let mut next = 0usize;
            let mut chunk = 1usize;
            while next < TOTAL {
                let n = chunk.min(TOTAL - next);
                if p.push_with(n, |i| fr(next + i)) {
                    next += n;
                    chunk = chunk % 333 + 1 + (next % 7);
                } else {
                    std::thread::yield_now();
                }
            }
        });
        let mut expect = 0usize;
        let mut buf = [[0.0f32; 2]; 257];
        while expect < TOTAL {
            let want = 1 + expect % 257;
            let got = c.pop_frames(&mut buf[..want]);
            if got == 0 {
                std::thread::yield_now();
            }
            for f in &buf[..got] {
                assert_eq!(*f, fr(expect), "out of order at {expect}");
                expect += 1;
            }
        }
        assert_eq!(c.available_frames(), 0);
    });
}
