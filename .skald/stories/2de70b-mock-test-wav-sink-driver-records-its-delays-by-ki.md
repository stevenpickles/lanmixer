---
title: "Mock test wav_sink_driver_records_its_delays_by_kind flakes when a host write before the injection is the worst"
status: "done"
rank: 180
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T08:55:44Z"
updated_at: "2026-12-07T10:04:31Z"
---
## Requirements

Test-only change in `crates/lanmixer-audio/tests/mock.rs`, `wav_sink_driver_records_its_delays_by_kind` (story 8e80f2). No change under `crates/lanmixer-audio/src/` and none to SPEC (the driver record is test support, not specified behaviour).

The failure: CI of PR #121, run 47783724761, job `check (windows-latest)`, panicked at mock.rs:1314 (`d.output.at_ns > injected_at`) with `DriverDelays { wake: 1.0339ms, callback: 60.3412ms at 213666100, output: 241.5668ms at 465270600 }`. `DriverDelays` keeps only the worst delay of each kind (`WorstCell::record` in `src/mock/engine.rs` replaces only on a strictly longer one). A host file write of about 241 ms that ended before the injection was already the worst `output`, so the injected 150 ms stall (`STALL`) was never recorded and the "after the injection" assertion failed.

Checked at Gate 1 against `src/mock/engine.rs` (`Device::fire`, `WorstCell`, `reset_delays`, `inject_output_stall`) and `src/mock.rs` (`reset_wav_sink_delays`, `inject_wav_sink_stall`): the fix proposed when the story was filed is sound, with the order and the two additions below.

1. After `until(30)`, read the record once (`sink.delays()`) and make the callback-kind assertions on that reading: `callback.duration >= SLOW_CALLBACK` and `callback.at_ns` in `start..t_read`, where `t_read` is `monotonic_ns()` taken after the reading. (Block 10 has ended by then; reading before the injection also stops a slow callback after the injection from moving `at_ns` out of the range.)
2. Then, in this order: `injected_at = monotonic_ns()`; `assert!(reset_wav_sink_delays(&path))`; `assert!(inject_wav_sink_stall(&path, STALL))`. With the reset between the time stamp and the injection, any `output` record that survives was written after the reset, so it ended after `injected_at`; and the injected block's own `output` is at least `STALL`, so the worst after the reset is at least `STALL` whether it is the injected block or later host noise. The two `output` assertions (`duration >= STALL`, `at_ns > injected_at`) stay as they are and now hold for any host write before the injection.
3. `reset_delays` clears all three kinds, so after `until(60)` the callback record no longer holds block 10; do not assert on `callback` after the reset. Keep the `eprintln!` of the record(s).
4. Second flake source found at Gate 1: `assert_eq!(wav_sink_delays(&path), Some(d))` compares two readings taken while the driver thread is still running, so a new worst `wake` (or `output`) between them fails it. Move `sink.stop()` before the two readings (stop joins the driver; the sink stays registered until it is dropped), or compare after the stop.
5. State the one remaining window in a comment, in one or two sentences: `WorstCell::reset` racing a `record` "may keep its value", so a write longer than the injected block's `output` that ended just before `injected_at` and is stored just after the reset would still fail `at_ns > injected_at`. That needs a host write over 150 ms and a preemption of the driver thread inside the few instructions between its clock read and its store, at the same time; it is accepted, not fixed (fixing it needs a driver change, which is out of scope).
6. Keep the rest of the test: the default record before `start`, the reset-then-default check of `output` at the end (after the stop it is exact), `None` and `false` after the drop, and the frame count. `STALL` and `SLOW_CALLBACK` keep their values. `virtual_wav_sink_records_no_delays` is unchanged.

Out of scope: the users of the same helpers in `crates/lanmixer/tests/skeleton.rs` and `server_runtime.rs` (they reset before their measured window already; file a story if reading them shows the same pattern).

## Acceptance

- [x] Order in the test is: callback assertions on a reading taken before the injection; `injected_at`; reset; inject; the `output` assertions on a reading taken after block 60 (code read at Gate 2)
- [x] Temporary patch, not committed, numbers in the handoff: in `Device::fire` (`src/mock/engine.rs`), inside the timed output window of the wall-clock WAV path, sleep 300 ms on one block before block 30 (for example the 20th). Without the test change the test fails at the `output.at_ns > injected_at` assertion; with it the test passes, 20 of 20 runs of `cargo test -p lanmixer-audio --test mock wav_sink_driver_records_its_delays_by_kind`
- [x] The comparison of `sink.delays()` with `wav_sink_delays(&path)` is made with the driver stopped
- [x] Assertion strength kept: `callback.duration >= SLOW_CALLBACK` with its time before the injection, `output.duration >= STALL` with its time after `injected_at`, the reset check, the `None`/`false` after the drop, `frames >= 60 * 480`
- [x] The accepted reset/record race is stated in a comment in the test
- [x] No file under `crates/lanmixer-audio/src/` changed; `virtual_wav_sink_records_no_delays` unchanged
- [x] The unpatched test passes 50 of 50 consecutive local runs (command and count in the handoff)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` pass; CI green

## [fable] 2026-12-07 09:35 UTC · decision
Gate 1 verdict: APPROVE with changes; no split; no question for the human. Machine A is enough (no timing run on a named machine; the proof is a temporary driver patch).

Decisions:
D1. Fix the test, not the driver. The worst-only record is what the skeleton evidence rules are built on; the test's premise (no host write over 150 ms in the first 30 blocks) is what was wrong.
D2. The proposed fix (reset just before the injection) is correct once the order is fixed: time stamp, reset, inject. Reasoned from `WorstCell::record`/`reset` and `Device::fire`: after the reset every surviving `output` record ended after the time stamp, and the worst after the reset is at least the injected block's, which is at least `STALL`. A larger `STALL` is not needed and would only slow the test.
D3. `reset_delays` clears the callback kind too, so the callback assertions move before the reset. This also makes the callback time-range assertion independent of anything after the injection.
D4. Added: the equality of the two readings is made with the driver stopped (a second, rarer flake in the same test: a new worst wake between two readings of a running driver).
D5. The reset/record race (a record racing the reset may survive) is accepted and stated in a comment; closing it needs a driver change (out of scope).
D6. The acceptance proof names where the temporary 300 ms sleep goes (inside the timed output window in `Device::fire`, before block 30) and asks for the failing run without the fix as well as the passing runs with it.
D7. The story file did not exist on `dev` (it was filed in commit 2462927 on feature/3bb75e/long-callback-stall-step); that commit is cherry-picked onto this branch. If 3bb75e merges to `dev` first, merging `dev` into this branch gives an add/add conflict on the story file: keep this branch's version.

## [sonnet-worker] 2026-12-07 09:52 UTC · handoff
Changed only crates/lanmixer-audio/tests/mock.rs (wav_sink_driver_records_its_delays_by_kind), per the Gate 1 rewrite: callback assertions on a reading taken after until(30) with t_read as the upper bound; then injected_at, reset, inject; until(60); sink.stop() before the two readings, which are compared with the driver stopped; output assertions (duration >= STALL, at_ns > injected_at) kept; reset/record race stated in a comment; end-of-test reset check, None/false after drop and frames >= 60*480 kept. No src/ change; virtual_wav_sink_records_no_delays unchanged.
Proof (temporary patch in Device::fire, not committed, reverted): a 300 ms sleep on the 21st timed wall-clock block. Old test: fails at mock.rs:1314 (output 300.08ms at 500211800, after-injection assertion). New test: 20 of 20 passes. Unpatched new test: 50 of 50 passes (loop of `cargo test -p lanmixer-audio --test mock wav_sink_driver`, debug). No failure seen in the loops, so no rerun was needed.
Checks: cargo fmt --all --check, clippy --workspace --all-targets --locked -D warnings, cargo test --workspace --locked (822 passed, 0 failed), cargo doc with -D warnings: all green locally. CI (acceptance 8) not yet run; left unticked.

## [fable] 2026-12-07 09:55 UTC · review
Gate 2 (Fable, fresh reviewer), PR #127: APPROVE, no blocking findings. Diff is the one test and the story. Checked against `src/mock/engine.rs`: with the order callback read, `injected_at`, reset, inject, any surviving `output` was stored after the reset, and the injected block's `output` is at least `STALL`; `stop` joins the driver thread, so the compared readings are exact. Assertion strength kept. Runs on A (debug): unpatched new test 20/20; with a 300 ms sleep in `Device::fire` on the 21st timed block the new test passes 20/20 and the dev version fails at mock.rs:1314 (output 300.1 ms), reproducing the CI failure. The story file after the add/add conflict resolution is byte-identical to the branch version. Non-blocking: a second reset/record interleaving leaves a long duration with `at_ns` 0; same conditions and same outcome (the test fails), so the accepted-risk comment covers it.

## [agent] 2026-12-07 10:04 UTC
Item 8: CI run 47794872687 on 4812bbb green on all checks.
