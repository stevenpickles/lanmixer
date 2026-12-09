---
title: "Triage: PR #151 Gate 2 nits (dcf2fb pre-lock refill: H3 size bound, seam, loaded-run wording, fs_in assert, SPEC wrap)"
status: "backlog"
rank: 430
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T20:27:49Z"
updated_at: "2026-12-09T00:59:17Z"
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

## [opus-worker] 2026-12-09 00:51 UTC
a71b96 R5 outcome for item 3 (300 loaded whole-binary runs on A at f0efa7f; details in the note on dcf2fb and in a71b96's handoff): **refuted by the criterion, with a qualification.** 51 attempts with a counted re-buffer under a sender pause or monitor overshoot of 10 ms or more had a `restart (n)` gap within its limit (gaps 10 to 100 ms, limits 117.4 to 618.7 ms), which supports "now ends in a counted re-buffer, so its `n` already gets the priming term". But block 1 had two over-limit `chain` gaps (run 2: 110 ms against 80 ms, `chain (48 underruns)`, `rebuffers 2`; run 21: 90 ms against 80 ms, `chain (18 underruns)`, `rebuffers 0`), both with no starved sender (worst pause 14.0 and 6.2 ms) and after a render-side fill jump, filed as 10ae96. For the rewording: the `CONTRIBUTING.md` sentence ("gives `restart (n)` with the priming term instead of the chain that failed 2 of 200 loaded runs") is supported for the starved-sender case, but neither it nor the `tone_gap_limit` doc comment should imply that over-limit chains no longer occur; 10ae96 names the case that remains. The loaded A of this batch starved the sender less than be2d1b's did (30 to 33 s per run against 40 to 78 s).

## [orchestrator] 2026-12-09 00:59 UTC
From a71b96's Gate 2: run 124 (block 2) is a disguised chain like run 2 (216 gaps, 2 re-buffers, passed under the `restart (1)` limit). The 51 "restart within limit" attempts are 50 plus that one; the chain after a re-buffer (over-limit or hidden) occurred in 2 of 300 runs (2, 124); with run 21's over-limit chain, 3 of 300. See 10ae96.
