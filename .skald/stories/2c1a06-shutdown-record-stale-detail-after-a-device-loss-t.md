---
title: "Shutdown record: stale detail after a device loss; two test-strength nits"
status: "done"
rank: 260
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "shutdown", "tests"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T18:50:19Z"
updated_at: "2026-12-07T20:47:37Z"
---
## Background
Gate 2 of 11a734 (PR #132) found four non-blocking points in the device-stop record. Gate 1 (2026-12-07) checked them against `dev` at 1b6c3ac; all three code points still stand. Point 4 (stale text in a 11a734 note) is closed by a correction note on 11a734 in the Gate 1 commit and is not part of the worker's task.

## Requirements

One PR, one worker. The only product change is R1 (a few lines on the host thread at shutdown; no real-time thread is touched). No bound, wait or order of the shutdown sequence changes.

- **R1. `ShutdownTimings::device_stop_detail` is `None` unless this shutdown stopped an open device.** `crates/lanmixer/src/server/runtime.rs`, `Server::run`, after the host loop (about lines 1014-1021). Today the detail is read by path (`wav_sink_stop_delays`) whatever `host.device_lost()` did. When the stop comes while the device is away (within 1 s of a loss, or while the reopen keeps failing), `device_lost()` is a no-op and the lookup returns the record of the earlier stop (the loss's), or of the abandoned pending sink, beside a microsecond `device_stop`.
  - Read `host.is_open()` before `host.device_lost()`; look the record up only if it was open, otherwise the detail is `None`. (The open stream's sink is the newest registry entry at the path: the reopen factory runs only while no device is open, and a successful reopen clears `pending`.)
  - A timestamp guard alone (`requested_ns` at or after a `monotonic_ns()` read taken before `device_lost()`) is not enough: the abandoned pending sink can be dropped by its own thread after that read. It may be added on top of the `is_open` rule, not instead of it.
  - Update the field's doc comment (`runtime.rs` about line 349: "`Some` for the `wav` output backend" becomes "... when this shutdown stopped an open device") and the module docs (about lines 99-104). The `server stopped` log line then prints `device_stop_detail = none` for such a stop; no other log change.
  - SPEC: no change. §3.6 (about line 545) describes the sink's record, not when the server reports it. If the worker finds SPEC text that says the server always reports it for `wav`, fix that sentence.
- **R2. `wav_sink_stop_record_names_a_long_callback` (`crates/lanmixer-audio/tests/mock.rs`, about line 1484) is true on any host.**
  - The 300 ms hold counts from `stop_called`, read before `sink.stop()` reads `requested_ns`. If the test thread is held up there for 300 ms or more, the callback is released before the request and the block asserts are false. Run the asserts on the block and the join (`last.end_ns > r.requested_ns`, `last.end_ns >= released`, the `callback` lower bound, the `driver_exit` and `join` lower bounds) only when `released >= r.requested_ns`; otherwise print one line that says the stop came after the release and skip them, as `wav_sink_stop_record_names_a_long_write` does for its case.
  - Remove `assert!(r.flush + r.sync + r.close < r.join)`: it is not a lower bound (the 11a734 batch saw a 309 ms flush). Do not replace it with another upper bound on the finalize.
- **R3. A test that a finalize error still leaves the stop record.** The code is right (`mock/engine.rs`, `Stream::stop` writes the record before it returns `result`); nothing tests it. Add a unit test inside `lanmixer-audio` (the flush-failure trick of `flush_failure_is_reported_and_file_stays_intact` in `mock/wav.rs` needs the writer's private handle, so it cannot be an integration test): a wall-clock WAV sink is started, fires a few blocks, its writer is made to fail the finalize (the read-only handle of that test, or a latched write error as in `latched_error_still_patches_sizes`), `stop()` returns `Err`, and then `stop_delays()` is `Some`, equals `wav_sink_stop_delays(path)`, has `requested_ns` between clock reads taken before and after the stop, `join > 0` and a `last_block`. Any hook needed to reach the writer is `#[cfg(test)]` only; no production path changes.

Out of scope: any shutdown bound or allowance, the registry's retention, the record's fields or text.

## Acceptance
- [x] R1: a new `server_runtime` test `a_stop_while_the_device_is_away_has_no_device_stop_detail`: start, `report_device_lost()`, wait until `device_rate()` is `None`, read `monotonic_ns()`, `shutdown_with_timings()`. It asserts the detail is `None`, or (only if the reopen won the race on a slow host) is a record whose `requested_ns` is at or after that read; it prints which case it took. The test fails on `dev` at 1b6c3ac (the worker shows the failing run in the handoff) and, in the worker's recorded passing run, took the `None` case.
- [x] R1: `a_clean_shutdown_has_a_phase_record` also asserts that its detail's `requested_ns` is at or after a `monotonic_ns()` read taken just before the shutdown call; the doc comments named in R1 are updated.
- [x] R2: the guard and the removed assert as specified. The worker shows, by a temporary local edit that is not committed, that the test still fails on an unloaded host when the record's `last_block` is `None`, and when `join` and `driver_exit` are zero (both results in the handoff).
- [x] R3: the new unit test (name contains `finalize_error` and `stop_record`) passes; it fails if the record is written only on `Ok` (temporary local edit, result in the handoff).
- [x] `git diff origin/dev` touches none of `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `SHUTDOWN_SLOW`, `JOIN_LIMIT`, `control::SHUTDOWN_WAIT`, and no statement on the WAV driver thread.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace --locked` pass on A (single runs; no load or timing batch); CI green on Ubuntu and Windows.

## [fable] 2026-12-07 20:24 UTC · decision
Gate 1 (Fable): APPROVE with the requirements rewritten. No split: three small items in two crates, one worker, one PR; finishable on A alone, no hardware and no human step. Tagged `model:sonnet` (well-specified test work plus a three-line host-thread change).

Checked against `dev` at 1b6c3ac: `runtime.rs` 1016-1021 still reads the detail by path after an unconditional `device_lost()`; `tests/mock.rs` 1484-1535 still has the unguarded block asserts and `flush + sync + close < join`; no test covers a finalize error with the record.

Decisions:
1. R1 uses "the host was open before `device_lost()`", not the timestamp rule alone. In the away window a pending reopen can exist; `run` drops it without waiting, and its sink can be stopped by its own thread after any clock read the host takes, so a `requested_ns` guard could still show the abandoned sink's record. While a device is open no pending reopen exists and the open sink is the newest entry at the path, so `is_open` is exact. The timestamp may be added on top.
2. R1's test accepts `None`, or a record requested after the stop began (the reopen can win the race on a slow host); the worker's recorded run must show the `None` case and a failing run on `dev`.
3. R2: the finalize assert is removed, not relaxed; any upper bound on the finalize is a timing bound that the batch already broke once (309 ms flush).
4. R3 is a unit test inside `lanmixer-audio` with a `cfg(test)` hook: the only portable way to fail a finalize is the writer's private handle or its latched error.
5. Finding 4 (stale text in a 11a734 note) is closed here by a correction note on 11a734; notes are history and are not edited.
6. SPEC: no change needed (§3.6 describes the sink's record only).
No question for the human.

## [sonnet-worker] 2026-12-07 20:35 UTC · handoff
Handoff (sonnet-worker).
Files: crates/lanmixer/src/server/runtime.rs (R1: `host.is_open()` read before `device_lost()`, detail looked up only if it was open; field doc and module docs updated), crates/lanmixer/tests/server_runtime.rs (new a_stop_while_the_device_is_away_has_no_device_stop_detail; a_clean_shutdown_has_a_phase_record asserts requested_ns >= a monotonic_ns read before the shutdown), crates/lanmixer-audio/tests/mock.rs (R2 guard on released >= requested_ns with a skip line; flush+sync+close < join assert removed), crates/lanmixer-audio/src/mock.rs + mock/engine.rs + mock/wav.rs (R3: cfg(test) hook latch_error / latch_wav_error; unit test mock::tests::finalize_error_still_leaves_the_stop_record). SPEC: no text said the server always reports the record; no change.
Results (machine A, single runs): fmt, clippy -D warnings, doc -D warnings, cargo test --workspace --locked all green.
Temporary local edits (reverted, not committed):
- R1 test on dev's runtime.rs: FAILS ("an earlier record": the loss's stop record shown beside device stop 300ns). With the fix the run took the None case ("stopped while away: no detail").
- R2: last_block forced to None: long_callback test fails ("the held block" expect). join and driver_exit forced to ZERO: fails at the join/driver_exit lower-bound assert.
- R3: record written only when result.is_ok(): unit test fails ("a record despite the error").
No SHUTDOWN_* / JOIN_LIMIT line is touched; no WAV driver thread statement is changed. Unmet: CI on Ubuntu and Windows (acceptance 6 tail) is for the human/after push.

## [fable] 2026-12-07 20:38 UTC · review
Gate 2 (Fable), PR #138 at 6af9f4b: APPROVE, no blocking findings, conditional on CI.

Checked: fmt, clippy and doc clean; `finalize_error_still_leaves_the_stop_record`, the four `wav_sink_stop_record*` tests (long-callback took the asserted branch: callback 305.8 ms, join 304.8 ms), `a_clean_shutdown_has_a_phase_record` and the away test (the `None` case, device stop 100 ns) pass. R1 is exact: `was_open` is read before `device_lost()`, and `pending` exists only while the host is closed, so an open device's sink is the newest record at the path. R2's guard holds on any host (`released` read before the release store). R3 hooks are `#[cfg(test)]` only and the record is written before `result` returns. No shutdown constant, driver-thread statement, RT thread or `unsafe` touched; no SPEC change needed.

Non-blocking findings:
1. The away test could pass on the old code in a microsecond race: `fs_out = 0` is stored before `device_lost()` reads the loss stop's `requested_ns`, so a clock read in that gap would accept the loss's own record. Fixed by the orchestrator: the test waits for the loss stop's record at the path before reading the clock.
2. `mock.rs` finalize-error test: the temp file name is unique only per process id; fine with one such test. Left as is.

## [orchestrator] 2026-12-07 20:47 UTC · review
CI at the Gate 2 fix commit (run 47913803324): green on Ubuntu and Windows, all jobs; no `SHUTDOWN SLOW` or `SHUTDOWN ALLOWANCE` lines.
