---
title: "Idle loop period reaches 15 ms on loaded A while the 2 ms monitor is on time: measure the wake thread"
status: "done"
rank: 610
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T08:33:37Z"
updated_at: "2026-12-13T05:09:31Z"
---
## Requirements

Gate 1 text (Fable, 2026-12-12), checked against dev at 804fab2. It replaces the text of 2026-12-07; items 1 to 4 of that text are kept and made precise, item 5 (the decision on the next step) moved to its own story (see "Out of scope").

### Problem

From d2a788 (blocker path of its requirement D) and the Gate 2 of PR #120. On machine A with all cores loaded, the idle network-loop period reached 15.41 ms: 3 of 130 loaded runs were more than 8 ms above the 2 ms monitor's mean period, worst +13.3 ms while the monitor's worst overshoot was 0.45 ms. 495628's batch 1 gave a rate: period above 10 ms in 9 of 150 loaded whole-binary runs, 6 of them with the monitor on time. SPEC Â§4.D's 20 ms check was missed once (20.17 ms, about 1 loaded run in 250). No run was above 20 ms in the last 310, and there is no audible effect, so this is low priority.

What slows the loop is not measured. Each pass of an idle loop is one wake datagram, and the `lanmixer-wake` thread (`run_wake_timer`, `crates/lanmixer/src/server/runtime/net.rs`) sends one after each `std::thread::sleep(WAKE_INTERVAL)`. Two readings are open:

* **Wake thread late**: the wakes are sent late (the 5 ms sleep returns late, or the thread loses time outside the sleep), and each one sent makes a pass.
* **Passes missing**: the wakes are sent on time, but the network thread's receives return late or not at all.

A hypothesis to test, not a finding: 15.41 ms is close to the 15.6 ms default Windows timer tick, and 123304 saw the host's 10 ms tick at about 16 and 31 ms on loaded A.

### State on dev (v0.2.0)

* 495628 is done (PR #128). The wake counter it shares with this story exists: `Waker::wakes_sent()` (`runtime/net.rs`), one relaxed `fetch_add` in `Waker::wake` for every send that succeeded, by the wake thread and by `request_stop`; `Waker::send_failures()` counts the others. `NetStop::wakes_sent` is its difference over the network-stop wait. **This story reads that counter and adds no second count of wakes sent.** Its meaning, `NetStop`, and the asserts of `the_wake_timer_runs_until_the_network_thread_exits` (2ef6aa) do not change. The doc comment of `wakes_sent` already names this story.
* `RuntimeStats` (`runtime.rs`) carries `wake_send_failures` but not `wakes_sent`, and nothing records the wake thread's sleeps.
* `check_idle_loop` (`crates/lanmixer/tests/server_runtime.rs`) prints the `IDLE` line with the monitor's figures; its doc comment, the module docs of that file and the doc of `IDLE_PERIOD` (`tests/common/mod.rs`) say "the wake thread itself is not measured".

### Change

A. **Wake-thread record (server, `runtime/net.rs`).** `run_wake_timer` reads `Instant::now()` before and after each sleep and records, in relaxed atomics that only this thread writes:
   * sleeps completed (count);
   * time slept (sum, ns), each sleep from just before the call to just after it returns;
   * sleeps that returned `WAKE_INTERVAL` or more late (count), so a window can tell "every sleep a little late" from "a few sleeps very late";
   * worst sleep overshoot (the sleep's length minus `WAKE_INTERVAL`, ns; since the thread started);
   * time outside the sleep (sum, ns: from the end of one sleep to the start of the next, which is the `Waker::wake` call and the loop) and its worst value.
   The atomics live with the waker (`Waker`, or a small stats struct it owns); the shape and names are the worker's choice. The recording step is a function that takes the two durations, so a unit test can feed it values. The thread is not a real-time thread, but its loop stays free of allocation, locks, blocking calls other than the sleep, and logging. No timing constant changes (`WAKE_INTERVAL`, `JOIN_LIMIT`, `POLL_INTERVAL_NS`), the thread's priority does not change (D6 of 1655a2 stands here), and the network thread gains nothing: not one more atomic operation on `lanmixer-net` (PLAN Â§6 item 11, `CONTRIBUTING.md` "Real-time rules").

B. **`RuntimeStats` (`runtime.rs`).** Add `wakes_sent` (from `Waker::wakes_sent()`) and the record of A (a `Copy` value; a nested struct is fine). `RuntimeStats` keeps its derives. Update the thread table and the "Wake" text of the `runtime.rs` and `runtime/net.rs` module docs. The `server stopped` log line gains the sleeps completed, the mean sleep and the worst overshoot as fields (host thread, `info`).

C. **`IDLE` line (`check_idle_loop`).** The line keeps its present text up to `limit <ms> ms` (earlier batches' scripts read it) and gains, after it, over the same 1 s window (differences of two `h.stats()` reads, except the two worst values, which are since the thread started and are labelled so): wakes sent, wake send failures, wake sleeps, mean sleep (ms), sleeps late by 5 ms or more, worst sleep overshoot (ms), time outside the sleep (total and worst, ms). So a period failure now shows the send failures (Gate 2 finding 2 of PR #120); the `wake_send_failures == 0` assert stays where it is.
   New asserts, each true on any host, so none is a timing limit:
   * the monitor measured at least one sleep (`monitor.sleeps > 0`; Gate 2 finding 4), before its mean is used;
   * the wake thread completed at least one sleep in the window;
   * the mean sleep in the window is at least 5 ms, where 5 ms is a constant of the test file (the design value), not the imported `WAKE_INTERVAL`: a sleep never returns early, and a test that imports the server's constant cannot notice that constant changing;
   * wakes sent plus send failures in the window differ from the sleeps completed in the window by at most 2 (the reads are not one snapshot).
   No upper limit is added and `IDLE_PERIOD` (20 ms) is unchanged.

D. **Message nits (Gate 2 findings 3 and 4 of PR #120).** The two period failure messages do not end in a dangling "; " when the monitor saw no stall (leave the stall list out, or write `no STALL`). Update the three doc comments named above: the wake thread is now measured.

E. **Instrument check on idle A** (temporary patches, not committed; each run with the filtered command of "Runs"; the `IDLE` lines go into a note):
   1. `WAKE_INTERVAL` at 25 ms: the idle test fails on the 20 ms limit and the line shows the first reading (wakes sent within 2 of the passes, about 40; mean sleep about 25 ms). The new "mean sleep at least 5 ms" assert holds, since it does not use the patched constant.
   2. A 20 ms `std::thread::sleep` after each receive returns in `net::run`: the line shows the second reading (about 190 wakes sent, about 50 passes, mean sleep about 5 ms).
   3 runs each.

F. **Loaded batch on A and the reading** (section "Runs"). One note with the per-run tables and one sentence that says which reading holds, by these definitions (5 ms is the design value as a literal, not `WAKE_INTERVAL`):
   * A run is **slow** if its pass period is above 10 ms.
   * A slow run shows **wake thread late** if wakes sent minus passes is at most 2. It is then **sleep late** if the mean sleep is within 1 ms of the pass period, else **time outside the sleep** (give the total and the worst).
   * A slow run shows **passes missing** if wakes sent minus passes is above 2.
   * The note also gives, over all loaded runs, the median and maximum of (mean sleep âˆ’ 5 ms) beside the median and maximum of (monitor mean period âˆ’ 2 ms): whether the 5 ms sleep is delayed more than the 2 ms sleep of a thread of the same priority.
   * If fewer than 5 runs are slow in the whole batch, the note says so and gives the same split for the runs above 8 ms; it does not extend the batch without asking the orchestrator.
   No assert, bound or constant changes because of the batch. What to do about the reading is the next story's.

G. **SPEC.** No change: no behaviour, message or limit of `docs/SPEC.md` changes (Â§4.D's "at most 20 ms on average" stays as it is; `RuntimeStats` is not described there). If the worker finds a SPEC sentence that the change makes wrong, the same PR corrects it and a decision note says which.

### Runs (A only, agent-run, no human step, no need for C)

Exclusive use of A: `lane:a-load`. The worker asks the orchestrator for the slot before the first run and reports when it is free again. Before each batch the script checks that no `cargo`, `rustc` or test binary (`server_runtime*`, `skeleton*`, `clock_sim*`, `pipeline_sim*`) that it did not start is running, and waits. Code runs: the committed branch head, debug, `--locked`; the test binary is built before the load starts.

Commands:
* filtered: `cargo test --locked -p lanmixer --test server_runtime -- idle_network_loop`
* whole binary: `cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`

| Batch | Load | Command | Runs | Expected time |
| :--- | :--- | :--- | ---: | :--- |
| 1 | none | filtered | 30 | about 3 min |
| 2 | 32 busy loops | filtered | 150 | about 20 min (the test is about 4 s; cargo starts slowly under load) |
| 3 | 32 busy loops | whole binary | 30 | about 40 min (be2d1b: 76 to 78 s per loaded run) |
| E | none | filtered, two temporary patches | 6 | about 5 min with two rebuilds |

**Expected duration of the exclusive slot: about 1 h 15 min; the script stops itself at 2 h 30 min** and reports what it has.

The script (scratch, not committed; its text goes into the note or the handoff so it can be re-run):
* **Processes.** The only processes it starts are the 32 busy loops and `cargo test`. Each busy loop is started with PowerShell `Start-Process -PassThru` (`bash.exe -c 'while [ $SECONDS -lt 9000 ]; do :; done'`, normal priority: a loop that ends by itself after 2 h 30 min even if the script dies) and its Windows process id is written to a pid file at once. Stopping is `Stop-Process -Id` for each recorded id, in a `finally` block, followed by a check that none of the recorded ids is still alive (`Get-Process -Id`). Nothing is stopped by name, and no process the script did not start is stopped. The note gives the 32 ids' fate (all stopped), and CPU % before the load and with it.
* **No server process.** Every server of these tests runs inside the test binary, started by the test with its WAV under `CARGO_TARGET_TMPDIR`; no `lanmixer` executable is started. If the worker starts one for any reason, its config names a `state_dir` under the session scratch directory.
* **State directory.** The tests on dev pass `StateDir::None`, or an explicit path under `CARGO_TARGET_TMPDIR`; one test (`no_state_file_without_an_explicit_state_dir`) passes `StateDir::Default` and asserts that nothing is read or written. A test added by this story does the same as the first two. As a check, the script lists `%LOCALAPPDATA%\lanmixer` (exists or not; names, sizes and write times of its files) before batch 1 and after the last batch, and the note says the two listings are equal. The script does not write, move or delete anything there.
* **Per run it keeps** the whole output (`run-N.log`), and extracts every `IDLE` line; in batch 3 also every failure with its message, every `SHUTDOWN SLOW` and `SHUTDOWN ALLOWANCE` line, and the `service passes` and `mean host tick` of the `REOPEN` lines of `device_loss_runs_service_passes_and_reopens_after_1_s` and `a_session_survives_device_loss_and_reopen` (the load check asked for in the note of 2026-12-08: counts near 98 mean a 10 ms tick).

Failures of other tests in batch 3 are listed with test, message and records and are not fixed here; a new kind gets a story.

### Out of scope

* The choice of what to do next (elevate the wake thread, which reverses D6 of 1655a2; drive the idle tick another way; make SPEC Â§4.D's 20 ms sentence conditional on load; or leave it). That is the story filed at this Gate 1, blocked by this one; its own Gate 1 decides, from this story's note.
* Any change to `WAKE_INTERVAL`, `IDLE_PERIOD`, the wake thread's priority, or the 20 ms sentence of SPEC Â§4.D.
* A limit that uses the new record. If a later story adds one, it uses the 5 ms design value as a constant, not the imported `WAKE_INTERVAL` (in d2a788 a rule built on `WAKE_INTERVAL` passed its own 25 ms negative check).
* The host loop's 10 ms tick (`HOST_TICK`), other than the per-run load check above.

## Acceptance

- [x] `run_wake_timer` records sleeps completed, time slept, sleeps late by `WAKE_INTERVAL` or more, worst sleep overshoot, and time outside the sleep (sum and worst) in relaxed atomics written only by the wake thread; no second count of wakes sent exists (`Waker::wakes_sent()` is the one counter, shared with `NetStop::wakes_sent`); `git diff origin/dev` shows no change inside `net::run`, `NetIngest` or `Waker::wake`
- [x] Unit test `wake_record_sums_sleeps_and_keeps_the_worst` (`runtime/net.rs`) feeds the recording function fixed durations and asserts every field, the late count at exactly `WAKE_INTERVAL` included
- [x] Unit test `the_wake_timer_records_its_sleeps` (`runtime/net.rs`) runs `run_wake_timer` for about 60 ms and asserts: at least 1 sleep, time slept at least sleeps times 5 ms, wakes sent plus send failures equal to the sleeps once the thread is joined; one iteration of the timer's loop body runs under `assert_no_alloc`
- [x] `RuntimeStats` carries `wakes_sent` and the wake-thread record; the `server stopped` line carries sleeps, mean sleep and worst overshoot; the module docs of `runtime.rs` and `runtime/net.rs` describe the record
- [x] `check_idle_loop` prints the `IDLE` line with its present text up to `limit <ms> ms` unchanged, followed by wakes sent, send failures, wake sleeps, mean sleep, sleeps late by 5 ms or more, worst overshoot and time outside the sleep; it asserts `monitor.sleeps > 0`, wake sleeps above 0, mean sleep at least 5 ms (a constant of the test file, not `WAKE_INTERVAL`), and wakes sent plus failures within 2 of the sleeps; `IDLE_PERIOD` is 20 ms and no upper limit was added
- [x] A period failure message does not end in "; " when the monitor saw no stall (shown by the message of instrument check E1 in the note), and the three doc comments no longer say the wake thread is not measured
- [x] Instrument check E on idle A (temporary patches, not committed), 3 runs each, lines in a note: with `WAKE_INTERVAL` at 25 ms the test fails on the 20 ms limit and its line shows wakes sent within 2 of the passes and a mean sleep of about 25 ms; with a 20 ms sleep after each receive the line shows at least 150 wakes sent, at most 60 passes and a mean sleep under 7 ms
- [x] Batch 1 (idle A, 30 filtered runs): 30 pass; the note gives min, median and max of the pass period, the mean sleep and the monitor mean period
- [x] Batches 2 and 3 (loaded A, 150 filtered and 30 whole-binary runs, exclusive slot): a note tabulates per run the pass period, passes, wakes sent, send failures, mean sleep, late sleeps, worst overshoot, time outside the sleep, the monitor's mean period and worst overshoot, and for batch 3 the service passes and mean host tick of the two device-loss tests; it lists every run above 20 ms
- [x] The note classifies every slow run (period above 10 ms) as "wake thread late" (sleep late, or time outside the sleep) or "passes missing" by the definitions of F, gives the two medians and maxima of F, and states in one sentence which reading holds (or that fewer than 5 runs were slow, with the split at 8 ms)
- [x] Batch hygiene in the note: the script text; CPU % before and with load; the 32 recorded process ids all stopped by id and none alive afterwards; no process stopped by name; the two listings of `%LOCALAPPDATA%\lanmixer` equal; start and end time of the slot
- [x] Other failures in batch 3 are listed with test, message and records, not fixed here; each new kind has a story id
- [x] `git diff origin/dev --stat` shows only `crates/lanmixer/src/server/runtime.rs`, `crates/lanmixer/src/server/runtime/net.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/common/mod.rs` and `.skald/` (and `docs/SPEC.md` only under G, with a decision note); `WAKE_INTERVAL`, `JOIN_LIMIT`, `POLL_INTERVAL_NS`, `IDLE_PERIOD` and the wake thread's priority are unchanged
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [x] After the PR's CI run (orchestrator): CI green; the `IDLE` lines of the Windows and Ubuntu jobs are copied to a note

## [opus-worker] 2026-12-08 12:29 UTC
From be2d1b's loaded batch (300 whole-`server_runtime` runs on A under 32 busy loops, debug, dev a220101; R5 branch W): records of the WAV device stop on the device-loss path where the driver thread had ended but the join returned hundreds of ms later. Host scheduling of a normal-priority thread, like this story's wake-thread question; no change made in be2d1b.

All are in `device_loss_runs_service_passes_and_reopens_after_1_s` (each reopened within its 2.5 s limit; none failed). Of its 300 loss stops, `join after exit` was under 50 ms in 50, 50 to 100 ms in 15, 100 to 400 ms in 223 and 400 ms or more in 12; in `a_session_survives_device_loss_and_reopen` it was under 100 ms in all 300 (294 under 50 ms). So the long joins belong to that one test's path, not to the sink. The 10 loss stops of 500 ms or more (`driver join`, `driver exit`, `join after exit`, `sync`):
* run 7: 554.1, 0.5, 553.6, 12.8 ms
* run 204: 516.5, 25.1, 491.3, 8.4 ms
* run 206: 739.5, 105.0, 634.6, 5.6 ms (last block write 123.6 ms, ending +105.0 ms)
* run 209: 499.6, 4.3, 495.3, 5.8 ms
* run 219: 497.2, 109.9, 387.4, 5.6 ms
* run 223: 647.3, 244.1, 403.2, 39.0 ms
* run 273: 504.6, 1.6, 503.0, 17.1 ms
* run 282: 484.3, 20.7, 463.5, 21.7 ms
* run 285: 721.6, 389.8, 331.9, 10.6 ms (largest part: driver exit)
* run 300: 733.4, 233.3, 500.1, 27.2 ms

Example line (run 7): `REOPEN device_loss_runs_service_passes_and_reopens_after_1_s (crates\lanmixer\tests\server_runtime.rs:1882): reopened after 1.5866228s; closed 493.4109ms; stop (driver join 554.1229ms (driver exit 516.1µs, join after exit 553.6068ms); last block start -9.4656ms, callback 49.8µs, write 54.9µs, end -9.3609ms; lock 7.3µs; flush 174.6µs; sync 12.837ms; close 201.5µs; ...) requested 10.3305ms seen 581.6795ms; ...`

The logs are in the session scratchpad (`be2d1b-batch/run-N.log`) and may be cleared; the figures above are the record.

## [fable] 2026-12-08 13:09 UTC
From 123304's Gate 1 (Fable, 2026-12-08): the host loop's 10 ms tick (`HOST_TICK`, the no-device service passes) on loaded A, from be2d1b's `REOPEN` records. It is the same kind of question as this story's (the period of a normal-priority loop under 32 busy loops), on another thread.

Service passes at the reopen, about 1.01 s after the end of the lost sink's stop (100 would be a 10 ms tick):

| Batch, test | Median | 10th percentile | Minimum |
|---|---|---|---|
| 300-run batch, reopen test | 98 | 97 | 40 (run 6; every other run 97 to 100) |
| 300-run batch, session test | 98 | 97 | 96 |
| regression batch, reopen test | 47 | 35 | 24 |
| regression batch, session test | 97 | 34 | 27 |

`device_loss_runs_service_passes_and_reopens_after_1_s` failed its `service passes >= 30` check in regression runs 4, 50, 82 and 139 (27, 26, 28, 24 passes). The low counts start at regression run 1 and are absent from all three blocks of the first batch, block 3 included, although block 3 was as slow per run (75.8 s against 77.7 s). So the regression batch's load differed in kind, and the tick is a sensitive sign of it: counts near 32 and 64 (a tick of about 31 and 16 ms) are common there. No assert was changed. 123304 adds the mean host tick to the `REOPEN` line; a71b96 reports it per block of its batch. If this story's batch runs, record the service passes of the two device-loss tests per run as a load check.

## [fable] 2026-12-13 03:46 UTC · decision
Gate 1 (Fable, 2026-12-12): APPROVE with the body rewritten and one split. Checked against dev at 804fab2: `runtime/net.rs` (`Waker`, `run_wake_timer`, `stop_threads`, `NetStop`), `runtime.rs` (`RuntimeStats`, `Shared`, the `lanmixer-wake` spawn), `tests/server_runtime.rs` (`check_idle_loop`), `tests/common/mod.rs` (`IDLE_PERIOD`, `MonitorWatch`, `Overshoots::text`), SPEC Â§4.D and the real-time section, PLAN Â§3, Â§5, Â§6 items 11 and 15, and the notes of d2a788, 495628, 2ef6aa and 1655a2 (D6).

1. **Split.** Items 1 to 4 stay here: the instrument, the `IDLE` line, the two message nits, the loaded batch and the note that names the reading. Item 5 (what to do next) is story 9a78f3, blocked by this one, with no release tag: it cannot be scoped before the reading exists, one of its options reverses D6 of 1655a2 and would need the human, and nothing in it must ship. This story keeps `release:0.2.1` as planned; it is small (two source files, two test files) and one worker finishes it in one PR.
2. **Coordination with 495628.** 495628 is done on dev (PR #128). The shared counter is `Waker::wakes_sent()`: successful sends by the wake thread and by `request_stop`, one relaxed `fetch_add` in `Waker::wake`; `NetStop::wakes_sent` is its difference over the network-stop wait. This story reads it through `RuntimeStats` and adds no second count of wakes. The wake thread's own counters (sleeps, time slept, late sleeps, worst overshoot, time outside the sleep) are new and separate, because `wakes_sent` also counts the stop wake and says nothing about when a wake was sent. `NetStop` and 2ef6aa's asserts are untouched.
3. **The old item 1 asked for "sum and worst" of the overshoot.** Added: a count of sleeps late by `WAKE_INTERVAL` or more, and the time outside the sleep. A worst value cannot be read over a window (it is since the thread started), and the sum alone does not tell 200 sleeps each 5 ms late from a few very late ones. The time outside the sleep covers the case where the sleep is on time and the thread is held before or in the send.
4. **The two readings have definitions** (Requirements F), fixed before the batch: slow is a pass period above 10 ms; "wake thread late" is wakes sent minus passes at most 2, "passes missing" is above 2. Each wake datagram returns one receive, so the second reading can only appear as a growing difference; the instrument check E2 shows the line can display it.
5. **New asserts are invariants, not timing limits**: a sleep never returns early (mean sleep at least 5 ms, with 5 ms a constant of the test, not the imported `WAKE_INTERVAL`), and one wake per sleep. No upper limit is added, `IDLE_PERIOD` stays 20 ms, and no constant or priority changes. D6 of 1655a2 stands in this story.
6. **Real-time rules (PLAN Â§6 item 11).** The wake thread is not a real-time thread; its loop still gets no allocation, lock or log, only two `Instant` reads and relaxed atomic stores per 5 ms. The network thread gains nothing, and acceptance checks that `net::run`, `NetIngest` and `Waker::wake` are not in the diff.
7. **Security (PLAN Â§6 item 15).** No new input, socket, message or file; the record is local counters read by tests and one log line.
8. **SPEC.** No change expected: `RuntimeStats` is not described in SPEC and no behaviour or limit changes.
9. **Batch, agent-run on A alone, no human step.** 30 idle filtered, 150 loaded filtered, 30 loaded whole-binary runs, and 6 instrument-check runs: about 1 h 15 min of exclusive use of A, with a self-stop at 2 h 30 min. The 32 busy loops are started with `Start-Process -PassThru`, recorded by process id, stopped by id in a `finally` block and checked; each loop also ends by itself after 2 h 30 min. Every server runs inside the test binary with `StateDir::None` or a path under `CARGO_TARGET_TMPDIR`, no `lanmixer` executable is started, and the script compares a listing of `%LOCALAPPDATA%\lanmixer` before and after. 150 filtered runs instead of d2a788's 100: every loaded run now carries the wake record (d2a788's loaded median period was 9.96 ms, so about half the runs are near the slow line), and the runs are cheap.
10. **Hypothesis recorded, not adopted**: 15.41 ms is close to the 15.6 ms default Windows timer tick. The late-sleep count and the mean sleep will show it or not.
11. Stale text removed: the body said 495628's phase record still had to be coordinated; it is merged. The note of 2026-12-08 asking for the service passes of the two device-loss tests is in the batch (batch 3).

No question for the human. Machine C is not needed.

## [opus-worker] 2026-12-13 04:59 UTC
Measurements (batches E, 1, 2, 3 and 3b on A; opus-worker). Code: branch head dcae428, debug, `--locked`. Orchestrator go for the exclusive slot received 2026-12-13 03:55 UTC (recorded at 03:55:53Z). Slot: E 03:56:08 to 03:56:26; batches 1 to 3 03:57:23Z to 04:30:29Z; batch 3b 04:31:21Z to 04:54:39Z; then `cargo test --workspace` (idle). All UTC.

## Instrument check E (idle A, temporary patches of `runtime/net.rs`, reverted with `git checkout`, never committed; filtered command, 3 runs each)

E1, `WAKE_INTERVAL` at 25 ms: all 3 fail on the 20 ms limit; wakes sent = passes = 40, mean sleep 25.26 to 25.29 ms, so the line shows "wake thread late, sleep late"; the "mean sleep at least 5 ms" assert held (it does not use the patched constant). (Under this patch the record's late count is by 25 ms, not the 5 ms of the label; 0 either way.)

E2, a 20 ms `std::thread::sleep` after each receive returns in `net::run`: all 3 fail on the 20 ms limit (20.00 to 20.41 ms); wakes sent 190 to 192, passes 49 to 50, mean sleep 5.20 to 5.24 ms: the line shows "passes missing" (sent minus passes 140 to 143).

```
IDLE idle_network_loop_period_is_bounded: 40 passes, 25.01 ms each; 40 polls, 25.01 ms each; monitor 435 sleeps, mean period 2.30 ms, worst overshoot 1.05 ms; limit 20.00 ms; wakes 40 sent, 0 send failures; wake 40 sleeps, mean sleep 25.29 ms, 0 late by 5 ms or more, worst overshoot 0.70 ms since start; outside the sleep 1.37 ms, worst 0.27 ms since start
IDLE idle_network_loop_period_is_bounded: 40 passes, 25.00 ms each; 40 polls, 25.00 ms each; monitor 435 sleeps, mean period 2.30 ms, worst overshoot 1.00 ms; limit 20.00 ms; wakes 40 sent, 0 send failures; wake 40 sleeps, mean sleep 25.29 ms, 0 late by 5 ms or more, worst overshoot 0.72 ms since start; outside the sleep 1.56 ms, worst 0.21 ms since start
IDLE idle_network_loop_period_is_bounded: 40 passes, 25.00 ms each; 40 polls, 25.00 ms each; monitor 438 sleeps, mean period 2.29 ms, worst overshoot 1.14 ms; limit 20.00 ms; wakes 40 sent, 0 send failures; wake 40 sleeps, mean sleep 25.26 ms, 0 late by 5 ms or more, worst overshoot 0.51 ms since start; outside the sleep 1.46 ms, worst 0.18 ms since start
IDLE idle_network_loop_period_is_bounded: 49 passes, 20.41 ms each; 49 polls, 20.41 ms each; monitor 438 sleeps, mean period 2.29 ms, worst overshoot 0.93 ms; limit 20.00 ms; wakes 192 sent, 0 send failures; wake 192 sleeps, mean sleep 5.20 ms, 0 late by 5 ms or more, worst overshoot 1.03 ms since start; outside the sleep 5.33 ms, worst 0.19 ms since start
IDLE idle_network_loop_period_is_bounded: 50 passes, 20.01 ms each; 50 polls, 20.01 ms each; monitor 438 sleeps, mean period 2.28 ms, worst overshoot 0.98 ms; limit 20.00 ms; wakes 190 sent, 0 send failures; wake 191 sleeps, mean sleep 5.22 ms, 0 late by 5 ms or more, worst overshoot 0.72 ms since start; outside the sleep 4.91 ms, worst 0.20 ms since start
IDLE idle_network_loop_period_is_bounded: 50 passes, 20.00 ms each; 50 polls, 20.00 ms each; monitor 431 sleeps, mean period 2.32 ms, worst overshoot 0.98 ms; limit 20.00 ms; wakes 190 sent, 0 send failures; wake 190 sleeps, mean sleep 5.24 ms, 0 late by 5 ms or more, worst overshoot 0.90 ms since start; outside the sleep 4.73 ms, worst 0.19 ms since start
```

Failure message of E1 run 1 (no monitor stall, so it ends in "no STALL", not "; "):

```
idle period 25.01 ms above the limit; IDLE idle_network_loop_period_is_bounded: 40 passes, 25.01 ms each; 40 polls, 25.01 ms each; monitor 435 sleeps, mean period 2.30 ms, worst overshoot 1.05 ms; limit 20.00 ms; wakes 40 sent, 0 send failures; wake 40 sleeps, mean sleep 25.29 ms, 0 late by 5 ms or more, worst overshoot 0.70 ms since start; outside the sleep 1.37 ms, worst 0.27 ms since start; no STALL
```

## Batch 1 (idle, 30 filtered runs): 30 of 30 pass

pass period min 5.24, median 5.29, max 5.35 ms; mean sleep min 5.21, median 5.26, max 5.31 ms; monitor mean period min 2.26, median 2.30, max 2.34 ms. Wakes sent = passes in every run, 0 send failures, 0 late sleeps.

### Batch 1 (30 runs)

| run | period ms | passes | wakes sent | fail | sent-passes | mean sleep ms | late | worst over ms | outside ms (worst) | monitor mean ms | monitor worst ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 5.29 | 189 | 189 | 0 | 0 | 5.26 | 0 | 0.75 | 5.89 (0.20) | 2.30 | 1.03 |
| 2 | 5.29 | 189 | 189 | 0 | 0 | 5.28 | 0 | 0.97 | 6.22 (0.19) | 2.34 | 1.04 |
| 3 | 5.26 | 190 | 190 | 0 | 0 | 5.24 | 0 | 1.04 | 6.08 (0.20) | 2.30 | 1.03 |
| 4 | 5.29 | 189 | 189 | 0 | 0 | 5.25 | 0 | 1.02 | 5.96 (0.21) | 2.30 | 1.04 |
| 5 | 5.35 | 187 | 187 | 0 | 0 | 5.30 | 0 | 0.79 | 5.65 (0.17) | 2.31 | 1.04 |
| 6 | 5.29 | 189 | 189 | 0 | 0 | 5.27 | 0 | 1.00 | 5.99 (0.20) | 2.29 | 0.98 |
| 7 | 5.24 | 191 | 191 | 0 | 0 | 5.22 | 0 | 0.79 | 5.82 (0.20) | 2.28 | 1.02 |
| 8 | 5.29 | 189 | 189 | 0 | 0 | 5.24 | 0 | 0.74 | 5.30 (0.28) | 2.29 | 1.07 |
| 9 | 5.29 | 189 | 189 | 0 | 0 | 5.28 | 0 | 0.99 | 6.23 (0.24) | 2.31 | 1.05 |
| 10 | 5.32 | 188 | 188 | 0 | 0 | 5.29 | 0 | 0.61 | 6.05 (0.18) | 2.32 | 0.99 |
| 11 | 5.29 | 189 | 189 | 0 | 0 | 5.28 | 0 | 0.81 | 5.58 (0.21) | 2.29 | 1.03 |
| 12 | 5.32 | 188 | 188 | 0 | 0 | 5.29 | 0 | 0.74 | 7.25 (0.20) | 2.31 | 1.03 |
| 13 | 5.29 | 189 | 189 | 0 | 0 | 5.27 | 0 | 0.95 | 5.86 (0.26) | 2.28 | 0.97 |
| 14 | 5.26 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.60 | 6.00 (0.28) | 2.31 | 0.97 |
| 15 | 5.27 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.68 | 5.96 (0.20) | 2.29 | 0.98 |
| 16 | 5.29 | 189 | 189 | 0 | 0 | 5.26 | 0 | 0.69 | 6.39 (0.17) | 2.27 | 0.97 |
| 17 | 5.24 | 191 | 191 | 0 | 0 | 5.22 | 0 | 0.66 | 5.41 (0.21) | 2.27 | 1.04 |
| 18 | 5.35 | 187 | 187 | 0 | 0 | 5.30 | 0 | 0.78 | 6.42 (0.30) | 2.31 | 0.90 |
| 19 | 5.32 | 188 | 188 | 0 | 0 | 5.27 | 0 | 0.69 | 6.53 (0.20) | 2.32 | 1.10 |
| 20 | 5.24 | 191 | 191 | 0 | 0 | 5.22 | 0 | 0.85 | 5.91 (0.21) | 2.27 | 0.94 |
| 21 | 5.32 | 188 | 188 | 0 | 0 | 5.31 | 0 | 1.01 | 5.89 (0.19) | 2.31 | 0.95 |
| 22 | 5.29 | 189 | 189 | 0 | 0 | 5.27 | 0 | 0.65 | 5.83 (0.18) | 2.30 | 0.84 |
| 23 | 5.24 | 191 | 191 | 0 | 0 | 5.22 | 0 | 0.71 | 5.55 (0.21) | 2.28 | 0.92 |
| 24 | 5.24 | 191 | 191 | 0 | 0 | 5.22 | 0 | 0.79 | 5.80 (0.18) | 2.27 | 0.99 |
| 25 | 5.29 | 189 | 189 | 0 | 0 | 5.24 | 0 | 0.78 | 5.66 (0.20) | 2.28 | 0.98 |
| 26 | 5.26 | 190 | 190 | 0 | 0 | 5.25 | 0 | 0.67 | 5.60 (0.17) | 2.28 | 0.73 |
| 27 | 5.24 | 191 | 191 | 0 | 0 | 5.21 | 0 | 0.63 | 6.01 (0.18) | 2.26 | 0.99 |
| 28 | 5.35 | 187 | 187 | 0 | 0 | 5.31 | 0 | 0.96 | 5.74 (0.19) | 2.33 | 0.92 |
| 29 | 5.32 | 188 | 188 | 0 | 0 | 5.27 | 0 | 0.69 | 7.53 (0.21) | 2.31 | 1.02 |
| 30 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.64 | 5.60 (0.22) | 2.30 | 1.38 |

## Batch 2 (32 busy loops, 150 filtered runs): 150 of 150 pass

### Batch 2 (150 runs)

| run | period ms | passes | wakes sent | fail | sent-passes | mean sleep ms | late | worst over ms | outside ms (worst) | monitor mean ms | monitor worst ms |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 9.72 | 103 | 103 | 0 | 0 | 9.64 | 35 | 12.78 | 3.40 (0.23) | 6.59 | 13.75 |
| 2 | 10.65 | 94 | 94 | 0 | 0 | 10.48 | 34 | 18.46 | 4.41 (1.27) | 6.64 | 15.08 |
| 3 | 8.52 | 118 | 118 | 0 | 0 | 8.53 | 21 | 12.56 | 3.67 (0.30) | 7.56 | 14.57 |
| 4 | 6.15 | 163 | 163 | 0 | 0 | 6.10 | 10 | 13.00 | 5.97 (0.25) | 8.57 | 15.00 |
| 5 | 13.00 | 77 | 77 | 0 | 0 | 12.97 | 55 | 14.74 | 4.09 (1.31) | 6.86 | 13.09 |
| 6 | 8.68 | 116 | 116 | 0 | 0 | 8.63 | 23 | 11.27 | 3.94 (0.54) | 6.52 | 14.24 |
| 7 | 10.43 | 96 | 96 | 0 | 0 | 10.38 | 43 | 14.40 | 3.05 (0.20) | 6.27 | 14.72 |
| 8 | 9.75 | 103 | 103 | 0 | 0 | 9.63 | 38 | 12.99 | 3.16 (0.23) | 6.10 | 13.06 |
| 9 | 10.02 | 100 | 100 | 0 | 0 | 9.86 | 47 | 12.73 | 3.44 (0.23) | 6.30 | 14.03 |
| 10 | 10.65 | 94 | 94 | 0 | 0 | 10.62 | 43 | 12.76 | 3.08 (0.24) | 8.36 | 14.69 |
| 11 | 9.91 | 101 | 101 | 0 | 0 | 9.92 | 38 | 13.87 | 3.48 (0.23) | 6.04 | 12.05 |
| 12 | 8.45 | 119 | 119 | 0 | 0 | 8.42 | 29 | 12.67 | 4.03 (0.28) | 6.30 | 14.58 |
| 13 | 9.13 | 110 | 110 | 0 | 0 | 9.11 | 29 | 11.74 | 3.72 (0.23) | 9.58 | 15.00 |
| 14 | 7.95 | 126 | 126 | 0 | 0 | 7.97 | 27 | 10.99 | 3.62 (0.25) | 5.91 | 10.78 |
| 15 | 11.32 | 89 | 89 | 0 | 0 | 11.32 | 47 | 15.32 | 4.40 (1.48) | 6.93 | 13.78 |
| 16 | 8.17 | 123 | 123 | 0 | 0 | 8.13 | 18 | 7.33 | 3.79 (0.27) | 6.18 | 15.72 |
| 17 | 8.42 | 119 | 119 | 0 | 0 | 8.36 | 30 | 11.85 | 3.98 (0.18) | 7.31 | 14.45 |
| 18 | 8.71 | 115 | 115 | 0 | 0 | 8.64 | 38 | 11.01 | 4.32 (0.44) | 8.17 | 15.19 |
| 19 | 9.63 | 104 | 104 | 0 | 0 | 9.63 | 33 | 13.11 | 3.68 (0.24) | 7.04 | 14.10 |
| 20 | 10.01 | 100 | 100 | 0 | 0 | 9.99 | 41 | 13.20 | 3.14 (0.28) | 6.68 | 13.23 |
| 21 | 11.00 | 91 | 91 | 0 | 0 | 10.83 | 39 | 13.29 | 10.23 (6.73) | 5.63 | 13.46 |
| 22 | 10.77 | 93 | 93 | 0 | 0 | 10.75 | 44 | 13.28 | 2.67 (0.69) | 5.91 | 12.26 |
| 23 | 8.21 | 122 | 122 | 0 | 0 | 8.14 | 14 | 12.52 | 4.06 (0.19) | 7.37 | 14.04 |
| 24 | 8.08 | 124 | 124 | 0 | 0 | 8.03 | 12 | 7.48 | 4.18 (0.46) | 6.35 | 14.76 |
| 25 | 10.13 | 99 | 99 | 0 | 0 | 10.12 | 40 | 14.03 | 3.35 (0.24) | 6.28 | 13.77 |
| 26 | 9.11 | 110 | 110 | 0 | 0 | 9.07 | 36 | 12.61 | 3.62 (0.24) | 6.34 | 9.83 |
| 27 | 9.94 | 101 | 101 | 0 | 0 | 9.87 | 32 | 12.84 | 3.21 (0.22) | 6.68 | 10.15 |
| 28 | 8.79 | 114 | 114 | 0 | 0 | 8.70 | 34 | 11.85 | 3.74 (0.23) | 6.44 | 14.05 |
| 29 | 9.66 | 104 | 104 | 0 | 0 | 9.58 | 37 | 12.73 | 3.55 (0.22) | 5.81 | 10.29 |
| 30 | 8.85 | 113 | 113 | 0 | 0 | 8.95 | 24 | 13.01 | 3.35 (0.23) | 6.75 | 11.70 |
| 31 | 8.97 | 112 | 112 | 0 | 0 | 8.95 | 31 | 14.64 | 3.69 (0.21) | 5.24 | 7.84 |
| 32 | 5.58 | 181 | 181 | 0 | 0 | 5.54 | 0 | 5.88 | 6.81 (0.27) | 6.03 | 12.12 |
| 33 | 9.02 | 111 | 111 | 0 | 0 | 9.05 | 24 | 12.57 | 3.70 (0.22) | 7.67 | 14.23 |
| 34 | 9.27 | 108 | 108 | 0 | 0 | 9.23 | 33 | 12.70 | 3.83 (0.41) | 6.71 | 15.56 |
| 35 | 9.02 | 111 | 111 | 0 | 0 | 8.95 | 29 | 11.66 | 4.55 (0.74) | 7.09 | 11.74 |
| 36 | 9.02 | 111 | 111 | 0 | 0 | 9.04 | 29 | 11.92 | 3.48 (0.25) | 6.69 | 13.25 |
| 37 | 11.27 | 89 | 89 | 0 | 0 | 11.30 | 50 | 12.45 | 3.89 (0.85) | 5.04 | 8.71 |
| 38 | 8.87 | 113 | 113 | 0 | 0 | 8.82 | 21 | 13.65 | 3.77 (0.25) | 5.42 | 11.68 |
| 39 | 10.54 | 95 | 95 | 0 | 0 | 10.41 | 46 | 15.17 | 11.61 (7.90) | 7.65 | 14.03 |
| 40 | 9.02 | 111 | 111 | 0 | 0 | 9.07 | 32 | 12.99 | 3.46 (0.23) | 6.83 | 11.18 |
| 41 | 9.29 | 108 | 108 | 0 | 0 | 9.26 | 38 | 15.02 | 3.97 (0.21) | 6.05 | 12.23 |
| 42 | 7.57 | 133 | 133 | 0 | 0 | 7.55 | 21 | 11.98 | 5.26 (0.52) | 6.08 | 13.27 |
| 43 | 9.27 | 108 | 108 | 0 | 0 | 9.28 | 40 | 12.50 | 3.81 (0.21) | 5.53 | 9.87 |
| 44 | 8.69 | 116 | 116 | 0 | 0 | 8.70 | 35 | 12.54 | 3.58 (0.26) | 6.27 | 14.44 |
| 45 | 8.57 | 117 | 117 | 0 | 0 | 8.53 | 21 | 12.45 | 3.74 (0.25) | 6.43 | 11.06 |
| 46 | 13.54 | 74 | 74 | 0 | 0 | 13.32 | 61 | 12.78 | 2.25 (6.22) | 5.58 | 10.53 |
| 47 | 8.48 | 118 | 118 | 0 | 0 | 8.44 | 34 | 12.85 | 4.47 (0.22) | 6.09 | 10.56 |
| 48 | 8.88 | 113 | 113 | 0 | 0 | 8.82 | 37 | 12.86 | 3.55 (0.26) | 6.13 | 12.01 |
| 49 | 9.63 | 104 | 104 | 0 | 0 | 9.56 | 34 | 12.91 | 4.58 (0.81) | 6.80 | 14.55 |
| 50 | 12.35 | 82 | 82 | 0 | 0 | 12.27 | 53 | 12.78 | 2.64 (0.26) | 6.89 | 15.42 |
| 51 | 11.00 | 91 | 91 | 0 | 0 | 11.03 | 48 | 12.84 | 3.18 (0.22) | 6.22 | 11.30 |
| 52 | 10.45 | 96 | 96 | 0 | 0 | 10.42 | 38 | 12.47 | 2.99 (0.26) | 5.72 | 11.82 |
| 53 | 12.93 | 78 | 78 | 0 | 0 | 12.94 | 48 | 12.78 | 2.76 (0.24) | 10.02 | 15.63 |
| 54 | 8.88 | 113 | 113 | 0 | 0 | 8.90 | 31 | 12.01 | 4.02 (0.55) | 5.50 | 10.20 |
| 55 | 8.97 | 112 | 112 | 0 | 0 | 8.83 | 31 | 14.55 | 3.61 (0.20) | 7.05 | 12.43 |
| 56 | 8.56 | 117 | 117 | 0 | 0 | 8.50 | 32 | 12.44 | 3.99 (0.26) | 5.74 | 16.12 |
| 57 | 9.56 | 106 | 106 | 0 | 0 | 9.52 | 36 | 17.46 | 3.73 (0.22) | 7.29 | 14.20 |
| 58 | 10.01 | 100 | 100 | 0 | 0 | 9.94 | 38 | 15.49 | 3.71 (0.26) | 6.46 | 13.97 |
| 59 | 10.08 | 100 | 100 | 0 | 0 | 10.06 | 41 | 12.64 | 3.37 (0.22) | 5.99 | 12.29 |
| 60 | 9.72 | 104 | 104 | 0 | 0 | 9.57 | 34 | 12.99 | 3.93 (0.26) | 7.34 | 14.84 |
| 61 | 10.21 | 99 | 99 | 0 | 0 | 10.18 | 42 | 13.73 | 3.43 (0.27) | 6.48 | 13.53 |
| 62 | 17.42 | 58 | 58 | 0 | 0 | 17.36 | 57 | 24.49 | 2.29 (0.35) | 6.97 | 13.76 |
| 63 | 15.41 | 65 | 65 | 0 | 0 | 15.41 | 61 | 19.10 | 2.40 (0.20) | 6.12 | 10.44 |
| 64 | 15.51 | 65 | 65 | 0 | 0 | 15.22 | 59 | 25.39 | 4.05 (1.37) | 7.99 | 14.93 |
| 65 | 12.58 | 80 | 80 | 0 | 0 | 12.43 | 53 | 16.24 | 3.19 (0.26) | 6.10 | 15.06 |
| 66 | 10.02 | 100 | 100 | 0 | 0 | 9.94 | 42 | 12.61 | 3.54 (0.23) | 4.87 | 7.36 |
| 67 | 8.78 | 114 | 114 | 0 | 0 | 8.70 | 19 | 15.00 | 3.97 (0.44) | 5.76 | 13.38 |
| 68 | 11.03 | 91 | 91 | 0 | 0 | 11.08 | 44 | 14.51 | 3.10 (0.25) | 6.03 | 13.11 |
| 69 | 11.07 | 91 | 91 | 0 | 0 | 11.09 | 50 | 13.07 | 2.80 (0.19) | 6.01 | 14.34 |
| 70 | 9.62 | 104 | 104 | 0 | 0 | 9.47 | 31 | 12.75 | 3.20 (0.25) | 6.95 | 14.17 |
| 71 | 10.67 | 94 | 94 | 0 | 0 | 10.67 | 38 | 15.99 | 3.53 (0.28) | 7.98 | 16.91 |
| 72 | 10.93 | 92 | 92 | 0 | 0 | 10.82 | 46 | 13.61 | 3.49 (0.70) | 5.44 | 9.63 |
| 73 | 8.59 | 118 | 118 | 0 | 0 | 8.53 | 25 | 13.59 | 3.65 (0.24) | 6.50 | 13.79 |
| 74 | 15.02 | 67 | 67 | 0 | 0 | 14.94 | 61 | 14.75 | 2.35 (0.22) | 5.96 | 11.31 |
| 75 | 8.48 | 119 | 119 | 0 | 0 | 8.46 | 25 | 12.02 | 3.91 (0.22) | 6.45 | 16.79 |
| 76 | 8.94 | 112 | 112 | 0 | 0 | 8.89 | 32 | 12.95 | 3.82 (0.24) | 7.01 | 14.06 |
| 77 | 9.67 | 104 | 104 | 0 | 0 | 9.62 | 29 | 12.98 | 3.38 (0.21) | 8.25 | 14.03 |
| 78 | 9.21 | 109 | 109 | 0 | 0 | 9.13 | 28 | 12.63 | 3.45 (0.24) | 6.66 | 13.63 |
| 79 | 12.70 | 79 | 79 | 0 | 0 | 12.65 | 50 | 13.65 | 4.12 (1.28) | 5.43 | 8.22 |
| 80 | 10.89 | 93 | 93 | 0 | 0 | 10.91 | 42 | 12.73 | 3.09 (0.25) | 6.73 | 14.28 |
| 81 | 7.20 | 139 | 139 | 0 | 0 | 7.13 | 20 | 10.98 | 4.66 (0.28) | 5.54 | 7.80 |
| 82 | 14.06 | 72 | 72 | 0 | 0 | 14.02 | 57 | 12.99 | 2.25 (0.26) | 5.96 | 12.16 |
| 83 | 10.71 | 94 | 94 | 0 | 0 | 10.64 | 44 | 13.98 | 3.87 (0.25) | 6.18 | 11.71 |
| 84 | 9.91 | 101 | 101 | 0 | 0 | 9.91 | 38 | 13.91 | 6.21 (2.52) | 6.65 | 13.50 |
| 85 | 8.50 | 118 | 118 | 0 | 0 | 8.46 | 21 | 10.94 | 3.93 (0.24) | 5.84 | 10.52 |
| 86 | 9.61 | 105 | 105 | 0 | 0 | 9.54 | 37 | 13.15 | 3.44 (0.24) | 6.53 | 12.83 |
| 87 | 8.23 | 122 | 122 | 0 | 0 | 8.21 | 11 | 7.64 | 3.90 (0.27) | 6.88 | 14.14 |
| 88 | 11.51 | 87 | 87 | 0 | 0 | 11.44 | 43 | 14.74 | 2.67 (0.25) | 6.90 | 14.64 |
| 89 | 10.46 | 96 | 96 | 0 | 0 | 10.45 | 37 | 13.01 | 3.42 (0.24) | 6.32 | 11.88 |
| 90 | 8.47 | 119 | 119 | 0 | 0 | 8.44 | 25 | 11.02 | 3.74 (0.25) | 7.31 | 13.95 |
| 91 | 8.51 | 118 | 118 | 0 | 0 | 8.45 | 29 | 10.90 | 4.01 (0.27) | 6.51 | 14.52 |
| 92 | 11.54 | 87 | 87 | 0 | 0 | 11.48 | 43 | 15.79 | 2.88 (0.24) | 5.85 | 8.89 |
| 93 | 8.52 | 118 | 118 | 0 | 0 | 8.53 | 32 | 9.23 | 4.72 (0.30) | 6.16 | 14.39 |
| 94 | 10.46 | 96 | 96 | 0 | 0 | 10.47 | 40 | 13.31 | 3.04 (0.28) | 5.53 | 9.68 |
| 95 | 8.70 | 115 | 115 | 0 | 0 | 8.67 | 21 | 12.85 | 4.82 (1.09) | 6.36 | 14.03 |
| 96 | 11.04 | 91 | 91 | 0 | 0 | 11.02 | 42 | 14.87 | 3.28 (0.32) | 6.03 | 11.24 |
| 97 | 9.47 | 106 | 106 | 0 | 0 | 9.42 | 35 | 12.21 | 3.60 (0.20) | 6.79 | 12.57 |
| 98 | 9.86 | 102 | 102 | 0 | 0 | 9.80 | 35 | 12.76 | 3.14 (0.26) | 6.58 | 11.57 |
| 99 | 8.87 | 113 | 113 | 0 | 0 | 8.84 | 33 | 16.86 | 3.88 (0.24) | 6.43 | 11.28 |
| 100 | 8.70 | 116 | 116 | 0 | 0 | 8.58 | 21 | 12.19 | 5.75 (1.94) | 6.65 | 11.74 |
| 101 | 7.10 | 141 | 141 | 0 | 0 | 7.03 | 17 | 13.42 | 12.00 (6.53) | 6.14 | 14.79 |
| 102 | 10.68 | 94 | 94 | 0 | 0 | 10.66 | 40 | 25.53 | 3.57 (0.27) | 6.98 | 14.08 |
| 103 | 10.74 | 94 | 94 | 0 | 0 | 10.65 | 41 | 14.15 | 3.00 (0.26) | 6.27 | 11.83 |
| 104 | 8.59 | 117 | 117 | 0 | 0 | 8.51 | 17 | 12.13 | 3.51 (0.25) | 6.06 | 10.27 |
| 105 | 10.55 | 96 | 96 | 0 | 0 | 10.51 | 42 | 17.13 | 3.55 (0.24) | 6.69 | 15.61 |
| 106 | 8.23 | 122 | 122 | 0 | 0 | 8.22 | 18 | 11.13 | 3.80 (0.25) | 7.60 | 15.03 |
| 107 | 8.63 | 116 | 116 | 0 | 0 | 8.58 | 18 | 12.98 | 3.68 (0.24) | 5.70 | 11.48 |
| 108 | 5.48 | 183 | 183 | 0 | 0 | 5.44 | 0 | 9.15 | 6.82 (0.26) | 6.79 | 15.62 |
| 109 | 5.48 | 185 | 185 | 0 | 0 | 5.44 | 0 | 2.43 | 7.13 (0.43) | 5.31 | 10.04 |
| 110 | 12.24 | 82 | 82 | 0 | 0 | 12.20 | 46 | 12.68 | 2.84 (0.21) | 6.74 | 10.53 |
| 111 | 11.93 | 84 | 84 | 0 | 0 | 11.95 | 51 | 15.63 | 3.19 (0.26) | 7.43 | 15.74 |
| 112 | 13.90 | 72 | 72 | 0 | 0 | 13.78 | 53 | 15.17 | 3.12 (0.71) | 6.64 | 15.09 |
| 113 | 11.38 | 88 | 88 | 0 | 0 | 11.20 | 42 | 12.84 | 2.69 (0.26) | 5.66 | 9.21 |
| 114 | 8.78 | 114 | 114 | 0 | 0 | 8.64 | 34 | 11.40 | 4.04 (0.21) | 8.28 | 15.13 |
| 115 | 13.18 | 76 | 76 | 0 | 0 | 13.22 | 54 | 12.76 | 2.82 (0.53) | 6.99 | 11.96 |
| 116 | 11.93 | 84 | 84 | 0 | 0 | 11.91 | 52 | 13.84 | 3.98 (1.03) | 7.78 | 14.03 |
| 117 | 9.04 | 111 | 111 | 0 | 0 | 8.97 | 27 | 12.57 | 3.86 (0.23) | 7.08 | 14.03 |
| 118 | 9.63 | 104 | 104 | 0 | 0 | 9.53 | 39 | 12.38 | 3.57 (0.19) | 5.71 | 11.35 |
| 119 | 8.65 | 117 | 117 | 0 | 0 | 8.63 | 23 | 12.82 | 3.76 (0.24) | 6.87 | 14.64 |
| 120 | 8.42 | 119 | 119 | 0 | 0 | 8.38 | 17 | 9.53 | 4.00 (0.26) | 6.60 | 14.49 |
| 121 | 9.34 | 108 | 108 | 0 | 0 | 9.34 | 24 | 12.45 | 3.49 (0.26) | 5.64 | 13.08 |
| 122 | 11.03 | 91 | 91 | 0 | 0 | 10.94 | 46 | 12.73 | 3.00 (0.21) | 6.13 | 14.30 |
| 123 | 9.74 | 103 | 103 | 0 | 0 | 9.65 | 32 | 13.18 | 3.24 (0.27) | 5.79 | 11.03 |
| 124 | 15.93 | 63 | 63 | 0 | 0 | 15.88 | 60 | 14.95 | 2.19 (0.29) | 6.69 | 10.26 |
| 125 | 11.64 | 86 | 86 | 0 | 0 | 11.72 | 52 | 12.90 | 2.72 (0.23) | 6.88 | 13.39 |
| 126 | 11.29 | 89 | 89 | 0 | 0 | 11.17 | 46 | 19.48 | 4.41 (0.56) | 6.50 | 15.26 |
| 127 | 11.68 | 86 | 86 | 0 | 0 | 11.75 | 46 | 13.53 | 2.62 (0.25) | 7.02 | 16.01 |
| 128 | 8.93 | 112 | 112 | 0 | 0 | 8.96 | 23 | 12.79 | 3.71 (0.35) | 5.61 | 9.76 |
| 129 | 9.11 | 111 | 111 | 0 | 0 | 9.08 | 31 | 12.03 | 3.63 (0.24) | 6.39 | 15.63 |
| 130 | 8.91 | 113 | 113 | 0 | 0 | 8.86 | 27 | 11.61 | 3.87 (0.23) | 6.03 | 10.54 |
| 131 | 9.41 | 107 | 107 | 0 | 0 | 9.50 | 26 | 12.28 | 3.19 (0.25) | 6.38 | 11.22 |
| 132 | 9.82 | 102 | 102 | 0 | 0 | 9.81 | 33 | 12.88 | 3.27 (0.23) | 5.48 | 9.11 |
| 133 | 5.62 | 178 | 178 | 0 | 0 | 5.59 | 1 | 8.58 | 6.66 (0.29) | 6.57 | 14.25 |
| 134 | 9.14 | 110 | 110 | 0 | 0 | 9.11 | 30 | 12.31 | 3.73 (0.21) | 7.18 | 12.98 |
| 135 | 9.27 | 108 | 108 | 0 | 0 | 9.33 | 32 | 17.02 | 3.61 (0.20) | 6.12 | 14.33 |
| 136 | 11.03 | 91 | 91 | 0 | 0 | 11.02 | 48 | 13.39 | 3.31 (0.42) | 7.05 | 16.92 |
| 137 | 9.66 | 104 | 104 | 0 | 0 | 9.60 | 40 | 12.43 | 5.54 (2.18) | 6.45 | 11.81 |
| 138 | 13.25 | 76 | 76 | 0 | 0 | 13.24 | 55 | 15.96 | 2.99 (0.51) | 6.19 | 8.02 |
| 139 | 8.70 | 115 | 115 | 0 | 0 | 8.60 | 24 | 11.70 | 3.83 (0.22) | 7.34 | 14.94 |
| 140 | 9.36 | 107 | 107 | 0 | 0 | 9.26 | 32 | 12.75 | 3.52 (0.19) | 5.41 | 11.40 |
| 141 | 9.13 | 110 | 110 | 0 | 0 | 9.05 | 36 | 12.59 | 3.46 (0.25) | 7.03 | 14.06 |
| 142 | 8.81 | 114 | 114 | 0 | 0 | 8.82 | 25 | 12.38 | 3.88 (0.23) | 8.26 | 14.49 |
| 143 | 8.08 | 124 | 124 | 0 | 0 | 8.10 | 20 | 7.16 | 3.82 (8.45) | 7.27 | 14.29 |
| 144 | 9.27 | 108 | 108 | 0 | 0 | 9.22 | 33 | 12.82 | 3.91 (0.25) | 5.20 | 10.52 |
| 145 | 10.02 | 100 | 100 | 0 | 0 | 9.94 | 40 | 13.09 | 2.99 (0.26) | 5.95 | 13.34 |
| 146 | 8.72 | 115 | 115 | 0 | 0 | 8.79 | 25 | 13.70 | 4.25 (0.22) | 5.93 | 10.30 |
| 147 | 9.92 | 101 | 101 | 0 | 0 | 9.74 | 35 | 13.23 | 3.16 (0.25) | 7.45 | 14.33 |
| 148 | 12.88 | 78 | 78 | 0 | 0 | 12.85 | 51 | 15.48 | 3.19 (0.23) | 6.25 | 14.04 |
| 149 | 9.75 | 103 | 103 | 0 | 0 | 9.70 | 41 | 15.69 | 4.08 (0.26) | 6.40 | 15.62 |
| 150 | 9.36 | 107 | 107 | 0 | 0 | 9.29 | 33 | 12.77 | 3.69 (0.25) | 5.95 | 10.55 |

## Batch 3 (32 busy loops, 30 whole-binary runs): 29 of 30 pass

The device-loss columns are "none" in batch 3: `print_reopen` writes the `REOPEN` line only near its limit or with `LANMIXER_TEST_SHUTDOWN_RECORDS` set, which the story's command does not set. Batch 3b below repeats batch 3 with that variable set (it only prints; no check changes) to get the load check of the 2026-12-08 note.

### Batch 3 (30 runs)

| run | period ms | passes | wakes sent | fail | sent-passes | mean sleep ms | late | worst over ms | outside ms (worst) | monitor mean ms | monitor worst ms | service passes / mean host tick (device_loss; session_survives) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 5.29 | 191 | 191 | 0 | 0 | 5.26 | 0 | 0.40 | 6.87 (0.14) | 2.12 | 0.21 | none; none |
| 2 | 5.25 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.52 | 6.06 (0.13) | 2.11 | 0.25 | none; none |
| 3 | 5.29 | 189 | 189 | 0 | 0 | 5.26 | 0 | 0.44 | 6.24 (0.13) | 2.12 | 0.26 | none; none |
| 4 | 5.27 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.43 | 5.85 (0.17) | 2.11 | 0.33 | none; none |
| 5 | 5.29 | 190 | 190 | 0 | 0 | 5.25 | 0 | 0.44 | 6.65 (0.13) | 2.11 | 0.48 | none; none |
| 6 | 5.28 | 190 | 190 | 0 | 0 | 5.22 | 0 | 0.43 | 7.22 (0.13) | 4.46 | 15.74 | none; none |
| 7 | 13.22 | 76 | 76 | 0 | 0 | 13.29 | 48 | 14.92 | 2.33 (0.20) | 2.11 | 0.35 | none; none |
| 8 | 5.29 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.37 | 7.36 (0.14) | 2.11 | 0.24 | none; none |
| 9 | 5.28 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.38 | 6.68 (0.12) | 2.11 | 0.35 | none; none |
| 10 | 5.28 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.55 | 6.28 (0.14) | 2.11 | 0.22 | none; none |
| 11 | 5.29 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.42 | 6.57 (0.12) | 2.11 | 0.40 | none; none |
| 12 | 5.25 | 193 | 193 | 0 | 0 | 5.24 | 0 | 0.55 | 6.47 (0.13) | 2.11 | 0.25 | none; none |
| 13 | 5.28 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.43 | 6.48 (0.12) | 2.11 | 0.25 | none; none |
| 14 | 8.30 | 121 | 121 | 0 | 0 | 8.21 | 26 | 12.15 | 3.59 (0.13) | 10.18 | 16.34 | none; none |
| 15 | 5.29 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.39 | 6.42 (0.12) | 2.11 | 0.22 | none; none |
| 16 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.36 | 6.39 (0.12) | 2.11 | 0.40 | none; none |
| 17 | 5.26 | 191 | 191 | 0 | 0 | 5.23 | 0 | 0.35 | 5.56 (0.14) | 2.10 | 0.22 | none; none |
| 18 | 5.26 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.44 | 5.23 (0.11) | 2.11 | 0.54 | none; none |
| 19 | 5.28 | 191 | 191 | 0 | 0 | 5.23 | 0 | 0.37 | 6.41 (0.13) | 2.11 | 0.47 | none; none |
| 20 | 5.27 | 192 | 192 | 0 | 0 | 5.26 | 0 | 0.39 | 6.34 (0.13) | 2.11 | 0.26 | none; none |
| 21 | 5.27 | 191 | 191 | 0 | 0 | 5.25 | 0 | 0.47 | 5.47 (0.19) | 2.11 | 0.33 | none; none |
| 22 | 5.28 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.40 | 5.61 (0.13) | 2.11 | 0.47 | none; none |
| 23 | 5.29 | 189 | 189 | 0 | 0 | 5.24 | 0 | 0.53 | 5.77 (0.15) | 2.11 | 0.26 | none; none |
| 24 | 5.28 | 190 | 190 | 0 | 0 | 5.25 | 0 | 0.41 | 5.41 (0.11) | 2.11 | 0.24 | none; none |
| 25 | 5.30 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.43 | 7.44 (0.11) | 2.11 | 0.63 | none; none |
| 26 | 5.28 | 190 | 190 | 0 | 0 | 5.25 | 0 | 0.41 | 5.63 (0.16) | 2.12 | 0.55 | none; none |
| 27 | 5.27 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.39 | 5.11 (0.11) | 2.11 | 0.52 | none; none |
| 28 | 5.25 | 192 | 192 | 0 | 0 | 5.23 | 0 | 0.47 | 6.15 (0.12) | 2.10 | 0.21 | none; none |
| 29 | 5.30 | 189 | 189 | 0 | 0 | 5.25 | 0 | 1.79 | 6.24 (0.13) | 2.11 | 0.51 | none; none |
| 30 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.34 | 7.54 (0.13) | 2.11 | 0.52 | none; none |

## Batch 3b (32 busy loops, 30 whole-binary runs, `LANMIXER_TEST_SHUTDOWN_RECORDS=1`): 29 of 30 pass

### Batch 3b (30 runs)

| run | period ms | passes | wakes sent | fail | sent-passes | mean sleep ms | late | worst over ms | outside ms (worst) | monitor mean ms | monitor worst ms | service passes / mean host tick (device_loss; session_survives) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 5.26 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.40 | 6.67 (0.11) | 2.11 | 0.54 | 98 / 10.3 ms; 97 / 10.4 ms |
| 2 | 5.25 | 193 | 193 | 0 | 0 | 5.24 | 0 | 0.54 | 6.72 (0.13) | 2.11 | 0.51 | 98 / 10.3 ms; 98 / 10.4 ms |
| 3 | 13.83 | 73 | 73 | 0 | 0 | 13.78 | 53 | 14.98 | 1.77 (0.14) | 2.11 | 0.47 | 59 / 17.1 ms; 97 / 10.3 ms |
| 4 | 5.28 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.36 | 6.13 (0.11) | 2.11 | 0.22 | 98 / 10.3 ms; 97 / 10.5 ms |
| 5 | 5.28 | 192 | 192 | 0 | 0 | 5.23 | 0 | 0.36 | 5.93 (0.12) | 2.10 | 0.35 | 98 / 10.3 ms; 98 / 10.4 ms |
| 6 | 5.28 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.38 | 6.67 (0.12) | 2.11 | 0.25 | 99 / 10.2 ms; 97 / 10.5 ms |
| 7 | 5.30 | 190 | 191 | 0 | 1 | 5.24 | 0 | 0.38 | 6.67 (0.12) | 2.11 | 0.55 | 98 / 10.3 ms; 97 / 10.4 ms |
| 8 | 5.29 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.42 | 5.89 (0.12) | 2.10 | 0.27 | 56 / 18.0 ms; 97 / 10.4 ms |
| 9 | 5.26 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.51 | 5.93 (0.12) | 2.11 | 0.21 | 60 / 16.9 ms; 97 / 10.5 ms |
| 10 | 12.85 | 78 | 78 | 0 | 0 | 12.73 | 46 | 12.98 | 1.97 (0.14) | 2.11 | 0.51 | 59 / 17.3 ms; 98 / 10.4 ms |
| 11 | 5.25 | 193 | 193 | 0 | 0 | 5.22 | 0 | 0.35 | 6.28 (0.13) | 2.10 | 0.54 | 98 / 10.3 ms; 68 / 15.0 ms |
| 12 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.46 | 6.67 (0.11) | 2.10 | 0.21 | 98 / 10.3 ms; 98 / 10.4 ms |
| 13 | 5.27 | 192 | 192 | 0 | 0 | 5.23 | 0 | 0.53 | 7.08 (0.12) | 2.11 | 0.47 | 98 / 10.3 ms; 97 / 10.4 ms |
| 14 | 5.29 | 189 | 189 | 0 | 0 | 5.24 | 0 | 0.52 | 6.84 (0.15) | 2.11 | 0.54 | 56 / 18.0 ms; 98 / 10.5 ms |
| 15 | 16.69 | 60 | 60 | 0 | 0 | 16.67 | 57 | 16.39 | 1.87 (0.32) | 2.11 | 0.50 | 57 / 17.6 ms; 97 / 10.5 ms |
| 16 | 5.27 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.36 | 5.87 (0.13) | 2.11 | 0.53 | 98 / 10.4 ms; 98 / 10.3 ms |
| 17 | 5.27 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.36 | 6.57 (0.12) | 2.11 | 0.29 | 62 / 16.3 ms; 98 / 10.4 ms |
| 18 | 5.27 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.50 | 6.62 (0.12) | 2.11 | 0.55 | 98 / 10.3 ms; 97 / 10.5 ms |
| 19 | 5.27 | 191 | 191 | 0 | 0 | 5.24 | 0 | 0.36 | 6.16 (0.12) | 2.11 | 0.24 | 98 / 10.3 ms; 62 / 16.4 ms |
| 20 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.37 | 6.57 (0.11) | 2.11 | 0.23 | 98 / 10.2 ms; 97 / 10.4 ms |
| 21 | 5.25 | 191 | 191 | 0 | 0 | 5.23 | 0 | 0.46 | 6.57 (0.12) | 2.11 | 0.24 | 97 / 10.4 ms; 97 / 10.4 ms |
| 22 | 5.29 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.37 | 6.30 (0.14) | 2.11 | 0.30 | 98 / 10.3 ms; 99 / 10.3 ms |
| 23 | 5.29 | 189 | 189 | 0 | 0 | 5.24 | 0 | 0.45 | 7.27 (0.13) | 2.11 | 0.47 | 98 / 10.3 ms; 97 / 10.4 ms |
| 24 | 5.27 | 190 | 190 | 0 | 0 | 5.23 | 0 | 0.35 | 6.60 (0.12) | 2.10 | 0.22 | 98 / 10.2 ms; 98 / 10.3 ms |
| 25 | 5.26 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.38 | 6.11 (0.14) | 2.11 | 0.24 | 99 / 10.2 ms; 97 / 10.3 ms |
| 26 | 5.28 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.40 | 7.09 (0.18) | 2.11 | 0.75 | 98 / 10.3 ms; 97 / 10.4 ms |
| 27 | 5.25 | 193 | 193 | 0 | 0 | 5.23 | 0 | 0.44 | 6.21 (0.12) | 2.11 | 0.54 | 98 / 10.3 ms; 98 / 10.3 ms |
| 28 | 5.27 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.44 | 6.43 (0.13) | 2.11 | 0.23 | 98 / 10.3 ms; 97 / 10.5 ms |
| 29 | 5.28 | 190 | 190 | 0 | 0 | 5.24 | 0 | 0.37 | 7.56 (0.13) | 2.11 | 0.27 | 98 / 10.3 ms; 56 / 18.1 ms |
| 30 | 5.29 | 192 | 192 | 0 | 0 | 5.24 | 0 | 0.42 | 6.45 (0.13) | 2.12 | 4.98 | 98 / 10.3 ms; 97 / 10.3 ms |

Device-loss load check (batch 3b): `device_loss_runs_service_passes_and_reopens_after_1_s` had 97 to 99 service passes (mean host tick 10.2 to 10.4 ms) in 23 runs and 56 to 62 (16.3 to 18.0 ms) in 7 (runs 3, 8, 9, 10, 14, 15, 17); `a_session_survives_device_loss_and_reopen` 97 to 99 (10.3 to 10.5 ms) in 27 and 56 to 68 (15.0 to 18.1 ms) in 3 (runs 11, 19, 29). So under this load the host's 10 ms tick runs at about 16 to 18 ms in about 1 run in 5, as 123304 saw.

## Runs above 20 ms

None in batches 2, 3 or 3b (210 loaded runs; maximum 17.42 ms, batch 2 run 62).

## Classification (definitions of Requirements F; 5 ms and 2 ms as literals)

Slow runs (pass period above 10 ms): 58 in batches 2 and 3 (57 in batch 2, 1 in batch 3: run 7), and 3 more in batch 3b (runs 3, 10, 15). **Every one of the 61 is "wake thread late: sleep late"**: wakes sent minus passes is 0 in all of them (and at most 1 in all 210 loaded runs, 0 send failures), and the mean sleep is within 0.29 ms of the pass period in every one. The time outside the sleep is small: 1.77 to 11.61 ms in total per 1 s window, worst single 0.14 to 7.9 ms. In the slow runs 34 to 61 of 58 to 100 sleeps (median about half) were late by 5 ms or more, with a worst overshoot of 12.45 to 25.53 ms (median 13.8 ms): a 5 ms sleep that is late returns after about 15 to 18 ms, which fits the 15.6 ms default timer tick hypothesis, but this story does not test that. (The per-run lines of the 61 slow runs and the 143 runs above 8 ms all classify the same way; the list is in the tables above.)

Over all 180 loaded runs of batches 2 and 3: mean sleep âˆ’ 5 ms median 4.11 ms, maximum 12.36 ms; monitor mean period âˆ’ 2 ms median 4.27 ms, maximum 8.18 ms. With batch 3b (210 runs): 3.92 / 12.36 against 4.09 / 8.18. In the median the 5 ms sleep is delayed about as much as the 2 ms sleep of a thread of the same priority; at the top it is delayed more. In the slow runs it is delayed more: median 6.09 ms against the monitor's 4.29 ms (batches 2 and 3), and in batch 3b's three slow runs the monitor ran on time (mean period 2.11 ms, worst overshoot under 0.51 ms) while the wake thread's mean sleep was 12.7 to 16.7 ms: the d2a788 pattern, now measured.

**Reading: the wake thread is late, and it is late in its sleep: in all 61 slow loaded runs the wakes were sent as late as the passes came (sent minus passes 0) and the mean sleep equals the pass period; no slow run shows passes missing.**

## Other failures (batches 3 and 3b), not fixed here

* `an_injected_render_stall_inside_the_ring_does_not_overrun`, batch 3 run 24: "a gap of 440 ms (limit 149.712067ms) in [440], worst host stall 550.4Âµs, worst sender pause 15.9827ms; longest gap 440 ms at 860 ms (limit 149.7 ms); target 40.8..41.7 ms, burst 18.0 ms; underrun 2, rebuffers 1, restarts 0; ... (mapping error 353.7 ms); gap kind restart (1), n 1, T 41.7 ms, U 18.0 ms"; monitor no stall; sender pauses 10 to 16 ms throughout. Batch 3b run 13: the same test, "a gap of 160 ms (limit 149.179833ms) in [160], worst host stall 460.6Âµs, worst sender pause 15.7145ms; ... gap kind restart"; STALLS line: monitor worst 0.5 ms, WAV driver worst write 303.5 ms (the injected 300 ms). be2d1b listed four of these (90 to 340 ms) without a story; filed as **516fb9**.
* `SHUTDOWN SLOW` lines (passing, under the 1 s bound), batch 3: run 5 `oversized_datagrams_do_not_throttle_the_loop` 603.5 ms (control join 303.8, network stop 230.0, wake join 61.6 ms); run 21 `net_thread_priority_is_reported` 817.4 ms (control join 360.6, network stop 246.9, wake join 46.1, device stop 73.2 ms) and `binds_only_bind_ip_and_reports_addresses` 542.2 ms (control join 280.3, wake join 136.6 ms); run 26 `oversized_datagrams_do_not_throttle_the_loop` 532.6 ms. No `SHUTDOWN ALLOWANCE` line. Batch 3b: none.

## [opus-worker] 2026-12-13 04:59 UTC
Batch hygiene (batches E, 1, 2, 3, 3b on A; opus-worker).

* Slot: go 2026-12-13 03:55 UTC; E 03:56:08 to 03:56:26; batches 1 to 3 03:57:23Z to 04:30:29Z; batch 3b 04:31:21Z to 04:54:39Z; `cargo test --workspace` (idle) after it, done about 05:00 UTC. About 1 h 5 min in all, under the 2 h 30 min self-stop.
* Processes started: `cargo` (and the test binaries it runs) and 2 x 32 busy loops; one extra busy loop (id 38008, `$SECONDS -lt 20`) was started at 03:57 to check the start/stop path and stopped by id at once (not alive afterwards). No `lanmixer` executable was started; every server ran inside the test binary.
* Foreign-process check before each batch (`cargo`, `rustc`, `server_runtime*`, `skeleton*`, `clock_sim*`, `pipeline_sim*`): none found, no wait.
* Busy loops, batches 2 and 3: ids 45076 48668 7708 48108 13736 48252 44136 37904 25540 45924 46836 23948 40720 43996 43476 46556 33936 42732 46592 44204 47712 22984 42508 28176 47764 33980 42204 40076 45132 33068 45836 43608. Batch 3b: 48544 37128 43960 36916 37364 46144 45768 48392 46156 42116 34316 38864 38672 46060 42960 48964 42580 3764 41400 27896 23968 47940 25288 28248 41312 45088 42324 42748 43932 40880 15424 25580. Each set: 32 alive 12 s after start, all 32 stopped by `Stop-Process -Id` in the `finally` block, 0 alive afterwards (`Get-Process -Id`), and none of either set alive at the end. Nothing was stopped by name.
* CPU (`\Processor(_Total)\% Processor Time`, 3 x 2 s): before load 3 % (5.2 % before 3b); with load 100 % at start, after batch 2 and after batch 3 (and 3b); after stop 3.5 % (5.5 %).
* `%LOCALAPPDATA%\lanmixer`: listed before E (03:56:00Z), before batch 1, after batch 3, before and after batch 3b: "exists: no" every time; the listings are equal. Nothing was written, moved or deleted there.
* No change to network, firewall, audio devices, services, power or Defender; no command was denied.
* Working tree: E's patches were applied and reverted with `git checkout -- crates/lanmixer/src/server/runtime/net.rs`; `git status` clean and head dcae428 at the start of batches 1 to 3 and of 3b (logged by the script).

Scripts (scratch, not committed). Batch 3b is `batches.ps1` with: log `batches-3b.log`, `$env:LANMIXER_TEST_SHUTDOWN_RECORDS = '1'`, batches 1 and 2 removed, batch 3's directory `b3b`, separate pid file and listing names.

`batches.ps1`:
```powershell
# Batches 1, 2 and 3 of story 498115 on machine A (scratch, not committed).
# Starts only 32 busy loops (bash.exe, normal priority, each ends by itself
# after 9000 s) and `cargo test`. Stops only the recorded busy-loop ids, by id.
param([string]$B, [string]$WT)
$ErrorActionPreference = 'Continue'
$start = Get-Date
$deadline = $start.AddMinutes(150)
$log = Join-Path $B 'batches.log'
function Say([string]$m) { $l = "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss')) $m"; Add-Content -LiteralPath $log $l; Write-Output $l }
function Cpu {
  try {
    $v = (Get-Counter '\Processor(_Total)\% Processor Time' -SampleInterval 2 -MaxSamples 3 -ErrorAction Stop).CounterSamples.CookedValue | Measure-Object -Average
    [math]::Round($v.Average, 1)
  } catch { "cim " + (Get-CimInstance Win32_Processor | Measure-Object LoadPercentage -Average).Average }
}
$mine = New-Object System.Collections.Generic.HashSet[int]
function WaitForeign {
  $names = 'cargo','rustc','server_runtime*','skeleton*','clock_sim*','pipeline_sim*'
  while ($true) {
    $f = @(Get-Process -Name $names -ErrorAction SilentlyContinue | Where-Object { -not $mine.Contains($_.Id) })
    if ($f.Count -eq 0) { return }
    Say ("waiting: foreign " + (($f | ForEach-Object { "$($_.Name):$($_.Id)" }) -join ' '))
    Start-Sleep -Seconds 10
  }
}
function RunBatch([string]$name, [int]$runs, [string[]]$cmd) {
  $dir = Join-Path $B $name; New-Item -ItemType Directory -Force $dir | Out-Null
  WaitForeign
  Say "batch $name start: cargo $($cmd -join ' ')"
  for ($n = 1; $n -le $runs; $n++) {
    if ((Get-Date) -gt $deadline) { Say "batch $name stopped at run ${n}: 2 h 30 min reached"; return }
    $f = Join-Path $dir "run-$n.log"
    $t = Get-Date
    & cargo @cmd *> $f
    $code = $LASTEXITCODE
    Say ("batch $name run $n exit $code {0:N1} s" -f ((Get-Date) - $t).TotalSeconds)
  }
  Say "batch $name end"
}
Set-Location -LiteralPath $WT
& powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $B 'list-localappdata.ps1') -Out (Join-Path $B 'localappdata-before-batches.txt') | Out-Null
Say "slot start $($start.ToUniversalTime().ToString('o')); head $(git rev-parse --short HEAD); status: $(git status --short)"
& cargo test --locked -p lanmixer --test server_runtime --no-run *> (Join-Path $B 'build.log')
Say "build exit $LASTEXITCODE"
$filtered = @('test','--locked','-p','lanmixer','--test','server_runtime','--','idle_network_loop')
$whole = @('test','--locked','--no-fail-fast','-p','lanmixer','--test','server_runtime')

RunBatch 'b1' 30 $filtered

$pidFile = Join-Path $B 'busy-pids.txt'
Set-Content -LiteralPath $pidFile ''
$bash = 'C:\Program Files\Git\usr\bin\bash.exe'
$ids = @()
try {
  $before = Cpu
  Say "CPU before load: $before %"
  for ($k = 0; $k -lt 32; $k++) {
    $p = Start-Process -FilePath $bash -ArgumentList '-c','"while [ $SECONDS -lt 9000 ]; do :; done"' -WindowStyle Hidden -PassThru
    Add-Content -LiteralPath $pidFile $p.Id
    $ids += $p.Id
    [void]$mine.Add($p.Id)
  }
  Say "started 32 busy loops: $($ids -join ' ')"
  Start-Sleep -Seconds 5
  $alive = @($ids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }).Count
  Say "busy loops alive: $alive; CPU with load: $(Cpu) %"
  RunBatch 'b2' 150 $filtered
  Say "CPU with load (after batch 2): $(Cpu) %"
  RunBatch 'b3' 30 $whole
  Say "CPU with load (after batch 3): $(Cpu) %"
} finally {
  foreach ($i in $ids) { Stop-Process -Id $i -Force -ErrorAction SilentlyContinue }
  Start-Sleep -Seconds 2
  $left = @($ids | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
  Say ("stopped by id: $($ids.Count); still alive: $($left.Count) $($left -join ' ')")
  Say "CPU after stop: $(Cpu) %"
  & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $B 'list-localappdata.ps1') -Out (Join-Path $B 'localappdata-after.txt') | Out-Null
  Say "slot end $((Get-Date).ToUniversalTime().ToString('o'))"
}
```

`list-localappdata.ps1`:
```powershell
param([string]$Out)
$d = Join-Path $env:LOCALAPPDATA 'lanmixer'
$lines = @("listing of $d at $((Get-Date).ToUniversalTime().ToString('o'))")
if (Test-Path -LiteralPath $d) {
  $lines += "exists: yes"
  Get-ChildItem -LiteralPath $d -Recurse -Force | Sort-Object FullName | ForEach-Object {
    $lines += ("{0}`t{1}`t{2}" -f $_.FullName.Substring($d.Length), $(if ($_.PSIsContainer) {'<dir>'} else {$_.Length}), $_.LastWriteTimeUtc.ToString('o'))
  }
} else { $lines += "exists: no" }
$lines | Set-Content -LiteralPath $Out -Encoding utf8
$lines
```

`batch-e.sh` (batch E):
```bash
#!/bin/bash
# Batch E of 498115: instrument check on idle A, two temporary patches, 3 runs each.
set -u
B="$1"; WT="$2"
cd "$WT" || exit 1
F=crates/lanmixer/src/server/runtime/net.rs
run3() { # $1 tag
  cargo test --locked -p lanmixer --test server_runtime --no-run > "$B/E/$1-build.log" 2>&1 || { echo "build failed $1"; return 1; }
  for n in 1 2 3; do
    cargo test --locked -p lanmixer --test server_runtime -- idle_network_loop > "$B/E/$1-run-$n.log" 2>&1
    echo "$1 run $n exit $?"
    grep -h "^IDLE" "$B/E/$1-run-$n.log"
    grep -h "idle period\|idle poll period\|panicked" "$B/E/$1-run-$n.log" | head -3
  done
}
# E1: WAKE_INTERVAL at 25 ms.
python - "$F" <<'PY'
import sys;p=sys.argv[1];s=open(p,encoding='utf-8').read()
a="pub const WAKE_INTERVAL: Duration = Duration::from_millis(5);"
assert s.count(a)==1;open(p,'w',encoding='utf-8',newline='\n').write(s.replace(a,"pub const WAKE_INTERVAL: Duration = Duration::from_millis(25);"))
PY
git diff --stat
run3 E1
git checkout -- "$F"
# E2: a 20 ms sleep after each receive returns in net::run.
python - "$F" <<'PY'
import sys;p=sys.argv[1];s=open(p,encoding='utf-8').read()
a="        match socket.recv_from(&mut buf) {\n"
assert s.count(a)==1
s=s.replace(a,"        let received = socket.recv_from(&mut buf);\n        std::thread::sleep(Duration::from_millis(20));\n        match received {\n")
open(p,'w',encoding='utf-8',newline='\n').write(s)
PY
git diff --stat
run3 E2
git checkout -- "$F"
git status --short
```

## [opus-worker] 2026-12-13 04:59 UTC · handoff
Handoff (opus-worker).

Files changed (code commit dcae428): `crates/lanmixer/src/server/runtime/net.rs` (`WakeRecord`, `WakeStats`, `Waker::wake_record`, `run_wake_timer` now calls `wake_once`; module docs "The wake thread's record"; two unit tests), `crates/lanmixer/src/server/runtime.rs` (`RuntimeStats::wakes_sent`, `RuntimeStats::wake_timer`; thread table and "Wake check" docs; `server stopped` gains `wake_sleeps`, `wake_mean_sleep`, `wake_worst_overshoot`), `crates/lanmixer/tests/server_runtime.rs` (`WAKE_DESIGN` = 5 ms; `IDLE` line extended after `limit <ms> ms`; asserts monitor sleeps > 0, wake sleeps > 0, mean sleep >= 5 ms, |sent + failures - sleeps| <= 2; "no STALL" instead of a dangling "; "; module and fn docs), `crates/lanmixer/tests/common/mod.rs` (`IDLE_PERIOD` doc). `git diff origin/dev` shows no change in `net::run`, `NetIngest` or `Waker::wake`; `WAKE_INTERVAL`, `JOIN_LIMIT`, `POLL_INTERVAL_NS`, `IDLE_PERIOD` and the wake thread's priority are unchanged. No SPEC change (G): no SPEC sentence became wrong.

Tests added: `wake_record_sums_sleeps_and_keeps_the_worst` (every field, late at exactly `WAKE_INTERVAL` counted, just under not), `the_wake_timer_records_its_sleeps` (about 60 ms of the real timer; at least 1 sleep, slept >= sleeps x 5 ms, sent + failures = sleeps after the join; one `wake_once` under `assert_no_alloc`).

Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` clean; `cargo test --workspace --locked` passed (idle A, after the batches).

Results (notes "Measurements" and "Batch hygiene"): E1 (25 ms interval) 3/3 fail at 25.0 ms with sent = passes = 40 and mean sleep 25.3 ms; E2 (20 ms after each receive) 3/3 fail at 20.0 to 20.4 ms with 190 to 192 sent, 49 to 50 passes, mean sleep 5.2 ms. Batch 1: 30/30 pass, period 5.24/5.29/5.35 ms. Batch 2: 150/150 pass, 57 slow. Batch 3: 29/30 pass, 1 slow. Batch 3b (batch 3 again with `LANMIXER_TEST_SHUTDOWN_RECORDS=1`, because the story's command does not make the `REOPEN` lines print): 29/30, 3 slow. No run above 20 ms (max 17.42 ms). All 61 slow runs: wake thread late, sleep late (sent minus passes 0, mean sleep within 0.29 ms of the period); none passes missing. Mean sleep âˆ’ 5 ms median 4.11 / max 12.36 against monitor âˆ’ 2 ms 4.27 / 8.18 (batches 2 and 3).

Deviations and open items:
* Batch 3b (30 extra loaded whole-binary runs, 23 min, inside the granted slot) was added only to get the device-loss records that batch 3 could not print; its IDLE lines are tabulated separately and the F statistics are given with and without it.
* Failure kind `an_injected_render_stall_inside_the_ring_does_not_overrun` gap check (b3 run 24, 440 ms; b3b run 13, 160 ms): filed as 516fb9.
* Acceptance 15 (CI and the CI `IDLE` lines) is the orchestrator's.
* Logs and scripts: session scratchpad `b498115/` (E/, b1/, b2/, b3/, b3b/, batches*.log, tables.md, tables-with-3b.md).

## [orchestrator] 2026-12-13 05:09 UTC · review
Gate 2 (Fable, PR #172): APPROVE, no blocking findings. The reviewer re-parsed all 240 run logs with its own script (0 mismatches against the tables) and reproduced the classification: 61 slow runs, all "wake thread late, sleep late", none with passes missing; maximum 17.42 ms. Acceptance 9 met through batch 3b: batch 3's command could not print the `REOPEN` lines (`print_reopen` prints only near its limit or with `LANMIXER_TEST_SHUTDOWN_RECORDS`), a Gate 1 defect; 3b is the same command with only that print switch set.

Story wording corrections: batch 3b's slow runs have worst overshoot at most 0.51 ms (run 10 is 0.51), not under; the slow-run median of mean sleep minus 5 ms is 6.08, not 6.09.

Non-blocking findings filed as 4bd2f0 (not on 0.2.1). 516fb9 moved off 0.2.1 (decision note there). The two-population reading of the loaded batches is noted on 9a78f3.

CI green on 32b5e63 (run 49069458864, all jobs and ci-ok). IDLE lines:

Ubuntu:
```
IDLE idle_network_loop_period_is_bounded (crates/lanmixer/tests/server_runtime.rs:2389): 197 passes, 5.08 ms each; 197 polls, 5.08 ms each; monitor 486 sleeps, mean period 2.06 ms, worst overshoot 0.35 ms; limit 20.00 ms; wakes 197 sent, 0 send failures; wake 197 sleeps, mean sleep 5.06 ms, 0 late by 5 ms or more, worst overshoot 0.19 ms since start; outside the sleep 2.40 ms, worst 0.14 ms since start
IDLE idle_network_loop_period_is_bounded_on_0_0_0_0 (crates/lanmixer/tests/server_runtime.rs:2399): 198 passes, 5.05 ms each; 198 polls, 5.05 ms each; monitor 486 sleeps, mean period 2.06 ms, worst overshoot 0.12 ms; limit 20.00 ms; wakes 198 sent, 0 send failures; wake 198 sleeps, mean sleep 5.06 ms, 0 late by 5 ms or more, worst overshoot 0.08 ms since start; outside the sleep 2.24 ms, worst 0.02 ms since start
```
Windows:
```
IDLE idle_network_loop_period_is_bounded (crates\lanmixer\tests\server_runtime.rs:2389): 187 passes, 5.35 ms each; 187 polls, 5.35 ms each; monitor 451 sleeps, mean period 2.22 ms, worst overshoot 0.75 ms; limit 20.00 ms; wakes 187 sent, 0 send failures; wake 187 sleeps, mean sleep 5.29 ms, 0 late by 5 ms or more, worst overshoot 0.79 ms since start; outside the sleep 6.85 ms, worst 0.15 ms since start
```
