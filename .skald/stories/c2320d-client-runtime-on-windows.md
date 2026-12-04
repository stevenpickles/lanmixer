---
title: "Client runtime on Windows"
status: "ready"
rank: 480
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["534d97"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T15:57:17Z"
---
## Requirements

Wire the skeleton client to loopback capture: handshake, sender, reconnect with backoff.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Reconnects after server restart within backoff cap
- [ ] Pre-merge hw smoke report from C

## [claude] 2026-12-04 15:56 UTC · decision
Closed without separate work: absorbed into 534d97 by the fast-path 0.2.0 decision of 2026-12-04 (see 9e27ae). Its acceptance (reconnect after server restart within the backoff cap; hw smoke on C) is covered by the existing client runtime tests and 534d97's smoke on C.

## [claude] 2026-12-04 15:57 UTC · decision
Correction: c2320d stays open until 534d97 merges and is then closed at 534d97's Done commit (it cannot be done before its own dependency).
