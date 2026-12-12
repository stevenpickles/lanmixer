---
title: "Triage: PR #151 Gate 2 nits (dcf2fb pre-lock refill: H3 size bound, seam, loaded-run wording, fs_in assert, SPEC wrap)"
status: "done"
rank: 470
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T20:27:49Z"
updated_at: "2026-12-12T23:04:24Z"
---
## Found by

Gate 2 of dcf2fb (PR #151), findings 1 to 4, 6 and 7; see its review note.

## Requirements

Tests, doc comments and SPEC wording only; no change of behaviour. Checked against dev at 644bb14. All five filed items are still open; d0e2a9 and 10ae96 did not touch them. d0e2a9 left the H3 residual in place (a pre-lock target rise in Streaming is not bounded: human decision d0e2a9 Q1, SPEC §5.6.3 Limits (3c)), so item 1 keeps its meaning.

1. **H3 size bound** (`crates/lanmixer-dsp/tests/clock_sim/prelock_hold.rs`, `measure` and `hold_checks`). Today a seed of H3 over the clamp allowance passes if the cause matches (`streaming_rise_residual`), whatever its size.
   * Add `Measured::streaming_rises_ms`: the sum of `target_ms` rises over blocks that started in Streaming, later than the last pre-lock re-prime's Primed block, before the first lock, with `fs_in` unchanged (0 without a pre-lock re-prime).
   * Add a constant `CLAMP_RATE_MS_PER_S: f64 = 2.0` (the acquisition clamp, 2000 ppm, as ms of fill per second). Write it as a literal with a comment; do **not** derive it from `ACQ_CLAMP`, or the mutant below cancels out.
   * In the `residual` branch of `hold_checks`, keep the cause check and add `Check::le` on `at_clamp_s − base.at_clamp_s − streaming_rises_ms / CLAMP_RATE_MS_PER_S` against `CLAMP_EXTRA_S` (2.0 s). It applies to every judged H3 run.
   * Add "Streaming rises after re-prime ms" and "allowance s" columns to the residual table, and update the module doc's H3 bullet.
   * Dev today (Gate 1 ran `full_prelock_hold`): six residual seeds. Seeds 10, 14, 17, 18, 19: 5.95 to 5.96 s over the no-hold run, one rise (at the 40 ms hold; about 15 ms by the target rule, so an allowance of about 9.5 s). Seed 13: 9.27 s, two rises (about 30 ms, about 17 s). The rise sizes are Gate 1's inference, not a measurement: the new column prints them. If a seed fails on unchanged product code, do not add margin: record the figures in a note and stop on this item.
   * Mutant M1: `ACQ_CLAMP` 2000e-6 → 1000e-6 in `clock.rs`. On dev it leaves the cause check passing while seeds 10, 14, 17, 18, 19 sit 10.29 to 10.37 s over the no-hold run; the new check must fail in those seeds (10.3 s against about 9.5 s; TH-6 also fails there by 0.07 to 0.10 s, which is not the evidence). If it does not fail because the printed rises are larger than inferred, report the figures in a note and do not tune the check to the mutant.
   * SPEC §7 M1 item 5 (the "pre-lock hold run" text, about line 4766) and the B.1 "Pre-lock refill" row: one clause that the H3 residual is bounded by 2.0 s plus the rises at 2 ms/s.
2. **Test seam.** `SlotClock::with_prelock_refill` (`clock.rs` about line 2139): add `#[doc(hidden)]` (its doc comment already says it is a test seam). In SPEC Appendix B.1, "Pre-lock refill" row, name `SlotClock::with_prelock_refill(false)` as the seam of the simulation's rule-off runs, which the server never calls.
3. **Loaded-run wording**, now that a71b96's batch has run (300 loaded runs on A; its notes on this story and the orchestrator's note of 2026-12-09). Two places: `CONTRIBUTING.md` (about lines 218-223, "Before the first lock, a hold that underruns ... in be2d1b's batch") and the `tone_gap_limit` doc comment in `crates/lanmixer/tests/server_runtime.rs` (about lines 376-383, "The three kinds of over-limit gap ..."). Each must:
   * state the measurement, not a prediction: in a71b96's batch 50 attempts with a counted re-buffer under a sender pause or monitor overshoot of 10 ms or more had a `restart (n)` gap within its limit; be2d1b's batch had the chain that failed 2 of 200 runs;
   * not say or imply that chains no longer occur: 3 of a71b96's 300 runs had a chain with no starved sender. Runs 2 (110 ms against 80 ms) and 124 (216 gaps, passed under a `restart (1)` limit) followed a fill-bound re-prime on a wrong fill reading (story 10ae96, SPEC §5.6.3 Limits (2); not reproduced in `clock_sim`, origin open). Run 21 (90 ms against 80 ms, no re-buffer) was before the first lock (story 21ec31);
   * keep the d89766 sentence as it is.
4. **`fill_last` on an `fs_in` change.** In `prelock_refill_ends_at_the_first_lock` (`clock/tests.rs`), add a third case beside "device reopen" and "new generation": a `locked()` rig whose last update set `fill_last`, then `fs_in = 96_000` and one block that starts in Streaming and ends in Priming (`Cause::Reset`); assert `g.clock.fill_last == None` with the message "fs_in change". Mutant M4: delete `self.fill_last = None;` from the `rate_change` arm of `pre_block` (about line 2371). It passes all 98 `clock::` unit tests on dev today; the new assertion must fail on it.
5. **SPEC re-wrap, as the first commit of the PR, on its own** (so the line numbers below hold and the diff is checkable). Re-wrap these prose lines of `docs/SPEC.md`, all over 80 columns, at the width of their paragraph (at most 78): 1903, 1940, 2024, 2078, 2510, 2661, 2928, 2978, 3022, 3068, 3111, 3232, 3274, 3313, 3902, 3904, 4658, 4695, 4708, 4733, 4741, 4766, 4811, 4812. This covers what dcf2fb, 3c5627 (4d3693 item 6) and d0e2a9 added. Leave tables, code blocks and the file tree alone. No word changes in that commit.

## Acceptance

- [x] Gate 1 decision
- [x] Item 5: the re-wrap commit changes no word (`git show <commit> --word-diff=porcelain -- docs/SPEC.md | grep -E '^[+-][^+-]'` prints nothing) and none of the 24 listed lines is over 80 columns
- [x] Item 1: `cargo test --release --locked -p lanmixer-dsp --test clock_sim full_prelock_hold -- --ignored --nocapture` passes 20 of 20 on H3 with the new check; the residual table prints the rises and the allowance for seeds 10, 13, 14, 17, 18, 19
- [x] Item 1: the new check fails in seeds 10, 14, 17, 18, 19 on mutant M1 (`ACQ_CLAMP = 1000e-6`; run once, reverted, the failing rows quoted in the handoff)
- [x] Item 1: SPEC §7 M1 item 5 and the B.1 "Pre-lock refill" row state the bound
- [x] Item 2: `with_prelock_refill` is `#[doc(hidden)]`, B.1 names it, and `cargo doc --workspace --no-deps --locked` passes without warnings
- [x] Item 3: both texts cite a71b96's batch, name the chains that remain with stories 10ae96 and 21ec31, and no longer present the outcome as a prediction
- [x] Item 4: the "fs_in change" assertion passes and fails on mutant M4 (the `fill_last` clear deleted from the `rate_change` arm; run once, reverted)
- [x] The `clock_sim` default set and the full pre-lock sets (`full_prelock_hold`, `full_prelock_render_stall`) pass; `cargo fmt --check`, clippy with `-D warnings`, `cargo test --workspace --locked` pass
- [x] CI green

## [opus-worker] 2026-12-09 00:51 UTC
a71b96 R5 outcome for item 3 (300 loaded whole-binary runs on A at f0efa7f; details in the note on dcf2fb and in a71b96's handoff): **refuted by the criterion, with a qualification.** 51 attempts with a counted re-buffer under a sender pause or monitor overshoot of 10 ms or more had a `restart (n)` gap within its limit (gaps 10 to 100 ms, limits 117.4 to 618.7 ms), which supports "now ends in a counted re-buffer, so its `n` already gets the priming term". But block 1 had two over-limit `chain` gaps (run 2: 110 ms against 80 ms, `chain (48 underruns)`, `rebuffers 2`; run 21: 90 ms against 80 ms, `chain (18 underruns)`, `rebuffers 0`), both with no starved sender (worst pause 14.0 and 6.2 ms) and after a render-side fill jump, filed as 10ae96. For the rewording: the `CONTRIBUTING.md` sentence ("gives `restart (n)` with the priming term instead of the chain that failed 2 of 200 loaded runs") is supported for the starved-sender case, but neither it nor the `tone_gap_limit` doc comment should imply that over-limit chains no longer occur; 10ae96 names the case that remains. The loaded A of this batch starved the sender less than be2d1b's did (30 to 33 s per run against 40 to 78 s).

## [orchestrator] 2026-12-09 00:59 UTC
From a71b96's Gate 2: run 124 (block 2) is a disguised chain like run 2 (216 gaps, 2 re-buffers, passed under the `restart (1)` limit). The 51 "restart within limit" attempts are 50 plus that one; the chain after a re-buffer (over-limit or hidden) occurred in 2 of 300 runs (2, 124); with run 21's over-limit chain, 3 of 300. See 10ae96.

## [fable] 2026-12-12 22:39 UTC · decision
Gate 1 (Fable), 2026-12-12, against dev at 644bb14: APPROVE as rewritten. Stays on 0.2.1: tests, doc comments, one `#[doc(hidden)]` attribute and SPEC wording; nothing in the render path changes.

Each nit against the current code:
1. H3 size bound: open. Gate 1 ran `full_prelock_hold` on dev: 20 of 20 pass, six residual seeds (10, 14, 17, 18, 19 at 5.95 to 5.96 s over the no-hold run; 13 at 9.27 s). The filed formula holds with the 2.0 s allowance as the only margin, so no further margin is given. The mutant in the filed acceptance ("the re-prime leaves the fill short") has no one-line form, so it is replaced by `ACQ_CLAMP` halved, which Gate 1 ran: the cause check still passes and the five seeds sit 10.29 to 10.37 s over, against an allowance of about 9.5 s if the rise there is the 15 ms the target rule gives (inferred; the new column will print it). The rate in the new check must be a literal, or the mutant cancels out.
2. Seam: open (`#[doc(hidden)]` absent, B.1 does not name it).
3. Loaded-run wording: open, and a71b96 has run, so the "or update it after a71b96" branch applies. The texts must give the measurement (50 attempts; run 124 was the 51st and is a hidden chain) and name the chains that remain: runs 2 and 124 (10ae96, done, not reproduced, origin open) and run 21 (21ec31, ready).
4. `fill_last` on an `fs_in` change: open; deleting the clear passes all 98 `clock::` unit tests.
5. SPEC wrap: open and larger than filed. 24 prose lines are over 80 columns in §5.5.2 to §7 M1 item 5 (up to 1261 columns), from dcf2fb, 3c5627 and d0e2a9. One wrap-only commit covers them all, including 4d3693 item 6's SPEC part. The two over-long `clock.rs` doc lines belong to b0e910 and are not included.

Finding 3 of the Gate 2 review (the handoff's "not the Stalled one" is an inference for the loaded runs) needs no change: it is about a note, not a file.

Mutant logs: orchestrator's scratchpad `g1-triage-clock-mut`. Remaining size: one sim check with two table columns (about 40 lines), one attribute, one assertion, two reworded paragraphs, three SPEC clauses and the wrap commit.

## [sonnet-worker] 2026-12-12 22:55 UTC · handoff
Handoff (sonnet-worker). No behaviour change; the only clock.rs edit is `#[doc(hidden)]` on `with_prelock_refill`.

Commits: e0104e7 SPEC wrap only (word diff empty; the 24 lines and the rest of their paragraphs wrapped at <= 78 columns), then the code commit b1967c2.

Files: `docs/SPEC.md` (wrap; §7 M1 item 5 and B.1 "Pre-lock refill" row: the H3 residual bound 2.0 s + rises at 2 ms/s, and the seam `SlotClock::with_prelock_refill(false)`), `crates/lanmixer-dsp/tests/clock_sim/prelock_hold.rs` (`Measured::streaming_rises_ms`, literal `CLAMP_RATE_MS_PER_S = 2.0`, `clamp_beyond_rises`, new `Check::le` in the residual branch, two new table columns, module doc), `crates/lanmixer-dsp/src/clock.rs` (attribute), `CONTRIBUTING.md` and `crates/lanmixer/tests/server_runtime.rs` (a71b96 measurement, remaining chains runs 2, 124 -> 10ae96, run 21 -> 21ec31; d89766 sentence kept), `crates/lanmixer-dsp/src/clock/tests.rs` (`fs_in change` case in `prelock_refill_ends_at_the_first_lock`).

Results (release): `full_prelock_hold` passes, 20 of 20 on H3 with the new check. Residual table (rises are the printed sums, not Gate 1's inferred 15 ms):
* seeds 10, 14, 17, 18, 19: at clamp 5.95 to 5.96 s, rises 10.00 ms, allowance 7.00 s (the clamp excess is 5.95 to 5.96 s over the no-hold run, so margin about 1.0 s);
* seed 13: 9.50 s, rises 20.00 ms, allowance 12.00 s.
`full_prelock_render_stall` passes. Default clock_sim and pipeline_sim sets, fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass.

Mutant M1 (`ACQ_CLAMP` 1000e-6), run once and reverted: the new check fails in exactly seeds 10, 14, 17, 18, 19 ("at acq clamp - no holds - rises after the last re-prime at 2 ms/s (s)": 5.37, 5.36, 5.29, 5.35, 5.36 against <= 2.0; i.e. about 10.3 s over minus 5.0 s of rises). TH-6 also fails there (15.07 to 15.10 s), which is not the evidence. The mutant is killed; the rises are 10 ms rather than the inferred 15 ms, and no bound was tuned.
Mutant M4 (delete `self.fill_last = None;` in the `rate_change` arm of `pre_block`), run once and reverted: "fs_in change" fails (left: Some(1235.0)).

Unmet: CI (acceptance 10).

## [orchestrator] 2026-12-12 23:03 UTC · review
Gate 2 (Fable, PR #165): APPROVE; the reviewer re-ran the unit mutants and the release full_prelock_hold with ACQ_CLAMP halved (killed at 5.3 against 2.0); the wrap commit changes no word; clock.rs has only #[doc(hidden)]. CI green on 71e1490 (all 10 checks). Non-blocking findings filed as a3e6f1 (not on 0.2.1).
