---
title: "FormatUpdate and sample-rate change handling"
status: "ready"
rank: 330
tags: ["epic:m2-windows", "model:opus", "release:0.2.0"]
blocked_by: ["1655a2", "c2320d"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T15:06:56Z"
---
## Requirements

End-to-end handling of client format/rate change using stream_epoch without RT allocation.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Rate change mid-stream is click-free and allocation-free
