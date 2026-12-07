---
title: "Shutdown device stop (WAV sink stop) takes 1.1 s at times: split driver join from finalize"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T13:55:28Z"
updated_at: "2026-12-07T15:10:49Z"
---
## Requirements

Gate 1 (Fable, 2026-12-07) rewrote this section. **This story is the measurement step: a permanent, lock-free split of the WAV sink's stop, printed with the shutdown phase record, plus one loaded batch on A that uses it. It makes no fix and raises no bound.** What to change once a step is named is the follow-up story be2d1b, filed at Gate 1 and blocked by this one.

### Background (from 495628, unchanged facts)

On loaded A (32 busy loops), one run in about 250 whole-binary `server_runtime` runs had five shutdowns fail together at 1.09 to 1.22 s (495628's phase-print batch at 7d614aa, run 15 of 40): `binds_only_bind_ip_and_reports_addresses`, `net_thread_priority_is_reported`, `oversized_datagrams_do_not_throttle_the_loop`, `a_clean_shutdown_has_a_phase_record`, `a_non_reading_ping_flooder_is_closed_and_its_slot_freed`. In every record the slow phase was the **device stop** (`RenderHost::device_lost`, i.e. `WavSink::stop`): 1.078 to 1.090 s (868 ms for the ping flooder). The monitor saw no stall of 20 ms or more. The five device stops ran and ended at the same time, so they waited on one thing shared by the process or the machine. Two Ubuntu CI failures of the tone test (2.52 s and 1.107 s, the test alone) have no phase record.

A temporary split (not committed) over 60 loaded whole-binary runs (1,240 stops, no 1 s event): join plus lock median 4.6 ms, p99 138 ms, max 266 ms; finalize median 3.6 ms, p99 24 ms, max 55 ms (`sync_all` max 46 ms).

Candidate causes the instrument must tell apart (495628 Gate 2 finding 1, afbe54):

* **A**: the driver thread was inside a block when the stop was requested: a long render callback (afbe54 saw 615 ms on loaded A) or a long file write.
* **B**: the driver thread was between blocks (in its sleep of at most 2 ms) and did not run: host scheduling of a normal-priority thread (d2a788, 498115).
* **C**: the driver thread ended on time but the join returned late (thread exit, or the stopping thread not scheduled).
* **D**: the finalize: the flush and size patch, `sync_all`, or the close of the file.

### R1. Stop record in `lanmixer-audio` (`crates/lanmixer-audio/src/mock/engine.rs`, `mock/wav.rs`, `mock.rs`)

Add a public `StopDelays` (`Debug, Clone, Copy, PartialEq, Eq`), exported from `lanmixer_audio::mock` next to `DriverDelays`, filled by `Stream::stop` of a **wall-clock** stream. All times are `monotonic_ns` or durations of it. Fields (names may differ; the content may not):

1. `requested_ns`: the clock at the stop request (read just before `stop_requested` is stored).
2. `join`: from the request to the return of the driver thread's `join`.
3. `driver_exit`: from the request to the driver thread's last statement (the driver stores the clock in an atomic as the last thing `wall_thread` does on its normal return); zero if the driver had ended before the request. `join - driver_exit` is cause C.
4. `last_block`: for the last block the driver fired (none if it fired none): its start (the block's timestamp), the length of its render callback, the length of its output write, and its end. The driver stores these per block in atomics from the clock reads `Device::fire` already makes (`timestamp_ns`, `called`, `written`). A block that ended after `requested_ns` is cause A, and its callback and write lengths say which part; no such block with a long `driver_exit` is cause B.
5. `lock`: from the join's return to the start of the finalize (the device lock, the phase swap, the drop of the callback).
6. `flush`, `sync`, `close`: the three steps of `WavWriter::finalize`, timed apart: the buffer flush with the size patch writes; `File::sync_all` alone; the drop of the `File`. `patch_sizes` now ends in `sync_all`, so the finalize has to return or record the three times (for example `finalize` returns its `io::Result` and a small timing struct). Zero for a stream without a WAV output.
7. `driver`: the `DriverDelays` (worst wake, callback, output, with their times) read after the join.

Rules:

* **Real-time rule (PLAN §6 item 11, CONTRIBUTING "Real-time rules").** The driver thread is the audio thread of the mock. It gains only atomic stores of values it already has: **no new clock read per block**, no lock, no allocation, no log. The one new clock read is at the thread's end. Everything else (the other clock reads, storing the record, any registry lock) is on the stopping thread.
* The record is written once, by the `stop` that did the join and the finalize. A second `stop` (the `Drop`) leaves it. A finalize error still leaves the record.
* The virtual clock records nothing.
* It changes no wait and no order in `stop`, and the audio and block timing of a run are unchanged. `sync_all` stays (this story does not decide it).
* Reading it: `WavSink::stop_delays(&self) -> Option<StopDelays>` (`None` before the stop and on the virtual clock), and by path `wav_sink_stop_delays(path: &Path) -> Option<StopDelays>`: the record of the most recent finished stop of a wall-clock sink opened at `path` in this process. The by-path record **outlives the sink** (the server drops the stream inside `RenderHost::device_lost`, so the present `Weak<Device>` registry is not enough). Its storage is bounded: a new sink at the same path replaces the old record, and at most a fixed number of records of dropped sinks is kept (state the number; the oldest goes first). Rustdoc on `WavSink` ("Driver delays and fault injection") describes it.
* `impl fmt::Display for StopDelays`: one line naming every part, with the last block's end given relative to the request.

### R2. Shutdown phase record (`crates/lanmixer/src/server/runtime.rs`)

* `ShutdownTimings` gains `device_stop_detail: Option<StopDelays>`: `Some` for the `wav` output backend (read with `wav_sink_stop_delays` of the configured path right after `host.device_lost()` in the shutdown sequence), `None` otherwise. `ShutdownTimings` stays `Copy` and `Eq`.
* `Display` prints the detail after `device stop {..}` when it is `Some`. The `server stopped` info line gains it as one field.
* Module docs ("Shutdown") updated. No other change to the shutdown sequence: `JOIN_LIMIT`, `control::SHUTDOWN_WAIT` and the order are untouched.

### R3. Tests' use of it (`crates/lanmixer/tests/common/mod.rs`)

* `phases_text` needs no change beyond what `Display` gives; check that `SHUTDOWN SLOW`, `SHUTDOWN ALLOWANCE` and the failure message of `check_shutdown` carry the detail.
* New opt-in line for batches: when the environment variable `LANMIXER_TEST_SHUTDOWN_RECORDS` is set, `check_shutdown` writes one uncaptured `SHUTDOWN RECORD <test>: shutdown took ..; phases: ..` line for **every** shutdown (after the call returned, outside every timed phase). Without the variable nothing changes. This replaces the uncommitted print patch of 495628 (its Gate 2 finding 4).
* No bound changes: `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `SHUTDOWN_SLOW`, `shutdown_limit` and the evidence rule (the 2 ms monitor only) are untouched. The stop record is printed, and feeds no limit.

### R4. SPEC

`docs/SPEC.md` §3.6, the `output_backend = "wav"` item (the sentences on the driver's delay record, near line 536): add that `stop` records, for tests and the shutdown log, the driver thread's join, the last block, the lock and the finalize's flush, `sync_all` and close (`lanmixer_audio::mock::wav_sink_stop_delays`), and that this changes no audio, timing or wait. No other SPEC change.

### R5. Loaded batch on A (agent-run, no human step)

Method of 495628 batch 1: A alone (ask the orchestrator for the exclusive `lane:a-load` slot; check that no other timing or CPU-heavy run is active), 32 `bash -c 'while :; do :; done'` loops, trap-stopped, debug, `--locked`, at the PR head: `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`, **250 whole-binary runs** (about 3.5 h; may be split over two slots). Keep the logs in the scratchpad. Report in a note:

* runs, failures by test, every `check_shutdown` failure and every `SHUTDOWN SLOW` line with its record;
* over all `SHUTDOWN RECORD` lines: count, and median, p99 and max of `join`, `driver_exit`, `join - driver_exit`, `lock`, `flush`, `sync`, `close`, and of the last block's callback and write where the block ended after the request;
* for every device stop of 500 ms or more: the cause (A callback, A write, B, C, D flush, D sync, D close) with the numbers;
* "1 s event caught" or "not caught". Either result finishes this story; the batch is not repeated to force an event.

Also list the CI runs of the PR: any `SHUTDOWN SLOW` or `SHUTDOWN ALLOWANCE` line on either OS with its detail (Ubuntu has no record yet).

### Out of scope (filed or existing stories)

* Any fix: dropping or moving `sync_all`, the driver thread's priority, the render callback's length (afbe54), the wake thread (498115). be2d1b acts on this story's result.
* The after-tone ingest check and its evidence rule (afbe54).
* Other failures in the batch: list them with test, message and records; do not fix them here.

## Acceptance

- [x] Gate 1 decision on the instrument and on what a fix may change (decision note, 2026-12-07)
- [x] `lanmixer-audio` `tests/mock.rs`, `wav_sink_stop_record_splits_join_and_finalize`: a wall-clock sink that ran blocks and stopped has a record from `WavSink::stop_delays` equal to `wav_sink_stop_delays(&path)`, still returned after the sink is dropped; `join > 0`, `driver_exit <= join`, and `join + lock + flush + sync + close` is at most the time the test measured around `stop`; `None` before the stop; `None` on the virtual clock; a second sink at the same path replaces the record
- [x] `tests/mock.rs`, `wav_sink_stop_record_names_a_long_callback`: the callback of one block blocks until a helper thread releases it at least 300 ms after the test called `stop`; the record's last block ended after `requested_ns` and at or after the release, its callback length covers the time from its start to the release, `driver_exit` and `join` end at or after the release, and `flush + sync + close < join`. Lower bounds only, each true on any host
- [x] `tests/mock.rs`, `wav_sink_stop_record_names_a_long_write`: with `inject_wav_sink_stall` of 300 ms on the last block, the record's `driver.output` is at least 300 ms, and if the last block ended after `requested_ns` then `requested_ns + driver_exit` is at or after that end and the block's write length is at least 300 ms
- [x] `mock/wav.rs` unit test: the finalize's three times are reported, and the file is byte-identical to the one the present finalize writes (existing finalize tests pass unchanged)
- [x] Bounded storage: a test opens and stops more wall-clock sinks at distinct paths than the stated retention and shows the oldest record is gone and the newest are present
- [x] `server_runtime.rs` `a_clean_shutdown_has_a_phase_record`: `device_stop_detail` is `Some`, its parts sum to at most `device_stop`, and the record's text names the driver join, the last block, the lock, the flush, the sync and the close; a `runtime.rs` unit test shows `Display` with `None` prints as today
- [x] `LANMIXER_TEST_SHUTDOWN_RECORDS`: a unit test of the line's text (built by a function, as `shutdown_verdict` is); a run of `server_runtime` with the variable set prints one `SHUTDOWN RECORD` line per shutdown and none without it (both outputs quoted in the handoff)
- [x] Real-time rule: the handoff lists every statement added on the driver thread (atomic stores, one clock read at thread end) and confirms no new clock read per block, lock, allocation or log there; `cargo test -p lanmixer-audio` passes, and the existing `DriverDelays` tests pass unchanged
- [x] No bound changed: `git diff origin/dev` shows `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `SHUTDOWN_SLOW`, `JOIN_LIMIT`, `control::SHUTDOWN_WAIT`, `shutdown_limit` and `WavWriter`'s `sync_all` call untouched
- [x] SPEC §3.6 `wav` item updated (R4)
- [ ] Loaded A batch (R5), agent-run: 250 whole-binary runs with the variable set; a note gives the counts, the per-step median, p99 and max, the cause of every device stop of 500 ms or more, and "1 s event caught" or "not caught"
- [ ] A `--kind handoff` note for the follow-up story states which branch of it the evidence selects (or "no event: distribution only") and pastes each slow record
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass on A; CI green on both OSes, with any `SHUTDOWN SLOW` or `SHUTDOWN ALLOWANCE` line of the PR's runs listed

## [orchestrator] 2026-12-07 14:08 UTC
From 495628 Gate 2: the device stop's join waits on a driver thread that may be inside `device.fire` (render callback plus WAV write), so a long render callback is a candidate cause alongside the finalize; see afbe54 (615 ms callback on loaded A). The sink's existing `DriverDelays` (wake, callback, output) can be printed with the device stop to separate "driver in a long callback" from "driver not scheduled" from "finalize".

## [fable] 2026-12-07 14:52 UTC · decision
Gate 1 (Fable): APPROVE with a rewritten body. Checked against SPEC §3.6 (the `wav` backend), ruling Q2, PLAN §5 and §6 item 11, and the code on `dev` after v0.2.0 (`mock/engine.rs` `Stream::stop` and `wall_thread`, `mock/wav.rs` `finalize` and `patch_sizes`, `runtime.rs` `ShutdownTimings`, `tests/common/mod.rs` `check_shutdown`).

Decisions:

1. **This story is the measurement step only; the fix is be2d1b (filed, blocked by this).** The event is about 1 in 250 loaded runs and the step inside the device stop is unknown, so a fix chosen now would be a guess, and "wait for the next occurrence" has no end. The instrument and one 250-run loaded batch are finishable on A this week, all agent-run; the story is done whether or not the batch catches a 1 s event. The old acceptance item "the next occurrence names the step; the fix follows" moved to be2d1b.
2. **The record must separate four causes, not two.** The join can wait on a driver inside a block (long callback, as afbe54's 615 ms, or long write), on a driver that is not scheduled, or on its own return; the finalize has flush, `sync_all` and close. The worst-since-reset `DriverDelays` alone cannot say what the driver did during the join (an earlier longer callback hides it), so the record adds the last block's times and the driver's exit time, with `DriverDelays` as a snapshot beside them.
3. **Real-time rule.** The driver thread gains atomic stores of clock values it already reads, and one clock read at thread end. No new clock read per block, no lock, no allocation, no log. All other work is on the stopping thread.
4. **The by-path record outlives the sink**, because `RenderHost::device_lost` stops and drops the stream in one call and the present registry holds `Weak<Device>`. Bounded storage is required. `AudioPlayback::stop` keeps its signature: no trait change for a test backend's diagnostics.
5. **`ShutdownTimings` gains `device_stop_detail: Option<StopDelays>`** (public type of the `lanmixer` crate, no SPEC entry of its own; SPEC §3.6 gets one sentence on the sink's stop record).
6. **`LANMIXER_TEST_SHUTDOWN_RECORDS`** (opt-in, tests only) prints every shutdown's record, so the batch gives the per-step distribution without an uncommitted patch (495628 Gate 2 finding 4).
7. **No fix here and no bound raised.** `sync_all` stays in this story. Decided in advance for be2d1b: if `sync_all` is the slow step, the sink may stop syncing, because SPEC §3.6 and Q2 require only finalized sizes on clean shutdown, not durability; a long callback goes to afbe54; a driver that is not scheduled goes to 498115 with no server change. No question for the human.
8. Observation for the worker, not a requirement: five stops ending together points at something shared. Candidates that fit are one journal flush behind five `sync_all` calls on the same volume, and one process-wide stall of the driver threads. The record tells them apart (D sync against A or B); do not chase either before the batch.
9. Tags stay `model:opus`, `lane:a-load`, `release:0.2.1`. The batch needs the exclusive A slot from the orchestrator (afbe54 and 498115 share the lane).

## [opus-worker] 2026-12-07 15:10 UTC
Progress (opus-worker): instrument done, items 2-11 met; item 12 (loaded batch) waits for the exclusive A slot, items 13-14 follow it.

Files: `crates/lanmixer-audio/src/mock/engine.rs` (`StopDelays`, `LastBlock`, driver stores, `Stream::stop` record), `mock/wav.rs` (`finalize_timed` returns `(io::Result<()>, FinalizeTimes)`; `finalize` kept as a `cfg(test)` wrapper so the existing finalize tests are unchanged), `mock.rs` (registry with outliving records, `wav_sink_stop_delays`, `WavSink::stop_delays`, `WAV_SINK_STOP_RECORDS = 64`), `crates/lanmixer/src/server/runtime.rs` (`ShutdownTimings::device_stop_detail`, Display, `server stopped` field `device_stop_detail`, module docs), `tests/common/mod.rs` (`SHUTDOWN_RECORDS_VAR`, `shutdown_record_line`, call in `check_shutdown` only), `tests/server_runtime.rs`, `crates/lanmixer-audio/tests/mock.rs`, `docs/SPEC.md` §3.6.

Retention: a new sink at a path removes the dropped-sink entries at that path; at most 64 entries of dropped sinks are kept, the oldest removed first (pruned when a sink registers). Live sinks are not counted.

Real-time rule (item 9), every statement added on the driver thread:
* `Device::fire`, wall-clock playback branch, after the existing `record` calls: `block_start_ns.store(timestamp_ns, Relaxed)`, `block_called_ns.store(called, Relaxed)`, `block_end_ns.store(written, Relaxed)`: values the driver already read.
* `wall_thread`, after `catch_unwind` on the normal return: `exit_ns.store(monotonic_ns(), Release)`: the one new clock read, once per thread.
No new clock read per block, no lock, no allocation, no log on the driver thread. All other clock reads (request, join return, finalize start, the finalize's flush/sync/close) are on the stopping thread. Existing `DriverDelays` tests pass unchanged.

Item 10: `git diff origin/dev` touches none of `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `SHUTDOWN_SLOW`, `JOIN_LIMIT`, `control::SHUTDOWN_WAIT`, `shutdown_limit`. `sync_all` is still called, once, in the same place in the sequence and under the same condition (only if the size patch succeeded); it moved from the end of `patch_sizes` into `finalize_timed` so it can be timed alone, as R1 item 6 asks.

Item 8: with `LANMIXER_TEST_SHUTDOWN_RECORDS=1`, `cargo test --locked -p lanmixer --test server_runtime` (unloaded): 29 passed, 19 `SHUTDOWN RECORD` lines (16 tests; three tests shut down two servers). Without it: 29 passed, 0 lines. Example:
`SHUTDOWN RECORD binds_only_bind_ip_and_reports_addresses: shutdown took 18.0768ms; phases: control join 7.7µs; network stop 1.5597ms (joined, net::run returned, passes 2 -> 2, wakes sent 2, wake send failures 0); wake join 4.4312ms; device stop 2.1267ms (driver join 996.3µs (driver exit 933.6µs, join after exit 62.7µs); last block start -5.9975ms, callback 39.4µs, write 32.3µs, end -5.9258ms; lock 2.9µs; flush 172.6µs; sync 833.2µs; close 114.1µs; driver worst wake 543.9µs ending -3.381ms callback 39.4µs ending -5.9581ms output 32.3µs ending -5.9258ms); render shutdown 168.6µs; total 8.3013ms; outside the record 9.7755ms`

Checks on A (shared, unloaded): fmt --check, clippy -D warnings, doc -D warnings clean; `cargo test --workspace --locked` all pass (server_runtime 29, mock 34, lanmixer-audio lib 54, lanmixer lib 181).
