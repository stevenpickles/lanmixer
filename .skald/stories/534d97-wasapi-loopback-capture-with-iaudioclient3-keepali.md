---
title: "WASAPI loopback capture with IAudioClient3 keepalive"
status: "ready"
rank: 290
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T16:17:20Z"
---
## Requirements

Loopback capture plus silent IAudioClient3 render keepalive (fixes silence stall, shrinks
period). Callback → SPSC ring → sender thread. Virtual endpoint selection (e.g. VB-Cable).
Default-device change triggers FormatUpdate.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] No stall when nothing plays on C
- [ ] Default-device change handled
- [ ] Pre-merge hw smoke report from C
