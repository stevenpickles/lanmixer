---
title: "Client runtime on Windows"
status: "done"
rank: 40
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["534d97"]
released: "0.2.0"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T18:28:00Z"
---
## Requirements

Wire the skeleton client to loopback capture: handshake, sender, reconnect with backoff.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [x] Reconnects after server restart within backoff cap (517 ms after an A server restart, 534d97 step 2)
- [x] Pre-merge hw smoke report from C (on 534d97, 2026-12-06)

## [claude] 2026-12-04 15:56 UTC · decision
Closed without separate work: absorbed into 534d97 by the fast-path 0.2.0 decision of 2026-12-04 (see 9e27ae). Its acceptance (reconnect after server restart within the backoff cap; hw smoke on C) is covered by the existing client runtime tests and 534d97's smoke on C.

## [claude] 2026-12-04 15:57 UTC · decision
Correction: c2320d stays open until 534d97 merges and is then closed at 534d97's Done commit (it cannot be done before its own dependency).

## [claude] 2026-12-06 14:47 UTC · decision
Closed in 534d97's Done commit (absorbed; 2026-12-06): the client runs on Windows with `capture_mode = "loopback"` / `"auto"`, verified on C (step 1b) and C to A (step 2, C side).
