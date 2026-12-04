---
title: "Triage: PR #48 Gate 2 nits (PLAN 60 s wording, validator IDs)"
status: "backlog"
rank: 40
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["a24577"]
created_at: "2026-12-01T21:04:43Z"
updated_at: "2026-12-04T15:56:33Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #48 (68b97d), Fable round 2. Do after a24577 (PR #50) merges, so `aa635f` exists on dev.

1. `docs/PLAN.md` ~239 (§6): "CI simulates 60 s per scenario" — add the TH-16 exception (pause/resume run ≥ 120 s).
2. SPEC B.1 re-phase row (~2582) and the §5.11 validation scope still name `a24577` as validator; change to `aa635f` (closed-loop sim), consistent with row ~2583.
3. SPEC §7 M1 ~2388: "inside the window the report-and-stop rule applies" → the rule tests the state at the window's end.
4. Re-tag 00a8b9 to a post-M1 epic (or state in its body why it stays in epic:m1-core).

## Acceptance

- [ ] Items 1-4 applied; no other SPEC change; CI green

## [claude] 2026-12-01 21:34 UTC · context
Also (from PR #51 / 070a65 Gate 2 round 2, SPEC nits): §5.5.3 ~1522 'that block's ρ' → 'the exit block's ρ'; §5.5 ~1294 drop the vacuous reopen clause (δ = 0 on any reopen); §5.6.2 ~1577 fix the ragged wrap.

## [claude] 2026-12-01 22:55 UTC · context
Also (from PR #56 / 64caf1 Gate 2 round 2, SPEC nits): §5.6.4 latency-cost: don't attribute 3.9→4.0 ms to the minimum (old head ~1.95 ms already > 1 ms); say the ~4.0 ms is the standing gap (2 × max(held, fresh)), not a ceiling, and larger for ≤ 20 s after a burst decrease. §7 M1: '48 frames higher' is exact only at the low end (1184→1232); top end moves ~0-12 frames. Re-wrap §7 ~2678.

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 1-3 and both context notes moved to 839bba; item 4 moves to 0.2.0.
