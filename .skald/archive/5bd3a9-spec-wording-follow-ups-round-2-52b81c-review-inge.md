---
title: "SPEC wording follow-ups round 2 (52b81c review, ingest gaps)"
status: "done"
rank: 130
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["42cc2c"]
assignee: "sonnet-specr2"
released: "0.1.0"
created_at: "2026-12-01T17:48:43Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Items 1–7 folded; only docs/SPEC.md and story files change

## [claude] 2026-12-01 18:33 UTC · decision
Gate 1: content authored by Fable in prior reviews; treated as pre-reviewed (orchestrator decision).

## [sonnet-specr2] 2026-12-01 18:34 UTC · handoff
Handoff (sonnet-specr2): all items folded into docs/SPEC.md only.
1. §4.A.5 client step 2: added "(decoded first, §4.A.2)" after protocol_version ≠ 1.
2. §4.A.2 "Version first": "range rule below" now "integer-range rule above, in the bullet on out-of-range integer fields".
3. §4.D Time base: scoped to real backends and the wall-clock mock; virtual mock uses mock::VirtualClock.
4. §5.8 Meters: non-finite samples skipped in observe (no effect on peak, rms or n).
5. §5.4 step 5 (new "Timeline starts and atomicity" paragraph) and step 6: overrun/event overflow on a timeline-start datagram (pending new_timeline, taken restart_request, RESET_STREAM) pushes no Reset and keeps new_timeline = true; a table-forced start leaves tracking unchanged. Also step 4 restart-request paragraph: a taken request is kept as new_timeline on drop.
6. §5.4 intro, step 6, step 8: event_overflow is an arrival like overrun (idle=false, stalled_since=0, last_accept_time, burst estimator, W published), tracking unchanged; both short counts event_overflow; counts lost/timeline_reset only when action carried out; gap fill counts as written for the DLL.
7a. §5.4 step 4: new "Resync replays one duplicate" paragraph (late_run >= 64, next copy accepted as new baseline: Reset plus frames; needs an on-path replayer).
7. Further 42cc2c rulings: late_run reset after the resync baseline (step 4); bitmap covers exactly 64 seqs, ds=-2^31 or < -64 is late, advance >= 64 clears it (step 4); atomic pre-check of up to 2 event slots plus ring (step 5). Not added: counters-not-cleared-on-rebind and poll skipping non-Active slots (implementation, not wire behaviour).
Off-limits sections untouched.

## [sonnet-specr2] 2026-12-01 18:37 UTC
Gate 2 fixes: B1 §5.8 meters (non-finite frame still counts in n); B2 §5.4 step 4/5 seq_synced set on commit only; N1 §5.3.3 event-overflow wording; N2 baseline bitmap; N3 seq and timeline tracking; N4 wrapped L410. Note added on a34ce8.

## [fable] 2026-12-01 18:42 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Meter n, seq_synced-on-commit, §5.3.3 slot rule, baseline bitmap all verified against channel.rs/ingest.rs; no contradictions; off-limits sections untouched. Line-wrap and minor wording nits accepted.
