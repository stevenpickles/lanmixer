---
title: "Triage: PR #60 Gate 2 nits (slot stress/interleaving test strength, strip-at-Bind wording)"
status: "done"
rank: 570
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T02:28:31Z"
updated_at: "2026-12-13T00:14:05Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #60 (891428 (Slot lifecycle and mixer state)), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Item numbers are the original ones. Tests and comments only; no behaviour change. This is the largest story of the batch.

Closed, nothing to do:

* Item 1, the device-closed phase in the three-thread stress and a larger `CYCLES`: declined. The stress drives `release(i, g, 0)` and polls with real elapsed milliseconds, so it already fails a valve that ignores the device flag (`acks == completed`); a real valve phase needs a fake clock and a second set of accounting rules. The valve path's orderings are covered exhaustively and deterministically by item 4 instead, and the mixer-level valve tests of c2fa21 exist. The strip-load half of item 1 stays (1b below).
* Item 6: the two telemetry cells are `#[repr(align(128))]` since a34ce8 (`cells_are_cache_line_isolated`); padding the control words further has no measurement behind it. The `is_empty` docs now read "Always false: a table has at least one slot". Nothing to do.

To do:

1b. **Strip loads in every gate state** (`crates/lanmixer-dsp/tests/slot_stress.rs`, render thread). Today the strip is loaded only after `Bind` and `Run`, where the cell always carries the bound generation. Also load it after `Off` and `Release` (inside `assert_no_alloc`), and assert in all four states: a `Some(p)` has `bound[i] != 0 && strip_matches(bound[i], &p)`. (After `Off` the control thread may already have stored the next generation's strip, ahead of its `state_gen`: the tag check must then give `None`.) Mutant: `RenderGate::strip` (`crates/lanmixer-dsp/src/slot.rs`) returns `Some(cmd.params)` without comparing `cmd.generation` to `self.bound`. The kill is a race, so show it: the mutant must fail in 5 of 5 runs; if it does not, say so in the handoff (item 4 kills the same mutant deterministically).
2. **Bound the trailing loop of `interleavings_control_vs_snapshot`** (`crates/lanmixer-dsp/src/slot/tests.rs`): `while prog.step() { done += 1; }` never ends if the valve never frees. Assert `done < CONTROL_STEPS + 8` inside the loop with a message. Mutant: `elapsed > RELEASE_VALVE_MS as i32` in `ControlSlot::free_plan` (the test must fail, not hang).
3. **`interleavings_control_vs_render_gate`**: assert `all.len() == 177_100` (multisets of 6 from 0..=19: C(25, 6)), and check the order of free and ack at the step where it happens: after every `ctl.step()`, if `ctl.freed` grew, the generation just freed must already be in `ren.acked`. Keep the end-of-run checks. Mutant: `free_plan` with `let valve = elapsed >= RELEASE_VALVE_MS as i32;` (the device flag ignored). The end-of-run check already fails this mutant in the orderings with no ack at all; what the new check adds is the exact step and the orderings in which an ack follows a premature free. Show that with the mutant the **new** assertion is the first to fire.
4. **New test `interleavings_control_vs_render_gate_device_closed`** (same file): every ordering of the 17-step control program with the device closed (`ControlProgram::new(shared, false)`: the first free poll frees by the valve, so there is no slack and no failed poll) against six render steps: `cuts(CONTROL_STEPS, 6)`, `all.len() == 100_947` (C(23, 6)). Give `RenderProgram` a mode for the valve path (a field or a second constructor) in which:
   * a strip load may return `None`; a `Some(p)` must be `strip_for(g, 0)` or `strip_for(g, 1)` for the gate's bound `g`, never another generation's;
   * `Bind(g)` comes at most once per generation, and `Run(g)` only for the last bound one (as today);
   * an ack of a generation reported as `Release` still returns true, and the ack of another generation false; a free may come before its ack (do not assert the item 3 order here).
   After the last step of each ordering, quiescence: the control program is done (`ctl.phase > 6`, `ctl.freed == [1]`), and within at most four more render steps (a pending ack or strip load, a poll, a strip load) a poll gives `Bind(2)` or `Run(2)` and the strip load after it gives `Some(strip_for(2, 1))`. Coverage, asserted over all orderings: at least one strip load returned `None` while bound to generation 1 (the valve path: free and re-admit between `gate()` and `strip()`), and at least one ordering freed generation 1 before any ack. Mutant: the same `RenderGate::strip` mutant as 1b; it must fail here in every run.
5. **"The strip is there at Bind" holds only with the device open.** Reword the two comments that state it without the condition: `RenderProgram::step`, arm `RenderStep::Strip` (`slot/tests.rs`: "...so the bound generation's command is there") and the `Bind` arm of the stress's render thread (`slot_stress.rs`: "Published before state_gen and not reusable before this thread acks: must be there"). Both get "with the device open (no valve)"; on the valve path the load can be `None`, which item 4 tests. The strict `unwrap` stays in the device-open mode.

The new test must keep the file's run time reasonable: report the wall time of `cargo test --locked -p lanmixer-dsp --lib slot::tests::interleavings` in debug before and after; if the new test alone takes more than 20 s in debug, say so in the handoff rather than cutting the orderings.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1b: the stress loads the strip in all four gate states with the tag assertion; `cargo test --locked -p lanmixer-dsp --test slot_stress` passes 5 of 5 times; the `RenderGate::strip` mutant is killed deterministically by item 4's device-closed test (the 5-run stress was not run)
- [x] Item 2: the loop is bounded; with the `>` valve mutant `interleavings_control_vs_snapshot` fails within seconds instead of hanging (message in the handoff)
- [x] Item 3: `all.len() == 177_100` is asserted and the free-after-ack check runs at the freeing step; with the valve-ignores-device mutant the new assertion is the first to fire (message in the handoff)
- [x] Item 4: `interleavings_control_vs_render_gate_device_closed` passes over all 100_947 orderings with both coverage assertions, and fails with the `RenderGate::strip` mutant (message in the handoff); debug wall time before and after is in the handoff
- [x] Item 5: both comments name the device-open condition
- [x] `git diff dev -- crates/lanmixer-dsp/src/slot.rs` is empty (tests and comments only)
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Stays on 0.2.1 (tests and comments only, no change to `slot.rs`). Size: medium, about 140 lines; the largest story of the batch.

1. Item 1 split: the strip loads in every gate state stay (1b; after `Off` the next generation's strip can already be in the cell, which is where an untagged load shows). The device-closed stress phase and a larger `CYCLES` are declined: the stress already fails a valve that ignores the device flag, a real valve phase needs a fake clock and separate accounting, and item 4 covers the valve orderings exhaustively. Not filed as a story.
2. Item 2 valid: the trailing loop is unbounded; a `>` valve mutant hangs it.
3. Item 3 valid: the count is not asserted and the free/ack order is checked only at the end. The valve-ignores-device mutant is already failed by the end check in orderings with no ack, so the story asks to show that the new assertion fires first.
4. Item 4 valid and specified: device closed, 100_947 orderings, the invariants that still hold on the valve path, a quiescence check and two coverage assertions. I did not run the mutants; the worker must, and a surviving mutant is a finding.
5. Item 5 valid as a wording fix: both comments are true only with the device open, which is the mode they are in. The handoff note of 891428 that says the same is history and is not edited.
6. Item 6 closed: cells are 128-byte aligned since a34ce8, and the `is_empty` docs are fixed.
7. Run time: the new test adds about 100 000 orderings to a file that already runs 177 100; the worker reports the wall time and does not cut orderings without saying so.

## [sonnet-worker] 2026-12-12 23:54 UTC · handoff
Files: crates/lanmixer-dsp/src/slot/tests.rs, crates/lanmixer-dsp/tests/slot_stress.rs (slot.rs diff empty).
1b: the stress render thread loads the strip after Off, Bind, Run and Release (inside assert_no_alloc) and asserts a Some(p) has bound != 0 && strip_matches(bound, p). slot_stress passes 5/5 (debug, about 1 s for the 5 runs). The 5-run RenderGate::strip mutant over slot_stress was NOT RUN: the permission classifier denied it and the coordinator said to skip it. That clause of acceptance item 1b is left unticked. The same mutant is killed deterministically by item 4 (below).
2: trailing loop bounded (done < CONTROL_STEPS + 8). Mutant `elapsed > RELEASE_VALVE_MS`: interleavings_control_vs_snapshot fails: "the control program did not finish: 25 steps, phase 4, freed []" (no hang).
3: all.len() == 177_100 asserted; step_checked asserts at the freeing step that the generation is already acked. Mutant `valve = elapsed >= ..` (device flag ignored): the new assertion fires first, in interleavings_control_vs_render_gate: "freed 1 before its ack (acked [])".
4: interleavings_control_vs_render_gate_device_closed over 100_947 orderings (RenderProgram::new_valve), quiescence check, and both coverage assertions (a strip load None while bound to gen 1; a free before any ack) hold. Mutant RenderGate::strip without the generation compare: fails "1 StripParams { gain_db: -2.25, pan: -1.0, muted: true }" (another generation's strip), in the first run.
5: both comments name the device-open condition.
Wall time, debug, `cargo test -p lanmixer-dsp --lib slot::tests::interleavings`: before 1.01 s (2 tests), after 0.80 s (3 tests); the new test is well under 20 s.
Unmet: the 5-run mutant clause of 1b (not run); workspace checks ticked on the PR head.

## [sonnet-worker] 2026-12-13 00:02 UTC · handoff
Gate 2 fix: the 5-run RenderGate::strip mutant over slot_stress was not run; the mutant is killed deterministically by item 4's interleavings_control_vs_render_gate_device_closed. Acceptance item 1b reworded to say so and ticked.

## [orchestrator] 2026-12-13 00:10 UTC · decision
Gate 2 ruling (Fable, PR #168): the 5-run RenderGate::strip mutant stress in item 1b is waived. The item 4 device-closed interleaving test kills the same mutant deterministically (0.03 s, slot/tests.rs:849), which is stronger evidence than a racy 5-of-5 kill. The 5-run stress was not run because auto mode denied it. Residual: nothing shows the new Off and Release strip loads in slot_stress.rs can fail; they are harmless.

## [orchestrator] 2026-12-13 00:13 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
