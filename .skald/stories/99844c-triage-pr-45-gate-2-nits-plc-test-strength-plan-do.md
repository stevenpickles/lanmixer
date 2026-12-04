---
title: "Triage: PR #45 Gate 2 nits (PLC test strength, plan docs)"
status: "backlog"
rank: 10
tags: ["epic:m1-core", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-01T19:31:34Z"
updated_at: "2026-12-02T20:49:37Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #45 (acdf5f, PLC core), Fable round 2:

1. `plc.rs` ~1639: `foreign_reset_does_not_block_rebuffer_in_streaming` has `w == at`, so its "Priming next block" assertion passes without the B1 guard. Write frames after `at` before the second step so the test exercises the hold.
2. Property test: the foreign-Reset + re-buffer path is rare at default rates (re-buffer 1%, generation change 0.2%). Add a stress profile (e.g. re-buffer 25%, generation change ~1.4%) run over a few fixed seeds.
3. Doc on `BlockPlan::refill_history`: it may be set on a plan that does not end in Streaming (covered-debt resume followed by a front foreign Reset).
4. Doc on `BlockPlan::rebuffered`/`cause`: a Concealing re-buffer can go Concealing → Priming → Streaming in one block; consumers key re-prime on `cause`/`rebuffered`, not `before`/`after`.

## Acceptance

- [ ] Items 1-4 applied; reverting the B1 guard now fails item 1's test; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
