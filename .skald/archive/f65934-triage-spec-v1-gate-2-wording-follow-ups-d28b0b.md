---
title: "Triage: SPEC v1 Gate 2 wording follow-ups (d28b0b)"
status: "done"
rank: 50
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spectriage"
released: "0.1.0"
created_at: "2026-12-01T15:49:53Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking follow-ups from Gate 2 round 3 of PR #5 (docs/SPEC.md v1, story d28b0b). Line numbers refer to SPEC.md at e9c26c1.

a. Stall-release clock order (L967, L1020): "load the `stalled_since` word first, then sample `now_ms`; compare as signed: `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000`". This closes a spurious release when the control thread is delayed after sampling `now_ms`.
b. `restart_request` (L1084): state that the swap is also performed, with the result discarded, when the datagram starts a timeline for another reason; note that one benign duplicate Reset remains possible.
c. Loop-pass rebind (L996): say it is the full step-2 reset (`seq_synced = false`, `new_timeline = true`, `idle = true`), not only `idle`.
d. Stream-state table Priming row (L975): add the `EndOfStream` → Idle and `Reset` exits defined in §5.5.3. In the Q4 ruling row, change "EOS sent once" to "one marker (3 copies)".

## Acceptance

- [x] (a) L967 and L1018–1023: load `stalled_since` first, then sample `now_ms`; compare `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000`. The parenthetical at L1021–1022 gives the signed-validity bound (< 2³¹ ms). L928 checked and consistent
- [x] (b) L1084–1086: the swap runs for every datagram that passes step 4, result discarded if a timeline already starts; one benign duplicate `Reset` noted. Wording reconciled with L978, L1181–1186 ("a `Reset` always follows") and §5.5.3 Reset-in-Priming
- [x] (c) L996–997 names all three step-2 fields (`seq_synced = false`, `new_timeline = true`, `idle = true`)
- [x] (d) L975 Priming exits add `EndOfStream` → Idle (discard before `at`) and `Reset` → Priming per L1204–1217; L1731 reads "one marker (3 copies)", matching L1510
- [x] (e) §2 tree gains one line: `spikes/  # throwaway spike crates; not workspace members` (same precedent as `fuzz/`)
- [x] Diff touches only `docs/SPEC.md` (§2 tree, §5.3.4, §5.4 step 4, Appendix B.2); no renumbering, no new tests or thresholds

## Gate 1 decisions (Fable)

1. Item (b) is a clarification: the current text already swaps unconditionally.
2. No PLAN edit needed.
3. Item (e) added from the S1/S4 Gate 1 review (SPEC §2 is normative and the spikes create `spikes/`).

## Out of scope

- Any §3 or §4 text; any §2 change beyond item (e).

## [fable] 2026-12-01 15:57 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.

## [opus-spectriage] 2026-12-01 15:58 UTC · handoff
Applied (a)-(e) to docs/SPEC.md only; no renumbering, tests or thresholds.
(a) §5.3.4 state table Active row and "3 s" bullet: "loads the `stalled_since` word first, then samples `now_ms`" ... "`(now_ms.wrapping_sub(tag_ms) as i32) >= 3000` (u32 wrapping arithmetic compared as signed, valid because the interval is far below 2^31 ms)". L928 field row unchanged and consistent.
(b) §5.4 step 4: "Every datagram that passes this step performs `restart_request.swap(0)` ... The swap is also performed when the datagram already starts a timeline for another reason (`new_timeline` already set, or `RESET_STREAM`); the result is then discarded ... One benign duplicate `Reset` remains possible ... handles it like any other `Reset` (§5.5.3), normally while still in Priming." Checked against Stalled row ("a `Reset` always follows"), §5.5.2 case 4 and §5.5.3 Reset-in-Priming: consistent, left unchanged.
(c) §5.3.4 50 ms bullet: "(the full §5.4 step 2 reset: `seq_synced = false`, `new_timeline = true` and `idle = true`)".
(d) Priming row exits add "`EndOfStream` -> discard frames before `at`, Idle; `Reset` -> discard frames before `at`, rebind the format, Priming (§5.5.3)". B.2 Q4 now "with one marker (3 copies) sent", matching §6.4.
(e) §2 tree: "├── spikes/  # throwaway spike crates; not workspace members" after the fuzz/ block.

## [fable] 2026-12-01 16:00 UTC · decision
Gate 2 (Fable): APPROVE, no blocking findings. Non-blocking wording notes accepted as-is.
