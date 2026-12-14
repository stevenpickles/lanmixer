---
title: "Hardware: full-length C session L1/L2/L3 and X (315a83 observations 1, 3, 4)"
status: "ready"
rank: 940
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human"]
blocked_by: []
created_at: "2026-12-14T20:59:50Z"
updated_at: "2026-12-14T20:59:50Z"
---
## Found by

Story 315a83 (Gate 2 round 1, PR #179). The 2026-12-14 C session was cut short by the human's deadline for machine C: L1 ran 12 min 9 s, L2 3 min 58 s and L3 3 min 55 s, and X did not run. 315a83's observations 1, 3 and 4 are therefore "not reproducible in the time available", not tested at full length. Observations 2 and 6 are explained (66ca91) and 5 was not reproduced in 21.7 min; neither is carried here.

## Requirements

Re-run phases L and X of the session plan in story 315a83 (section "Session plan" of its Requirements: machines, configs, standing rules, folders, the capture with sequence numbers, the wake logs, the recorder chain, the tone, human steps H1 and H8) at full length, on the then-current `origin/dev` build on both machines. D0 and D1 are not repeated (3ad29e is done). Use the analysis rules of 315a83 (Requirements, "Analysis") and its classes. If efd07a or 6db9dc has a fix or a C-side send capture by then, include it and say so. Lessons from 2026-12-14: quote the capture filter as one argument (`Start-Process` splits at spaces), and test any timer script in a dry run before the session.

Human: the session needs machine C for about 60 min with nobody using either PC (H8), and the human pastes H1 and any elevated step.

## Acceptance

- [ ] The build commit on both machines is in the note (`git rev-parse` on C, `git merge-base HEAD origin/dev` on A).
- [ ] L1 ran at least 20 min from `session admitted` on a fresh server process with an empty `state_dir`; L2 at least 10 min after a client restart (Ctrl-Break, exit 0, 5 s pause) on the same server process; L3 at least 5 min after a server restart (same `state_dir`) with the client reconnecting by itself. A's Npcap capture with sequence numbers and the server wake log covered all three; the recorder chain ran throughout L.
- [ ] X ran at least 8 min on C (server on 127.0.0.1 with the WAV backend, the client in loopback; tone 3 min, no tone 30 s, tone to 8 min), and both processes exited 0.
- [ ] Observations 1, 3 and 4 of 315a83 each have a cause, or "not reproducible" with these full durations and the build named, in a note that lists every counter increment and every NIC gap of 20 ms or more with its class.
- [ ] Any lanmixer defect found is filed as its own story (or linked to efd07a or 6db9dc if it is the same).
- [ ] Hygiene note as in 315a83 acceptance 6 (state dirs, pids, `--list-devices` before and after on both machines, `Get-NetQosPolicy` empty, firewall unchanged, C's clone back on its branch, WAVs deleted). Hardware report note (docs/hw-report-template.md).
