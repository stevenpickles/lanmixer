---
title: "Slot lifecycle and mixer state"
status: "ready"
rank: 220
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c", "4b9a58", "acdf5f"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T17:34:47Z"
---
## Requirements

Pre-allocated max_clients slots at max rate×channels; generation-counter state machine for
connect, disconnect, reset and format change; lock-free command/telemetry exchange between
control, network and render threads.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Connect/disconnect/reset/format change cause no allocation or lock on the render thread
- [ ] Stale-generation packets and commands are ignored
- [ ] Loom or stress test for the cross-thread state machine
- [ ] Gain/mute commands reach the strip without tearing

## [claude] 2026-12-01 16:18 UTC
Constraint from 4b9a58 Gate 2: StripCommandCell::publish encodes non-finite gain/pan as 0 dB/centre (cell cannot express 'ignore'), so the slot/control layer MUST validate gain/pan (finite, in range) before publish.
