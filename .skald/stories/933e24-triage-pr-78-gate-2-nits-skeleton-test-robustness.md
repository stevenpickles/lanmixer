---
title: "Triage: PR #78 Gate 2 nits (skeleton test robustness)"
status: "done"
rank: 460
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-03T02:47:25Z"
updated_at: "2026-12-12T23:21:11Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #78 (9e8f77 (Walking skeleton over localhost: end-to-end acceptance)), Fable rounds 1 and 2. The SPEC-accuracy item (round 1 nit 7, acquisition measured as noise) went to 839bba (SPEC accuracy sweep from the 0.1.0 triage stories).

Gate 1 on 2026-12-12 re-checked every item against dev 09f5733 and closed all seven with a recorded reason; no work remains. The reasons are in the Fable decision note below; in short:

1. "Counters start from 0" under heavy load: decided, keep strict and unmarked. Since 8fb7d1 the check is `fresh_session` through `until_parts`; skeleton passed in 10 of 10 (8fb7d1), 26 of 26 and 29 of 29 (e00bda) runs with one busy loop per logical CPU on A.
2. The process-wide Ctrl-C handler in `client_role_stops_on_request`: declined (a signature change of `client::run_role` for a developer nuisance that the watchdogs bound).
3. An orphaned server child after a hard kill of the test process: declined (platform FFI in a test for a manual-kill case; CI runners are discarded).
4. The 842 ms shutdown once in the restart test: superseded by e00bda's `check_shutdown` (1 s plus measured stalls) and by 495628.
5. An AbortOnPanic guard on the client's threads: declined (release builds have `panic = "abort"`; the test watchdog covers debug).
6. The `GATE_DEADLINE` doc comment: rewritten since (c11f29, a00397, ad72f1); the sentence is gone and the present text cites SPEC §5.6.2 to §5.6.4.
7. `Client::stop`'s bound: now stated in its doc comment (about 3 s; about 20 s at most while a capture open hangs on Windows); the tests' watchdogs (60 s and up) are above it.

## Acceptance

- [x] Each item fixed, or closed with a recorded reason (all seven closed at Gate 1, 2026-12-12; no code change)

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): all seven items closed, no work remains; the story goes to Done without a code change. Nothing here needs 0.2.1.

1. "Counters start from 0" (now `fresh_session` in `stopped_clients_free_their_slots`): decision, keep it strict and unmarked. The failure was seen with 64 busy loops on 2 CPUs in debug during PR #78. Since 8fb7d1 the check waits out absent parts, and the skeleton binary passed in 10 of 10 (8fb7d1), 26 of 26 (e00bda baseline) and 29 of 29 (e00bda after) runs with one busy loop per logical CPU on A. It follows e00bda's rule: a check is loosened only for a stall the test measured. If it fails again, that run's message is the evidence for a new story.
2. Ctrl-C handler: declined. Making the handler injectable changes `client::run_role`'s signature (as `run_cli_with` does for the server) for a developer nuisance: after this test a Ctrl-C does not end the test binary, and the watchdogs (60 s to 440 s) do. CI is not affected.
3. Orphaned server child after a hard kill: declined. It needs a job object on Windows and a parent-death signal on Linux, that is new `unsafe` FFI in a test, for a case that needs a manual kill of the test process; `KillOnDrop` covers every other exit, and CI runners are discarded. The `Children` code is also being edited by PR #166.
4. 842 ms shutdown once: superseded. The bound is `common::check_shutdown` (1 s plus the monitor's measured overshoots) since e00bda, and the remaining loaded-host shutdown failure is 495628.
5. AbortOnPanic on the client's threads: declined. Release builds have `panic = "abort"` (Cargo.toml), `Client::stop` re-raises a thread's panic in tests, and a panic before the stop ends at the watchdog.
6. `GATE_DEADLINE` doc: stale. The comment was rewritten by c11f29, a00397 and ad72f1; the "about 30 s target decay" sentence is gone and the text cites SPEC §5.6.2 to §5.6.4.
7. `Client::stop` bound: stale. Its doc comment states it (about 3 s: a connect in progress plus the 1 s goodbye linger; about 20 s at most while a capture open hangs on Windows), below every watchdog.
