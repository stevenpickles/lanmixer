---
title: "Underruns at 24 to 36 ms fill on 16 to 22 ms arrival gaps (2026-12-14 C-to-A session)"
status: "ready"
rank: 920
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-14T20:49:46Z"
updated_at: "2026-12-14T20:51:55Z"
---
## Requirements

## Found by

Story 315a83 (2026-12-14 C-to-A session, build `e280ac2`; A server on "Speakers (Mesh Card)", period 336; C client in loopback, 1 ms datagrams sent in bursts of 10 every 10 ms). Logs in the orchestrator scratchpad `c-session\` (`d0\`, `l\`); they are not committed.

## What was seen

Three underruns on A's LAN server. Each came with an arrival gap at A's NIC (Npcap, sequence continuous across the gap, so nothing was lost) much shorter than the fill the server reported. The wake log shows no render stall: no wake of 10.5 ms or more, padding 402 throughout.

1. **L1, 20:28:22 UTC, steady state (2.6 min into a fresh session, after lock):** `underrun` 1 to 2, no re-buffer, at `fill_ms=35.94 target_ms=setpoint_ms=35.94 burst_ms=15.96`, `delta_ppm` -24. A's capture has one gap of 21.1 ms at 20:28:22.310 (seq 154849 to 154850, on the 30 s grid of A's NIC holds). The recorder on A (loopback of the Mesh Card into a WAV) has a **3.69 ms zero run** at that moment, so the underrun was audible output, not just a counter.
2. **L1, 20:25:52, 5 s after admission, during acquisition:** `underrun` and `rebuffers` 0 to 1, with `fill_ms` about 23.8 before, `burst_ms` 11.06 to 15.96 and target 23.77 to 35.94. The largest gaps at A's NIC were 13 to 16 ms (20:25:52.22 to .39); none was 20 ms or more. The recorder WAV has a 17.69 ms zero run there.
3. **D0, 20:05:37.5 to 38.4, 10 s after admission, after the trim had settled (delta_ppm -16 to -24):** `underrun` and `rebuffers` 0 to 1 at `fill_ms` 24.40, `burst_ms` 11.91 to 22.40, target 24.38 to 43.12. Gap at A's NIC: 22.4 ms at 20:05:38.341 (seq 10289 to 10290), off the grid.

With 10-packet bursts every 10 ms, the ring should hold more than the 10 to 12 ms of extra lateness these gaps add when the fill is 24 to 36 ms. So either the fill figure overstates the real margin before a render read, or the server saw a longer gap than the NIC (the "after the filter" class of 315a83). For example, the receive thread or the ring hand-off might be late.

## Requirements

Investigate; do not change the clock loop's tuning without a decision. Determine, from code and a reproduction (a desk sim with 10-packet bursts and a single 21 ms gap at 36 ms fill, then a hardware run with the wake log and a receive-side timestamp), why an underrun is counted and audible at these fills. Report whether `fill_ms` is the margin at the render read. File a fix story with the cause.

## Acceptance

- [ ] The cause of the three underruns above is stated, with the code path and a reproduction (sim or hardware) that shows an underrun for a single gap shorter than the reported fill, or shows why the fill figure did not apply.
- [ ] A fix story is filed (or the note explains why none is needed), with the log lines above.

## [opus-worker] 2026-12-14 20:51 UTC
Possibly the same mechanism as observation 1 of 315a83: on 2026-12-06 at 12:50:16 a local loopback run on C (server on 127.0.0.1, WAV backend) logged underrun 1, rebuffers 1 with the target raising 25.94 -> 36.00 ms, lost 0, late 0. No arrival or wake data exist for that run.
