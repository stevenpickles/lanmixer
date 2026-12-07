---
title: "Skeleton/server_runtime timing checks fail with every core busy (tone gap, 1 s shutdown)"
status: "backlog"
rank: 300
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: ["8e80f2"]
created_at: "2026-12-04T17:24:38Z"
updated_at: "2026-12-06T23:34:58Z"
---
## Requirements

Found while working on 8fb7d1 (Windows 11, 32 logical CPUs, debug build,
`cargo test --locked -p lanmixer --test skeleton --test server_runtime`,
default test threads, pre-fix commit c6cbd35). With one busy loop per
logical CPU at normal priority (`while :; do :; done` x 32) running beside
the loop, two timing checks unrelated to telemetry failed in about 4
loaded runs; none failed in about 100 runs without that load. Later, at f5d9b2d (8fb7d1's fix, which does not touch these paths), 10 runs under the same load all passed, so the rate is well below one in two; it needs measuring.

1. `server_runtime.rs` `raw_socket_session_writes_the_tone_to_the_wav`
   (line 522): `a gap of 930 ms (limit 243.7754ms) ... worst host stall
   213.7754ms`. The WAV had a 930 ms silence, the last telemetry sample
   showed the slot `state=stalled fill_ms=985.07`, and `monitor_stalls`
   saw at most 214 ms. The monitor thread's sleep overshoot does not bound
   the starvation of the sender or the server threads when every core is
   busy, so the "no gap longer than the worst stall + 30 ms" premise does
   not hold under this load.
2. `skeleton.rs` `client_role_stops_on_request` (`stop_server`, line 115):
   `shutdown took 1.7988458s` against the 1 s bound.

Decide, without loosening a threshold for ordinary hosts: whether these
tests should detect host starvation better (for example measure the
starvation of the threads that matter, or use the existing stall-retry
rule for the gap check), or whether all-core saturation is simply out of
their scope and the test docs should say so. No change to thresholds is
proposed here.

## Acceptance

- [ ] Decision recorded (in scope or out of scope for all-core load), with
  a measurement of how often each check fails under one busy loop per
  logical CPU
- [ ] If in scope: the checks tolerate the load by a better stall signal,
  not by a larger limit; if out of scope: the test docs say so

## [fable] 2026-12-06 20:24 UTC · decision
Gate 1 of 8e80f2 (Fable, 2026-12-06): this story stays separate from 8e80f2 (Skeleton two-client gate missed once on Windows CI) and is now blocked by it. 8e80f2 is one CI failure with a specific cause to find (a render-side stop of about a second that `monitor_stalls` did not see, then a slow recovery since c11f29); this story is a scope decision and a failure-rate measurement for two other checks under all-core saturation. The shared part is the stall signal: 8e80f2 must give the two-client tests evidence of a render-side stall that the 2 ms sleep monitor cannot see. Reuse that signal here for the tone-gap check (item 1) before designing another one; the 1 s shutdown bound (item 2) is not covered by it.

## [claude] 2026-12-06 23:34 UTC · context
From the 8e80f2 (skeleton retry on a host stall) Gate 2, 2026-12-06: when this story reuses `common::host_stall`, consider a larger bound for the WAV driver evidence than 20 ms. The 8e80f2 analysis shows only a stall that overruns the 1.2 s slot ring explains the slow recovery, and under disk load 5 of 40 attempts had a file write of 20 ms or more.
