---
title: "Stream ingest and packet loss concealment"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["3c3e92", "4b9a58"]
assignee: "opus-ingest"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T17:29:55Z"
---
## Requirements

Per-slot ingest on the network thread: session/epoch check, seq/frame_index tracking,
exact-length gap zero-fill, late/duplicate drop, NaN/Inf→0 and ±4.0 clamp, reset and re-prime.
Consumer-side PLC: 2 ms fade at low watermark, 2 ms fade-in on resume; 50 ms stall fade.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Gap of N frames fills exactly N frames (timeline preserved)
- [ ] Late and duplicate packets dropped and counted
- [ ] NaN/Inf/1e30 inputs never reach the ring unsanitized
- [ ] Concealment edges no steeper than a 2 ms ramp of the signal peak
- [ ] Stall > 50 ms fades out; resume fades in
- [ ] No allocation on the hot path (harness)
