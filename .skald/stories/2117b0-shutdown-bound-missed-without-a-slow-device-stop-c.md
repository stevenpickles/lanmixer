---
title: "Shutdown bound missed without a slow device stop: control join and network stop (be2d1b Gate 2)"
status: "backlog"
rank: 410
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T12:35:31Z"
updated_at: "2026-12-09T00:51:59Z"
---
## Found by

Gate 2 of be2d1b (PR #143), finding 7. Two loaded runs on A missed the 1 s shutdown bound with no slow device stop:

* be2d1b batch run 300, `net_thread_priority_is_reported`: 1.0009 s; control join 495 ms, network stop 260 ms.
* be2d1b regression batch (at 5d709d7), `oversized_datagrams_do_not_throttle_the_loop`: 1.052 s.

Logs: the orchestrator's scratchpad folders `be2d1b-batch` and `be2d1b-reg` (may be cleared). Both blocks ran under heavier load than specified (1.6 to 1.9 times slower per run).

## Requirements

Triage only: read the SHUTDOWN RECORD lines of both runs, say which phase took the time and whether it is the same path as 123304's long `join after exit`, then either propose a fix story or close with the reading. No bound is loosened here.

## Acceptance
- [ ] Gate 1 decision
- [ ] Both records read; the slow phase named for each
- [ ] Outcome: a fix story filed, or a closing note with the reading

## [fable] 2026-12-08 13:09 UTC
From 123304's Gate 1 (Fable, 2026-12-08), for this story's Gate 1. The long joins of the device-loss path look like this story's subject, so read them together.

* `device_loss_runs_service_passes_and_reopens_after_1_s` asks for the loss 10 ms after its server starts, in the first moments of the test binary. Its lost sink's `join after exit` was 100 ms or more in 235 of 300 be2d1b batch runs (median 157 ms, max 635 ms) and in the regression batch a median of 326 ms; in `a_session_survives_device_loss_and_reopen`, whose loss comes seconds later, it was under 50 ms in 294 of 300.
* Regression runs 82, 130 and 184 of that test: `driver exit` 504.6, 311.9 and 388.6 ms, then `join after exit` 338.1, 306.6 and 319.2 ms, with `last block none; driver worst wake 0s callback 0s output 0s`. The WAV driver thread had not run one block when the stop was requested: it first ran hundreds of ms after it was spawned, and its exit took hundreds of ms more to reach the join.
* The regression batch has 207 `SHUTDOWN SLOW` lines, in the tests that stop right after their start: `net_thread_priority_is_reported` 77, `binds_only_bind_ip_and_reports_addresses` 71, `oversized_datagrams_do_not_throttle_the_loop` 51 (6 in `a_clean_shutdown_has_a_phase_record`, 1 elsewhere). Their `control join` has a median of 350 ms (10th to 90th percentile 278 to 478 ms, max 684 ms) and `network stop` a median of 142 ms (68 to 218 ms, max 433 ms), while the device stop is a few ms (206 lines parsed from `be2d1b-reg/analysis.txt`). This story's two records are the tail of that set.

Reading, not measured: threads of the test binary start and exit slowly in its first second under load, when about 35 tests start their servers at once (thread start and exit are serialized per process on Windows). If so it is the test binary's start-up, not the server's shutdown. a71b96 (R5) runs the device-loss test alone under the same load as a control and adds the result here. This story's Gate 1 should check the same for `control join` (the same tests run alone, or the phase against the time since the binary started) before it proposes a fix.

## [opus-worker] 2026-12-09 00:51 UTC
a71b96 R6 control (2026-12-09 00:47 UTC, A under the same 32 busy loops, `dev` at f0efa7f, debug): 30 runs of `device_loss_runs_service_passes_and_reopens_after_1_s` alone, next to the 300 whole-binary runs of the same batch (its `REOPEN` line).

| | n | `join after exit` under 50 ms | 100 ms or more | median | max | `driver exit` under 50 ms | 100 ms or more | median | max | service passes at the reopen: median, min, below 90 |
|---|---|---|---|---|---|---|---|---|---|---|
| alone (control) | 30 | 30 | 0 | 0.1 ms | 0.2 ms | 30 | 0 | 1.4 ms | 2.9 ms | 99, 99, 0 |
| whole binary (batch) | 300 | 291 | 0 | 20.9 ms | 84.3 ms | 300 | 0 | 1.1 ms | 38.4 ms | 99, 88, 1 |

Reading by the rule: `join after exit` under 50 ms in 30 of 30 runs alone, so the long joins come from the binary's start-up and contention (about 40 tests starting their servers at once), not from this test's path. Note that even the whole-binary figures are far below be2d1b's (median 157 ms, 235 of 300 at 100 ms or more): none of 300 reached 100 ms in this batch, whose loaded runs took 30 to 33 s against be2d1b's 40 to 78 s. Service passes alone are not below 90 in any run, so there is no note on 498115.
