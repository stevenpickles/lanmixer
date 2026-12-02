---
title: "SPEC follow-ups from renderer and slot-lifecycle reviews (W_low δ margin, faults, valve)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec3"
created_at: "2026-12-02T02:28:31Z"
updated_at: "2026-12-02T02:52:15Z"
---
## Requirements

SPEC follow-ups from the PR #59 (6e253b SlotRenderer) and PR #60 (891428 slot lifecycle) Gate 2 reviews. SPEC-only.

From PR #59 (Fable rulings on the worker's gaps):
1. **`W_low` has no δ margin (real gap):** §5.5.1/§5.5.3 "guarantees a full 2 ms fade" is false for δ > 0 — the F-frame fade can need one input frame more than `W − R`. Either add `ceil(ρ_nom·δ_max·(F+B)) + 1` to `W_low`, or specify zero-masking of reads past W during a watermark fade (what the renderer now does). Decide and state it.
2. §5.6.3: prime-skip formula subtracts a same-block discard; no skip on `Resumed`, `FinalSegment` or a `Primed` plan with `zero_from`.
3. §5.5.3: state the gap fade-out latching rule and the one-frame guard.
4. §5.5.3: a play-out zero may come one frame before the first `P_k ≥ at` (f64 rounding at the latch); gain is 0 at every frame with `P_k ≥ at`.
5. §5.12: add `render_faults`; TH-14: a render fault is an instant cut — state the exception (and the post-fault 2 ms fade-in).

From PR #60:
6. §5.3.4: Releasing → Free keeps the generation; a valve-freed slot that the render thread had bound goes Off then Bind; valve 100 ms measured from the control-side release time.
7. §5.3.2 / §5.4 step 1: the `state_gen` re-read in the network snapshot is load-bearing; a torn read counts as `unknown_session`. Optionally record the bit layout chosen in slot.rs.
8. §3 / §5.8: whether out-of-range saved strip defaults are rejected at config load or clamped (admit validates them).

## Acceptance

- [ ] Items 1-8 applied; §4.D/§5.4 numbering stable; notes on c2fa21 where wording changes its contract

## [claude] 2026-12-02 02:52 UTC · context
From PR #59 round 2 (Fable): the renderer's zeros-past-W branch accepts a shortfall up to H frames (≈ ρ·δ·(B+F)+2; ~17 frames at B=7680, 2000 ppm; up to ~H/F gain in a reset-raise corner). Prefer adding the δ margin to W_low (item 1) over only documenting zero-masking. Also from a34ce8 handoff (telemetry SPEC gaps): render_faults in §5.12; meter windows not generation-tagged though §5.3.2 says all telemetry is; §5.12 should state counters are per session (reset at a new generation) and globals cumulative; state limiter gain-reduction is max-since-last-read with a single reader; hw-report fill min-max/trim range need runner-side history.

## [claude] 2026-12-02 02:52 UTC · decision
Gate 1: Fable-authored follow-ups (PR #59/#60/#61 Gate 2); pre-reviewed.
