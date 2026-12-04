---
title: "Spike S3: PipeWire virtual sink quantum probe"
status: "ready"
rank: 80
tags: ["epic:spikes", "hw:linux-d", "model:sonnet", "release:0.3.0"]
blocked_by: ["2c441c"]
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-02T03:01:57Z"
---
## Requirements

Prototype a pipewire-rs virtual sink; measure delivered block sizes with default settings and
with node.latency = 128/48000; observe behavior across a PipeWire daemon restart.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Prototype creates a sink named lanmixer without root
- [ ] Measured quantum with and without node.latency request recorded
- [ ] Daemon-restart behavior documented

## [steven] 2026-12-02 03:01 UTC · decision
Human decision 2026-12-01: 0.1.0 is Windows-only. S3 (PipeWire probe) moves to 0.3.0 (M3); still gates 907c1a.
