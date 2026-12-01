---
title: "Absorb re-phase correction outside the PI loop (fill offset)"
status: "backlog"
rank: 30
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-01T21:00:03Z"
updated_at: "2026-12-01T21:00:03Z"
---
## Requirements

After a re-phase, the provisional-phase overwrite (SPEC §5.6.2) injects a fill step of up to about 0.6 ms at p99. The PI loop works it off as an +84/−52 ppm transient over about 40 s. That forces a 60 s TH-7/TH-10 exclusion window (§5.11, from 68b97d).

Design and specify an alternative: hide the correction from the PI as a fill offset that bleeds in slowly, so that the exclusion window can shrink or go away.
- The pitch transient must stay within TH-8 and TH-9.
- The change must not clip the onset.

Blocked by aa635f (the closed-loop simulation story). That story exists only on the a24577 branch, so the blocker is recorded here rather than with `skald block`.

## Acceptance

- [ ] A design note with modelled transient figures
- [ ] SPEC changes (§5.6.2, §5.11, Appendix B.1)
- [ ] Closed-loop validation (aa635f harness) showing the shortened window
