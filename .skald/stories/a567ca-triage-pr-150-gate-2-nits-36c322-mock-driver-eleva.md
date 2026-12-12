---
title: "Triage: PR #150 Gate 2 nits (36c322 mock driver elevation: report the outcome, a test that sees it, SPEC §5.1)"
status: "done"
rank: 490
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T20:06:27Z"
updated_at: "2026-12-12T23:12:32Z"
---
## Found by

Gate 2 of 36c322 (PR #150), findings 1, 2 and 4; see its review note.

## Requirements

Checked at Gate 1 on 2026-12-12 against `dev` 644bb14: all three items are current. The driver thread still drops the outcome (`crates/lanmixer-audio/src/mock/engine.rs:881-884`, "The outcome is not reported"), `mock_capture_elevate_flag_keeps_delivery` (`crates/lanmixer-audio/tests/mock.rs:1266`) passes with the elevation removed, and SPEC §5.1 names two users. One worker does this in one PR with 47e5b3, 54134f, e28dc3 and 9b69fc (branch `feature/triage-m2/windows-nits`).

1. **Keep the outcome (mock engine).** `engine.rs`: `Device` gets `priority: AtomicU64`, 0 for "no outcome", else `Priority::to_bits`. The wall-clock driver thread stores its outcome there before `wall_thread(&device)` and keeps the guard until the thread ends, as now. With `elevate` set, `Stream::start` returns only after the driver thread has stored the outcome (a `sync_channel(1)` handoff as in `client/sender.rs`, waiting at most 2 s; after a timeout `start` still returns `Ok` and the outcome stays 0). The wait happens after the state lock is released (it is, line 873). Without `elevate`, and with the virtual driver, nothing is stored and nothing waits.
2. **Read it.** `MockCapture::driver_priority(&self) -> Option<Priority>` (public, documented: `None` before `start`, without `elevate`, and with virtual pacing).
3. **Hand it to the client.** `lanmixer_audio::AudioCapture` gets a provided method `fn driver_priority(&self) -> Option<Priority> { None }` ("the outcome of a capture whose driver thread elevates itself through `thread_priority`; valid once `start` has returned"); `MockCapture` overrides it. The WASAPI capture keeps the default: its MMCSS outcome is on the `capture opened` line as `mmcss=`. In `crates/lanmixer/src/client/supervisor.rs` `start_capture` (line 258), after a successful `start`, store `capture.driver_priority().map_or(0, Priority::to_bits)` in a new `ClientStats::capture_priority: AtomicU64`; the snapshot gets `capture_priority: Option<Priority>` (both beside `sender_priority`, `client/mod.rs:126-129`, `:170-171`, `:202`).
4. **Print it.** The `session started` line (`client/session.rs:657-669`) gets `capture_priority=ok|unsupported|failed|none` after `sender_priority`: the label of the stored outcome, `none` for 0. It is the outcome of the capture started last.
5. **A test that sees it.** `mock_capture_elevate_flag_keeps_delivery` reads `cap.driver_priority()` after `start`: `Some(Elevated)` or `Some(Failed(_))` on Windows, `Some(Unsupported)` elsewhere. A second capture with the default params (wall clock, `elevate: false`), started and stopped in the same test, reads `None`.
6. **Docs.** SPEC §5.1, the "Thread priority" bullet (lines 1176-1183): name the mock capture driver of `capture_mode = "mock"` as the third thread that elevates itself through `lanmixer_audio::thread_priority`, and say its outcome is on `session started` as `capture_priority=`. SPEC §6.5 (the sender bullet, line 4353): add `capture_priority=ok|unsupported|failed|none` to what `session started` carries. Module docs: `thread_priority.rs` (lines 1-3: a third user), `mock.rs:25-26`, the comment at `engine.rs:881-883`, `session.rs` step 3.

The worker may wire items 1 to 3 differently if the acceptance holds as written; record the change as a decision note. No real-time path changes: the store and the handoff are before the driver's loop, where the elevation call already is.

## Acceptance

- [x] Gate 1 decision
- [x] `mock_capture_elevate_flag_keeps_delivery` asserts the outcome as in item 5; run once with `stream.set_elevate(params.elevate)` removed (`mock.rs:447`) and once with the `elevate.then(...)` line removed, it fails each time; both reverted, both failures quoted in the handoff
- [x] New test in `crates/lanmixer/src/client/tests.rs`, `capture_priority_is_reported`: `start_capture` on a wall-clock `MockCapture` with `elevate: true` leaves `stats.snapshot().capture_priority` at `Some(Elevated)` or `Some(Failed(_))` on Windows and `Some(Unsupported)` elsewhere; with `elevate: false` it is `None`
- [x] `binaries_reach_a_streaming_summary` (`crates/lanmixer/tests/skeleton.rs`): the client's `session started` line contains `capture_priority=ok` or `capture_priority=failed` on Windows and `capture_priority=unsupported` elsewhere (checked on every OS, before the children are killed)
- [x] `cargo test -p lanmixer-audio --locked --test mock` passes on A 5 times in a row (the start handoff adds no flake)
- [x] SPEC §5.1 and §6.5 and the four module docs of item 6 name the mock driver and `capture_priority=`; `grep -n "The outcome is not reported" crates/lanmixer-audio/src/mock/engine.rs` prints nothing
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`; `ci-ok` green on the PR

## [fable] 2026-12-12 22:37 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 644bb14): PASS, stays on 0.2.1, model:sonnet. The mock driver and the client's log; no real device and no real-time path (the store is before the driver's loop).

- All three items current: engine.rs:881-884 drops the outcome, no test sees the elevation, SPEC §5.1 (lines 1176-1183) names two threads.
- The story did not say how the outcome gets from the mock `Device` to the session thread, which only holds a `Box<dyn AudioCapture>` on another thread. Decided: a provided trait method `AudioCapture::driver_priority` (default `None`), copied into `ClientStats::capture_priority` by `start_capture`, read by the session thread like `sender_priority`. No trait object downcast and no shared cell through the opener.
- The outcome is stored by the driver thread after `start` has spawned it; the MMCSS call can take milliseconds, a loopback connect and welcome less. To keep `capture_priority=none` from appearing by a race (and the test from flaking), `start` waits for the report when `elevate` is set, the same handoff the sender uses, bounded at 2 s. Only the client binary and the one test set `elevate`.
- "Test-only read" became a public `MockCapture::driver_priority`: the test is an integration test (`tests/mock.rs`) and the client needs the same read.
- The log field is pinned in the existing binary test on every OS; an in-process test pins the statistic.
- `none` covers the loopback capture, whose own MMCSS outcome is already on `capture opened`.

Size: small to medium (about 3 hours); the largest of the five.

## [sonnet-worker] 2026-12-12 23:01 UTC · handoff
Handoff (sonnet-worker), commit "Mock capture driver reports its priority".
Files: lanmixer-audio lib.rs (AudioCapture::driver_priority, default None), mock.rs (MockCapture::driver_priority), mock/engine.rs (Device.priority AtomicU64, sync_channel(1) handoff, 2 s wait after the state lock is released), thread_priority.rs docs, tests/mock.rs; lanmixer client/mod.rs (ClientStats::capture_priority + snapshot), supervisor.rs (start_capture stores it), session.rs (`capture_priority=` after sender_priority), client/tests.rs (`capture_priority_is_reported`), tests/skeleton.rs (field pin, any OS; NO_COLOR=1 on children), docs/SPEC.md §5.1, §6.5.
Mutation checks, both fail and were reverted: without `stream.set_elevate(params.elevate)` -> panic at tests/mock.rs:1292 `None`; with `elevate.then(` replaced by `false.then(` -> same panic at :1292 `None` (after 2.01 s, the start wait).
`cargo test -p lanmixer-audio --locked --test mock` x5 on A: 36 passed each time (0.82 to 0.97 s). No concurrent failures.
The skeleton test passes on Windows with capture_priority=ok.
Unmet: nothing. Decision note: ScriptCapture (test wrapper) does not forward driver_priority; not needed.

## [orchestrator] 2026-12-12 23:12 UTC · review
Gate 2 (Fable, PR #166): APPROVE, no blocking findings; mutants re-checked (set_elevate removed; reopen window count forced off); Linux CI ran the unix-only binary pins. CI green on 4c3a4a5. Non-blocking findings filed as fabce7 (release:0.2.1, mainly the reopen-log cap wording: windows start at a logged line, so up to 8 lines can come in a row across a boundary).
