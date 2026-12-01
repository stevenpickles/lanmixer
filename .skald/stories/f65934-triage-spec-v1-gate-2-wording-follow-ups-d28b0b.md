---
title: "Triage: SPEC v1 Gate 2 wording follow-ups (d28b0b)"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spectriage"
created_at: "2026-12-01T15:49:53Z"
updated_at: "2026-12-01T15:57:02Z"
---
## Requirements

Non-blocking follow-ups from Gate 2 round 3 of PR #5 (docs/SPEC.md v1, story d28b0b). Line numbers refer to SPEC.md at e9c26c1.

a. Stall-release clock order (L967, L1020): "load the `stalled_since` word first, then sample `now_ms`; compare as signed: `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000`". This closes a spurious release when the control thread is delayed after sampling `now_ms`.
b. `restart_request` (L1084): state that the swap is also performed, with the result discarded, when the datagram starts a timeline for another reason; note that one benign duplicate Reset remains possible.
c. Loop-pass rebind (L996): say it is the full step-2 reset (`seq_synced = false`, `new_timeline = true`, `idle = true`), not only `idle`.
d. Stream-state table Priming row (L975): add the `EndOfStream` → Idle and `Reset` exits defined in §5.5.3. In the Q4 ruling row, change "EOS sent once" to "one marker (3 copies)".

## Acceptance

- [ ] (a) L967 and L1018–1023: load `stalled_since` first, then sample `now_ms`; compare `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000`. The parenthetical at L1021–1022 gives the signed-validity bound (< 2³¹ ms). L928 checked and consistent
- [ ] (b) L1084–1086: the swap runs for every datagram that passes step 4, result discarded if a timeline already starts; one benign duplicate `Reset` noted. Wording reconciled with L978, L1181–1186 ("a `Reset` always follows") and §5.5.3 Reset-in-Priming
- [ ] (c) L996–997 names all three step-2 fields (`seq_synced = false`, `new_timeline = true`, `idle = true`)
- [ ] (d) L975 Priming exits add `EndOfStream` → Idle (discard before `at`) and `Reset` → Priming per L1204–1217; L1731 reads "one marker (3 copies)", matching L1510
- [ ] (e) §2 tree gains one line: `spikes/  # throwaway spike crates; not workspace members` (same precedent as `fuzz/`)
- [ ] Diff touches only `docs/SPEC.md` (§2 tree, §5.3.4, §5.4 step 4, Appendix B.2); no renumbering, no new tests or thresholds

## Gate 1 decisions (Fable)

1. Item (b) is a clarification: the current text already swaps unconditionally.
2. No PLAN edit needed.
3. Item (e) added from the S1/S4 Gate 1 review (SPEC §2 is normative and the spikes create `spikes/`).

## Out of scope

- Any §3 or §4 text; any §2 change beyond item (e).

## [fable] 2026-12-01 15:57 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.
