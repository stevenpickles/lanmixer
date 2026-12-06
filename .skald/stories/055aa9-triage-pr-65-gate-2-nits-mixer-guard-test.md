---
title: "Triage: PR #65 Gate 2 nits (mixer guard test)"
status: "backlog"
rank: 130
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T04:30:52Z"
updated_at: "2026-12-04T15:56:24Z"
---
## Requirements

Non-blocking Gate 2 round-2 findings from PR #65 (c2fa21), Fable:

1. `run_for_a_generation_the_renderer_is_not_bound_to_rebinds`: assert `current_gain()` (not `params()`) so the guard-without-`reset_to` mutant is caught.
2. Consider pinning the two `park()` defence lines (`gaps.clear()`, `asrc_dirty = true`) or keep the comments (accepted as defence).

## Acceptance

- [ ] Item 1 applied and kills its mutant; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
