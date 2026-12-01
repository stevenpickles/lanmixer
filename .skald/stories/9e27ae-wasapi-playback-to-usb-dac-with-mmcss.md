---
title: "WASAPI playback to USB DAC with MMCSS"
status: "ready"
rank: 270
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T16:17:20Z"
---
## Requirements

IAudioClient3 event-driven shared-mode render in device mix format (incl. >2 ch /
WAVEFORMATEXTENSIBLE), fallback to IAudioClient, MMCSS Pro Audio, Drop cleanup.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Renders mixer output to the DAC in its mix format
- [ ] MMCSS registered and reverted on drop
- [ ] Pre-merge hw smoke report from A
