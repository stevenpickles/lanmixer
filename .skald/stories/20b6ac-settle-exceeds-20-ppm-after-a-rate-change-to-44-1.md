---
title: "Lock/settle later than 15 s after a rate change to 44.1 kHz on the Mesh Card (A)"
status: "backlog"
rank: 580
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-13T21:37:42Z"
updated_at: "2026-12-13T21:47:18Z"
---
## Requirements

Found in the combined machine A hardware session of 2026-12-13 (stories 3d1352 and c7b228; build origin/dev 96eedbd). At 19:37:09Z (human step H2) the Mesh Card's Default Format changed from 32 bit, 48000 Hz to 32 bit, 44100 Hz. Every pair recovered correctly: the output reopened in 1.25 s, the capture reopened in 0.25 s, format_update was sent and accepted, there was no new session, and Streaming came back within 1 s. No counter moved. But no pair met the "settled" rule of the hardware stories, which asks for a delta_ppm max - min of at most 20 ppm from 15 s after the anchor line. In the +15 to +40 s window the ranges were 48.3 ppm (n), 64.3 (d), 74.6 (l) and 75.1 (f).

Over the full 84 s of 44.1 kHz telemetry (up to H3 at 19:38:35) every pair did settle, only later than the 15 s rule allows. The table gives the first second from which the range stays at most 20 ppm, up to H3:

| Pair | Role | Settled from | delta_ppm after that |
| :-- | :-- | :-- | :-- |
| n | WASAPI server, `output_device = "Mesh Card"` (06af49) | 19:37:37.95 (+26.8 s after the reopen; looks like the lock switch) | 87.25 .. 98.24 (11.0 ppm) |
| d | WASAPI server, `output_device = "default"` | 19:37:37.95 (the same second) | 89.82 .. 97.36 (7.5 ppm) |
| l | WAV server fed by loopback capture of the Mesh Card (fc1f21) | 19:37:42.76 (+32.6 s after "format_update accepted") | 2.13 .. 18.89 (16.8 ppm) |
| f | WAV server fed by default-endpoint loopback | 19:37:42.78 (+32.6 s) | -0.42 .. 17.36 (17.8 ppm) |

So the finding is a lock/settle time later than 15 s (TH-6) after a rate change to 44.1 kHz, not a failure to settle.

Wake pattern. At 44100 Hz the shared-mode period is 309 frames (7.007 ms) on 1 ms USB frames. The n server's wake log (`LANMIXER_WAKE_LOG`, read with `wake.py`) shows a wake interval of about +1.0 ms (8.0 ms instead of 7.0 ms) about every 1.02 s, with the padding unchanged. That is 82 odd intervals in that open, and they carry on for the whole 84 s, also after every pair had settled. At 48 kHz there were 3 to 7 odd intervals in each open before the replug, and bursts of render-line steps after it (908 odd intervals in the fourth open; see the 3d1352 note). The d wake log is the same. This device-level pattern explains the wakes. It does not by itself explain the settle time.

Confound. The change did not start from a steady state. A lone -1.005 ms wake at 19:36:01.804 (padding 402 -> 402) is a 66ca91 render-line step. From 19:36:02 all four pairs were slewing at about 8 ppm/s: n swung between -35 and +194 ppm (d -35 to +197), and l and f between -99 and +136 ppm. They were still slewing when H2 landed at 19:37:09, 68 s into a transient that takes about 93 s. Part of the late settle at 44.1 kHz may therefore be the tail of that transient. For l and f in particular, this run cannot pin the result on 44.1 kHz: their servers write no wake log, and no capture-side wake evidence exists.

The run sheet's single-pair rerun was not done in that session (coordinator decision), so the 44.1 kHz sub-items of 3d1352 (item 1) and c7b228 (item 1), and their "filed after one rerun" items, stay open and are blocked by this story.

Evidence: the session's scratch run folder (`main-analysis.txt`, `main-n-wake.csv`, `main-d-wake.csv`, `main-*-server.log`, `main-*-client.log`). The hardware report notes are on 3d1352 and c7b228.

Decide after the rerun: either (a) a fix to the acquisition/lock criterion, so that lock is declared within TH-6 under a periodic 1 ms render or capture step at a 7.007 ms period; or (b) accept the slower settle at 44.1 kHz on a USB DAC with 1 ms frames as a known limit (SPEC 5.11/6.1 note and the 0.2.1 release notes).

## Acceptance

- [ ] Rerun one pair alone at 44.1 kHz on the Mesh Card (a human session on A; Default Format "32 bit, 44100 Hz (Studio Quality)"). Steady state first: at least 150 s before the change with no odd wake interval and a delta_ppm range of at most 20 ppm. After the change, at least 120 s of telemetry. Record the time to settle (the first second from which the range stays at most 20 ppm) and the lock-switch time. Pair n alone with its wake log on. Then pair l alone: WAV servers write no wake log, so run a WASAPI server on the Mesh Card alongside for the log (or name the capture-side evidence wanted, for example a capture wake log). Control run: a cold start at 44.1 kHz with no rate change, with the same records. Confirm or refute the device-level cause, separately from the 66ca91 transient.
- [ ] Decision recorded by the user: a fix (item 3) or the slower settle accepted as a known limit in the 0.2.1 release notes (and a SPEC 5.11/6.1 note)
- [ ] If fixed: the lock time (TH-6) at a 7.007 ms period with a periodic 1 ms step is within 15 s. This needs a clock-sim regression case for that period on 1 ms frames, and the 44.1 kHz settle check passing on A.

## [orchestrator] 2026-12-13 21:47 UTC · decision
User decision 2026-12-13: 20b6ac is tagged release:0.2.1. A human re-run on machine A (acceptance item 1) comes first. After it, the user decides between a fix (item 3) and accepting the slower settle as a known limit in the 0.2.1 release notes.
