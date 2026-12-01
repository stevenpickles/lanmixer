---
title: "SPEC follow-ups: post-re-phase TH-7/TH-10 exclusion, pause/resume bound"
status: "ready"
rank: 580
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
created_at: "2026-12-01T19:28:19Z"
updated_at: "2026-12-01T19:28:19Z"
---
## Requirements

SPEC follow-ups from PR #44 (e103f6) Gate 2 targeted check (Fable), on the re-phase-with-provisional-phase rule (human decision option b):

1. §5.11 "after lock": a provisional-phase overwrite after a re-phase injects a one-off fill step (up to ~0.6 ms at p99) that the tracking loop works off at 8 ppm/s — roughly 70 ppm peak trim over ~15–20 s. That breaks TH-7 (±8 ppm) and can break TH-10 (±0.5 ms) as written. Add a post-re-phase exclusion window (or scope) for TH-7/TH-10, define when it ends, and mark it provisional in B.1 (validated by a24577).
2. §7 M1 pause/resume run: define the measured point as "first audible frame of the new timeline"; for the `RESET_STREAM` variant loosen the bound to `target_ms` + two render periods (zero-jitter hand calc lands exactly on +1 period), or mark it provisional.
3. §5.6.2 cost text: state the ~70 ppm, 15–20 s transient and that 0.6 ms is the p99 jitter budget, not a hard maximum.

## Acceptance

- [ ] Items 1–3 applied; B.1 rows updated; note added on a24577 with the final wording
