---
title: "Server runtime on Windows: control sessions, UDP demux, render integration"
status: "ready"
rank: 310
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["9e27ae"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T15:06:55Z"
---
## Requirements

Wire the skeleton server to WASAPI playback: bind_ip pinning, source-IP check, elevated
network thread priority, DSCP best effort.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Binds only to bind_ip
- [ ] UDP from non-session IP ignored
- [ ] Pre-merge hw smoke report from A
