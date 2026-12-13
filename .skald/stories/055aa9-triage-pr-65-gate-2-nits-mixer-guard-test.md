---
title: "Triage: PR #65 Gate 2 nits (mixer guard test)"
status: "done"
rank: 520
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T04:30:52Z"
updated_at: "2026-12-13T00:11:32Z"
---
## Requirements

Non-blocking Gate 2 round-2 findings from PR #65 (c2fa21 (Mixer: per-block render loop, park/bind/release, bus and output mapping)), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Test only; no behaviour change.

Closed, nothing to do:

* Item 2 (pin the two `park()` defence lines): `SlotRenderer::park` (`crates/lanmixer-dsp/src/render.rs`) keeps `gaps.clear()` and `asrc_dirty = true` under a "Defence in depth" comment that says why neither is needed today. Accepted as defence at Gate 2; a test would pin lines that no behaviour depends on.

To do:

1. **`run_for_a_generation_the_renderer_is_not_bound_to_rebinds`** (`crates/lanmixer-dsp/src/mixer.rs`, unit tests). The guard in `MixerSlot::gate`, arm `GateAction::Run`, rebinds the renderer and calls `self.strip.reset_to(...)`. The test asserts `params() == quiet` only, which the following `set_params` of the same block also produces, so a guard that rebinds without `reset_to` passes. Asserting `current_gain()` after the test's 480-frame callback would not catch it either: the ramp is `ramp_frames(48_000)` = 240 frames and has ended by then.
   Change the second callback (the one after "Break the agreement behind the gate's back") to a block shorter than the ramp, 64 frames (`out` of 128 samples, still inside `assert_no_alloc`), and assert after it, besides the existing assertions:
   * `strip.current_gain() == strip.target_gain()` ("the strip jumped, no ramp"), and
   * `strip.current_gain()` equals the `current_gain()` of a fresh `ChannelStrip` after `reset_to(quiet)`.
   Mutant: delete the `self.strip.reset_to(...)` call inside the `Run` guard (keep `self.renderer.bind(g)`).

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1: `cargo test --locked -p lanmixer-dsp --lib run_for_a_generation_the_renderer_is_not_bound_to_rebinds` passes, and fails on the `current_gain` assertion with the mutant (message in the handoff)
- [x] Only the test changed: `git diff dev -- crates/lanmixer-dsp/src/mixer.rs` touches nothing outside `mod tests`
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Stays on 0.2.1 (one unit test). Size: very small, about 10 lines.

1. Item 1 valid, but the fix as filed would not work: after the test's 480-frame callback the 240-frame ramp has ended, so `current_gain()` equals the target with or without `reset_to` in the guard. The second callback becomes 64 frames and the test asserts `current_gain() == target_gain()` and the value of a strip reset to the same parameters. Mutant: the guard without `reset_to`.
2. Item 2 closed: the two `park()` lines stay as commented defence, as Gate 2 accepted; no test.

## [sonnet-worker] 2026-12-12 23:30 UTC · handoff
Files: crates/lanmixer-dsp/src/mixer.rs, mod tests only (one hunk, in run_for_a_generation_the_renderer_is_not_bound_to_rebinds).
Change: the second callback is 64 frames (128 samples, inside assert_no_alloc); after it the test asserts current_gain() == target_gain() ("the strip jumped, no ramp") and current_gain() equals that of a fresh ChannelStrip after reset_to(quiet). Existing assertions kept.
Result: the test passes.
Mutant (delete self.strip.reset_to(..) in the Run guard, keep renderer.bind(g)): fails on the new assertion: "assertion left == right failed: the strip jumped, no ramp  left: [0.76, 0.76]  right: [0.1, 0.1]". Reverted; the diff holds only the test change.
Unmet: nothing; workspace checks are ticked on the PR head.

## [orchestrator] 2026-12-13 00:11 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
