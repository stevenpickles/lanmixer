---
title: "Skeleton/server_runtime timing checks fail with every core busy (tone gap, 1 s shutdown)"
status: "backlog"
rank: 300
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-04T17:24:38Z"
updated_at: "2026-12-04T17:24:38Z"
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
