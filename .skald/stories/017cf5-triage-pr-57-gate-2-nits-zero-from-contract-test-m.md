---
title: "Triage: PR #57 Gate 2 nits (zero_from contract test, mock test comments, SPEC wrap)"
status: "done"
rank: 420
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T23:01:35Z"
updated_at: "2026-12-12T22:25:30Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #57 (5e4660 (Follow-ups: reopen/latched-fade edge cases, plc docs, flaky mock tests)). Rewritten at Gate 1 on 2026-12-12 against `dev` at 8277d17; line numbers are of that commit. Done in one PR with 03efa8, 8e90fc, 901ac0 and 99844c (branch `feature/triage-m1core/core-nits`). Test and comment changes only: no change to non-test code, no SPEC change.

1. **`zero_from` for an event at or below `R` during a latched fade.** `crates/lanmixer-dsp/src/plc.rs`, test `event_during_a_latched_fade_publishes_zero_from` (line 2506) uses only `at = rig.r + 12`. In `PlcCore::stream` the latched-fade branch sets `self.zero_from = self.zero_from.or(front_at)` (line 1028); a mutant that publishes `max(at, R)` there passes every test. Add a case with B = 48 for both latched fades (`Pending::Rebuffer` and `Pending::Conceal`, set up as in the existing test): push `eos(at)` with `at = rig.r - 1`, write frames, step once, and assert `p.zero_from == Some(at)`, `p.after == StreamState::Streaming` and `p.render_frames == 48`. Put it in the same test or in a new test `event_at_or_below_r_during_a_latched_fade_publishes_its_at`.
2. **Doc wrap.** `plc.rs` lines 862-864, the doc of `held_final_segment`: the sentence "(SPEC §5.5.3). A producer that" breaks mid-line. Re-wrap the paragraph; no change of wording.

Dropped at Gate 1 (stale):

* Old item 2 (`crates/lanmixer-audio/tests/mock.rs` comments). `wall_clock_variable_blocks` now waits until three blocks with a differing length exist (`wait_until`, 30 s bound), so it no longer depends on seed 5 giving a different length in the first blocks. `wall_clock_driver_smoke` and the `WALL_DEADLINE` doc now say that a loaded machine only makes the tests slower and that only the upper bound on the block count is asserted.
* Old item 3 (SPEC §5.5.3) was moved to 839bba, which is done.

## Acceptance

- [x] `cargo test -p lanmixer-dsp --lib plc::` passes with the new case of item 1
- [x] Mutant check, recorded in the handoff note and reverted: with line 1028 changed to `self.zero_from.or(front_at.map(|a| a.max(r)))` the new case fails and `event_during_a_latched_fade_publishes_zero_from`'s existing `at = rig.r + 12` case still passes
- [x] The `held_final_segment` doc has no mid-line break; `git diff` shows only whitespace and line-break changes in it
- [x] `git diff dev --stat` for this story touches only `crates/lanmixer-dsp/src/plc.rs`, inside `#[cfg(test)]` except the doc re-wrap
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 3 moved to 839bba; the rest moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch with 03efa8, 8e90fc, 901ac0, 99844c, ba6bfb: APPROVE, rewritten. Stays on 0.2.1.
- Item 1 (zero_from at `at = R − 1` during a latched fade) is still open: `plc.rs` line 1028 publishes `zero_from.or(front_at)` and no test has an event below R on that branch. Kept, with a named mutant in acceptance. Test-only, so no risk to the release.
- Item 2 (mock.rs comments) is stale and dropped: `wall_clock_variable_blocks` waits for a differing length instead of relying on seed 5, and the smoke test's comments already state the load tolerance.
- Item 3 went to 839bba (done). Item 4 (doc wrap of `held_final_segment`) is still there (lines 862-864) and kept.
- Size: small (one test case, one re-wrap).

## [sonnet-worker] 2026-12-12 21:54 UTC · handoff
Files: crates/lanmixer-dsp/src/plc.rs only. New test `event_at_or_below_r_during_a_latched_fade_publishes_its_at` (both Pending::Rebuffer and Pending::Conceal, B = 48, at = R - 1): zero_from == Some(at), after == Streaming, render_frames == 48. Doc of `held_final_segment` re-wrapped (whitespace and line breaks only).
Results: `cargo test -p lanmixer-dsp --lib plc::` 59 passed.
Mutant: line 1028 changed to `self.zero_from.or(front_at.map(|a| a.max(r)))`: new test FAILED (Rebuffer case, zero_from Some(144) vs at = R - 1), the other 58 tests including `event_during_a_latched_fade_publishes_zero_from` passed. Reverted; diff confirmed free of the mutant.
Workspace-wide fmt/clippy/test/doc gates are run once for the PR; see the final gate commit.

## [orchestrator] 2026-12-12 22:25 UTC · review
Gate 2 (Fable, PR #164): round 1 CHANGES REQUIRED (901ac0 doc note overstated saturation), round 2 APPROVE at 5cd40af; mutants re-checked by the reviewer. 99844c item 2 was reworded to the reviewer's narrow-mutant text (Fable's wording, orchestrator-approved). CI green on 5cd40af (all 10 checks).
