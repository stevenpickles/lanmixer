---
title: "Shutdown bound missed without a slow device stop: control join and network stop (be2d1b Gate 2)"
status: "done"
rank: 410
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T12:35:31Z"
updated_at: "2026-12-12T21:28:24Z"
---
## Found by

Gate 2 of be2d1b (PR #143), finding 7. Two loaded runs on A missed the 1 s shutdown bound with no slow device stop:

* be2d1b batch run 300, `net_thread_priority_is_reported`: 1.0009 s; control join 495 ms, network stop 260 ms.
* be2d1b regression batch (at 5d709d7), `oversized_datagrams_do_not_throttle_the_loop`: 1.052 s.

Logs: the orchestrator's scratchpad folders `be2d1b-batch` and `be2d1b-reg` (may be cleared). Both blocks ran under heavier load than specified (1.6 to 1.9 times slower per run).

## Requirements

Triage only: read the SHUTDOWN RECORD lines of both runs, say which phase took the time and whether it is the same path as 123304's long `join after exit`, then either propose a fix story or close with the reading. No bound is loosened here.

## Acceptance
- [x] Gate 1 decision
- [x] Both records read; the slow phase named for each
- [x] Outcome: a fix story filed, or a closing note with the reading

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

## [fable] 2026-12-12 21:28 UTC · decision
Gate 1 (Fable, 2026-12-12): triage done in this gate, from the logs only (no run, no code change). Verdict: closed with the reading; no fix story; no bound loosened. It does not hold 0.2.1.

**The two records**

| | be2d1b batch run 300, `net_thread_priority_is_reported` (head 2781318) | be2d1b regression run 138, `oversized_datagrams_do_not_throttle_the_loop` (head 5d709d7) |
|---|---|---|
| shutdown took | 1.0009 s | 1.0520 s |
| control join | 495.2 ms | 420.8 ms |
| network stop | 259.7 ms (joined, `net::run` returned, passes 38 -> 38, 12 wakes) | 424.6 ms (joined, returned, passes 290 -> 290, 81 wakes) |
| wake join | 195.8 ms | 138.8 ms |
| device stop | 44.6 ms (`join after exit` 34.3 ms) | 33.5 ms (`join after exit` 32.3 ms) |
| render shutdown | 0.5 ms | 0.4 ms |
| outside the record | 5.1 ms | 33.9 ms |
| monitor overshoots of 10 ms or more | 0 (worst 0.52 ms) | 0 (worst 0.56 ms) |
| the run took | 77 s | 74 s |

* Run 300: the control join is the slow phase (half of the time); the network stop and the wake join share the rest.
* Run 138: the control join and the network stop, about 0.42 s each, then the wake join.
* Neither has a slow device stop. Neither server had a client, so each of the three waits is for a thread with at most one 5 ms sleep of its own work left (`control::TICK`, `net::WAKE_INTERVAL`; the 200 ms `SHUTDOWN_WAIT` applies only with connections). The 2 ms monitor was on time in both, so the allowance of e00bda adds nothing: correct by its rule, no stall was measured.
* The story text's second record is run 138. Regression run 44 (`net_thread_priority_is_reported`, 1.0084 s, control join 643.6 ms) is the same shape but had 11 credited overshoots and passed.

**Same path as 123304's long `join after exit`: yes, by position in the binary and by load** (scripts and parsing in the orchestrator's scratchpad folder `2117b0-triage`, over every `SHUTDOWN RECORD` line of the three batches):

| batch (32 busy loops each) | run time | records | control join, first four records of the binary: median, p90, max | network stop, first four: median, p90, max | network stop, later records: median, p90, max | `join after exit`, first four / later: median |
|---|---|---|---|---|---|---|
| be2d1b batch | median 47 s, to 159 s | 5946 | 89 to 109, 234 to 273, 585 ms | 17 to 34, 69 to 118, 485 ms | 1.5 ms, 2 to 13, 77 ms | 5.8 / 0.09 ms |
| be2d1b regression | median 75 s, to 181 s | 5164 | 203 to 233, 334 to 369, 684 ms | 36 to 67, 112 to 172, 433 ms | 1.5 ms, 14 to 27, 83 ms | 18.2 / 0.5 ms |
| a71b96 batch (the specified load) | 29 to 33 s | 6558 | 6 to 10, 22 to 54, 212 ms (the max is a test with a client) | 2 to 5, 9 to 16, 38 ms | 1.5 ms, 1.6 to 2.1, 34 ms | 0.11 / 0.09 ms |
| a71b96 idle run | 16 s | 22 | 0.0 ms | 1.6 ms | 1.4 to 1.6 ms | - |

1. The first four records of every run are the tests that stop right after their start (`binds_only_bind_ip_and_reports_addresses`, `net_thread_priority_is_reported`, `oversized_datagrams_do_not_throttle_the_loop`, `a_clean_shutdown_has_a_phase_record`). Both records of this story are among them (positions 1 and 2), and so are the longest shutdowns without a slow device stop in each be2d1b batch (the next five of the batch, the top six of the regression batch).
2. In the same runs, under the same load, the same network stop (the same thread tail: priority guard, ingest, socket) takes a median of 1.5 ms once the binary is past its start, and never reached 100 ms in about 8900 later records; in the first four it reached 100 ms in 121 of 1200 (batch) and 237 of 1000 (regression). A control join of 100 ms or more in later records is the 200 ms wait of a test with a client, by design.
3. The WAV driver's `join after exit`, which has no server logic in it, shows the same split (5.8 and 18.2 ms against 0.09 and 0.5 ms). That is 123304's signature, here in the shutdown's own device stop.
4. Under the specified load (a71b96: the same 32 loops, runs of 29 to 33 s) the same four tests' whole shutdown has a median of 16 to 35 ms and a max of 132 ms in 1160 records: no miss in 300 runs, none near. The two misses came from blocks that ran 1.6 to 1.9 times slower per run than specified (runs of 74 and 77 s).

So: threads of the test binary start, run and exit slowly in its first second when about 35 tests start their servers at once on a host with every core busy; the shutdown is then a chain of three thread waits, each late. It is the test binary's start-up contention, as in 123304 and a71b96 R6, not a server shutdown defect.

**Not measured** (stated so nobody reads more into this): these tests were not run alone under the loops (a71b96 R6 did that for the device-loss test only); position in the log stands in for time since the binary started. The record does not time the part between `net::run` returning and the network thread finishing (its priority revert, the ingest drop and the socket close), so within a slow network stop the record cannot say whether the thread woke late, exited late or was seen late. Point 2 is why that part is not suspected.

**Decisions**

* D1. No fix story. The server's stop sequence has no wait here that could be shortened: nothing in the records shows a wait that is long on its own account.
* D2. No bound changes: `SHUTDOWN_BOUND` stays 1 s and the allowance rule of e00bda stays as it is (it rightly credits nothing when no stall is measured).
* D3. Not a 0.2.1 holder: 2 misses in 550 loaded runs, both above the specified load, 0 in 300 at it, no server change behind it. The `release:0.2.1` tag stays so the reading is listed with that release's work.
* D4. Reopen rule: if one of these four tests misses 1 s under the specified load (runs of about 30 s under 32 loops) or on CI, file a story then, and start with the missing control (the test alone under the loops) and a time for the network thread's tail, not with the bound.
