---
title: "Absorb re-phase correction outside the PI loop (fill offset)"
status: "backlog"
rank: 30
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-01T21:00:03Z"
updated_at: "2026-12-12T21:39:21Z"
---
## Requirements

After a re-phase, the provisional-phase overwrite (SPEC §5.6.2) injects a fill step of up to about 0.6 ms at p99. The PI loop works it off as an +84/−52 ppm transient over about 40 s. That forces a 60 s TH-7/TH-10 exclusion window (§5.11, from 68b97d).

Design and specify an alternative: hide the correction from the PI as a fill offset that bleeds in slowly, so that the exclusion window can shrink or go away.
- The pitch transient must stay within TH-8 and TH-9.
- The change must not clip the onset.

The closed-loop simulation it needs (aa635f) is done and on `dev` (`crates/lanmixer-dsp/tests/clock_sim/`).

Epic (Gate 1 of ba6bfb, 2026-12-12): this story stays in `epic:m1-core`. It changes the M1 clock core and its validation (SPEC §5.6.2, §5.11, Appendix B.1), which is what that epic groups. SPEC B.1 calls it "a post-M1 story": that means after the M1 exit gate, not another epic. It has no release tag, so it is not scheduled; a release is chosen when it is taken up.

## Acceptance

- [ ] A design note with modelled transient figures
- [ ] SPEC changes (§5.6.2, §5.11, Appendix B.1)
- [ ] Closed-loop validation (aa635f harness) showing the shortened window

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 of ba6bfb (Fable), 2026-12-12: body updated only. Stays in `epic:m1-core` with the reason stated; the stale note that aa635f exists only on a branch was replaced (aa635f is done). No change to scope or acceptance; this story has not had its own Gate 1.
