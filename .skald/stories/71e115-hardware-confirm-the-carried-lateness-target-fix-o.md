---
title: "Hardware: confirm the carried-lateness target fix on the C to A path (efd07a)"
status: "ready"
rank: 960
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.1"]
blocked_by: ["efd07a"]
created_at: "2026-12-15T03:00:37Z"
updated_at: "2026-12-15T04:23:48Z"
---
## Requirements

Hardware confirmation of the efd07a (Underruns at 24 to 36 ms fill) fix on the real C to A path. Filed at Gate 1 of efd07a so that the code PR does not wait for a C session. Run it in the next booked C session, with the efd07a fix in the build. It can share the session of 5db0e4 or 7793e1.

* Setup as the 2026-12-14 L session: A server on "Speakers (Mesh Card)" (period 336), `LANMIXER_WAKE_LOG` set, a fresh `state_dir` (unseeded), Npcap capture of the audio flow on A, the loopback recorder on A; C client in loopback playing the agreed test signal. At least 30 minutes of stream in one session.
* An agent runs it. The audible run on A needs the human's OK, which the orchestrator gets. No key presses or music from the human.
* Offline, from A's capture, compute for every datagram the depth `late + interval` with `late ← max(0, late + interval − audio − interval × 1000 ppm)` (reset at a sequence break or an interval above 50 ms), as efd07a specifies.

## Acceptance

- [ ] The hardware report (template `docs/hw-report-template.md`) gives the build, devices, duration, the capture's drop counters and the server's counters at the end.
- [ ] For every `underrun` after the first lock, the note gives the depth of the episode at that time and the largest depth seen earlier in the session. No underrun happens at a depth that is at or below an earlier depth minus 2 ms (no repeat of a covered episode). A wake of 10.5 ms or more within 1 s before an underrun excuses it and is reported.
- [ ] Whenever the telemetry prints, `burst_ms` is at least the largest offline depth so far minus 2.1 ms and at most that depth plus 0.5 ms (after 10 s of stream, within the 600 s window).
- [ ] Each zero run of 1 ms or more in the recorder WAV after the first lock is matched to an `underrun` or `rebuffers` step; there is none otherwise.
- [ ] If any item fails, a defect story is filed with the log lines and this story's note says so.

## [fable] 2026-12-15 03:01 UTC · question
Should this hardware confirmation gate release 0.2.1? efd07a (the code fix) is in 0.2.1 by your decision of 2026-12-14; this story needs a C session and is not tagged release:0.2.1. Answer 'yes' to tag it, or 'no' to let 0.2.1 ship on the simulation evidence with the confirmation following in the next C session.

## [fable] 2026-12-15 03:55 UTC · decision
Answers Q1 [fable] 2026-12-15 03:01 UTC · Should this hardware confirmation gate release 0.2.1? efd07a (the code fix) is in 0.2.1 by your decision of 2026-12-14; this story needs a C session and is not tagged release:0.2.1. Answer 'yes' to tag it, or 'no' to let 0.2.1 ship on the simulation evidence with the confirmation following in the next C session.
Yes (the user's decision, through the orchestrator, 2026-12-15): 71e115 gates 0.2.1; release:0.2.1 added.

## [orchestrator] 2026-12-15 04:23 UTC · decision
From Gate 2 of efd07a (finding 1 in 766004): if the first late episode in a session does not underrun, the target rises but the setpoint ramps at 0.05 ms/s for about 270 s, so a second episode inside that time can still dip below W_low and, rarely, underrun once. Count such an underrun against acceptance only if it falls outside the ramp, or record it as the known ramp case.
