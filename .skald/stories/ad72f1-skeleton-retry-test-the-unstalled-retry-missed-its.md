---
title: "Skeleton retry test: the unstalled retry missed its gate on Windows CI with only a 45 ms host stall"
status: "ready"
rank: 750
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T20:12:01Z"
updated_at: "2026-12-07T20:12:01Z"
---
## Requirements

## Found by

CI run 47906700837 (PR #136, f28662, which touches only `lanmixer-dsp` tests), job `skeleton (windows-latest)`, step "End-to-end render-stall tests (release)", 2026-12-07 about 20:10 UTC. A re-run of the failed job was started.

## What the log shows

`two_clients_retry_after_a_render_stall` (`crates/lanmixer/tests/skeleton.rs:820`) panicked: "gate missed twice: after 120.0052564s (render-side stall: a WAV driver file write took 2000.6 ms ending 72.0 s in), then after 120.0048919s (host stall: a 2 ms monitor sleep overran by 44.9148ms; WAV driver: worst wake-up overshoot 43.0 ms ending 31.4 s in, longest render callback 1.7 ms ending 31.4 s in, longest file write 0.5 ms ending 56.8 s in; worst monitor overshoot 44.9148ms)".

The first attempt is stalled on purpose and is meant to miss. The retry attempt is meant to open its gate; here it ran 120 s without opening it, and the only stall it recorded was one 45 ms monitor overshoot (and a 43 ms driver wake-up overshoot at 31.4 s). The same test passed (with its expected single RETRY) on both OSes in the other CI runs of the day, e.g. 47906648153.

## This story

Find why the retry attempt's gate stayed shut for 120 s with only about 45 ms of measured stall: whether `stalls.1` for the retry test is meant to stall too (check what the second attempt injects), whether a 45 ms stall can keep the gate shut (a defect, since SPEC §5.6.2 says a render interval below `RENDER_GAP` changes nothing), or whether the host starved the test unseen. Do not loosen a bound or add a second retry without a Gate 1 decision. The log of run 47906700837 attempt 1 is the evidence (GitHub keeps it for a limited time; copy the telemetry lines of the retry attempt into this story first).

## Evidence copied from the log (orchestrator)

Retry attempt (`stall_retry`, second 120 s): 123 telemetry samples. Gate reasons: 90 "trim off the drift", 10 "trim slew", 9 "not settled", 1 "target_ms". Monitor: 10 overshoots of 10 ms or more, 2 of 20 ms or more, all but two between 30.9 and 31.5 s (`STALL at 30948 over 34`, `STALL at 31417 over 44`), then 33737 and 55460 over 10. WAV driver worst wake 43.0 ms at 31.4 s, worst write 0.5 ms. Whole run: underrun 0, rebuffers 0, reacquires 0 on both slots. Client 1 at the end: `fill_ms=52.01 target_ms=52.02 burst_ms=36.69 delta_ppm` between -1.4 and -2.9, no counter set. So after the 31 s episode the gate was held mostly by "trim off the drift" for the rest of the attempt (about 90 s) while fill sat on target; client 1's burst estimate (36.7 ms against about 10.9 ms for client 0) is the first thing to look at.

The full step log is saved as session scratchpad `ad72f1-ci.log` (may be cleared).
