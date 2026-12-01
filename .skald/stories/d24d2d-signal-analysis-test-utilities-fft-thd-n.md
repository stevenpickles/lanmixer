---
title: "Signal-analysis test utilities (FFT, THD+N)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-analysis"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T16:00:47Z"
---
## Requirements

Dev-only crate or test-support module with windowed FFT, THD+N measurement over a band,
tone generators, and alias/imaging measurement, used by DSP acceptance tests.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] THD+N of an ideal f64 sine measures ≤ -140 dB; known added distortion measures within 0.5 dB
- [ ] Band-limited measurement (20 Hz-20 kHz) supported
- [ ] Documented in CONTRIBUTING for DSP test authors
