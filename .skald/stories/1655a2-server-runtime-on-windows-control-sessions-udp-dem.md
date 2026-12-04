---
title: "Server runtime on Windows: control sessions, UDP demux, render integration"
status: "ready"
rank: 310
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T16:04:46Z"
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

## [claude] 2026-12-04 15:57 UTC · decision
Fast-path 0.2.0 (2026-12-04, see 9e27ae): the WASAPI server wiring moved into 9e27ae. This story keeps the network hardening (source-IP check for UDP, elevated network thread priority, DSCP best effort) and is now release 0.2.1. "Binds only bind_ip" is already met by 0a9415.

## [claude] 2026-12-04 16:04 UTC · context
Correction to the decision note above (PR #87 Gate 2): the UDP source-IP check already exists (crates/lanmixer-dsp/src/ingest.rs, fed from runtime/net.rs). What remains here: elevated (MMCSS) network-thread priority, applying `dscp_ef` (parsed but never applied), the client sender-thread priority (SPEC §6.5), and the hw smoke on A.
