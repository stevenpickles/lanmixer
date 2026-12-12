---
title: "Mock test wav_sink_driver_records_its_delays_by_kind failed on Windows CI after a 460 ms host file write"
status: "done"
rank: 290
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T21:41:11Z"
updated_at: "2026-12-08T12:52:06Z"
---
## Found by

CI run 47924069755 attempt 1 (PR #140, 3148b6 (Device-loss tests: record the loss stop, the reopen and the samples after it (evidence for be2d1b's loaded batch)), which changes no `lanmixer-audio` code), job `check (windows-latest)`, 2026-12-07 about 21:35 UTC. The failed job was re-run.

## What the log shows

`crates/lanmixer-audio/tests/mock.rs:1332` (`assert!(d.output.duration >= STALL)`) failed. The two records the test prints:

```
DriverDelays { wake: WorstDelay { duration: 586.7µs, at_ns: 385004800 }, callback: WorstDelay { duration: 60.3911ms, at_ns: 445943200 }, output: WorstDelay { duration: 460.391ms, at_ns: 915547700 } }
DriverDelays { wake: WorstDelay { duration: 593.9µs, at_ns: 921969700 }, callback: WorstDelay { duration: 0ns, at_ns: 0 }, output: WorstDelay { duration: 0ns, at_ns: 0 } }
```

The first record (read after block 30) already holds a 460 ms file write by the host, before any injection. After `reset_wav_sink_delays`, `inject_wav_sink_stall(150 ms)` and "30 more blocks", the record has no callback and no output at all, only a wake.

## Cause (Gate 1, from the code and the two records; nothing was run)

A flaw in the test's wait, not in the driver. Times are `monotonic_ns` in ms.

* Playback block `k` is due at `t0 + k·10 ms` (`Schedule::ideal`, `mock/engine.rs`). Block 10's callback ended at 445.943 after 60.391 ms, so it fired at 385.552; the worst wake overshoot was 0.587 ms, so `t0` is between 284.965 and 285.552.
* The 460.391 ms write ended at 915.548, so it began at 455.157: block 17 (due 454.965 to 455.552). The counter stood at 18 while it blocked, so `until(30)` was still waiting.
* When the write returned, blocks 18 to 62 were overdue (block 59 was due by 875.552) and `wall_thread` fired them back to back with no sleep. The counter passed 30 and 60 in the same burst.
* The test thread, polling every 5 ms, then saw 30 or more, read the first record (it shows the write, so the read was after 915.548), reset, injected, and called `until(60)`, which returned at once. `sink.stop()` followed within microseconds.
* The driver was in a nap (so the catch-up was over and the counter was 63 or 64); the nap ended at 921.970, which is the only entry of the second record, and the driver then saw `stop_requested` and returned. No block fired after the reset, so the injected stall was never applied: `inject_ns` is consumed only in `Device::fire`, and a block that consumed it would have recorded an `output` of 150 ms or more before `stop` returned (`stop` joins the driver).

So the other two readings are out: the stall was not consumed by an earlier block (it would be in the record), and the record and the reset did not race (the reset precedes the injection on the test thread). The same failure needs no host write: any hold of 300 ms or more on the driver or on the test thread across block 30 does it.

The other callers of `inject_wav_sink_stall` wait on time or on telemetry, not on a fixed block count (`skeleton.rs` gate, `server_runtime.rs` `inject_and_wait`), and `wav_sink_stop_record_names_a_long_write` injects from the stalled block's own callback: they do not have this flaw.

## Requirements

Test code only: `crates/lanmixer-audio/tests/mock.rs`. No change to `lanmixer-audio/src`, to `DriverDelays`, or to SPEC (SPEC names the facility only, §3.6 "story `8e80f2`").

* R1. In `wav_sink_driver_records_its_delays_by_kind`, replace `until(60)` after the injection by a wait on a count read after the injection: `let at_inject = blocks.load(Ordering::Relaxed);` directly after `inject_wav_sink_stall`, then `until(at_inject + 30)`. Why this is enough: the callback increments the counter before the block's write and before the driver's `inject_ns` check, so any block counted after `at_inject` checks `inject_ns` after the injection; the stalled block therefore records after the reset, and `stop` joins the driver before the record is read. The assertions `d.output.duration >= STALL` and `d.output.at_ns > injected_at` stay as they are; so does `frames >= 60 * 480` (`at_inject` is at least 30).
* R2. A regression test that makes the overrun happen without the host: the same body with a callback slow enough that the catch-up passes block 60 before the test thread can reset. Move the body into a helper taking the slow callback's length; keep `wav_sink_driver_records_its_delays_by_kind` at 60 ms and add `wav_sink_driver_records_a_stall_after_a_long_catch_up` at 550 ms (block 10 fires at `t0 + 100 ms` and returns at `t0 + 650 ms`, when blocks 11 to 65 are overdue). With the old `until(60)` this test must fail as CI did (an empty `output` after the reset); with R1 it passes. It adds about 0.6 s to the test binary.
* R3. Update the test's doc comment and the comment at the wait: why the count is relative, with this story's id. Keep the existing comment on the accepted reset race.
* Not in this PR: the 460 ms write on the CI runner as evidence for be2d1b. The orchestrator notes it on be2d1b in that story's own worktree (its story file is being edited there).
* Machine A is running be2d1b's exclusive loaded batch: the worker does not build or run tests until the orchestrator says the batch has ended. Reading and editing are fine before that.

## Acceptance
- [x] Gate 1 decision
- [x] `wav_sink_driver_records_its_delays_by_kind` waits for `at_inject + 30` (R1); no assertion is loosened or removed
- [x] `wav_sink_driver_records_a_stall_after_a_long_catch_up` exists (R2) and passes
- [x] Negative control, run once and reverted: with the wait put back to `until(60)`, `wav_sink_driver_records_a_stall_after_a_long_catch_up` fails at `d.output.duration >= STALL` with an `output` of 0 ns in the second record; the printed records are in the handoff
- [x] `cargo test -p lanmixer-audio --test mock wav_sink_driver -- --nocapture` passes 20 times in a row on A
- [x] `git diff dev --stat` shows only `crates/lanmixer-audio/tests/mock.rs` and `.skald/`
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` and `cargo test --workspace --locked` pass on A, run after be2d1b's batch has ended
- [x] CI green on Ubuntu and Windows

## [orchestrator] 2026-12-07 21:41 UTC · decision
Likely cause (a reading, not measured): the 460 ms write ended at 915.5 ms, so about 46 blocks were overdue and the wall driver fired them back to back. The counter can then pass 60 before the test's reset at 921.9 ms; `until(60)` returns at once, the sink stops, and no block runs after the reset, which leaves only the stop-time wake in the record. If so, it is a test flaw: the test should wait for a block count taken after the reset (for example `until(blocks_at_reset + 30)`), not a fixed 60.

## [fable] 2026-12-07 22:06 UTC · decision
Gate 1 verdict: APPROVE, no split (`dev` at a220101 plus the filing commit: `tests/mock.rs` 1262-1343, `mock/engine.rs` `Schedule`, `Device::fire`, `WorstCell`, `Stream::stop` and `wall_thread`, `mock.rs` registry functions, the other callers of `inject_wav_sink_stall` in `skeleton.rs` and `server_runtime.rs`, and the saved log lines read; nothing built or run, machine A is in be2d1b's exclusive batch).

The orchestrator's reading is confirmed from the code and the two records; the arithmetic is in the body under "Cause". In short: `t0` is 284.97 to 285.55 ms, the 460 ms write was block 17's and ended at 915.548 ms with blocks 18 to 62 overdue, the driver fired them back to back, so the counter was 63 or 64 when the test reset at about 921.9 ms, `until(60)` returned at once, and `stop` came before any block fired. The injected stall was never applied. It is a test flaw; the driver, the record and the reset behaved as documented.

Decisions:
* D1, the fix is the relative wait (`until(at_inject + 30)`, count read after the injection). The assertion is not loosened.
* D2, a second test with a 550 ms callback reproduces the overrun on any host, and its failure under the old wait is an acceptance item. Without it the fix could only be shown by waiting for another 460 ms write on a CI runner.
* D3, no SPEC, driver or `lanmixer` crate change; the other injection callers do not wait on a fixed block count.
* D4, retagged `model:sonnet` (was opus): the cause is found and what is left is a well-specified test change (PLAN §3, test utilities).
* D5, the note on be2d1b about the 460 ms CI write is the orchestrator's, in be2d1b's worktree, not this PR's: editing that story file here would conflict with its running work.
* D6, builds wait for the end of be2d1b's batch; it is a requirement line and an acceptance condition.

No question for the human.

## [sonnet-worker] 2026-12-08 12:39 UTC · handoff
Files changed: crates/lanmixer-audio/tests/mock.rs only (plus this story file).
R1: the body moved into `wav_sink_delays_by_kind(tag, slow_callback)`; after `inject_wav_sink_stall` it reads `at_inject` and waits `until(at_inject + 30)`. No assertion changed. R3: doc comments and the wait comment updated with this story id; the accepted-race comment is kept.
R2: `wav_sink_driver_records_its_delays_by_kind` (60 ms) and new `wav_sink_driver_records_a_stall_after_a_long_catch_up` (550 ms). The helper takes a path tag: both tests used `temp_path("delays")`, and the sink registry is keyed by path, so running in parallel one failed at `wav_sink_delays(&path) == None` after drop; the tags are "delays" and "delays-long".
Negative control (wait put back to `until(60)`, then reverted): the 550 ms test fails at `assert!(d.output.duration >= STALL)` (mock.rs line 1352) with
DriverDelays { wake: WorstDelay { duration: 359.1us, at_ns: 655850700 }, callback: WorstDelay { duration: 0ns, at_ns: 0 }, output: WorstDelay { duration: 0ns, at_ns: 0 } }
Passing run of the 550 ms test (relative wait): output 150.04 ms, at_ns 810277100, after injected_at.
20 consecutive runs of `cargo test -p lanmixer-audio --test mock wav_sink_driver`: 20/20 pass. Load before the loop: CPU 36%, 4 cargo/rustc processes (other workers' builds); no run failed, so no rerun was needed. Each pair ran in about 0.96 s.
Gates on A (after be2d1b's batch ended): cargo fmt --check, clippy --workspace --all-targets --locked -D warnings, cargo doc with -D warnings, cargo test --workspace --locked: all pass, no failures.
Unmet: acceptance 8 (CI green), left for the orchestrator after push.

## [fable] 2026-12-08 12:44 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #144, head 2ac3af3: APPROVE, conditional on CI. No blocking findings. The reviewer checked the ordering in `Device::fire` (callback count, then write, then the `inject_ns` swap and sleep, then the output record): every block counted after `at_inject` sees the injection, and `stop` joins the driver, so the relative wait is deterministic. It ran the negative control itself in a scratch copy: with `until(60)` the 550 ms test failed 18 of 20 runs with the CI shape (second record only a wake), while the 60 ms test passed 20 of 20. The fixed code passed 20 of 20. The per-test path tag is justified: `temp_path` is per process and `wav_sink_at` resolves the latest live sink at a path.

Non-blocking findings:
1. The doc comment said the old wait always fails; it fails about 90% of runs. Reworded by the orchestrator to "usually", with the 18 of 20 figure.
2. The visibility argument rests on Relaxed/Release atomics without a formal happens-before edge; with 30 blocks of margin this cannot fail on real hardware. No change.
3. Trailers: checked by the orchestrator, every commit carries `Skald-Story: 359f19`.

## [orchestrator] 2026-12-08 12:51 UTC · decision
CI green on Ubuntu and Windows for dc0055d (PR #144): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok.
