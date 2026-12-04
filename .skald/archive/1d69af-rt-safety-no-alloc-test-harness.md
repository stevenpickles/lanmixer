---
title: "RT-safety no-alloc test harness"
status: "done"
rank: 40
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-noalloc"
released: "0.1.0"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

Test helper/macro that fails on any allocation or deallocation in scope (e.g. assert_no_alloc
or a counting global allocator in test builds).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `lanmixer_testkit::no_alloc` exports `assert_no_alloc<T>(f: impl FnOnce() -> T) -> T` (`#[track_caller]`), which panics after `f` returns if the current thread allocated, reallocated or deallocated inside it; the message carries the three counts
- [x] It also exports `count_allocs(f) -> (T, AllocCounts)`, the non-panicking form
- [x] Counting is per thread: a self-test shows another thread allocating concurrently does not trip the scope
- [x] Self-tests (using `std::hint::black_box`) pass for in-capacity `Vec::push` with the return value passed through, and `#[should_panic]` for each of: `Vec::push` growth, `Box::new`, dropping a pre-allocated `Box` in scope
- [x] Self-tests cover a nested scope and a panic inside `f` (state restored, no double panic)
- [x] `crates/lanmixer-dsp/tests/no_alloc_smoke.rs` uses the harness with no setup beyond the existing dev-dependency
- [x] No new dependencies; `Cargo.lock` changes at most trivially; `cargo deny check` still passes
- [x] fmt, clippy `-D warnings`, test and doc `-D warnings` are clean natively on Windows (and in the `rust:1.100` Linux container); every `unsafe` block has a `// SAFETY:` comment
- [x] CONTRIBUTING "Real-time rules" documents usage, limits, and that it is required for DSP, ingest, mixer and codec hot-path tests

## Gate 1 decisions (Fable)

1. Custom allocator, no crate (the `assert_no_alloc` crate aborts on violation, defeating `#[should_panic]` self-tests, and adds a dependency).
2. Allocator: zero-sized `CountingAlloc` wrapping `std::alloc::System`, implementing `alloc`, `alloc_zeroed`, `realloc`, `dealloc`; each counts then forwards.
3. Never panic, allocate or format inside the allocator. State lives in `thread_local!` statics with `const { Cell::new(..) }` initializers (no lazy init, no destructor), accessed through `try_with`. Count only while scope depth > 0.
4. Opt-in is automatic: `#[global_allocator] static A: CountingAlloc` unconditionally in testkit. No feature, no install macro.
5. Document in module docs: binaries linking testkit cannot define their own global allocator; testkit stays a dev-dependency only.
6. Scope handling: RAII guard restores depth and counters on unwind; the check panics only when `!std::thread::panicking()`. Nested scopes allowed; an inner violation also fails the outer.
7. Documented limits: threads spawned inside the scope are not covered; `println!`/panic formatting inside scope allocate; locks and syscalls are not detected (review still covers them, PLAN §4).
8. Self-tests in `crates/lanmixer-testkit/tests/no_alloc.rs`; must pass with default parallel test threads.
9. CONTRIBUTING: insert one paragraph after the "See docs/PLAN.md section 6, item 11." paragraph. Touch nothing from `## Local checks` down (01a000 owns that).
10. Code is portable (`System` only, no cfg). Whichever of 01a000 / 1d69af merges second rebases on `dev` and must be green on all three OS.

## Out of scope

- Applying the harness to real DSP code (downstream stories), lock/syscall detection, allocation-site backtraces, the `analysis` module (d24d2d), Miri, root manifest or lint changes, CI workflow edits.

## [fable] 2026-12-01 15:41 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance replaced; decisions and out-of-scope recorded in story body.

## [sonnet-noalloc] 2026-12-01 15:45 UTC · handoff
Implemented per Gate 1: CountingAlloc global allocator + count_allocs/assert_no_alloc in crates/lanmixer-testkit/src/no_alloc.rs; self-tests (10) in crates/lanmixer-testkit/tests/no_alloc.rs; smoke test crates/lanmixer-dsp/tests/no_alloc_smoke.rs; CONTRIBUTING paragraph after PLAN item 11 paragraph. No new deps, Cargo.lock unchanged.
Native Windows (MSVC, rust 1.100): cargo fmt --check; cargo clippy --workspace --all-targets --locked -- -D warnings; cargo test --workspace --locked (x5, 10/10 testkit self-tests + doctest + dsp smoke, no flakiness); RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked: all clean (pre-existing unused-dependency manifest warnings only).
Linux rust:1.100 container (copy of tree, CARGO_TARGET_DIR=/tmp/t): same four commands clean, tests x3 green; cargo deny check: advisories ok, bans ok, licenses ok, sources ok.
Note: a dropped Box in-scope counts as dealloc (documented); assert_no_alloc forgets the return value on violation.

## [sonnet-noalloc] 2026-12-01 15:51 UTC
Gate 2 fixes: B1 release-proof self-tests (black_box on boxes and &mut v), N1-N8 applied (docs limits, __scope_depth assertions, rewritten nested test, thread handshake, full should_panic strings, wrapping_add, must_use). Native: fmt, clippy -D warnings, test debug x3 and --release x3 (10/10 each), doc -D warnings, all --locked. Linux rust:1.100: test debug x2 and --release x2 green.

## [fable] 2026-12-01 15:54 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 and N1-N8 resolved; debug/release/fat-LTO test runs green. Cosmetic NB1-NB2 accepted.
