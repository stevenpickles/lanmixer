---
title: "WASAPI playback to USB DAC with MMCSS"
status: "ready"
rank: 270
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T17:11:16Z"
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

## [claude] 2026-12-01 17:11 UTC
From 29b102 Gate 2: the limiter passes subnormal signal samples through unchanged on its fast path by design (FTZ/DAZ belongs to lanmixer-audio). The WASAPI render backend MUST set FTZ/DAZ on the render thread (§5.2).
