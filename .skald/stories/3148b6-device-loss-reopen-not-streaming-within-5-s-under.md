---
title: "Device-loss tests: record the loss stop, the reopen and the samples after it (evidence for be2d1b's loaded batch)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:srt-record", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T19:52:52Z"
updated_at: "2026-12-07T20:31:25Z"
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
R2. **The line.** One line per test, `REOPEN <test> (<file>:<line>): Streaming again after <t> | reopened after <t>; closed <t>; stop <StopDelays as the shutdown record prints it> seen <t>; reopened <t> (after the stop <t>); samples <t state, ...>`, built by one function in `common` with a unit test. It is in the panic message of every limit assertion of the two tests, written uncaptured to stderr (as `SHUTDOWN SLOW` is) when the measured time is near its limit (4 s or more of the 5 s in the session test; 2 s or more of the 2.5 s in the reopen test), and written uncaptured for every run when `LANMIXER_TEST_SHUTDOWN_RECORDS` is set (the batch's switch).
R3. **No behaviour change.** The 5 s limit, the 900 ms to 2500 ms window, `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` keep their values; the tests' assertions keep their order. The poller sleeps; it holds no lock of the server.
R4. **Docs.** `CONTRIBUTING.md`: the `REOPEN` line beside the `SHUTDOWN SLOW` and `STALLS` lines (what it carries, when it prints). `docs/SPEC.md` is unchanged (test output only; if a SPEC passage lists the tests' lines, add it there too).

## Acceptance

- [ ] `cargo test --locked -p lanmixer --test server_runtime` passes; with `LANMIXER_TEST_SHUTDOWN_RECORDS=1` one idle run prints exactly two `REOPEN` lines, each with every field of R2 filled (`stop` is `Some`, `closed <= stop seen <= reopened`), pasted in the handoff
- [ ] Unit test `reopen_line_names_the_test_and_the_steps` (the line's format from fixed values, as `SHUTDOWN RECORD`'s test does)
- [ ] Both tests assert that the record is complete (a missing `stop` record or `reopened` time fails with a message that names the missing part)
- [ ] Negative check, recorded in the handoff and not committed: with the session limit lowered to 1 s the test fails and its panic message and an uncaptured `REOPEN` line carry the record
- [ ] 20 idle runs of the two tests (`cargo test ... device_loss a_session_survives`): 20 of 20 pass, 40 `REOPEN` lines, the largest `stop` and `after_stop` reported
- [ ] `git diff dev -- crates/*/src` is empty, and no limit constant changed
- [ ] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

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
