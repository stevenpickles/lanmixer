---
title: "SPEC follow-ups: post-re-phase TH-7/TH-10 exclusion, pause/resume bound"
status: "done"
rank: 170
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec"
released: "0.1.0"
created_at: "2026-12-01T19:28:19Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

SPEC follow-ups from PR #44 (e103f6) Gate 2 targeted check (Fable), on the re-phase-with-provisional-phase rule (human decision option b):

1. §5.11 "after lock": a provisional-phase overwrite after a re-phase injects a one-off fill step (up to ~0.6 ms at p99) that the tracking loop works off at 8 ppm/s — roughly 70 ppm peak trim over ~15–20 s. That breaks TH-7 (±8 ppm) and can break TH-10 (±0.5 ms) as written. Add a post-re-phase exclusion window (or scope) for TH-7/TH-10, define when it ends, and mark it provisional in B.1 (validated by a24577).
2. §7 M1 pause/resume run: define the measured point as "first audible frame of the new timeline"; for the `RESET_STREAM` variant loosen the bound to `target_ms` + two render periods (zero-jitter hand calc lands exactly on +1 period), or mark it provisional.
3. §5.6.2 cost text: state the ~70 ppm, 15–20 s transient and that 0.6 ms is the p99 jitter budget, not a hard maximum.

## Acceptance

- [x] Items 1–3 applied; B.1 rows updated; note added on a24577 with the final wording

## [claude] 2026-12-01 19:52 UTC · decision
Gate 1: Fable-authored follow-up from PR #44 targeted check; treated as pre-reviewed (PLAN §3).

## [claude] 2026-12-01 19:52 UTC · context
Also decide (from PR #45 Gate 2): an EndOfStream arriving after a re-buffer is latched/complete discards the whole buffered tail (~70 ms in probe) because Priming+EOS discards before at then Idle. Should a re-buffered Priming play out to at instead? Update §5.3.4/§5.5.3 accordingly.

## [opus-spec] 2026-12-01 20:03 UTC · handoff
Done. Only docs/SPEC.md and story files changed. §4.D, §5.4 and §5.8 are untouched (checked with git diff hunks), and TH IDs and headings are unchanged. Line numbers below are post-change.

SPEC changes
- §5.3.4 Priming row (1027): exception for a Priming entered by a re-buffer.
- §5.5 per-block order step 6 (1258-1259) and §5.5.2 re-buffer paragraph (1370-1371): point to the final-segment exit.
- §5.5.3 (1427-1470): EOS and Reset bullets now refer to the exception. New bullet "Final segment after a re-buffer" (1442-1470).
- §5.6.2 re-phase cost text (1614-1650): states that 0.6 ms is the p99 of the jitter budget, not a hard maximum. Adds the median and p99.9 figures, a step-response table and the TH-7/TH-10 consequence.
- §5.6.3 (1769-1772): "Priming, Stalled or Idle" bullet qualified for the new exit.
- §5.11 (2104-2134): "Post-re-phase window" for TH-7 and TH-10. The loss-free sentence now notes that those runs contain no re-phase.
- §7 M1 item 5, pause/resume run (2349-2380): measured points defined; asserts rebuffers == 0 and no underrun; bound target_ms + 2T in both variants, with the derivation.
- B.1: re-phase row cost text updated (2543); new provisional row for the window (2544).

Decision 1: post-re-phase window, validated by a24577
- Start: the datagram that re-phases the arrival DLL.
- End: 60 s of PI-updating render time after the first block that uses the overwritten phase. Frozen blocks do not count. A new re-phase replaces an open window.
- TH-8, TH-9, TH-11 to TH-14 and the reacquires, rebuffers and underrun counts are not exempt. The step cannot cause a re-acquire or re-buffer: the target does not depend on fill, and the fill trough is -0.27 ms at p99, inside the 1 ms floor margin.
- Loss-free runs contain no re-phase, so their reacquires == 0 and rebuffers == 0 assertions are unaffected.

Decision 2: the "~70 ppm over 15-20 s" figure is NOT confirmed
- Model: the deterministic §5.6.3 tracking PI with the error LPF, slew limit and anti-windup, plant d(fill_ms)/dt = 1000(d - δ), locked start, then a fill step. Results are identical for T_block 2.7, 10 and 21.3 ms.
- The slew limit acts in both directions, so the response is a slewed overshoot.
- 0.6 ms step: +84 ppm at 10.4 s, -52 ppm at 27 s, within ±8 ppm after 39 s; fill error within ±0.5 ms after 5 s.
- 0.45 ms step: +70 ppm (the review's peak), 26 s.
- 0.9 ms step (p99.9): +106 ppm, 55 s.
- Median step 0.09 ms: +23 ppm, 6 s.
- 60 s covers steps up to 0.935 ms.
- The SPEC states these figures instead of "15-20 s".

Decision 3: resume bound is target_ms + 2 render periods, in BOTH variants (Gate 2: the EOS variant also changed from +1T)
- Measured from the arrival of the first datagram of the new timeline to the first frame at or after the new Reset.at with a nonzero gain.
- Derivation: the exit is in the first block after the rebind block with avail >= target. The rebind block is the first block (EOS) or the old-tail run-out block (RESET_STREAM), and the next block is <= t0 + target - P + T. The completing burst arrives at (ceil(target/C) - 1)·P plus its extra delay, < target. So delay < target + T + the extra delay.
- With zero jitter the supremum is exactly target + T (the reviewer's hand calc), for both variants.
- Harness: a scratch Rust crate driving the merged PlcCore, with ideal DLLs, has_point a burst after t0, and prime_skip applied on the Primed exit. Over C {128, 480, 1024}, B {128, 480}, targets near and just above burst multiples, 50 block phases and 20 exponential-jitter seeds at the 0.6 ms p99 budget, the worst was target + 1.16T (both variants). With zero jitter the worst was target + 0.996T. For the run's 480/480 case the worst was target + 0.56T.

Decision 4: EOS after a re-buffer is a behaviour change (Gate 2 decision)
- A re-buffered Priming now plays out a final segment instead of discarding it.
- Applies to an EOS, or a same-generation Reset, at the front with at > R + φ. Once W >= at: Streaming from R with a fade-in, no prime_skip, no target or has_point requirement, loop frozen, play through to at, then Idle or Priming.
- Ends on leaving Priming or applying a Reset. A foreign Reset, or at <= R + φ, keeps the old behaviour.
- Rationale: a re-buffer is a latency adjustment inside a live timeline with R kept. Streaming and Concealing (check 1) already play a known final segment out. The old rule cut up to target + a burst (~70 ms in the probe).
- The fresh-Reset Priming (including the 1-frame EOS-marker timeline) is deliberately unchanged.
- Code follow-up: story ed78ef (backlog, epic:m1-core, release:0.1.0, model:opus, blocked by 68b97d) names the plc.rs change and its tests.

Notes added: a24577 (final wording and what to validate), 6e253b (consumer must not apply prime_skip on the new exit).

## [steven] 2026-12-01 21:00 UTC · decision
Human decision 2026-12-01: accept the 60 s post-re-phase TH-7/TH-10 exclusion for 0.1.0. The transient is about +84/-52 ppm for about 40 s at p99, and about 106 ppm for 55 s at p99.9. A post-M1 story will hide the phase correction from the loop (filed by the orchestrator).

## [steven] 2026-12-01 21:00 UTC · decision
Human decision 2026-12-01: confirm decision 4. A buffered tail after a re-buffer plays out (SPEC §5.3.4/§5.5.3; code story ed78ef).

## [opus-spec] 2026-12-01 21:00 UTC · handoff
Gate 2 round 1 fixes (PR #48). origin/dev was already merged (7e6a68a), so no new merge was needed. §4.D, §5.4 and §5.8 are untouched. Line numbers are after this commit.

BLOCKING
- B1, the window is now exercised:
  - TH-16 row (2205): the pause/resume run lasts at least 120 s.
  - §7 M1 pause/resume run (2380-2425): ≥ 120 s; TH-7 and TH-10 are asserted before the resume and from the window's end to the end of the run.
  - §5.11 "Report and stop" bullet (2150-2154): any seed still outside ±8 ppm or ±0.5 ms (e_f) at the window's end reports the step size, peak and settle time, then stops.
  - The validator is aa635f in §5.11 (2121-2123) and in B.1 (2583). The B.1 row also records the human acceptance and the post-M1 follow-up.
- B2: §5.6.3 Start of Streaming (1799-1802): the final-segment exit is not a Start of Streaming. It has no skip, no mode change and no loop-state reset; ρ comes from the held δ.
- B3: §5.11 window rules (2138-2145): a shift keeps the window, which stays open until the overwrite's 60 s have elapsed. It ends early only on a re-initialisation, and a new re-phase replaces it. A window that is never overwritten stays open until a replacement or a re-initialisation.

NON-BLOCKING
- N1 (2132-2136): the count starts at the first block that reads the DLL published by the overwrite; this can be in Priming.
- N2: the §5.6.2 table (1631-1640) has a filtered-e_f TH-10 column: 5.8 s and 10.9 s, about 28 s just above 0.9 ms. The raw trough is a separate column. §5.11 "Why 60 s" (2146-2149) gives the same figures. Re-checked with the model: 0.92 ms gives 28.4 s.
- N3 (2160-2161): the p99.9 trough is −0.49 ms, inside the 1 ms margin.
- N4 (2391-2399): the resume delay runs from the arrival t_k to t_j + k/fs_out, with the frame chosen by canonical position at or after Reset.at.
- N5 (2419-2422): the +0.56·T figure holds at targets of 1184-1283 frames; a target of 1921 gives +1.04·T.
- N6 (1463-1465): W < at lasts at most one block, because §5.3.3 sets at = W at push.
- N7 (1473-1474): the dip is the fade-out, silence to the end of that block, then the fade-in.

Stories
- ed78ef: requirements now ask for a distinct Cause::FinalSegment and four more tests (ordinary exit while W < at, EOS with a Reset queued behind it, at ≤ R + φ after a latched fade, run_random invariants).
- New 00a8b9, "Absorb re-phase correction outside the PI loop (fill offset)": backlog, epic:m1-core and model:opus, no release tag. Its blocker aa635f is named in the body, because `skald block` rejects it on this branch.
- Two human decision notes are recorded here (--as steven).
- The a24577 validation note is left for the orchestrator to move to aa635f.

## [fable] 2026-12-01 21:04 UTC · decision
Gate 2 round 2 (Fable): APPROVE. All round-1 items resolved; timeline fits (window ends ~90.2 s, ~30 s asserted in a 120 s run); no contradictions. Non-blocking: ba6bfb; aa635f items (rewrite validation note from current SPEC; confirm 'locked in this generation' does not force acquisition after a pause) to be added once aa635f is on dev.
