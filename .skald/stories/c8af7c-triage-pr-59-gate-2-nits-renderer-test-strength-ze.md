---
title: "Triage: PR #59 Gate 2 nits (renderer test strength, zeros-past-W doc bound)"
status: "done"
rank: 540
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T02:43:23Z"
updated_at: "2026-12-13T00:22:52Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Test code and one doc line in `crates/lanmixer-dsp`; `render.rs` production code does not change. Items keep their original numbers.

1. **Fade audio in the watermark tests.** `crates/lanmixer-dsp/src/render.rs`, `watermark_cycles` (tests, line 1766): the fade block `rep2` is checked for levels only. When `!rep2.fault`, also check the audio: for each fade frame `k` in `0..rep2.render_frames`, with `P_k = rep2.r + rep2.phi + rep2.rho·k`, if the frame's window lies wholly below the published `W` (`floor(P_k) + H < W`, `H = rep2.h`, `W` = the value stored to `write_index` for that block), assert `|out[k][c] − 0.5·level_k/96| ≤ tol` on both channels (the input is DC 0.5). This runs for `lie = 0` (every frame is checked) and `lie < 0` (the frames that read zeros past `W` are skipped). Choose `tol` from a measurement: print the worst deviation of the unmutated code, set `tol` at no more than 10 times it, and say both numbers in the handoff.
   Mutants, both in `SlotRenderer::process`'s defence branch (`(limit, Some(w))`, line 1333) and both judged by `a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting`: (a) `Some(self.ring_pos)`; (b) `Some(w − 1)`. Each must fail the new assertion. If (b) survives because the frames it changes are all skipped, narrow the skip rule to `floor(P_k) + H < W` exactly as written and report the deviation it produces.
2. **Gap latch on an entry that directly follows the fade block.** In `gap_latched_before_a_rebuffer_is_relatched_at_the_reprime` (line 1879) the block after the re-buffer fade is `h.block(0)`, a silent block (`n == 0`), which clears the latches by the second half of `if plan.refill_history || n == 0` (line 1144). Add a second test, `gap_latched_in_the_fade_block_is_dropped_by_a_direct_reprime`, with the same set-up, in which the block right after the `Cause::Rebuffer` block already has the fill at the new target, so that block itself is `Cause::Primed` (no silent block between). Push the frames to the target with the first block after the fade (the target is `h.ren.clock().target_frames().max(611)` after the fade block). Assert that block's cause is `Primed` and the same level checks as the existing test (fade-in, then the gap's fade-out ending one frame before its first window, `render_faults == 0`). If the PLC needs one Priming block before it can exit (the direct entry cannot be made), say so in the handoff with the block causes seen, and close the item: do not change `render.rs`.
   Mutant: `if plan.refill_history || n == 0` to `if n == 0`. It must pass the existing test and fail the new one.
3. **Fault skip.** `forced_seek_backward_is_a_silent_counted_fault_then_a_reset` (line 1720): after the faulting block, assert that the backlog above `R` is still in the ring: `h.ren.ring_pos == h.ren.position().0.min(h.w)` and `h.ren.ring_pos < h.w`; and in the next block, `rep.r` equals the position after the fault (no raise to `W`).
   Mutant: in `fault()`, `self.skip_ring_to(self.r.min(w))` to `self.skip_ring_to(w)`. It must fail.
4. **"gain ≤ 2/F" wording: closed, already done.** 13ce22 reworded the module docs and the `process()` comment (the branch is a defence that accepts up to `H` frames); `grep -rn "2/F" crates/lanmixer-dsp docs/SPEC.md` is empty.
5. **Reopen first error: docs against the test.** `render.rs` module docs (lines 84-91) say the first PI error after a reopen without backlog is in `[−(H + 1), 0]` frames; `crates/lanmixer-dsp/tests/render_scenarios.rs:506` allows `H + 2` (`raise_ms = (h + 2)/48`). Measure: print `pb.e_f` in frames for every `reopen_scenario(.., 0)` caller. If the worst is within `H + 1` frames, change the test to `pb.rep.h + 1`. If a case needs `H + 2`, keep the test and correct the module docs (and say which case and why in the handoff). Check the unit while there: `raise_ms` divides by 48, which is right only if `e_f` is in ms of a 48 kHz input; say what you found.
6. **`wrapping_add`: closed, already done** (fcf759; `render.rs:1195-1197`).

## Acceptance

- [x] Item 1: `watermark_cycles` asserts the fade audio; mutants (a) and (b) each fail `a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting`; the handoff gives the measured deviation and `tol`
- [x] Item 2: `gap_latched_in_the_fade_block_is_dropped_by_a_direct_reprime` exists and fails under `if n == 0`, or the item is closed with the block causes that show a direct entry cannot be made
- [x] Item 3: the two assertions are in `forced_seek_backward_is_a_silent_counted_fault_then_a_reset`; the `skip_ring_to(w)` mutant fails it
- [x] Item 5: the module docs and `render_scenarios.rs` state the same bound, backed by the measured worst `e_f`
- [x] `git diff dev -- crates/lanmixer-dsp/src/render.rs` changes only `mod tests` and doc comments
- [x] `cargo test -p lanmixer-dsp --locked` in debug and release; fmt, clippy `-D warnings`, doc `-D warnings`

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22: item 4 is partly done there. W_low now has a δ margin (SPEC §5.5.1), so the zeros-past-W branch is defence only; render.rs module docs, the process() comment and the new BlockReport::zeros_past_w probe say so. The B1 test now asserts the branch is never taken (incl. at the 2000 ppm clamp), and a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting exercises it via a W snapshot that trails the ring. Item 1's fade-audio assertion still applies to that new test.

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 6 moved to fcf759; the rest moves to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable): READY, items 1, 2, 3 and 5 remain; 4 and 6 closed as already done (13ce22, fcf759). Stays on 0.2.1: tests and a doc line only, `render.rs` production code is frozen by an acceptance item. Item 1 is re-aimed: since 13ce22 the B1 path never takes the zeros-past-W branch, so the two `zero_from` mutants are judged by the defence test (`lie = -12`), and the audio check skips frames whose window reaches the published W. Item 2: the existing N1 test has a silent block between the fade and the re-prime, which is why the `if n == 0` mutant survives; the new test needs a direct entry, and closes with a reason if the PLC cannot make one. Item 5: the worker measures and tightens the test or corrects the docs, whichever the measurement supports.

## [sonnet-worker] 2026-12-12 23:42 UTC · handoff
Files: crates/lanmixer-dsp/src/render.rs (mod tests only), crates/lanmixer-dsp/tests/render_scenarios.rs. render.rs production unchanged (git diff HEAD hunks are all in mod tests).
Item 1: watermark_cycles now checks the fade audio when !rep2.fault, per frame with floor(P_k)+H <= W (window's last input index is floor+H-1, per Asrc::input_needed, so the frame with floor+H == W reads only below W). Measured worst deviation of unmutated code over all cycles (39,764 samples): 1.49e-7; tol WATERMARK_AUDIO_TOL = 1e-6 (6.7x). Mutant (a) Some(self.ring_pos): killed, a_short_w_snapshot... fails ("fade frame 6 ch 0: 0.46875262 vs 0.46875"). Mutant (b) Some(w - 1): SURVIVES. Even with the skip rule at the narrowest (frames with floor+H == W are checked, the only ones whose last tap is W-1), the deviation under the mutant is at most ~4e-8 (f32 noise): the last kernel tap at the window edge has negligible weight. Finding: (b) is not distinguishable at audio level.
Item 2: gap_latched_in_the_fade_block_is_dropped_by_a_direct_reprime added; the block after the Rebuffer fade (pushed to max(target,611)) is Primed directly. Mutant `if n == 0` passes the existing test and fails the new one (fade-in frame 0: left 0).
Item 3: assertions added (ring_pos == position().0.min(w), ring_pos < w, next rep.r == position after fault). Mutant skip_ring_to(w) at fault(): fails (ring_pos assert).
Item 5: measured only caller with downtime 0 is (48000, 480): e_f = -31 frames (e_f is filtered, ms of a 48 kHz input: frames = e_f*48; the /48 is right for fs_in = 48 kHz only, the only rate used here). H = 32. Test changed to H + 1; module docs already said [-(H+1), 0], unchanged.
Results: cargo test -p lanmixer-dsp --locked debug and release pass.

## [sonnet-worker] 2026-12-13 00:13 UTC · handoff
Gate 2 fix round. CORRECTION of the earlier handoff: the claim that mutant (b) survives with "about 4e-8" deviation was wrong; the skip rule was hiding it (the window's last input index is floor(P_k)+H, Asrc::needed_end is one past it).
Item 1 reworked: the skip rule is dropped. watermark_cycles now computes the expected sample from the kernel for every fade frame: want = 0.5*level/96 * sum_{j<m}(r0[j] + a*(r1[j]-r0[j])), q0 and a as in asrc::render, m = min(2H, W - (r + floor(phi+rho k) + 1 - H)); and when rep2.fault it asserts silent output and zero levels. Measured worst deviation of unmutated code (46,080 samples, incl. the new w_lag = 30 run): 1.19e-7; tol 1e-6 (8x). Mutant (a) Some(self.ring_pos): killed (a_short_w_snapshot... and a_ring_short_of_a_lagging_w at "fade frame 6: 0.46875262 vs 0.46875"). Mutant (b) Some(w - 1): KILLED by a_short_w_snapshot... ("fade frame 92 ch 0: 0.020832539 vs 0.020833755"). a_short_w_snapshot... now also runs w_lag = 30: 0 faults, zeros_past_w in 30 of 30 cycles (asserted for both lags). Tol const and its comment moved above watermark_cycles' doc. BlockReport::zeros_past_w doc says "also set when the block then faults". a_ring_short_of_a_lagging_w asserts zeros_past_w each cycle. render_scenarios comment: "(filtered)" dropped, e_f is raw in Acquisition.
Tests: lanmixer-dsp lib 266 pass debug and release; clippy -D warnings, fmt, doc -D warnings clean.

## [orchestrator] 2026-12-13 00:22 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
