---
title: "Lock-free ring wrapper and channel strip"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af"]
assignee: "sonnet-strip"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T16:00:44Z"
---
## Requirements

SPSC frame ring wrapper (rtrb or ringbuf) and per-client channel strip: smoothed gain, mute,
pan, peak/RMS meters.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] No allocation after construction (harness)
- [ ] Ring wrap and full/empty tests
- [ ] Gain ramp is exactly 5 ms and monotonic
- [ ] Mute is a ramp; pan law documented
- [ ] Peak and RMS within 0.1 dB of analytic values
