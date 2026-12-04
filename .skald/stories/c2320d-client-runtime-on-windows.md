---
title: "Client runtime on Windows"
status: "ready"
rank: 320
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["534d97"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T15:06:55Z"
---
## Requirements

Wire the skeleton client to loopback capture: handshake, sender, reconnect with backoff.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Reconnects after server restart within backoff cap
- [ ] Pre-merge hw smoke report from C
