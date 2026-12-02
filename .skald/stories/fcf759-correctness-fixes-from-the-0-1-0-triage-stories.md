---
title: "Correctness fixes from the 0.1.0 triage stories"
status: "ready"
rank: 660
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0", "triage"]
blocked_by: []
created_at: "2026-12-02T20:49:15Z"
updated_at: "2026-12-02T20:49:15Z"
---
## Requirements

Correctness items collected from the 0.1.0 triage stories (human decision 2026-12-02: only items that affect correctness or the SPEC's accuracy stay in 0.1.0). Full text of each item is in the source story.

1. 4fa500 item 3: a non-hello first frame with a bad version must be `protocol_error`, not `version_mismatch` (SPEC §4.A.5 step 1).
2. 4fa500 item 4: already `debug!` on dev, except the `info!` on the parked-supersede path (`session.rs` ~738). Demote that one when the replaced holder is parked.
3. 4fa500 item 5: clamp `SessionConfig.heartbeat_interval_ms` to 100..=10000 (0 times every session out).
4. 65d9b3 item 2: discard the first meter reading after a rebind (it can hold the previous session's audio).
5. 65d9b3 item 3: `NetSlots::into_slots` drops `DropCounters`; remove or deprecate it.
6. 65d9b3 item 5: generation-0 slot reports `Some(zeros)`; document or return `None`.
7. 901ac0 items 1-2: `drop_front` at `to == u64::MAX` is one frame early; add the monotonicity assert.
8. c8af7c item 6: `wrapping_add` for `underrun`/`rebuffers` (hardening; a u64 cannot overflow in practice).
9. 995537 items 3-4: Mixer lost on a panic after `take()` (restore or document); increment `kernel_builds` after success. Item 6: confirm `macos-nightly` is green.
10. ddd8e7 item 2: start-up self-check that passes advance within about 100 ms, else warn.

## Acceptance

- [ ] Items 1-10 applied (items 6 and 9 may be documented with reasons; the nightly check in 9 needs no code); each behaviour change has a test that fails without it
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, deny, all `--locked`; Linux `cargo test -p lanmixer`
