---
title: "Idle loop period reaches 15 ms on loaded A while the 2 ms monitor is on time: measure the wake thread"
status: "backlog"
rank: 400
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T08:33:37Z"
updated_at: "2026-12-08T13:09:22Z"
---
## Requirements

From story d2a788 (blocker path of its requirement D) and the Gate 2 of PR #120. On machine A with all cores loaded, the idle network loop period reached 15.41 ms (3 of 130 loaded runs more than 8 ms above the 2 ms monitor's mean period, worst +13.3 ms with the monitor's worst overshoot 0.45 ms). The 20 ms check (SPEC §4.D) was missed once before (20.17 ms, about 1 in 250 loaded runs). What slows the loop is not measured: the `lanmixer-wake` thread is the likely place, but it is not instrumented.

1. Server instrument (small `src` change): the `lanmixer-wake` thread counts wakes sent and records its own sleep overshoot (sum and worst) in atomics on `Waker` or `NetStats`. Not a real-time thread, but lock-free and no logging on its loop.
2. The `IDLE` line (crates/lanmixer/tests/server_runtime.rs `check_idle_loop`) adds wakes sent, the wake thread's mean period and worst overshoot, and wake send failures (Gate 2 finding 2: the `wake_send_failures == 0` assert comes after the period asserts, so a period failure never shows it).
3. Gate 2 nits: the failure message ends in a dangling "; " when the monitor saw no stall (finding 3); assert `sleeps > 0` on the watch result in `check_idle_loop` (finding 4).
4. A loaded batch on A (the d2a788 method: 32 busy loops; exclusive use of A) that separates "wake thread late" from "wakes sent but passes missing", with per-run tables.
5. Then a decision note (Gate 1 of the next step) between: elevating the wake thread (reverses D6 of 1655a2), driving the idle tick another way, or making SPEC §4.D's 20 ms sentence conditional on load. Any limit built on evidence must use the 5 ms design value as a constant, not the imported `WAKE_INTERVAL` (a rule using `WAKE_INTERVAL` passed its own 25 ms negative check idle).

Shares the wake counter with 495628's phase record ("wakes sent during the network-stop wait"); coordinate the field so both use one counter. Low priority: no run above 20 ms in 160, no audible effect.

## Acceptance

- [ ] Wake-thread counters exist, lock-free; no-alloc tests pass
- [ ] The `IDLE` line carries wakes sent, wake-thread mean period and worst overshoot, and send failures; the message nits are fixed
- [ ] Loaded A batch (at least 100 filtered runs, exclusive slot) tabulated; the note states which of the two readings holds
- [ ] Decision note on the next step (or a question note for the human if it reverses D6)
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace` pass; CI green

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
