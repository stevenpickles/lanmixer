---
title: "Triage: analysis utilities Gate 2 round 3 tightening (d24d2d)"
status: "done"
rank: 80
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-antriage"
released: "0.1.0"
created_at: "2026-12-01T16:28:39Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking findings from Gate 2 round 3 of PR #14 (analysis utilities, story d24d2d). Refs are `crates/lanmixer-testkit/src/analysis.rs` at 30abd83.

1. Tighten the notch pin: `NOTCH_BINS` = 13, 14, 15 still pass all tests. Move the pinning spur to `pk + 16` (same ±0.01 dB tolerance) so every widening ≥ 13 fails; re-run the mutation sweep (13, 14, 15, 16, 40, 108, 6, 11) and record results.
2. Doc: "dead output cannot pass an absolute threshold" is overstated — only exact zeros panic; a 1e-30-amplitude record returns ≈ −786 dB from `band_power_db`. Document that absolute-threshold callers must also assert `tone_level_db` of the fundamental.
3. Assert all input samples are finite (`is_finite`) in the four measurement functions; fix the misleading "all zeros" panic message for NaN input.
4. Document (or guard) that f64 amplitudes ≈ 1e-160 underflow power to −inf (unreachable from f32-derived data).

## Acceptance

- [x] Items 1–4 done with tests; mutation sweep recorded in a note
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 16:54 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-antriage] 2026-12-01 16:59 UTC · handoff
Items 1-4 done in crates/lanmixer-testkit/src/analysis.rs plus CONTRIBUTING "Signal analysis".
1. Pin spur moved to pk+16 (test renamed spur_16_bins_from_f0_is_measured_at_2_16), tolerance 0.01 dB.
2. Silence docs: only exact zeros panic; absolute-threshold callers must also assert tone_level_db of the fundamental. Test near_silence_does_not_panic_so_callers_must_check_tone. NOTE: a 1e-30 sine measures about -600 dB from band_power_db, not the -786 dB in the finding; docs say -600 and say the exact figure varies.
3. Spectrum::measure asserts every sample is finite (message names the index and value); all-zeros message reworded. Test non_finite_samples_panic_with_clear_message covers NaN/inf in all four functions and checks all-NaN is not reported as zeros.
4. Underflow documented plus test. NOTE: the finding says ~1e-160 gives -inf; measured: 1e-160 is subnormal and reads -3200 dB (precision lost), 1e-170 underflows to zero and panics as zero power. Docs and test reflect that. No guard added.

Mutation sweep (NOTCH_BINS value, analysis tests failing out of 24, with the failing tests):
| NOTCH_BINS | failures | tests |
| 13  | 1 | spur_16_bins |
| 14  | 1 | spur_16_bins |
| 15  | 1 | spur_16_bins |
| 16  | 1 | spur_16_bins |
| 40  | 1 | spur_16_bins |
| 108 | 2 | spur_16_bins, close_in_spur_blind_zone_is_pinned |
| 6   | 7 | close_in_spur_blind_zone, thd_n_band_inside_notch_panics, dc_offset, out_of_band_component, thd_n_floor_of_f64_sine, max_spur_all_excluded_panics, max_spur_finds_alias |
| 11  | 1 | close_in_spur_blind_zone_is_pinned |
| 12  | 0 | baseline passes |
Every widening >= 13 fails at least one test. NOTCH_BINS reverted to 12, confirmed via git diff.

Verified with --locked: fmt --check, clippy -D warnings, test (debug and release), doc -D warnings all clean (pre-existing unused-dependency manifest warnings only).

## [sonnet-antriage] 2026-12-01 17:06 UTC
Gate 2 fixes: every measurement now panics on zero/subnormal/non-finite power (thd_n_db checks notch and residual) and on a non-finite result, so no -inf or +inf is returned; tests at 1e-158, 1e-163, 1e-170 and 1e298 for all four functions. Underflow bullet rewritten (no 'around 1e-160'), garbled doc line fixed, review chatter removed, index asserted for all four non-finite tests, max_spur_db doc updated. NOTCH_BINS 13 and 40 still fail spur_16_bins; reverted to 12. fmt/clippy/test debug+release/doc clean with --locked.

## [fable] 2026-12-01 17:11 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Exhaustive amplitude sweep: no ±inf/NaN returned anywhere; legitimate uses (f32 -110 dBc alias, -150 dBFS tone, silent alias band) intact; notch mutations still caught; CI green on d9b7d6b. Accepted as-is (pessimistic or cosmetic): partial-overflow max_spur_db at >=1e150 reads high; double-space in check_power message; Silence bullet wording; 1e-150 pin only on tone_level_db.
