---
title: "Pipeline sim: Mixer level probe to check TH-14 at zeroed-history frames"
status: "backlog"
rank: 160
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-02T12:32:51Z"
updated_at: "2026-12-02T20:49:33Z"
---
## Requirements

Follow-up from PR #69 (2bacdb) Gate 2 round 3 (Fable): the pipeline sim bounds frames whose ASRC window touches zeroed history (below an ASRC reset, or past `zero_from`) only by a loose 1.15 × DC overshoot (measured worst 0.354 × DC). A missing fade-in right after an ASRC reset, or a missing fade before `zero_from`, would not be caught.

Add a read-only per-frame applied-gain-level probe to `Mixer`/`SlotRenderer` (test-only accessor, no behaviour change, no allocation) so the harness can assert TH-14 on the applied gain level (step ≤ 1/F) across zeroed-history frames, and tighten the overshoot bound to a derived value.

## Acceptance

- [ ] Probe added (read-only, real-time safe, documented); harness asserts TH-14 on applied levels at zeroed-history frames
- [ ] Mutants: drop the fade-in after an ASRC reset; drop the fade before `zero_from` — each fails the release set
- [ ] Release set still within the CI budget; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
