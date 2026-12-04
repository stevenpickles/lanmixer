---
title: "Triage: PR #78 Gate 2 nits (skeleton test robustness)"
status: "backlog"
rank: 230
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-03T02:47:25Z"
updated_at: "2026-12-04T15:56:30Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #78 (9e8f77), Fable rounds 1 and 2. The SPEC-accuracy item (round 1 nit 7, acquisition measured as noise) went to 839bba.

1. `skeleton.rs` (~683): "counters start from 0" is the first assertion to fail under heavy load (`underrun = 1` in the first sample; 9 of 10 under 64 busy loops in debug, 0 of 25 otherwise). The test runs in `check` and is not marked timing-sensitive. Decide: relax, gate, or mark.
2. `client_role_stops_on_request` installs the process-wide `ctrlc` handler, so Ctrl-C no longer ends the test binary afterwards (watchdogs bound it).
3. If the test process is killed hard, the smoke test's server child keeps writing its WAV (about 23 MB per minute); the `*_runs_until_ctrl_c` tests share the pattern. Consider a job object (Windows) / parent-death signal (Linux).
4. Restart test: the 1 s shutdown bound saw 842 ms once (debug, 64 busy loops, 2 CPUs, four tests in parallel).
5. Optional: an AbortOnPanic guard on the client's threads (today `Client::stop` re-raises; a panic before stop relies on the watchdog).
6. `GATE_DEADLINE` doc comment states the ~30 s target decay after a reacquire as fact; it was observed in one log (sk9e r2 cpu4 07). Trace it to SPEC/code and cite, or soften.
7. `Client::stop` has no bound of its own in the test; the watchdog is the backstop. Trace its bound.

## Acceptance

- [ ] Each item fixed, or closed with a recorded reason
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
