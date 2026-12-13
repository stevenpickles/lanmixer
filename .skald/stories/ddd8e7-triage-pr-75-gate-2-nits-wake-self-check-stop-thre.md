---
title: "Triage: PR #75 Gate 2 nits (wake self-check, stop_threads return, 997 counter in SPEC)"
status: "done"
rank: 550
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T16:26:15Z"
updated_at: "2026-12-13T00:23:22Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Items 2 and 3 were done in fcf759 and 839bba. Of items 1, 4 and 5 only item 4 remains; it is part of the one-PR batch on `feature/triage-f2/foundation-nits-2`.

1. **`stop_threads` left-behind return: closed, already covered.** The function now returns a `NetStop` record (495628). `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` (`server/runtime.rs:2677-2684`) asserts `!net.joined`, `!net.returned`, `net.waited >= JOIN_LIMIT` and the pass counts, so a mutant that reports the thread as joined fails. The warning text is one `warn!` on that `joined == false` branch (`runtime.rs:1490-1493`); the repository has no log capture in unit tests and one line does not justify adding it.
4. **SPEC §8 wording.** `docs/SPEC.md:4883`, the Security row: "A missing read timeout." becomes "A missing read deadline." (the control plane has had deadlines, not socket timeouts, since eaf952). One phrase; no other change on that line.
5. **Client `send` generic over `Write`: not done here.** It is a refactor of `crates/lanmixer/src/client/session.rs` (`Session::send`, line 838) for one mutant that is already killed on Linux CI, and PR #166 edits that file. Closed; reopen as its own story only if a Windows-only write path appears.

## Acceptance

- [x] `docs/SPEC.md` §8 Security row says "A missing read deadline."; `git diff --word-diff` for that line shows only that word change

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 2 moved to fcf759, item 3 to 839bba; items 1, 4, 5 move to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable): READY, one phrase remains (item 4). Stays on 0.2.1. Item 1 closed: 495628's `NetStop` record made the left-behind outcome observable and the no-wake shutdown test asserts it. Item 5 closed as not worth a production refactor in a file PR #166 is editing; the partial-write mutant is killed on the Linux leg.

## [sonnet-worker] 2026-12-12 23:42 UTC · handoff
docs/SPEC.md line 4885 only: "A missing read timeout." -> "A missing read deadline." (word diff shows only that change).

## [orchestrator] 2026-12-13 00:22 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
