---
title: "Triage: analysis utilities Gate 2 round 3 tightening (d24d2d)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-antriage"
created_at: "2026-12-01T16:28:39Z"
updated_at: "2026-12-01T16:54:55Z"
---
## Requirements

Non-blocking findings from Gate 2 round 3 of PR #14 (analysis utilities, story d24d2d). Refs are `crates/lanmixer-testkit/src/analysis.rs` at 30abd83.

1. Tighten the notch pin: `NOTCH_BINS` = 13, 14, 15 still pass all tests. Move the pinning spur to `pk + 16` (same ±0.01 dB tolerance) so every widening ≥ 13 fails; re-run the mutation sweep (13, 14, 15, 16, 40, 108, 6, 11) and record results.
2. Doc: "dead output cannot pass an absolute threshold" is overstated — only exact zeros panic; a 1e-30-amplitude record returns ≈ −786 dB from `band_power_db`. Document that absolute-threshold callers must also assert `tone_level_db` of the fundamental.
3. Assert all input samples are finite (`is_finite`) in the four measurement functions; fix the misleading "all zeros" panic message for NaN input.
4. Document (or guard) that f64 amplitudes ≈ 1e-160 underflow power to −inf (unreachable from f32-derived data).

## Acceptance

- [ ] Items 1–4 done with tests; mutation sweep recorded in a note
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 16:54 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
