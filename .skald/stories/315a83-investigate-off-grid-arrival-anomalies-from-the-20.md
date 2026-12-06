---
title: "Investigate off-grid arrival anomalies from the 2026-12-06 C-to-A runs"
status: "backlog"
rank: 320
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c"]
blocked_by: []
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-06T15:52:05Z"
---
## Requirements

Open observations from the 2026-12-06 hardware runs (story `534d97` step 2 and the `c11f29` investigation), recorded by `c11f29` and not fixed there. Investigate each, decide whether it is a lanmixer defect, and file fixes as separate stories.

1. A single underrun on C in a local run with music, at 12:50:15.97 (C clock), off the 30 s hold grid of A's NIC.
2. A dip of about 1 ms in the filtered fill estimate on A at 14:01:58, off the 30 s grid, which the tracking loop answered at its 8 ppm/s slew down to -133 ppm. Gate 1 of `c11f29` read it as the arrival DLL's response to a step in the delay floor.
3. Two large arrival intervals in session 2 off the 30 s grid: 14:11:21 (before the first lock) and 14:11:38.

Evidence: the orchestrator scratchpad `milestone-a\` (server-a.prev.log, server-a.log, s1c.txt) and the notes on `534d97` and `c11f29`.

## Acceptance

- [ ] Each of the three observations has a written cause (or "not reproducible" with what was tried) in a note
- [ ] Any lanmixer defect found is filed as its own story with a reproduction
