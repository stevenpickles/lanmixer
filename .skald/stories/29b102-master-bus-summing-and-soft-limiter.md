---
title: "Master bus summing and soft limiter"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d"]
assignee: "opus-limiter"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T16:54:43Z"
---
## Requirements

Sum active slots in f32, master gain, stereo-linked sample-peak soft limiter (zero lookahead,
instant attack, ~100 ms release) plus final hard clamp; FTZ/DAZ on the DSP thread.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] |out| ≤ ceiling for any finite input, incl. 8 × 0 dBFS and ±4.0 steps
- [ ] Signals ≤ -6 dBFS pass within 0.01 dB
- [ ] Stereo-linked gain reduction
- [ ] No denormal slowdown on silence tails (benchmark)
- [ ] No allocation (harness)
