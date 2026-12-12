---
title: "Triage: PR #48 Gate 2 nits (PLAN 60 s wording, validator IDs)"
status: "backlog"
rank: 40
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["a24577"]
created_at: "2026-12-01T21:04:43Z"
updated_at: "2026-12-12T21:39:21Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #48 (68b97d (SPEC follow-ups: post-re-phase TH-7/TH-10 exclusion, pause/resume bound)). Reviewed at Gate 1 on 2026-12-12 against `dev` at 8277d17.

Old items 1-3 and both context notes below were moved to 839bba, which is done. One item was left, and Gate 1 resolved it in `.skald/` (no code, so no worker):

1. **Epic of 00a8b9 (Absorb re-phase correction outside the PI loop (fill offset)).** Done at Gate 1: 00a8b9 stays in `epic:m1-core`, and its body now says why (it changes the M1 clock core and its validation, SPEC §5.6.2, §5.11 and B.1; "post-M1" in SPEC B.1 means after the M1 exit, not another epic; it has no release tag, so it is not scheduled). Its stale sentence about aa635f existing only on a branch was replaced: aa635f is done and on `dev`. The blocker of this story on a24577 is met (a24577 is done).

Nothing is left for a worker. The orchestrator can move this story to Done with the Gate 1 commit.

## Acceptance

- [x] 00a8b9's body states why it stays in `epic:m1-core` and no longer says aa635f is only on a branch (`skald show 00a8b9`)
- [x] No SPEC, PLAN or code change

## [claude] 2026-12-01 21:34 UTC · context
Also (from PR #51 / 070a65 Gate 2 round 2, SPEC nits): §5.5.3 ~1522 'that block's ρ' → 'the exit block's ρ'; §5.5 ~1294 drop the vacuous reopen clause (δ = 0 on any reopen); §5.6.2 ~1577 fix the ragged wrap.

## [claude] 2026-12-01 22:55 UTC · context
Also (from PR #56 / 64caf1 Gate 2 round 2, SPEC nits): §5.6.4 latency-cost: don't attribute 3.9→4.0 ms to the minimum (old head ~1.95 ms already > 1 ms); say the ~4.0 ms is the standing gap (2 × max(held, fresh)), not a ceiling, and larger for ≤ 20 s after a burst decrease. §7 M1: '48 frames higher' is exact only at the low end (1184→1232); top end moves ~0-12 frames. Re-wrap §7 ~2678.

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 1-3 and both context notes moved to 839bba; item 4 moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch: RESOLVED at Gate 1, nothing left for a worker; can be moved to Done by the orchestrator.
- Items 1-3 and both context notes went to 839bba (done).
- Item 4 (epic of 00a8b9): the finding allowed either a re-tag or a statement of why it stays. I kept `epic:m1-core` and wrote the reason into 00a8b9's body, and replaced its stale sentence about aa635f being only on a branch. Moving it to another epic (for example `epic:post-1.0`) would be a scheduling call for the human; the story has no release tag, so nothing is scheduled either way.
- The `blocked_by` a24577 is met (done).
