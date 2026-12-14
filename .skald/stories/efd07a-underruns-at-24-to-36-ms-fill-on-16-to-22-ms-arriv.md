---
title: "Underruns at 24 to 36 ms fill on 16 to 22 ms arrival gaps (2026-12-14 C-to-A session)"
status: "ready"
rank: 920
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-14T20:49:46Z"
updated_at: "2026-12-14T21:09:32Z"
---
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

## [opus-worker] 2026-12-14 20:59 UTC
Wake-log and telemetry evidence (Gate 2 round 1, PR #179). The exact lines are copied here because the scratch logs can be cleared. C was the sender in all three cases (tag `hw:win-c` added).

**D0, before the underrun of 20:05:38.** `d0\wake.log` (format `t_wake_ns,t_done_ns,padding,frames,timed_out`; UTC computed from the header's `unix_ns` and `monotonic_ns`). It has 14 wake intervals that alternate between 8.0 and 6.0 ms from 20:05:37.199 to 20:05:38.269, with padding 402 and 336 frames throughout. These are the only wakes outside 6.2..7.8 ms during the D0 session (20:05:28 to 20:07:59). Outside the session the log has 10 more: at the open (20:01:52), 7 between 20:04:40 and 20:04:44, and the step at 20:05:09. `identify_steps.py` finds no step in this group: the phase is unchanged, each 8 ms wake is followed by a 6 ms one within 2 to 4 wakes, and no wake is 10.5 ms or longer.

```
# open unix_ns=1797278512413069700 monotonic_ns=239284600 device="Speakers (Mesh Card)" fs=48000 period_frames=336 buffer_frames=738
225025868100,225025891000,402,336,0   # 20:05:37.199 UTC, interval 8.00 ms
225052864100,225052886600,402,336,0   # 20:05:37.226 UTC, interval 6.03 ms
225060862800,225060885400,402,336,0   # 20:05:37.234 UTC, interval 8.00 ms
225094844200,225094866700,402,336,0   # 20:05:37.268 UTC, interval 6.00 ms
225179856400,225179873300,402,336,0   # 20:05:37.353 UTC, interval 7.99 ms
225570844700,225570863400,402,336,0   # 20:05:37.744 UTC, interval 5.99 ms
225585847600,225585868400,402,336,0   # 20:05:37.759 UTC, interval 7.98 ms
225605840000,225605857100,402,336,0   # 20:05:37.779 UTC, interval 6.00 ms
225900850200,225900869000,402,336,0   # 20:05:38.074 UTC, interval 7.97 ms
225934849100,225934871800,402,336,0   # 20:05:38.108 UTC, interval 6.00 ms
225977859500,225977882700,402,336,0   # 20:05:38.151 UTC, interval 8.01 ms
226011859200,226011882300,402,336,0   # 20:05:38.185 UTC, interval 6.01 ms
226068842900,226068860300,402,336,0   # 20:05:38.242 UTC, interval 8.01 ms
226095854400,226095877000,402,336,0   # 20:05:38.269 UTC, interval 6.01 ms
```

D0 telemetry (server, A clock; the tail of each line is cut after `duplicate`):

```
2026-12-14T20:05:37.448150Z ... state=streaming fill_ms=24.40 target_ms=24.38 setpoint_ms=24.38 burst_ms=11.91 target_capped=false delta_ppm=-16.60 underrun=0 rebuffers=0 restarts=0 reacquires=0 pending_overflow=0 render_faults=0 wrong_epoch=0 lost=0 late=0 duplicate=0
2026-12-14T20:05:38.445502Z ... state=streaming fill_ms=43.12 target_ms=43.12 setpoint_ms=43.12 burst_ms=22.40 target_capped=false delta_ppm=-23.73 underrun=1 rebuffers=1 restarts=0 reacquires=0 pending_overflow=0 render_faults=0 wrong_epoch=0 lost=0 late=0 duplicate=0
```

A's NIC (Npcap): `20:05:38.341 gap 22.4 ms seq 10289->10290 (continuous) frames 48`.

**The two L1 cases.** `l\wake-1.log` has **no** wake interval outside 6.5..7.5 ms from 20:25:42 to 20:25:53 or from 20:28:12 to 20:28:23 (checked with the same script; 0 lines). Telemetry:

```
2026-12-14T20:25:51.682490Z ... fill_ms=23.78 target_ms=23.77 setpoint_ms=23.77 burst_ms=11.06 target_capped=false delta_ppm=7.51 underrun=0 rebuffers=0 ...
2026-12-14T20:25:52.683014Z ... fill_ms=35.43 target_ms=35.94 setpoint_ms=35.94 burst_ms=15.96 target_capped=false delta_ppm=-2000.00 underrun=1 rebuffers=1 ...
2026-12-14T20:28:21.682541Z ... fill_ms=35.94 target_ms=35.94 setpoint_ms=35.94 burst_ms=21.56 target_capped=false delta_ppm=-24.13 underrun=1 rebuffers=1 ...
2026-12-14T20:28:22.685326Z ... fill_ms=35.94 target_ms=35.94 setpoint_ms=35.94 burst_ms=21.56 target_capped=false delta_ppm=-24.43 underrun=2 rebuffers=1 ...
```

NIC gaps: `20:25:52.223 13.4 ms seq 4769->4770`, `20:25:52.313 15.6 ms seq 4859->4860`, `20:25:52.393 16.0 ms seq 4939->4940` (all continuous); `20:28:22.310 21.1 ms seq 154849->154850 (continuous)`.

**Correction to the body:** for case 1 (20:28:22), `burst_ms` was **21.56**, not 15.96 (15.96 was its value after the re-buffer of 20:25:52).

## [orchestrator] 2026-12-14 21:01 UTC · decision
The user's decision (2026-12-14, through the orchestrator): this story stays in 0.2.1 (release:0.2.1 kept).

## [orchestrator] 2026-12-14 21:09 UTC · review
Correction (Gate 2 round 2 finding 10, PR #179): the D0 wake log has 8 off-band wakes outside the session, not 10: one at 20:01:52 (open), six from 20:04:40 to 20:04:44, one at 20:05:09 (render line step). The 14 in-session lines are correct.
