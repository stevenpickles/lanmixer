---
title: "Triage: PR #59 Gate 2 nits (renderer test strength, zeros-past-W doc bound)"
status: "backlog"
rank: 90
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-02T02:43:23Z"
updated_at: "2026-12-02T20:49:39Z"
---
## Requirements

Non-blocking Gate 2 round-2 findings from PR #59 (6e253b, SlotRenderer), Fable:

1. The B1 regression test does not check fade audio: mutants `zero_from = Some(ring_pos)` and `Some(W − 1)` survive. Assert `|out − 0.5·level/F| < 1e-5` (or equivalent) on the fade frames.
2. N1 half tested: mutating `if plan.refill_history || n == 0` to `if n == 0` survives. Add a test where an entry (Primed or FinalSegment) directly follows a fade block with a latched gap.
3. Fault skip unpinned: mutating the skip in `fault()` from `min(R, W)` to `W` survives (would discard the whole backlog after a fault). Pin it.
4. Docs/comment "gain ≤ 2/F" overstate the bound: the zeros-past-W branch accepts a shortfall up to H (≈ `ρ·δ·(B+F) + 2` frames; up to ~H/F gain in the reset-raise corner). Reword; the SPEC margin is 13ce22 item 1.
5. Module docs say the reopen first error is `[−(H+1), 0]` frames; the test allows `H + 2`. Align them.
6. Use `wrapping_add` for `underrun`/`rebuffers` (from a34ce8 Gate 1 note).

## Acceptance

- [ ] Items 1-6 applied; each new test kills its mutant; checks green

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22: item 4 is partly done there. W_low now has a δ margin (SPEC §5.5.1), so the zeros-past-W branch is defence only; render.rs module docs, the process() comment and the new BlockReport::zeros_past_w probe say so. The B1 test now asserts the branch is never taken (incl. at the 2000 ppm clamp), and a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting exercises it via a W snapshot that trails the ring. Item 1's fade-audio assertion still applies to that new test.

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 6 moved to fcf759; the rest moves to 0.2.0.
