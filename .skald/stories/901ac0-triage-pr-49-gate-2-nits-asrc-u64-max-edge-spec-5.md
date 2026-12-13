---
title: "Triage: PR #49 Gate 2 nits (ASRC u64::MAX edge, SPEC §5.7 wording)"
status: "done"
rank: 440
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T21:17:32Z"
updated_at: "2026-12-12T22:26:18Z"
---
## Requirements

Non-blocking Gate 2 finding from PR #49 (0b18ec (Polyphase windowed-sinc resampler)). Rewritten at Gate 1 on 2026-12-12 against `dev` at 8277d17. Done in one PR with 017cf5, 03efa8, 8e90fc and 99844c. A doc note and test assertions only: no change to the behaviour of `asrc.rs`, no SPEC change.

Old items 1 and 2 were moved to fcf759 and old item 4 to 839bba; both are done and verified in the code: `drop_front` uses `to.saturating_sub(h.saturating_sub(1))` (`crates/lanmixer-dsp/src/asrc.rs` line 537) and `positions_near_u64_max_saturate_without_panic` (`crates/lanmixer-dsp/tests/asrc.rs` line 722) asserts that `next_input` never goes back. One item is left.

1. **Doc note on `Asrc`** (`asrc.rs`, the type doc at line 397): positions saturate at `u64::MAX` instead of wrapping. Once `R` has reached `u64::MAX` it no longer advances, `input_needed` returns 0 as soon as the window is full, and the output stays finite but carries no signal to rely on; the state is left only by `Asrc::reset`. Say that it cannot be reached in practice (2^64 frames is about 3 million years at 192 kHz) and that the guard exists so that a corrupt index cannot panic the render thread.
   The original finding said the output there is silence. Check it before writing: if the outputs of the blocks after saturation are all exactly 0.0, say "silence" and assert it; if not, keep "finite, not meaningful" and assert only finiteness (already asserted).
2. **Pin what the note says** in `positions_near_u64_max_saturate_without_panic`: after the "blocks at MAX" run and after each "blocks from near MAX" run, assert `a.input_needed(BLOCK, 2.0) == 0` and `a.position().0 == u64::MAX`; then `a.reset(&k, 1000, 0.0)` and assert `a.position() == (1000, 0.0)`, `a.input_needed(BLOCK, 2.0) > 0`, and that one `process` call with that many frames succeeds. If the first assertion does not hold as written (the window may need one more block to fill), assert what does hold and make the doc note match; the note must not claim more than the test shows.

## Acceptance

- [x] `cargo test -p lanmixer-dsp --test asrc positions_near_u64_max_saturate_without_panic` passes with the assertions of item 2
- [x] Every statement of the new doc note is asserted by that test (the handoff note maps each sentence to its assertion), including "silence" if the note says it
- [x] `git diff dev -- crates/lanmixer-dsp/src/asrc.rs` has doc-comment lines only
- [x] `cargo doc -p lanmixer-dsp --no-deps` builds without a new warning
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 1-2 moved to fcf759, item 4 to 839bba; item 3 moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch: APPROVE, rewritten. Stays on 0.2.1.
- Items 1, 2 and 4 went to fcf759 and 839bba (done); checked in the code (`drop_front` line 537, the monotonicity assert in the test).
- Item 3 (doc note on `Asrc` at R = u64::MAX) is still open. The finding's claim "outputs silence" is not verified by any test, and with R stuck the output is not obviously zero. So the requirement is: the note says only what the existing saturation test is extended to assert; "silence" only if asserted. No behaviour change, so no release risk.
- Size: small (a doc paragraph and a few assertions).

## [sonnet-worker] 2026-12-12 21:57 UTC · handoff
Files: crates/lanmixer-dsp/src/asrc.rs (doc paragraph on `Asrc`, doc-comment lines only), crates/lanmixer-dsp/tests/asrc.rs (`positions_near_u64_max_saturate_without_panic`, +21 lines).
Silence check (as the story required): a block rendered by `process` with the 0 frames `input_needed` asks for, at R = u64::MAX, is exactly 0.0 in every sample, in the "blocks at MAX" run and in all three "blocks from near MAX" runs (probed with a 9.0 prefill; all 4 cases gave [0.0, 0.0] for first and last frame). The note therefore says "silence" and the test asserts it. Mechanism: the window start is beyond the buffered frames, so `render` falls back to `[0.0; 2]`.
Note-to-assertion map (closure `saturated`, called after the "blocks at MAX" run and after each "blocks from near MAX" run, on a clone so the caller's next_input monotonic check is undisturbed):
- "R no longer advances once at u64::MAX": position().0 == u64::MAX before and after the extra block.
- "input_needed returns 0": assert_eq!(a.input_needed(BLOCK, 2.0), 0).
- "blocks rendered from there are exactly silent": out == [0.0, 0.0] for every frame.
- "only reset leaves that state": after reset(&k, 1000, 0.0): position() == (1000, 0.0), input_needed > 0, one process call with that many frames succeeds and is finite.
- "cannot be reached in practice" and "guard so a corrupt index cannot panic": rationale, not asserted (the test itself runs the saturated path without panic).
Results: `cargo test -p lanmixer-dsp --test asrc` 17 passed, 1 ignored (timing); `RUSTDOCFLAGS="-D warnings" cargo doc -p lanmixer-dsp --no-deps` clean. Item 2 assertion held as written (no extra block needed). Workspace gates run once for the PR; see the final gate commit.

## [sonnet-worker] 2026-12-12 22:13 UTC · handoff
Gate 2 fix. Doc note reworded: "Once R has reached u64::MAX it no longer advances. Once the window is full (at most one more block, which can still take up to H - 1 frames and render signal), input_needed returns 0 and the blocks rendered are exactly silent; only reset leaves that state."
Updated sentence-to-assertion map (test positions_near_u64_max_saturate_without_panic):
- "R no longer advances once at u64::MAX": position().0 == u64::MAX in `saturated` (before and after its extra block) and after each near-MAX run.
- "at most one more block, which can still take up to H - 1 frames": right after seek(u64::MAX), `input_needed(BLOCK, 2.0) > 0`, then one `run` block (which feeds input_needed frames and checks next_input/finite); `check` bounds input_needed by 2*BLOCK + 2*H.
- "input_needed returns 0 once the window is full": `saturated` asserts input_needed == 0 after that first block, after the 2 blocks at MAX, and after each near-MAX run.
- "blocks rendered are exactly silent": `saturated` renders a block and asserts every frame == [0.0, 0.0], in the same three places.
- "only reset leaves that state": reset(1000, 0.0) then position == (1000, 0.0), input_needed > 0, one process call succeeds.
- Rationale sentences (not reachable in practice, guard against panic): not asserted.

## [orchestrator] 2026-12-12 22:25 UTC · review
Gate 2 (Fable, PR #164): round 1 CHANGES REQUIRED (901ac0 doc note overstated saturation), round 2 APPROVE at 5cd40af; mutants re-checked by the reviewer. 99844c item 2 was reworded to the reviewer's narrow-mutant text (Fable's wording, orchestrator-approved). CI green on 5cd40af (all 10 checks).
