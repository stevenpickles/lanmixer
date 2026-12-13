---
title: "Triage: PR #63 Gate 2 nits (W_low test strength, SPEC wording)"
status: "done"
rank: 560
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T03:16:07Z"
updated_at: "2026-12-13T00:23:54Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Test code only, in `crates/lanmixer-dsp/src/plc.rs` and `render.rs` (`mod tests`). Items 4 and 5 were done in 839bba.

1. **The trim-clamp sweep must not use the constant it checks.** `plc.rs`, `w_low_covers_a_full_fade_at_the_trim_clamp` (line 1304): `dmax` is `W_LOW_DELTA_MAX_PPM·1e-6`, the constant `w_low_frames` sizes its margin with. Take it from the clock instead: `let dmax = crate::clock::ACQ_CLAMP;` (the acquisition clamp the constant's doc names), and add `assert_eq!(dmax, 2000e-6)` with a comment that the margin must cover the clamp the clock really applies.
   Mutant: `W_LOW_DELTA_MAX_PPM = 1000`. The sweep's `w >= need` must fail on its own (run only this test; `w_low_integer_form` fails too, which is expected).
2. **Zero-slack render configuration: closed, not done.** The `+ 1` and `div_ceil` mutants of `w_low_frames` are killed at unit level: `w_low_integer_form` pins the exact-product cases (614, 240, 8222) and the sweep requires `tight == 0`. A render-level zero-slack case needs the `Hand` fixture (fixed at 48 kHz to 48 kHz, B = 480, with 480, 611 and 96 written into `watermark_cycles`) parametrised over rate and block, for no further kill; and an off-by-one there would take the zeros-past-W defence, not a fault.
3. **The ring-short tests.** `render.rs` tests:
   * Rename `a_lying_w_within_h_still_faults` to `a_ring_short_of_w_still_faults` (W is honest there; the ring lacks frames below it) and assert `all` fades fault, not `any`. If some cycle does not fault, keep `any`, and report how many of the 30 do and why.
   * Give `watermark_cycles` separate arguments for the two things `lie` encodes now: `w_lag` (frames the published `W` trails the ring by; today `lie < 0`) and `missing` (frames taken from the ring below `W`; today `lie > 0`). Callers keep their behaviour: `(0, 0)`, `(12, 0)`, `(0, 8)`.
   * Add `a_ring_short_of_a_lagging_w_still_faults`: `w_lag = 12`, `missing = 20` at `eps = 400e-6`, 30 cycles. The ring is then 8 frames short of the published `W` while the fade would take the defence. Assert that every fade faults and none reports a rendered fade (`render_frames` and the levels as the existing fault path gives them).
   Mutant for the new test: in `SlotRenderer::process`, pass `Some(self.ring_pos)` (the end of what was popped) to `self.asrc.process` in place of `zero_from` when the defence was taken, so a short ring reads zeros instead of failing. The new test must fail; say in the handoff whether `a_ring_short_of_w_still_faults` survives it (expected: yes, the defence is not taken there).

## Acceptance

- [x] Item 1: the sweep uses `ACQ_CLAMP` and fails with `W_LOW_DELTA_MAX_PPM = 1000`
- [x] Item 3: `a_ring_short_of_w_still_faults` (renamed, `all`) and `a_ring_short_of_a_lagging_w_still_faults` pass; the new test fails under its mutant
- [x] `watermark_fade_with_positive_trim_stays_within_w` and `a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting` still pass unchanged in what they assert
- [x] `cargo test -p lanmixer-dsp --locked --lib` in debug and release; fmt, clippy `-D warnings`

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 4-5 moved to 839bba; the rest moves to 0.2.0.

## [fable] 2026-12-12 23:18 UTC · decision
Gate 1 (Fable): READY, items 1 and 3 remain; item 2 closed (the `+1` and floor mutants die at unit level, and a zero-slack render case would need the 48 kHz/480 `Hand` fixture parametrised for no further kill). Stays on 0.2.1: test code only. Item 1 uses `clock::ACQ_CLAMP` rather than a bare literal, so the test fails if either the margin constant or the clamp moves. Item 3 shares `watermark_cycles` with c8af7c item 1 (the fade-audio assertion): do c8af7c item 1 first, then split `lie`; the audio check applies when `!rep2.fault` only. An option not taken: asserting `zeros_past_w` is never set across the whole pipeline_sim set (no test reads that flag outside `render.rs`); worth a story if the defence is ever seen in the field.

## [sonnet-worker] 2026-12-12 23:44 UTC · handoff
Files: crates/lanmixer-dsp/src/plc.rs (w_low_covers_a_full_fade_at_the_trim_clamp uses crate::clock::ACQ_CLAMP with assert_eq!(dmax, 2000e-6)), crates/lanmixer-dsp/src/render.rs (mod tests: watermark_cycles(eps, cycles, w_lag, missing); callers (0,0), (12,0), (0,8); a_lying_w_within_h_still_faults renamed a_ring_short_of_w_still_faults and asserts all; new a_ring_short_of_a_lagging_w_still_faults, w_lag 12, missing 20, 30 cycles).
Item 1 mutant W_LOW_DELTA_MAX_PPM = 1000: the sweep fails alone ("48000->44100 B=1536: 1806 < 1807").
Item 3: all 30 cycles fault in a_ring_short_of_w_still_faults (so `all` holds). The new test asserts every one of 30 cycles faults; the reports show zeros_past_w = true (the defence branch is taken, then the shortfall below W faults), render_frames 96 as the fault path reports, silent output; so I did not assert !zeros_past_w. Mutant (Some(self.ring_pos) in place of zero_from in the defence branch): the new test FAILS; a_short_w_snapshot... fails too; a_ring_short_of_w_still_faults SURVIVES, as expected (defence not taken there).
Tests: lanmixer-dsp lib 262 pass debug and release.

## [sonnet-worker] 2026-12-13 00:13 UTC · handoff
Gate 2 fix: a_ring_short_of_a_lagging_w_still_faults asserts zeros_past_w each cycle; watermark_cycles asserts silent output and zero levels when the fade faults; BlockReport::zeros_past_w doc says it is also set when the block then faults.

## [orchestrator] 2026-12-13 00:23 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
