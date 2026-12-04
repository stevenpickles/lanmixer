---
title: "Signal-analysis test utilities (FFT, THD+N)"
status: "done"
rank: 60
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-analysis"
released: "0.1.0"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Dev-only crate or test-support module with windowed FFT, THD+N measurement over a band,
tone generators, and alias/imaging measurement, used by DSP acceptance tests.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] THD+N of an f64 997 Hz sine at −1 dBFS, fs 48 kHz, N = 2^16 measures ≤ −140 dB
- [x] Sine plus one harmonic at −60, −80, −100 dBc measures within 0.5 dB; sine plus seeded white noise of known in-band power within 0.5 dB
- [x] Band limits honoured: a 30 kHz component at fs 96 kHz is excluded from 20 Hz–20 kHz THD+N, and `tone_level_db` reports it within 0.1 dB
- [x] `tone_level_db` accurate to ≤ 0.01 dB for non-bin-centred tones 20 Hz–20 kHz (needed for TH-3)
- [x] FFT self-test against a naive DFT (N = 64) and Parseval
- [x] New "Signal analysis" section in CONTRIBUTING before "Local checks": method, minimum N, f32-input noise floor, and not calling analysis inside `assert_no_alloc`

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

## [sonnet-analysis] 2026-12-01 16:09 UTC · handoff
Implemented lanmixer_testkit::analysis (crates/lanmixer-testkit/src/analysis.rs); no new deps, Cargo.lock unchanged.
API: sine(fs,freq,amp,n), multi_tone(fs,&[(f,a)],n), to_f64(&[f32]), white_noise(seed,rms,n) (seeded uniform, splitmix64), fft(re,im), blackman_harris7(n), Spectrum::new(&[f64],fs) (+bin_hz/peak_bin/power), thd_n_db(sig,fs,f0,f_lo,f_hi), tone_level_db(sig,fs,f), band_power_db(sig,fs,f_lo,f_hi), max_spur_db(sig,fs,f_lo,f_hi,exclude). Levels: dBFS, amp 1.0 sine = 0 dB. Length must be a power of two (panics otherwise); use N>=2^16.
Method per Gate 1: f64 radix-2, periodic BH7 (Albrecht coefficients; a3=0.06592544638803; checked sum=1 and alternating sum ~6e-8), peak bin +-3 of nominal, notch +-12 bins. tone_level_db/max_spur_db sum power over +-5 bins (main lobe +-4) and normalise by N*sum(w^2), so no scalloping error.
Measured: THD+N floor f64 997 Hz -1 dBFS fs48k N=2^16 = -165.0 dB (f32-rounded input -153.4 dB). Harmonics -60/-80/-100 dBc -> -60.0000/-80.0000/-100.0000 dB. Seeded noise rms 1e-3/1e-4/1e-5 measured -56.807/-76.796/-96.814 vs expected -56.790/-76.790/-96.790 (<=0.025 dB). tone_level_db worst error 1.0e-7 dB over 120 off-bin tones 20 Hz-20 kHz at 48k/96k plus half-bin cases (limit 0.01). 30 kHz at fs 96k excluded from 20-20k THD+N and read within 0.1 dB.
Caveat: max_spur_db reports a lobe-summed level, so it suits tonal spurs; on a noise floor it over-reads (documented). band_power_db treats DC/Nyquist bins like others (irrelevant in practice).
Timings (analysis tests only): debug 3.8 s, release 0.9 s; full workspace debug test ~19 s wall including compile. Below the 10 s threshold. fmt/clippy/test (debug+release)/doc all clean with --locked. CONTRIBUTING: new "Signal analysis" section before "Local checks" only.

## [sonnet-analysis] 2026-12-01 16:18 UTC
Gate 2 fixes: blind-zone docs + 2^20 pinned spur test (+5 Hz -40 dBc: -40.0000 dB at 2^20, hidden at -133.2 dB at 2^16; max_spur -41.0000 dBFS); asserts for fs, band, N>=2^16, tone 8 bins from DC/Nyquist (should_panic tests); max_spur sums full lobe; docs for band edges/DC/Nyquist; tightened tests (floor <=-155, harmonics 0.01 dB, tone level 1e-6 dB, DC-offset case -165.0 dB). Debug analysis tests 3.6 s.

## [sonnet-analysis] 2026-12-01 16:23 UTC
Gate 2 round 2: empty band after notch/exclusions now panics (thd_n_db, max_spur_db) with should_panic tests; all-zero record panics in all four measurement fns (test added); DC/low-f0 limit documented; new test pins NOTCH_BINS (-40 dBc spur 19 bins from peak at 2^16 reads -40.0000 dB). Mutation check: NOTCH_BINS=40 -> spur_19_bins test fails (1 failed); NOTCH_BINS=6 -> 7 tests fail; reverted to 12.

## [fable] 2026-12-01 16:28 UTC · decision
Gate 2 round 3 (Fable): APPROVE. Empty-band and silence panics verified; legitimate uses intact; CI green on 30abd83. Remaining tightening (notch pin at pk+16, finite-input assert, doc wording) filed as d8a2f3.
