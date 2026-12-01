---
title: "Audio backend traits and block-I/O mock"
status: "ready"
rank: 160
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:09:47Z"
---
## Requirements

Define AudioCapture/AudioPlayback/DeviceInfo traits in lanmixer-audio (block push/pull with
device-reported period, RT contract documented) and a deterministic mock: seeded, with
configurable rate, ppm drift, block size and callback jitter, driven by a virtual clock.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Traits express block pull/push with device-reported period; RT contract in rustdoc
- [ ] Mock is deterministic by seed; configurable rate, ppm drift, block size, jitter
- [ ] Virtual clock simulates 60 s in < 2 s wall time
- [ ] Capture and render sides can use unequal block sizes
