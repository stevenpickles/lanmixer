use std::hint::black_box;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use lanmixer_testkit::no_alloc::{__scope_depth, AllocCounts, assert_no_alloc, count_allocs};

/// Allocates and leaks one box in a way the optimizer cannot remove.
fn leak_box() {
    std::mem::forget(black_box(Box::new(black_box(1u8))));
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
}

#[test]
fn in_capacity_push_passes() {
    let mut v: Vec<u32> = Vec::with_capacity(16);
    let v = assert_no_alloc(|| {
        for i in 0..16 {
            black_box(&mut v).push(black_box(i));
        }
        v
    });
    assert_eq!(v.len(), 16);
}

#[test]
#[should_panic(expected = "allocation in no-alloc scope: 1 alloc, 0 realloc, 0 dealloc")]
fn vec_growth_panics() {
    let mut v: Vec<u32> = Vec::new();
    assert_no_alloc(|| {
        black_box(&mut v).push(black_box(1));
    });
}

#[test]
#[should_panic(expected = "allocation in no-alloc scope: 1 alloc, 0 realloc, 0 dealloc")]
fn box_new_panics() {
    assert_no_alloc(leak_box);
}

#[test]
#[should_panic(expected = "allocation in no-alloc scope: 0 alloc, 0 realloc, 1 dealloc")]
fn dropping_preallocated_box_panics() {
    let b = Box::new(black_box(7u64));
    assert_no_alloc(move || drop(black_box(b)));
}

#[test]
fn counts_are_reported() {
    let ((), c) = count_allocs(|| {
        let b = black_box(Box::new(black_box(1u32)));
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
        black_box(&mut v).reserve(4096);
        v
    });
    assert_eq!(c.reallocs, 1);
    assert_eq!(c.allocs, 0);
    drop(v);
}

#[test]
fn other_thread_does_not_trip_scope() {
    let started = AtomicBool::new(false);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                drop(black_box(Box::new(black_box(0u64))));
                started.store(true, Ordering::Release);
            }
        });
        while !started.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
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
    let (inner, outer) = {
        let (inner, outer) = count_allocs(|| {
            let ((), inner) = count_allocs(leak_box);
            leak_box();
            inner
        });
        (inner, outer)
    };
    assert_eq!(inner.allocs, 1);
    assert_eq!(outer.allocs, 2);
    assert_eq!(__scope_depth(), 0);
}

#[test]
fn nested_inner_violation_fails_outer() {
    // The inner scope does not panic; the outer one must still fail.
    let r = catch_unwind(|| {
        assert_no_alloc(|| {
            let ((), inner) = count_allocs(leak_box);
            assert_eq!(inner.allocs, 1);
        })
    });
    let payload = r.unwrap_err();
    assert_eq!(
        panic_message(&*payload),
        Some("allocation in no-alloc scope: 1 alloc, 0 realloc, 0 dealloc")
    );
    assert_eq!(__scope_depth(), 0);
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
    assert_eq!(panic_message(&*payload), Some("boom"));
    assert_eq!(__scope_depth(), 0);
    // Allocating outside a scope is not counted afterwards.
    drop(black_box(Box::new(1u8)));
    let ((), c) = count_allocs(|| ());
    assert!(c.is_zero());
}
