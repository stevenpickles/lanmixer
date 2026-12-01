---
title: "Triage: SPEC v1 Gate 2 wording follow-ups (d28b0b)"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spectriage"
created_at: "2026-12-01T15:49:53Z"
updated_at: "2026-12-01T15:50:40Z"
---
## Requirements

Non-blocking follow-ups from Gate 2 round 3 of PR #5 (docs/SPEC.md v1, story d28b0b). Line numbers refer to SPEC.md at e9c26c1.

a. Stall-release clock order (L967, L1020): "load the `stalled_since` word first, then sample `now_ms`; compare as signed: `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000`". This closes a spurious release when the control thread is delayed after sampling `now_ms`.
b. `restart_request` (L1084): state that the swap is also performed, with the result discarded, when the datagram starts a timeline for another reason; note that one benign duplicate Reset remains possible.
c. Loop-pass rebind (L996): say it is the full step-2 reset (`seq_synced = false`, `new_timeline = true`, `idle = true`), not only `idle`.
d. Stream-state table Priming row (L975): add the `EndOfStream` → Idle and `Reset` exits defined in §5.5.3. In the Q4 ruling row, change "EOS sent once" to "one marker (3 copies)".

## Acceptance

- [ ] Items a–d applied to docs/SPEC.md with no other semantic changes
- [ ] Every reference touched is consistent across the state machines, ingest steps and §7 tests
