---
title: "Device-loss tests: record the loss stop, the reopen and the samples after it (evidence for be2d1b's loaded batch)"
status: "done"
rank: 260
tags: ["epic:m1-foundation", "lane:srt-record", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T19:52:52Z"
updated_at: "2026-12-07T20:59:27Z"
---
## Requirements

Rescoped at Gate 1 (Fable, 2026-12-07). This story now adds only the **evidence**: a reopen record in the two device-loss tests, merged before the shared loaded batch of be2d1b runs. The decision about the 5 s limit (or a reopen defect) moves to the follow-up story 123304 filed at this Gate 1, which is blocked by be2d1b's batch. No limit is changed here and nothing under `crates/*/src` changes.

Why a record first. On `dev` the loss path is: `ServerHandle::report_device_lost` sets a flag; the host loop (`Server::run`, `crates/lanmixer/src/server/runtime.rs`) stores `fs_out = 0`, then calls `RenderHost::device_lost()` **on the host thread**, which is the WAV sink's whole stop (driver join, finalize flush, `sync_all`, close); only when it returns is `next_reopen = now + REOPEN_PERIOD` (1 s) set. The test (`a_session_survives_device_loss_and_reopen`, `crates/lanmixer/tests/server_runtime.rs`) notices `device_opens == 2` only inside its `poll_samples` closure, which runs once per new 1 Hz sample, and then needs a later sample that is Streaming. So its normal budget is about 1 s (period) + up to 1 s (notice) + 1 s (next sample), and a 2.4 s device stop like the eight in the same run (afbe54 loaded run 31) puts it past 5 s with no defect in the reopen. That is arithmetic from the code, not a measurement: the failing log has no time for the loss stop, the reopen or the samples. This story makes the next occurrence print them.

R1. **The reopen record** (test code only: `crates/lanmixer/tests/server_runtime.rs`, shared helpers in `crates/lanmixer/tests/common/mod.rs`). In `a_session_survives_device_loss_and_reopen` and in `device_loss_runs_service_passes_and_reopens_after_1_s`, record, as durations from the `report_device_lost()` call on one clock:
   * `closed`: the first read of `device_rate() == None`;
   * `stop`: the lost sink's `StopDelays`, read with `lanmixer_audio::mock::wav_sink_stop_delays(&wav)` (the first `Some` after the request), and when it was first seen. The reopen registers a new sink at the same path and drops the old record (`register_wav_sink`), so read it from a thread that polls every 10 ms or less and was started before the request; the window is at least `REOPEN_PERIOD`;
   * `reopened`: the first read of `stats().device_opens == 2`, by the same poller (not by the 1 Hz sample closure), with `service_passes` at that moment;
   * derived `after_stop = reopened - (closed + stop.join + stop.lock + stop.flush + stop.sync + stop.close)`: the reopen period plus the new file's open;
   * session test only: for each telemetry sample after the request, when the test read it and the slot's render state (or "no render part"), up to the sample that ends the wait.
R2. **The line.** One line per test, `REOPEN <test> (<file>:<line>): [not ]Streaming again after <t> | reopened after <t>; closed <t>; stop (<StopDelays as the shutdown record prints it>) requested <t> seen <t>; reopened <t>, service passes <N> (after the stop <t>); poller worst gap <t>; samples <t state, ...>` (as built at Gate 2: the stop record in parentheses; `requested` is the record's `requested_ns` after `monotonic_ns()` at the call; `after the stop` is `reopened` less `requested + join + lock + flush + sync + close`; `samples` only in the session test; any part not seen reads `none`, and `after the stop` reads `unknown`), built by one function in `common` with a unit test. It is in the panic message of every limit assertion of the two tests, written uncaptured to stderr (as `SHUTDOWN SLOW` is) when the measured time is near its limit (4 s or more of the 5 s in the session test; 2 s or more of the 2.5 s in the reopen test), and written uncaptured for every run when `LANMIXER_TEST_SHUTDOWN_RECORDS` is set (the batch's switch).
R3. **No behaviour change.** The 5 s limit, the 900 ms to 2500 ms window, `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` keep their values; the tests' assertions keep their order. The poller sleeps; it holds no lock of the server.
R4. **Docs.** `CONTRIBUTING.md`: the `REOPEN` line beside the `SHUTDOWN SLOW` and `STALLS` lines (what it carries, when it prints). `docs/SPEC.md` is unchanged (test output only; if a SPEC passage lists the tests' lines, add it there too).

## Acceptance

- [x] `cargo test --locked -p lanmixer --test server_runtime` passes; with `LANMIXER_TEST_SHUTDOWN_RECORDS=1` one idle run prints exactly two `REOPEN` lines, each with every field of R2 filled (`stop` is `Some`, `closed <= stop seen <= reopened`), pasted in the handoff
- [x] Unit test `reopen_line_names_the_test_and_the_steps` (the line's format from fixed values, as `SHUTDOWN RECORD`'s test does)
- [x] Both tests assert that the record is complete (a missing `stop` record or `reopened` time fails with a message that names the missing part)
- [x] Negative check, recorded in the handoff and not committed: with the session limit lowered to 1 s the test fails and its panic message and an uncaptured `REOPEN` line carry the record
- [x] 20 idle runs of the two tests (`cargo test ... device_loss a_session_survives`): 20 of 20 pass, 40 `REOPEN` lines, the largest `stop` and `after_stop` reported
- [x] `git diff dev -- crates/*/src` is empty, and no limit constant changed
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

## Background (from the filing, 2026-12-07)

### Found by

Story afbe54 (Tone test fails its after-tone ingest check after a 0.6 s render stall under all-core load)'s loaded batch on A (60 runs of the whole `server_runtime` binary, 32 busy loops, debug, `--locked`, commit 7f02a84). Run 31 of 60 was the only failing run. Log: session scratchpad `afbe54-runs/loaded/run31.log` (it may be gone later, so the figures are here).

### What the log shows

One host episode failed 9 tests together:

* 8 shutdown-bound failures (`device_loss_runs_service_passes_and_reopens_after_1_s`, `no_state_file_without_an_explicit_state_dir`, `a_corrupt_state_file_is_ignored_and_replaced`, `burst_memory_survives_a_server_restart`, `oversized_datagrams_count_malformed_without_stalling`, `a_peer_that_never_closes_after_goodbye_is_dropped_in_about_1_s`, `malformed_and_unknown_session_datagrams_are_counted`, `idle_network_loop_period_is_bounded`). Each shutdown took 1.50 to 2.51 s, and in every one the time was in `device stop` (1.48 to 2.49 s). The other phases took a few ms, and the monitor's worst overshoot was 15 to 20 ms (credited at most 20.3 ms). That is the open problem of story 11a734 (WAV sink stop: driver join against finalize), now be2d1b. Those 8 failures go to be2d1b, not here.
* `a_session_survives_device_loss_and_reopen` (server_runtime.rs:1650): "not Streaming again after 5.0026084s" (`back` None, expected Some(1)). The sender's pauses were 10 to 15 ms; nothing of 20 ms or more was recorded.
* In the same run the tone test passed, and its STALLS line had the WAV driver's worst file write at 333.5 ms (monitor and sender worst 19.4 and 19.3 ms). So the episode looks like slow file I/O (the WAV finalize, flush or sync, and the WAV open on reopen), not CPU starvation.
* In that run `device_loss_runs_service_passes_and_reopens_after_1_s` passed its own reopen window (under 2.5 s) and failed only at its shutdown, so the episode did not cover every loss stop of the run.

### Original scope

Only the reopen failure: whether the device-loss reopen (a new WAV open on the driver thread) can take more than about 4 s in a file I/O episode that the test does not measure, and what the test should take as evidence (for example the WAV driver's write record, or a reopen-phase timing in `stats()`), or whether reopen has a defect. Do not loosen the 5 s limit without a Gate 1 decision. Seen once in 60 loaded runs; it was not seen in 20 idle runs.

## [fable] 2026-12-07 20:30 UTC · decision
Gate 1 (Fable): APPROVE after rescope. Decisions:

1. Shares be2d1b's batch; no batch of its own. The reopen failure was seen once, inside the one device-stop episode of 310 loaded runs, so a batch run for it alone would cost the same hours on A for a rarer event. What it needs from the shared batch is a record, and `dev` has none: the failing message has no time for the loss stop, the reopen or the samples.
2. Split. This story is the record only (test code, one PR, no load batch, mergeable now). The verdict on the 5 s limit or on a reopen defect is the new follow-up story 123304, blocked by be2d1b (the batch) and by this one.
3. Blockers: be2d1b is blocked by this story, so that the batch runs with the record in place. Lane changed from `a-load` to `srt-record` (shared with 5286d5: both edit `crates/lanmixer/tests/server_runtime.rs` and `tests/common/mod.rs`, neither loads A).
4. Reading of the code that the record will confirm or refute (not a measurement): the loss stop runs on the host thread before the 1 s reopen period starts, and the test notices the reopen only at a 1 Hz sample and then needs a later one, so about 3 s of the 5 s are used in a normal run and a 2.4 s device stop explains the failure without a reopen defect.
5. No limit is changed here, and nothing under `crates/*/src`. The record is read through the existing `wav_sink_stop_delays`; a new public reader or a `RuntimeStats` field was considered and rejected as an API change the evidence does not need.
6. The same record goes into `device_loss_runs_service_passes_and_reopens_after_1_s`, whose 2.5 s window also contains the loss stop.

## [opus-worker] 2026-12-07 20:42 UTC · handoff
Handoff (opus-worker), partial: the code is done, the 20-run batch (acceptance 5) has not been run yet because it waits for A to be quiet.

Files: crates/lanmixer/tests/common/mod.rs (ReopenRecord, ReopenWatch: a scoped thread that polls every 5 ms with 100 ms of grace after stop; reopen_line; print_reopen), crates/lanmixer/tests/server_runtime.rs (both device-loss tests record it; unit test reopen_line_names_the_test_and_the_steps; assert_complete; render_state), CONTRIBUTING.md (REOPEN line under CI checks / server_runtime; CONTRIBUTING had no SHUTDOWN SLOW or STALLS text to put it beside). docs/SPEC.md is unchanged (no passage lists the tests' lines).

Format: the stop record is in parentheses, `stop (<StopDelays>) seen <t>`, and the reopen reads `reopened <t>, service passes N (after the stop <t>)`. The reopen test has no `samples` part (R1: session test only). The uncaptured line prints at 4/5 of the limit (4 s of 5, 2 s of 2.5), so it follows a lowered limit.
Behaviour: limits are unchanged (named LIMIT consts with the same values). The reopen test now waits for both the close and the reopen before it asserts, so a run that never closes is late by up to 3 s; the order of the assertions is unchanged.

Acceptance 1 (one idle run, LANMIXER_TEST_SHUTDOWN_RECORDS=1, 34 passed):
REOPEN device_loss_runs_service_passes_and_reopens_after_1_s (...:1694): reopened after 1.0234238s; closed 10.7376ms; stop (driver join 80.2µs ...; lock 3.9µs; flush 1.1965ms; sync 969µs; close 145.5µs; ...) seen 16.1072ms; reopened 1.0182216s, service passes 97 (after the stop 1.0050889s)
REOPEN a_session_survives_device_loss_and_reopen (...:1767): Streaming again after 2.9950691s; closed 5.157ms; stop (driver join 2.2254ms ...; sync 1.9382ms; ...) seen 10.3627ms; reopened 1.0202868s, service passes 98 (after the stop 1.0107154s); samples 996.8748ms Priming, 1.9988793s Streaming, 2.9950639s Streaming
Acceptance 4 (session LIMIT set to 1 s, not committed): the test failed with "not Streaming again after 1.0002816s; REOPEN ... closed 5.4297ms; stop (...) seen 10.8272ms; reopened 1.0126259s, service passes 99 (after the stop 1.0033603s); samples none", and the same line was printed uncaptured. (Since then the line's head says "not Streaming again" when the wait fails.)
Acceptance 6: `git diff 1b6c3ac -- crates/*/src` is empty.
Acceptance 7: fmt, clippy -D warnings, doc -D warnings and cargo test --workspace --locked pass on A; CI has not run (nothing pushed).
Still open: acceptance 5. Script: sh scratchpad/wt/3148b6-batch.sh (20 runs, logs to scratchpad/wt/3148b6-runs/, REOPEN lines collected in reopen.txt). Then tick 5 and 7 and move the story to review.

## [opus-worker] 2026-12-07 20:44 UTC · handoff
Handoff (opus-worker), final. This adds to the previous handoff, which has the files, the format and acceptance items 1, 4 and 6.

Acceptance 5 (A idle; the coordinator confirmed no other cargo processes at the start): 20 runs of `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked -p lanmixer --test server_runtime -- device_loss a_session_survives`. All 20 passed (2 tests each), with 40 REOPEN lines and no `none` field in any of them. Largest `stop` (join + lock + flush + sync + close): 8.39 ms. `after_stop` (the reopen period plus the new open): 998.0 to 1014.6 ms. The reopen test's reopen took at most 1.031 s (limit 2.5 s). The session test was Streaming again after 2.989 to 3.007 s (limit 5 s); its samples show a Priming sample at about 1.0 s and then Streaming at 2.0 and 3.0 s, as Fable's Gate 1 reading of the 1 Hz notice predicts. Logs: scratchpad/wt/3148b6-runs/run1..20.log and reopen.txt.
Acceptance 7: the local half (fmt, clippy, doc, workspace tests on A) passed; it stays unticked until CI has run on both OSes.

## [opus-worker] 2026-12-07 20:50 UTC · handoff
Handoff (opus-worker), Gate 2 follow-ups. Merged origin/dev (bd9cc75) with no conflicts. PR #138 (2c1a06) was not on origin/dev at fetch time, so its merge is still to come.
1. The record now has `requested` (the stop record's `requested_ns` less `monotonic_ns()` taken at the `report_device_lost()` call; the reopen test now also takes it). `after the stop` = reopened - (requested + join + lock + flush + sync + close). The poller's times are kept as before.
2. The line now has `poller worst gap <t>` (the longest time between the starts of two poller passes).
3. CONTRIBUTING.md names the `::warning title=reopen slow::` line, the request time and the gap.
4. Story R2 template updated to the real format.
The unit test covers the new fields (after the stop 1.042s from requested 8ms). fmt, clippy -D warnings, doc -D warnings: pass. server_runtime: 34/34. A run with LANMIXER_TEST_SHUTDOWN_RECORDS=1 printed:
REOPEN device_loss_runs_service_passes_and_reopens_after_1_s (crates\lanmixer\tests\server_runtime.rs:1696): reopened after 1.0257533s; closed 10.4629ms; stop (driver join 139.6µs (driver exit 64.1µs, join after exit 75.5µs); last block start -1.8µs, callback 37.8µs, write 26µs, end +62µs; lock 3.8µs; flush 5.7913ms; sync 1.6612ms; close 106.4µs; driver worst wake 273.6µs ending -2.7µs callback 37.8µs ending +36µs output 26µs ending +62µs) requested 9.9351ms seen 20.9454ms; reopened 1.0262894s, service passes 98 (after the stop 1.008652s); poller worst gap 5.4915ms
REOPEN a_session_survives_device_loss_and_reopen (crates\lanmixer\tests\server_runtime.rs:1769): Streaming again after 2.9957797s; closed 5.1274ms; stop (driver join 1.1042ms ...; sync 4.6112ms; close 144.2µs; ...) requested 3.0438ms seen 10.444ms; reopened 1.0127767s, service passes 98 (after the stop 1.0037573s); poller worst gap 5.4775ms; samples 992.1541ms Priming, 1.9908118s Streaming, 2.9957713s Streaming
`after the stop` is now 1.004 to 1.009 s, at or above REOPEN_PERIOD, where the old derivation gave 998 ms. Item 7 stays unticked until CI has run.

## [fable] 2026-12-07 20:50 UTC · review
Gate 2 (Fable), PR #140: APPROVE, no blocking findings, conditional on CI.

Checked: no `crates/*/src` diff; limits unchanged in value (now named consts), assertion order kept; trailers present. Local: fmt and clippy clean; one run with the variable set gave 34 passed and exactly two complete `REOPEN` lines. `reopen_line_names_the_test_and_the_steps` asserts exact strings; `assert_complete` runs in both tests; the poller reads only atomics and the mock registry mutex, no server lock, no RT thread. Every figure in the story matches the 20 run logs (20/20; 40 lines, no missing field; largest stop 8.389 ms; after_stop 998.04-1014.63 ms; slowest reopen 1.0309 s; Streaming again 2.9893-3.0070 s; samples Priming, Streaming, Streaming in all 20).

Non-blocking findings, all fixed by the worker in e472bc6 before the batch:
1. `after_stop` depended on when the poller ran (idle runs showed 998 ms, below the 1 s period). Now taken from the stop record's own request time against a clock read at `report_device_lost()`; idle runs read 1.004-1.009 s.
2. A starved poller fails the test with `record lacks ["stop"]`. The line now ends with the poller's worst gap between passes (about 5.5 ms idle); be2d1b's batch should count `record lacks` failures apart from limit failures.
3. CONTRIBUTING now names the `::warning title=reopen slow::` line.
4. Story R2 template updated to the real line format.

## [orchestrator] 2026-12-07 20:59 UTC · review
CI at 8e8c951 (run 47916085459): green on Ubuntu and Windows, all jobs; no `REOPEN`, `SHUTDOWN SLOW` or `SHUTDOWN ALLOWANCE` lines (none near a limit).
