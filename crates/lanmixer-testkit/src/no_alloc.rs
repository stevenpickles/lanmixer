//! No-allocation test harness for real-time code paths.
//!
//! Linking this crate installs a counting global allocator
//! ([`CountingAlloc`], wrapping [`std::alloc::System`]) in the final binary.
//! [`assert_no_alloc`] runs a closure and panics if the current thread
//! allocated, reallocated or deallocated while it ran; [`count_allocs`] is
//! the non-panicking form that returns the counts.
//!
//! ```
//! use lanmixer_testkit::no_alloc::assert_no_alloc;
//!
//! let mut v: Vec<u32> = Vec::with_capacity(8);
//! let v = assert_no_alloc(|| {
//!     v.push(1);
//!     v
//! });
//! assert_eq!(v, [1]);
//! ```
//!
//! # Limits
//!
//! * Binaries linking this crate cannot define their own global allocator.
//!   Keep `lanmixer-testkit` a dev-dependency only.
//! * Counting is per thread. Threads spawned inside the scope are not
//!   covered.
//! * `println!` and panic formatting inside the scope allocate and will be
//!   counted.
//! * Locks and syscalls are not detected; code review still covers them.
//! * Violations inside `assert_no_alloc` are not reported while the thread is
//!   already unwinding; the original panic wins.
//! * Native thread-local storage is assumed. On targets with emulated TLS the
//!   counters would allocate and recurse into the allocator.
//! * Values dropped inside the scope count as deallocations. Return the
//!   value from the closure (as in the example) to drop it outside.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::thread::LocalKey;

thread_local! {
    // Const-initialized `Cell<usize>` has no lazy init and no destructor, so
    // access from inside the allocator never allocates.
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static REALLOCS: Cell<usize> = const { Cell::new(0) };
    static DEALLOCS: Cell<usize> = const { Cell::new(0) };
}

/// Allocation, reallocation and deallocation counts for one scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AllocCounts {
    /// Calls to `alloc` and `alloc_zeroed`.
    pub allocs: usize,
    /// Calls to `realloc`.
    pub reallocs: usize,
    /// Calls to `dealloc`.
    pub deallocs: usize,
}

impl AllocCounts {
    /// True if nothing was allocated, reallocated or deallocated.
    pub fn is_zero(&self) -> bool {
        *self == Self::default()
    }
}

/// Global allocator that counts calls made inside a scope, then forwards to
/// [`System`]. Never panics, allocates or formats.
#[derive(Debug, Default)]
pub struct CountingAlloc;

fn bump(counter: &'static LocalKey<Cell<usize>>) {
    // `try_with` so a call during thread teardown is ignored, not a panic.
    let _ = DEPTH.try_with(|depth| {
        if depth.get() > 0 {
            let _ = counter.try_with(|c| c.set(c.get().wrapping_add(1)));
        }
    });
}

// SAFETY: every method forwards unchanged arguments to `System`, which
// upholds the `GlobalAlloc` contract; the counting has no effect on the
// returned memory.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump(&ALLOCS);
        // SAFETY: caller's contract is forwarded as-is.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump(&ALLOCS);
        // SAFETY: caller's contract is forwarded as-is.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump(&REALLOCS);
        // SAFETY: caller's contract is forwarded as-is.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        bump(&DEALLOCS);
        // SAFETY: caller's contract is forwarded as-is.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

fn snapshot() -> AllocCounts {
    AllocCounts {
        allocs: ALLOCS.with(Cell::get),
        reallocs: REALLOCS.with(Cell::get),
        deallocs: DEALLOCS.with(Cell::get),
    }
}

/// RAII scope: restores depth (and clears counters at the outermost level)
/// on drop, including during unwinding.
struct Scope {
    start: AllocCounts,
}

impl Scope {
    fn enter() -> Self {
        let start = snapshot();
        DEPTH.with(|d| d.set(d.get() + 1));
        Self { start }
    }

    fn counts(&self) -> AllocCounts {
        let now = snapshot();
        AllocCounts {
            allocs: now.allocs - self.start.allocs,
            reallocs: now.reallocs - self.start.reallocs,
            deallocs: now.deallocs - self.start.deallocs,
        }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        let depth = DEPTH.with(|d| {
            d.set(d.get() - 1);
            d.get()
        });
        if depth == 0 {
            ALLOCS.with(|c| c.set(0));
            REALLOCS.with(|c| c.set(0));
            DEALLOCS.with(|c| c.set(0));
        }
    }
}

/// Runs `f` and returns its result with the number of allocations,
/// reallocations and deallocations the current thread made meanwhile.
///
/// Scopes nest: an inner scope's counts are also part of the outer scope's.
#[must_use]
pub fn count_allocs<T>(f: impl FnOnce() -> T) -> (T, AllocCounts) {
    let scope = Scope::enter();
    let value = f();
    let counts = scope.counts();
    drop(scope);
    (value, counts)
}

/// Runs `f` and panics after it returns if the current thread allocated,
/// reallocated or deallocated inside it. Returns `f`'s result.
///
/// If `f` itself panics, that panic propagates unchanged.
#[track_caller]
pub fn assert_no_alloc<T>(f: impl FnOnce() -> T) -> T {
    let (value, counts) = count_allocs(f);
    if !counts.is_zero() && !std::thread::panicking() {
        // Leak the value: dropping it here could hide or add a violation.
        std::mem::forget(value);
        panic!(
            "allocation in no-alloc scope: {} alloc, {} realloc, {} dealloc",
            counts.allocs, counts.reallocs, counts.deallocs
        );
    }
    value
}

/// Current scope nesting depth on this thread. For the harness's own
/// self-tests only.
#[doc(hidden)]
pub fn __scope_depth() -> usize {
    DEPTH.with(Cell::get)
}
