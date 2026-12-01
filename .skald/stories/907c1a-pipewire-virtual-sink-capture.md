---
title: "PipeWire virtual sink capture"
status: "ready"
rank: 360
tags: ["epic:m3-linux", "hw:linux-d", "model:opus", "release:0.3.0"]
blocked_by: ["0c461d", "897dfc", "c2320d"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-01T17:28:48Z"
---
## Requirements

pipewire-rs virtual sink "lanmixer" with node.latency request, daemon restart handling,
callback → SPSC → sender.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] No root required
- [ ] Survives PipeWire restart
- [ ] Pre-merge hw smoke report from D

## [claude] 2026-12-01 17:28 UTC
From 897dfc Gate 2: the lanmixer-audio crate docs' no-callback-after-stop example for this platform is unverified (CoreAudio: AudioDeviceStop waiting for an in-flight IOProc; PipeWire: process runs on the data loop). This backend story must verify the real guarantee and correct the doc.
