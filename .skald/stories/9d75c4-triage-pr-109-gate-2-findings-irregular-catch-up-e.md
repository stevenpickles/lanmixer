---
title: "Triage: PR #109 Gate 2 findings (irregular catch-up end, long-callback test, retry margin)"
status: "backlog"
rank: 370
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T03:20:23Z"
updated_at: "2026-12-07T06:42:50Z"
---
## Requirements

Non-blocking findings from the PR #109 Gate 2, 2026-12-07 (a00397, render-gap rule in the render DLL).

1. **The catch-up end test ends a slow or irregular catch-up early.**
   - Where: `crates/lanmixer-dsp/src/clock.rs`, `offer_catch_up`, the `None` arm.
   - What happens: a pause of `S/2` or more opens the 0.1 s window while the backlog is still draining. If more than 0.1 s of catch-up is left, the phase is set from a late point.
   - Gate 2 probe (RenderDll alone, 10 ms blocks; Ŷ − Y at +1 s, branch vs dev):

     | Stall | Catch-up spacing | Branch | dev |
     | :--- | :--- | :--- | :--- |
     | 2 s | 1000 µs + one 6 ms pause | −740 ms | −533 ms |
     | 2 s | 2000 µs + pause | −1114 ms | −629 ms |
     | 3 s | 1000 µs + pause | −1454 ms | −1241 ms |
     | 2 s | uniform 5000 µs | −1253 ms | −730 ms |

   - Uniform 4900 µs and 300 µs + pause are fine.
   - Reachable only on a catch-up backend (the WAV sink) with slow per-block cost.
   - A naive "restart the window on any interval under `S/2`" is wrong: a device delivering callbacks in pairs would never leave the catch-up.
   - Wanted:
     - a `clock_sim` render-stall case with an irregular catch-up (a pause mid-backlog, spacing near `S/2`);
     - a more robust end test (for example, require the catch-up to have consumed about the stall's worth of frames, or several consecutive normal-spacing points);
     - SPEC §5.6.2 ("Ŷ stays on the device line") and the Appendix B.1 row corrected to state the limitation, or the limitation removed.
   - No TH-*, gain, setpoint, target or re-buffer change; existing sim tables must stay identical.
2. **`long_callbacks_split_and_short_ones_work` is weak.**
   - Where: `crates/lanmixer-dsp/tests/mixer.rs`.
   - What happens: `last_measurement() == Some(t)` also holds for one call per sub-block.
   - Wanted: a 192 kHz variant (2.2 × `MIXER_MAX_BLOCK` = 88 ms, on the ordinary path) that shows a long callback steps the loop once.
3. **The retry test's first attempt has a thin margin against opening its own gate.**
   - Where: `crates/lanmixer/tests/skeleton.rs`, `gate()` skip branch.
   - What happens: after a stall no longer fits, the attempt runs stall-free to the deadline. With the last injection near 103 s and a 16 s recovery, it could open the gate and fail the test.
   - Fix: when a repeated stall no longer fits, end the gate as a miss at once (`return Some(false)`).

## Acceptance

- [ ] An irregular-catch-up `clock_sim` case exists. The end test is made robust, so that case meets the a00397 estimator bound (|Ŷ − Y| ≤ 0.25 ms within 0.25 s of the catch-up's true end). Or SPEC states the limitation, with a decision note saying why.
- [ ] The existing clock_sim and pipeline_sim tables are byte-identical, and `full_render_stall` still passes 420/420.
- [ ] The 192 kHz long-callback variant passes.
- [ ] The retry test ends its first attempt as a miss when a stall no longer fits; 3/3 on A.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green.

## [claude] 2026-12-07 04:13 UTC · context
Item 3 done early as a hotfix (orchestrator, 2026-12-07): dev CI 47742685721 (f4e93d3, after a00397 merged) failed `two_clients_retry_after_a_render_stall` on ubuntu: "gate 101.0 s after the injected stall", "the stalled attempt missed the gate and was retried" panicked, because after the last stall no longer fit, the first attempt ran stall-free and opened its own gate. In `gate()`, when a repeated stall (`every` set) no longer fits before the deadline, the attempt now ends at once as a miss (`return Some(false)`). Verified by CI on the hotfix PR; the 3/3 runs on A are still owed (A was under the e00bda load runs). Items 1, 2 and 4 of this story remain.

## [claude] 2026-12-07 04:22 UTC · context
Correction to the previous note (from the PR #113 Gate 2): "Verified by CI on the hotfix PR" overstated it. CI on d654ca0 is green, but in both skeleton jobs the last stall still fit (injected 109–110 s after both slots streamed) and the attempt ended as a plain deadline miss, so the new early-miss branch was not exercised. Its correctness rests on review. Item 3 stays unticked until a run shows "repeated stalls no longer fit … ends as a miss" followed by RETRY and a pass, or a deterministic unit test of the rule exists (Gate 2 finding 2: a pure helper beside `stalls_end_before_the_gate_deadline`). The doc comments of `gate()`, `Stalls::every` and the retry test now mention the early miss.

## [opus-worker] 2026-12-07 06:42 UTC
From 326842 (acceptance 11, release, idle A, commit 911a76e): `two_clients_retry_after_a_render_stall` passed 3 of 3, each with one RETRY naming the 2000.5 ms WAV driver file write. "repeated stalls no longer fit" was printed in none of the 3 runs: the last stall was injected 110 to 111 s after both slots streamed and the 120 s gate deadline came before the next was due, so each miss came from the deadline (gate missed after 120.00 s). The early-miss path of `gate()` was therefore not shown on A by these runs; item 3's unit test (or a run that reaches it) is still owed.
