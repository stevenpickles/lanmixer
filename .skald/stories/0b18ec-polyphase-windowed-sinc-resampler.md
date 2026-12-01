---
title: "Polyphase windowed-sinc resampler"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d", "e103f6", "f5826f"]
assignee: "opus-asrc"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T19:59:04Z"
---
## Requirements

Continuous-ratio resampler per S4 decision (rubato or custom), with cutoff scaling for
downsampling, sanitized input assumed.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Signals are deterministic (no seeds): tones f64 at −1 dBFS cast to f32, first 4096 output frames discarded, band 20 Hz–20 kHz, `process` in blocks of 480 unless stated.

- [ ] TH-1: 997 Hz THD+N ≤ −100 dB (`thd_n_db`, ±12 bins) for 48k → 48k at ρ = 1.0001 (N_fft = 2^20) and 44.1k → 48k (N_fft = 2^18)
- [ ] TH-2: 19 kHz THD+N ≤ −90 dB for the same two conversions and N_fft
- [ ] Handoff reports all four figures vs S4 (−141.5, −118.9, −112.0, −106.2 dB); any figure > 3 dB worse is explained
- [ ] TH-3: gain by least-squares sine fit at the 31 one-third-octave centres 20 Hz–20 kHz, max − min ≤ 0.1 dB, for 48k+100 ppm → 48k, 44.1k → 48k, 96k → 48k, 48k → 44.1k
- [ ] TH-4: 96k → 48k, N_fft = 2^16, one tone at a time at 24.5, 25, 26, 28, 30, 34, 40, 47 kHz plus a 1 kHz pilot at −20 dBFS: `max_spur_db` over 20 Hz–20 kHz excluding the pilot ≤ −90 dB re the tone; pilot level within 0.01 dB; 20–24 kHz level reported, not asserted
- [ ] Rate matrix: all 36 §4.C pairs at 997 Hz, N_fft = 2^16: finite output, THD+N ≤ −90 dB, gain within 0.01 dB; values reported
- [ ] Step test (997 Hz, 48k+100 ppm → 48k, block 480): ρ steps of +500, +2000, −2000 ppm; peak residual vs ideal `A·sin(2πf·P_k/fs_in)` within ±2048 frames ≤ −120 dBFS and within 3 dB of the residual away from the step
- [ ] Per-block ρ change (triangle ±5 ppm at 8 ppm/s) meets the same residual bound for blocks 48, 128, 480, 1024
- [ ] Position agreement with `plc`: property test over random (R, φ, ρ ∈ ρ_nom × [0.5, 2], n ≤ 4096): `R' − R = floor(φ + ρ·n)`; `out_frames_until(R, φ, ρ, R') ≤ n < out_frames_until(R, φ, ρ, R'+1)`; φ′ ∈ [0, 1)
- [ ] Seek/history: a tone rendered straight through is bit-identical to the same tone with `seek(R, φ)` inserted between blocks; after a forward seek by d, output equals a fresh instance fed the same absolute frames; `reset` gives zero history
- [ ] `zero_from`: output equals a reference whose input is zero from `at`; a short input is accepted only when missing frames are ≥ `at`; frames ≥ `at` stay intact for a later `seek` (non-destructive mask)
- [ ] ρ guard: non-finite or ≤ 0 → ρ_nom, else clamp to ρ_nom × [0.5, 2] (as `BlockPlan::rho`); no panic; finite output for input within ±4.0
- [ ] `crates/lanmixer-dsp/tests/no_alloc_asrc.rs`: `process`, `seek`, `reset` under `assert_no_alloc`, 1000 blocks with ρ changing each block, for 48→48, 44.1→48, 96→48, 192→44.1
- [ ] Render path: no locks, syscalls, logging or `Arc` drops; checked indexing; `#![forbid(unsafe_code)]` kept
- [ ] Performance: `#[ignore]` release test prints ns per stereo output frame at B = 480 (reported, not CI-gated). Targets: ≤ 60 ns for 64 taps; ≤ 2× the 64-tap per-tap cost when downsampling (≈125 ns 96→48, ≈250 ns 192→48). One `floor` per output frame, no per-tap f64 work
- [ ] No new dependencies; testkit additions have their own tests incl. the spike's blind-zone self-test (spur at f0 + 5 Hz, −40 dBc, read within 0.1 dB at 2^20)
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; report quality-test run time in debug (if > ~60 s, propose `#[ignore]` + release CI step; never lower N_fft)

## Gate 1 decisions (Fable)

Requirements note: the implementation is custom (not rubato), per SPEC §5.7.

1. Filter exactly §5.7: N = 64, L = 256, Kaiser rule with A capped at 140 dB, designed in f64, stored f32, mean DC gain over phases = 1. N = 80 not implemented.
2. One code path for all ratios: polyphase table (L+1) rows × T taps, T = 2H, row q = `s·h((j − q/L)·s)`, `s = min(1, fs_out/fs_in)`. Replaces the spike's `run_flat`. Largest table 192→44.1, 280 taps (~288 KiB).
3. `AsrcKernel::new(fs_in, fs_out)` allocates, is immutable, `Send + Sync`, built off the render thread. `process` borrows `&AsrcKernel`; `Asrc` state never owns or drops one. Kernel caching belongs to 6e253b/891428.
4. Export `const fn lookahead_frames(fs_in, fs_out) -> u32`: 32 when `fs_in ≤ fs_out`, else `(32·fs_in).div_ceil(fs_out)`. Unit-test 32, 35, 64, 128, 140.
5. Phase interpolation: linear between rows `q0 = min(floor(φ·L), L−1)` and `q0+1`, f32 blend; dot product with four partial sums per channel (spike `dot2`).
6. Position: `R: u64`, `φ: f64`. Frame k uses `p = φ + ρ·(k as f64)` (same expression as `plc::consumed`), no buffer-relative offset inside the floor. Block end: `R += floor(φ + ρ·n)`, `φ = frac`.
7. `process` is called once per render block for `render_frames`; a block above `max_out` returns `Err`, never splits.
8. ρ: f64, constant within a block, guarded inside `process`.
9. Channels: stereo `ringbuf::Frame` in and out (ingest already up-mixes mono).
10. Indices/history: expose `position() -> (R, φ)` and `next_input()` (absolute index of the next expected frame); wiring keeps the ring read index equal to `next_input()`. `seek(to, φ)` with `to ≥ R` keeps buffered frames from `to − H + 1`, reads dropped ones as zero, sets `next_input = max(next_input, to − H + 1)` (this is `refill_history` + `discard_to`). `reset(kernel, to, φ)` zeroes history and sets `next_input = to` (foreign `Reset`, format change, Stalled). `input_needed(n, ρ)` reports frames the next call needs.
11. `zero_from`: `process(kernel, ρ, input, zero_from, out)` masks by limiting the dot-product range; never overwrites the buffer.
12. Startup/sizing: indices before the first `reset` read as zero. `Asrc::new(max_out)` sizes for H = 140 and ρ = 2 × 192000/44100.
13. Reuse from spike: `AsrcDesign`, `proto`, `bessel_i0`, `dot2`, `run_poly` structure, experiment definitions in `asrc_exp.rs`. Do not port `run_flat` or `StopRule::StrictNyquist`.
14. Testkit (`analysis.rs`) additions: `thd_n_db_notch(…, notch_hz)`; `close_in_dbc(…, outer_hz)` (power between the ±12-bin edge and ±`outer_hz`); `sine_fit(signal, fs, f)` → amplitude, phase, peak residual. `thd_n_db` unchanged; invalid arguments panic.
15. Loop-driven TH-1/TH-2 are not asserted here (2bacdb does, with item 14's functions).
16. 0b18ec proves `out_frames_until` agreement at unit level; 6e253b still proves fade and `zero_from` alignment end to end.
17. If TH-3 or TH-4 fails with decision 2, report and stop; do not retune.

## Out of scope

- Clock loop, PLC wiring, gap fades, ring access; kernel caching and slot lifecycle; loop-driven thresholds; N = 80; SIMD and `unsafe`; SPEC edits (report needed wording instead — e.g. §5.7 "(L + 1) × N coefficients, 64 KiB" holds only for `fs_in ≤ fs_out`).

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.7 now specifies the custom polyphase windowed-sinc ASRC (N = 64, L = 256 phases with linear interpolation, Kaiser design rule with A capped at 140 dB, cutoff scaling by fs_out/fs_in, H = ceil(N·max(1, fs_in/fs_out)/2), f32 data / f64 position and ratio, R and φ observable, no allocation, checked indexing) and the measurement method (§5.7 "Measurement": ±12-bin notch = ±12·fs/N_fft, blind zone ±19·fs/N_fft, minimum N_fft per TH row, close-in level definition). §5.11 TH-1/TH-2 add loop-driven limits (±2 Hz notch at N_fft = 2^20; close-in ≤ −80 dBc at 997 Hz, ≤ −54 dBc at 19 kHz); TH-4 is in-band (20 Hz–20 kHz) only, with the 20–24 kHz level reported. N = 80 for downsampling is a non-normative option. Implement against these sections. Gap left for you: testkit `thd_n_db` has no notch-width parameter, so the ±2 Hz notch and the close-in level need one. Port notes: docs/design/clock-asrc.md §3.9 (run_flat per-tap cost).

## [fable] 2026-12-01 19:59 UTC · decision
Gate 1 (Fable): READY. Acceptance and decisions 1-17 written into the body; custom polyphase resampler per SPEC §5.7 (not rubato).
