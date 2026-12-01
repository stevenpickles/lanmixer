---
title: "SPEC wording follow-ups round 2 (52b81c review, ingest gaps)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["42cc2c"]
assignee: "sonnet-specr2"
created_at: "2026-12-01T17:48:43Z"
updated_at: "2026-12-01T18:33:16Z"
---
## Requirements

Second round of SPEC wording follow-ups (no behaviour change):

From PR #33 (52b81c) Gate 2:
1. §4.A.5 client step 2: add "(§4.A.2)" after `protocol_version ≠ 1` so a non-integer version is a protocol_error, not version_mismatch.
2. §4.A.2: "the range rule below" points the wrong way — fix the reference.
3. §4.D: qualify the shared time base as "real backends and the wall-clock mock" (the virtual mock uses `mock::VirtualClock`).
4. §5.8: meters skip non-finite samples (`observe`).

From ingest (42cc2c) handoff, once it merges:
5. Overrun or event overflow on a timeline-start datagram (pending `new_timeline`, a taken `restart_request`, or a `RESET_STREAM`-flagged datagram) pushes no Reset and leaves the start pending (`new_timeline = true`), so the next accepted datagram yields `Reset`.
6. `event_overflow` counts as an arrival, like overrun; apart from item 5's pending start it leaves tracking unchanged.
7a. Resync replays one duplicate: after 64 consecutive duplicate drops (`late_run >= 64`), the next copy is accepted as the new baseline (Reset plus its frames). This is what §5.4 step 4 specifies; state it explicitly and note it needs an on-path replayer.
7. Any further SPEC gaps listed in 42cc2c's handoff note.

Must not touch the S4 fold's sections (§5.5.1, §5.6.2–§5.6.4, §5.7, §5.11, OI-3..6).

## Acceptance

- [ ] Items 1–7 folded; only docs/SPEC.md and story files change

## [claude] 2026-12-01 18:33 UTC · decision
Gate 1: content authored by Fable in prior reviews; treated as pre-reviewed (orchestrator decision).
