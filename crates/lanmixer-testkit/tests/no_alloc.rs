use std::hint::black_box;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use lanmixer_testkit::no_alloc::{AllocCounts, assert_no_alloc, count_allocs};

#[test]
fn in_capacity_push_passes() {
    let mut v: Vec<u32> = Vec::with_capacity(16);
    let v = assert_no_alloc(|| {
        for i in 0..16 {
            v.push(black_box(i));
        }
        v
    });
    assert_eq!(v.len(), 16);
}

#[test]
#[should_panic(expected = "allocation in no-alloc scope")]
fn vec_growth_panics() {
    let mut v: Vec<u32> = Vec::new();
    assert_no_alloc(|| {
        v.push(black_box(1));
    });
}

#[test]
#[should_panic(expected = "allocation in no-alloc scope: 1 alloc")]
fn box_new_panics() {
    assert_no_alloc(|| {
        let b = Box::new(black_box(7u64));
        // Leak so the failure is the allocation, not the drop.
        std::mem::forget(black_box(b));
    });
}

#[test]
#[should_panic(expected = "0 alloc, 0 realloc, 1 dealloc")]
fn dropping_preallocated_box_panics() {
    let b = Box::new(black_box(7u64));
    assert_no_alloc(move || drop(black_box(b)));
}

#[test]
fn counts_are_reported() {
    let ((), c) = count_allocs(|| {
        let b = Box::new(black_box(1u32));
        drop(black_box(b));
    });
    assert_eq!(
        c,
        AllocCounts {
            allocs: 1,
            reallocs: 0,
            deallocs: 1
        }
    );
    let (_, c) = count_allocs(|| black_box(1));
    assert!(c.is_zero());
}

#[test]
fn realloc_is_counted() {
    let mut v: Vec<u8> = Vec::with_capacity(4);
    v.push(1);
    let (v, c) = count_allocs(|| {
        v.reserve(4096);
        v
    });
    assert_eq!(c.reallocs, 1);
    assert_eq!(c.allocs, 0);
    drop(v);
}

#[test]
fn other_thread_does_not_trip_scope() {
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                drop(black_box(Box::new(black_box(0u64))));
            }
        });
        for _ in 0..50 {
            assert_no_alloc(|| {
                for i in 0..10_000 {
                    black_box(i);
                }
            });
        }
        stop.store(true, Ordering::Relaxed);
    });
}

#[test]
fn nested_scope_counts_accumulate() {
    let ((inner, ()), outer) = count_allocs(|| {
        let r = count_allocs(|| std::mem::forget(Box::new(black_box(1u8))));
        std::mem::forget(Box::new(black_box(2u8)));
        (r.1, ())
    });
    assert_eq!(inner.allocs, 1);
    assert_eq!(outer.allocs, 2);
}

#[test]
fn nested_inner_violation_fails_outer() {
    let r = catch_unwind(|| {
        assert_no_alloc(|| {
            assert_no_alloc(|| {
                std::mem::forget(Box::new(black_box(1u8)));
            });
        })
    });
    assert!(r.is_err());
    // State restored: a clean scope still passes afterwards.
    assert_no_alloc(|| black_box(1));
}

#[test]
fn panic_inside_scope_restores_state() {
    let r = catch_unwind(AssertUnwindSafe(|| {
        assert_no_alloc(|| {
            // Allocation here is ignored: the original panic wins.
            let s = String::from(black_box("boom"));
            panic!("{s}");
        })
    }));
    let payload = r.unwrap_err();
    let msg = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied());
    assert_eq!(msg, Some("boom"));
    // Depth and counters are clean: allocating outside a scope is not
    // counted, and an empty scope reports zero.
    drop(black_box(Box::new(1u8)));
    let ((), c) = count_allocs(|| ());
    assert!(c.is_zero());
}
