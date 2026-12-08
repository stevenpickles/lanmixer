---
title: "Triage: PR #151 Gate 2 nits (dcf2fb pre-lock refill: H3 size bound, seam, loaded-run wording, fs_in assert, SPEC wrap)"
status: "backlog"
rank: 430
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T20:27:49Z"
updated_at: "2026-12-08T20:27:49Z"
---
## Found by

Gate 2 of dcf2fb (PR #151), findings 1 to 4, 6 and 7; see its review note.

## Requirements

1. `crates/lanmixer-dsp/tests/clock_sim/prelock_hold.rs` (about lines 230-237 and 298-302): the H3 residual check must also assert a size bound. The clamp time over the no-holds run must be at most 2.0 s plus the sum of target rises in Streaming after the last re-prime, divided by 2 ms/s, with a small margin.
2. `with_prelock_refill`: mark it `#[doc(hidden)]` and name it as a test seam in the B.1 "Pre-lock refill" row.
3. `CONTRIBUTING.md` (about lines 218-223) and `crates/lanmixer/tests/server_runtime.rs` (about lines 378-381): state the loaded-run outcome as expected, not as fact ("a71b96's batch confirms"), or update it after a71b96 has run.
4. Add one assertion to `prelock_refill_ends_at_the_first_lock` for the `fill_last` clear on an `fs_in` change.
5. Re-wrap the long lines dcf2fb added to `docs/SPEC.md` (§5.5.2 "Why", §7 M1 item 5 "Measured").

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 to 5 done; item 1's assert fails when the re-prime is made to leave the fill short (run once, reverted)
- [ ] `clock_sim` default and full prelock sets pass; fmt, clippy, doc, `cargo test --workspace --locked`; CI green
