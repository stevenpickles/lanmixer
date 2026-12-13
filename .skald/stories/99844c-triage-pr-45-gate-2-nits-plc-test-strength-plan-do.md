---
title: "Triage: PR #45 Gate 2 nits (PLC test strength, plan docs)"
status: "done"
rank: 450
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T19:31:34Z"
updated_at: "2026-12-12T22:26:42Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #45 (acdf5f (PLC core: stream-state machine, fades, W_low (pure logic))). Rewritten at Gate 1 on 2026-12-12 against `dev` at 8277d17; line numbers are of that commit. Done in one PR with 017cf5, 03efa8, 8e90fc and 901ac0. One test change and two doc notes in `crates/lanmixer-dsp/src/plc.rs`: no change to non-test code, no SPEC change.

"The B1 guard" below is the rule from PR #45 Gate 2 round 1 that Priming never exits in a block that applied a `Reset` (`plan.rebind.is_some()`), because the caller's `ρ`, target, `H` and `clocks_ready` belong to the old binding.

1. **Make the test exercise the guard.** `foreign_reset_does_not_block_rebuffer_in_streaming` (line 2162), first scenario: `at = rig.w`, so when the second `rig.step()` applies the foreign `Reset` there are no frames after `at` and its `assert_eq!(p.after, StreamState::Priming)` holds with or without the guard. Before that second step, write enough frames after `at` for a Priming exit (`rig.write(n)` with `n` at least the rig's target and `W_low`; 3000 as in `Rig::streaming(480, 3000)` is enough if the target is unchanged, check the rig), keep `clocks_ready` true, and keep the assertions: `p.after == Priming`, `p.rebind` is the new session of generation 2, `!p.rebuffered`, `rig.r == at`. Then assert that the following step ends in Streaming with cause `Primed` (the guard holds Priming for exactly the rebind block; size the write so that this step's exit conditions are met). Do the same in the second scenario (B = 48) for the step that applies the `Reset` if it needs no more than a `rig.write` and one assertion.
2. **Doc on `BlockPlan::refill_history`** (line 359): add that it can be set on a plan that does not end in Streaming, when Streaming is entered and left in the same block. Name the two cases the code has: a resume from Concealing (debt covered) with a foreign-generation `Reset` or an end of timeline at or below the position at the front, whose fade from level 0 ends at once; and a final segment after a re-buffer short enough to end in its entry block (already described on `Cause::FinalSegment`). Consumers refill the history whenever the flag is set, whatever `after` is.
3. **Doc on `BlockPlan::rebuffered`** (line 384) and on `Cause::Rebuffer` (line 241): a re-buffer applied in Concealing returns to Priming and can leave it in the same block, so one plan can have `before` Concealing, `after` Streaming, `rebuffered` set and cause `Primed` (the last change), never cause `Rebuffer`. Consumers count the re-buffer and re-prime on `rebuffered`, not on `cause` or on `before`/`after`. (The original finding said "`cause`/`rebuffered`"; `cause` is `Primed` in that block, so only `rebuffered` is reliable.) Before writing, confirm it with a short table test `concealing_rebuffer_can_resume_in_the_same_block`: a rig in Concealing, enough frames written for the target, `rig.rebuffer = true`, one step, assert `(p.before, p.after, p.cause, p.rebuffered) == (Concealing, Streaming, Some(Cause::Primed), true)` and `p.refill_history`. If an existing test already asserts exactly this, cite it in the doc's wording check instead of adding one.

Moved out at Gate 1:

* Old item 2 (a stress profile for the property test: re-buffer 25 %, generation change about 1.4 %) is now story c0e9c8, off release 0.2.1. A stronger property test of the real-time path can find a real defect in a rare path; that must not hold a patch release.

## Acceptance

- [x] `cargo test -p lanmixer-dsp --lib plc::` passes
- [x] Mutant check, recorded and reverted: with the B1 guard dropped for a foreign-generation `Reset` only (`plan.rebind.is_none()` → `plan.rebind.is_none_or(|b| b.generation == 2)` in `silent_exit`), `foreign_reset_does_not_block_rebuffer_in_streaming` fails at the item 1 assertion (`p.after == Priming` in the rebind block); the test as it was before this story passes with the same mutant. (Removing the guard outright trips `Rig::streaming`'s own assert, so that mutant fails both versions.)
- [x] `concealing_rebuffer_can_resume_in_the_same_block` (or the cited existing test) asserts the plan of item 3
- [x] The docs of `refill_history`, `rebuffered` and `Cause::Rebuffer` carry the notes of items 2 and 3; `cargo doc -p lanmixer-dsp --no-deps` builds without a new warning
- [x] `git diff dev -- crates/lanmixer-dsp/src/plc.rs` outside `#[cfg(test)]` has doc-comment lines only
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch: APPROVE after a split. Items 1, 3 and 4 stay on 0.2.1; item 2 is off the release as c0e9c8.
- Item 1 still open: `foreign_reset_does_not_block_rebuffer_in_streaming` (line 2162) still has `w == at` at the rebind step. "B1 guard" is defined in the requirements (no Priming exit in a rebind block, PR #45 round 1). The guard itself is already covered by `rebind_block_never_exits_priming` and the property test, so this only strengthens one test.
- Item 2 (stress profile of the property test) moved to c0e9c8 (backlog, model:opus, no release tag): a stronger random test of the PLC core may find a real defect in a rare path, and a failure needs PLC analysis, which is not sonnet work and must not hold 0.2.1.
- Items 3 and 4 (docs of `refill_history` and `rebuffered`) still open and confirmed against the code: `stream` can enter and leave Streaming in one block, and `conceal_checks` + `silent_exit` can give Concealing → Priming → Streaming in one block with cause `Primed`. Correction to the finding: in that block `cause` is `Primed`, so consumers must key on `rebuffered`, not on `cause`. A small table test confirms the plan before the doc states it.
- Size: small (one test strengthened, one short table test, three doc notes).

## [sonnet-worker] 2026-12-12 22:00 UTC · handoff
Files: crates/lanmixer-dsp/src/plc.rs only. Doc-comment lines outside cfg(test): `Cause::Rebuffer`, `BlockPlan::refill_history`, `BlockPlan::rebuffered`.
Tests: `foreign_reset_does_not_block_rebuffer_in_streaming` strengthened. Scenario 1 (B = 480): `rig.write(3000)` before the rebind step (target 3000, clocks_ready true), so Priming exit conditions are met; asserts as before, then the next step is (Streaming, Primed) with rebind None. Scenario 2 (B = 48): `rig.write(3000)` before the step that applies the foreign Reset; asserts rebind generation 2 and after == Priming. New table test `concealing_rebuffer_can_resume_in_the_same_block`: (before, after, cause, rebuffered) == (Concealing, Streaming, Some(Primed), true), refill_history, exactly one rebuffered plan; no existing test asserted this plan (grep of rebuffered asserts), so it was added. Setup: conceal(), step, write(100), target = 100, rebuffer = true, one step.
Mutant (the story's literal one: `plan.rebind.is_none()` replaced by `true` at the Priming exit): not distinguishing, because it breaks every test that uses `Rig::streaming` (its own assert at line 1232 that the rebind block holds Priming), so the old test failed with it as well. A narrower mutant that drops the guard only for a foreign-generation Reset (`plan.rebind.is_none_or(|b| b.generation == 2)`): OLD test (dev) PASSED, NEW test FAILED at the item 1 assertion (`p.after == Priming`, left Streaming, line 2184); `th14_seeded_random_sequences` also failed ("Primed in a rebind block"). Reverted, diff confirmed free of mutants.
Results: `cargo test -p lanmixer-dsp --lib plc::` 60 passed; `RUSTDOCFLAGS="-D warnings" cargo doc -p lanmixer-dsp --no-deps` clean. Workspace gates run once for the PR; see the final gate commit.
Unmet: the story's mutant check wording ("with the B1 guard removed ... before this story's change it passed") is not literally achievable; the narrower foreign-Reset mutant above shows the intended improvement.

## [orchestrator] 2026-12-12 22:26 UTC · review
Gate 2 (Fable, PR #164): round 1 CHANGES REQUIRED (901ac0 doc note overstated saturation), round 2 APPROVE at 5cd40af; mutants re-checked by the reviewer. 99844c item 2 was reworded to the reviewer's narrow-mutant text (Fable's wording, orchestrator-approved). CI green on 5cd40af (all 10 checks).
