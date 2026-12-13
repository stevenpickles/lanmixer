---
title: "Settle exceeds 20 ppm after a rate change to 44.1 kHz on the Mesh Card (A)"
status: "backlog"
rank: 580
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "triage"]
blocked_by: []
created_at: "2026-12-13T21:37:42Z"
updated_at: "2026-12-13T21:37:42Z"
---
## Requirements

Found in the combined machine A hardware session of 2026-12-13 (stories 3d1352 and c7b228; build origin/dev 96eedbd). After the Mesh Card's Default Format changed from 32 bit, 48000 Hz to 32 bit, 44100 Hz (human step H2, 19:37:09Z), every pair recovered correctly. The output reopened in 1.25 s, the capture reopened in 0.25 s, format_update was sent and accepted, there was no new session, and Streaming came back within 1 s. But no pair met the "settled" rule: from 15 s after the anchor line, `delta_ppm` max - min must be at most 20 ppm. The ranges in the +15 s .. +40 s window were:

| Pair | Role | delta_ppm range (ppm) |
| :-- | :-- | :-- |
| n | WASAPI server, `output_device = "Mesh Card"` (06af49) | 83.0 .. 131.3, range 48.3 |
| d | WASAPI server, `output_device = "default"` | 76.6 .. 140.8, range 64.3 |
| l | WAV server fed by loopback capture of the Mesh Card (fc1f21) | -39.8 .. 34.8, range 74.6 |
| f | WAV server fed by default-endpoint loopback | -39.3 .. 35.7, range 75.1 |

No counter moved in those windows (`underrun`, `rebuffers`, `reacquires`, `render_faults`). At 48000 Hz the same pairs settled every time: after H3 the ranges were 8.9 (n), 6.2 (d), 5.5 (l) and 9.4 (f) ppm, and after the replug they were all under 14 ppm.

Likely cause, not proven: a property of the device at 44.1 kHz rather than of the recovery code. At 44100 Hz the shared-mode period is 309 frames (7.007 ms) on 1 ms USB frames. The n server's wake log (`LANMIXER_WAKE_LOG`, `wake.py`) shows a wake interval of about +1.0 ms (8.0 ms instead of 7.0 ms) about every 1.02 s with the padding unchanged: 82 odd intervals in about 85 s, against 3 to 7 per run at 48000 Hz. The l and f pairs (WAV servers, loopback capture) swing slowly with a period of about 20 s, which looks like the client-side rate estimate reacting to the same capture-side packet cadence. The run sheet's single-pair rerun was NOT done (coordinator decision): the +1 ms pattern is device-level and is not caused by the other three pairs running alongside.

Evidence (scratch): `...\scratchpad\hw-a-session\run\main-analysis.txt`, `main-n-wake.csv`, `main-*-server.log`, `main-*-client.log`. The hardware report notes are on 3d1352 and c7b228.

Decide after the rerun: either (a) a fix, so that the trim estimate filters a periodic 1 ms render or capture step at 44.1 kHz, or (b) a SPEC/acceptance change that treats 44.1 kHz on a USB DAC with 1 ms frames like the 66ca91 render-line steps (recorded, not a failure).

## Acceptance

- [ ] Rerun one pair alone at 44.1 kHz on the Mesh Card (human session on A: pair n alone, then pair l alone; Default Format 32 bit, 44100 Hz (Studio Quality), at least 120 s of telemetry after the change, wake log on): record the delta_ppm range from +15 s and the wake-log odd-interval count, and confirm or refute the device-level cause
- [ ] Decision recorded: a code fix against 06af49/fc1f21 (trim estimate under a periodic 1 ms step), or a SPEC 5.11/6.1 note that relaxes the settle rule for this case
- [ ] If fixed: a clock-sim regression case for a 7.007 ms period on 1 ms frames, and the 44.1 kHz settle check passes on A
