---
title: "Triage: PR #57 Gate 2 nits (zero_from contract test, mock test comments, SPEC wrap)"
status: "backlog"
rank: 70
tags: ["epic:m1-core", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-01T23:01:35Z"
updated_at: "2026-12-02T20:49:32Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #57 (5e4660), Fable:

1. `plc.rs` ~2207: add a B = 48 case with `at = rig.r - 1` asserting `p.zero_from == Some(at)` (pins the contract against a `max(at, R)` mutant).
2. `crates/lanmixer-audio/tests/mock.rs` ~1241: note in the comment that the smoke test has no lower rate bound (load-tolerant by design), or assert the deterministic virtual-clock schedule elsewhere. ~1173: comment that `wall_clock_variable_blocks` relies on seed 5 producing a different block length.
3. SPEC §5.5.3 ~1452-1455: the latched-fade `zero_from` sentence — add "by up to `F·ρ` frames, as above"; re-wrap ~1511-1512.
4. `plc.rs` ~799-802: fix the odd line break in the `held_final_segment` doc.

## Acceptance

- [ ] Items 1-4 applied; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 3 moved to 839bba; the rest moves to 0.2.0.
