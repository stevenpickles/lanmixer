---
title: "Polyphase windowed-sinc resampler"
status: "ready"
rank: 180
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d", "e103f6", "f5826f"]
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:53:39Z"
---
## Requirements

Continuous-ratio resampler per S4 decision (rubato or custom), with cutoff scaling for
downsampling, sanitized input assumed.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] 997 Hz @ -1 dBFS THD+N ≤ -100 dB for 48k+100ppm→48k and 44.1k→48k
- [ ] 19 kHz THD+N ≤ -90 dB; passband ripple ≤ 0.1 dB to 20 kHz
- [ ] 96k→48k alias products ≤ -90 dB
- [ ] Ratio changes produce no clicks (step test)
- [ ] No allocation in process (harness)
