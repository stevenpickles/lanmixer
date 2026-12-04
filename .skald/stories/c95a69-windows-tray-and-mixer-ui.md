---
title: "Windows tray and mixer UI"
status: "ready"
rank: 440
tags: ["epic:m5-ui", "hw:win-a", "model:sonnet", "release:1.0.0"]
blocked_by: ["15cc70"]
created_at: "2026-12-01T15:03:23Z"
updated_at: "2026-12-01T15:07:01Z"
---
## Requirements

Tray icon plus compact mixer UI (or embedded web dashboard) for volume/mute/telemetry.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Gain/mute changes audible and click-free
- [ ] Idle CPU/RAM measured and recorded
