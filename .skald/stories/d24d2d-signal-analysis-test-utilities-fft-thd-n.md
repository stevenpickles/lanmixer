---
title: "Signal-analysis test utilities (FFT, THD+N)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-analysis"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T16:04:42Z"
---
## Requirements

Dev-only crate or test-support module with windowed FFT, THD+N measurement over a band,
tone generators, and alias/imaging measurement, used by DSP acceptance tests.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] THD+N of an f64 997 Hz sine at −1 dBFS, fs 48 kHz, N = 2^16 measures ≤ −140 dB
- [ ] Sine plus one harmonic at −60, −80, −100 dBc measures within 0.5 dB; sine plus seeded white noise of known in-band power within 0.5 dB
- [ ] Band limits honoured: a 30 kHz component at fs 96 kHz is excluded from 20 Hz–20 kHz THD+N, and `tone_level_db` reports it within 0.1 dB
- [ ] `tone_level_db` accurate to ≤ 0.01 dB for non-bin-centred tones 20 Hz–20 kHz (needed for TH-3)
- [ ] FFT self-test against a naive DFT (N = 64) and Parseval
- [ ] New "Signal analysis" section in CONTRIBUTING before "Local checks": method, minimum N, f32-input noise floor, and not calling analysis inside `assert_no_alloc`

## Gate 1 decisions (Fable)

1. Match S4's method exactly: f64 FFT, N a power of two ≥ 2^16; 7-term Blackman-Harris window; fundamental = peak bin near nominal; notch ±12 bins; THD+N = 10·log10(Σ|X|² in 20 Hz–20 kHz outside notch ÷ Σ|X|² inside notch). Keep the −140 dB self-test.
2. FFT: hand-written iterative radix-2 f64 in the module; no dependency, no manifest or `Cargo.lock` change; cargo with `--locked`.
3. API: `sine(fs, freq, amp, n) -> Vec<f64>`, `multi_tone`, `to_f64(&[f32])`; `Spectrum::new(&[f64], fs)`; `thd_n_db(signal, fs, f0, f_lo, f_hi)`; `tone_level_db(signal, fs, f)` (dBFS, amplitude 1.0 sine = 0 dB); `band_power_db`; `max_spur_db(signal, fs, f_lo, f_hi, exclude: &[f64])` for TH-4.
4. The module may allocate; it must not depend on any workspace crate.
5. CONTRIBUTING: edit only the new section (CI story 01a000 edits "Local checks"/"CI checks").

## Out of scope

- TH-1..TH-4 tests themselves (0b18ec), limiter/integration tests, sharing code with `spikes/`.

## [fable] 2026-12-01 16:04 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.
