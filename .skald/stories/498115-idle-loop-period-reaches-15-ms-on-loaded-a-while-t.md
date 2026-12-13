---
title: "Idle loop period reaches 15 ms on loaded A while the 2 ms monitor is on time: measure the wake thread"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T08:33:37Z"
updated_at: "2026-12-13T03:51:17Z"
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

- [ ] `run_wake_timer` records sleeps completed, time slept, sleeps late by `WAKE_INTERVAL` or more, worst sleep overshoot, and time outside the sleep (sum and worst) in relaxed atomics written only by the wake thread; no second count of wakes sent exists (`Waker::wakes_sent()` is the one counter, shared with `NetStop::wakes_sent`); `git diff origin/dev` shows no change inside `net::run`, `NetIngest` or `Waker::wake`
- [ ] Unit test `wake_record_sums_sleeps_and_keeps_the_worst` (`runtime/net.rs`) feeds the recording function fixed durations and asserts every field, the late count at exactly `WAKE_INTERVAL` included
- [ ] Unit test `the_wake_timer_records_its_sleeps` (`runtime/net.rs`) runs `run_wake_timer` for about 60 ms and asserts: at least 1 sleep, time slept at least sleeps times 5 ms, wakes sent plus send failures equal to the sleeps once the thread is joined; one iteration of the timer's loop body runs under `assert_no_alloc`
- [ ] `RuntimeStats` carries `wakes_sent` and the wake-thread record; the `server stopped` line carries sleeps, mean sleep and worst overshoot; the module docs of `runtime.rs` and `runtime/net.rs` describe the record
- [ ] `check_idle_loop` prints the `IDLE` line with its present text up to `limit <ms> ms` unchanged, followed by wakes sent, send failures, wake sleeps, mean sleep, sleeps late by 5 ms or more, worst overshoot and time outside the sleep; it asserts `monitor.sleeps > 0`, wake sleeps above 0, mean sleep at least 5 ms (a constant of the test file, not `WAKE_INTERVAL`), and wakes sent plus failures within 2 of the sleeps; `IDLE_PERIOD` is 20 ms and no upper limit was added
- [ ] A period failure message does not end in "; " when the monitor saw no stall (shown by the message of instrument check E1 in the note), and the three doc comments no longer say the wake thread is not measured
- [ ] Instrument check E on idle A (temporary patches, not committed), 3 runs each, lines in a note: with `WAKE_INTERVAL` at 25 ms the test fails on the 20 ms limit and its line shows wakes sent within 2 of the passes and a mean sleep of about 25 ms; with a 20 ms sleep after each receive the line shows at least 150 wakes sent, at most 60 passes and a mean sleep under 7 ms
- [ ] Batch 1 (idle A, 30 filtered runs): 30 pass; the note gives min, median and max of the pass period, the mean sleep and the monitor mean period
- [ ] Batches 2 and 3 (loaded A, 150 filtered and 30 whole-binary runs, exclusive slot): a note tabulates per run the pass period, passes, wakes sent, send failures, mean sleep, late sleeps, worst overshoot, time outside the sleep, the monitor's mean period and worst overshoot, and for batch 3 the service passes and mean host tick of the two device-loss tests; it lists every run above 20 ms
- [ ] The note classifies every slow run (period above 10 ms) as "wake thread late" (sleep late, or time outside the sleep) or "passes missing" by the definitions of F, gives the two medians and maxima of F, and states in one sentence which reading holds (or that fewer than 5 runs were slow, with the split at 8 ms)
- [ ] Batch hygiene in the note: the script text; CPU % before and with load; the 32 recorded process ids all stopped by id and none alive afterwards; no process stopped by name; the two listings of `%LOCALAPPDATA%\lanmixer` equal; start and end time of the slot
- [ ] Other failures in batch 3 are listed with test, message and records, not fixed here; each new kind has a story id
- [ ] `git diff origin/dev --stat` shows only `crates/lanmixer/src/server/runtime.rs`, `crates/lanmixer/src/server/runtime/net.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/common/mod.rs` and `.skald/` (and `docs/SPEC.md` only under G, with a decision note); `WAKE_INTERVAL`, `JOIN_LIMIT`, `POLL_INTERVAL_NS`, `IDLE_PERIOD` and the wake thread's priority are unchanged
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [ ] After the PR's CI run (orchestrator): CI green; the `IDLE` lines of the Windows and Ubuntu jobs are copied to a note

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
