---
title: "Latency measurement tool"
status: "ready"
rank: 340
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet", "release:0.2.1"]
blocked_by: ["1655a2", "c2320d"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-04T15:56:25Z"
---
## Requirements

Click/impulse loopback measurement of end-to-end added latency vs local playback.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Reports added latency with ±0.5 ms repeatability
