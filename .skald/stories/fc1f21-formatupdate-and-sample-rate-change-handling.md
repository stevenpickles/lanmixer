---
title: "FormatUpdate and sample-rate change handling"
status: "ready"
rank: 330
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: ["1655a2", "c2320d"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-05T14:38:29Z"
---
## Requirements

End-to-end handling of client format/rate change using stream_epoch without RT allocation.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Rate change mid-stream is click-free and allocation-free

## [claude] 2026-12-04 16:04 UTC · context
Fast-path 0.2.0 (2026-12-04): this story now also owns, from 534d97, the client's default-device change and capture re-init (SPEC §6.2), the §4.C downmix of more than 2 channels, and the 5 s retry on an unsupported rate.

## [claude] 2026-12-05 14:38 UTC · context
From the 534d97 Gate 2 (2026-12-05): (a) if the loopback opens but IAudioClient::Start fails, the client prints "error: capture failed to start: ..." without the `client.capture_device` key; add it. (b) The SPEC §4.C downmix drops FLC, FRC, BC and the top speakers like LFE, so 6.1 and "wide" 7.1 lose them; revisit the formula here.
