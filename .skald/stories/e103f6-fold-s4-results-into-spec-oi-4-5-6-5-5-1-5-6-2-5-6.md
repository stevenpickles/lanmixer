---
title: "Fold S4 results into SPEC (OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7)"
status: "ready"
rank: 500
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["f5826f", "f65934"]
created_at: "2026-12-01T15:53:39Z"
updated_at: "2026-12-01T17:42:22Z"
---
## Requirements

Apply the "Proposed SPEC changes" section of docs/design/clock-asrc.md (from f5826f) to SPEC.md: OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7, Appendix B. Reconcile with the wording changes from f65934.

## Acceptance

- [ ] All proposed changes applied verbatim or with documented deviations
- [ ] Appendix B open items for S4 removed
- [ ] Resampler (0b18ec) and clock (a24577) stories reference the final SPEC sections

## [claude] 2026-12-01 17:42 UTC
From 52b81c Gate 1: item 14 (analyzer blind zone ±12·fs/N Hz and minimum FFT size per scenario, N >= 2^18 for near-unity ratios) must be covered in this fold. Also reference SPEC §4.D's monotonic_ns time-base text (added by 52b81c) from the §5.6.2 rewrite. 52b81c will not touch §5.5.1, §5.6.2-§5.6.4, §5.7, §5.11 or OI-3..6.
