---
title: "Spike S4: clock recovery and ASRC design note with simulation"
status: "review"
rank: 10
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-s4"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T16:46:46Z"
---
## Requirements

Design note (docs/design/clock-asrc.md) plus a simulation: timestamp DLLs on both sides,
fill at a common instant including ASRC fractional phase, PI gains for the PLAN §6 loop
bandwidths, clamp and slew. Evaluate rubato (verify no-alloc process_into_buffer) vs a custom
polyphase windowed-sinc against the THD+N thresholds.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `spikes/s4-clock-asrc/` builds with fmt and clippy clean, and `cargo deny check licenses` passes there against the root `deny.toml`
- [x] `docs/design/clock-asrc.md` lists exact commands; committed summary tables are reproducible from fixed seeds
- [x] Analyzer self-test: pure f64 997 Hz sine at −1 dBFS measures THD+N ≤ −130 dB
- [x] ASRC table: rubato and custom resampler against TH-1 and TH-2 (48k+100 ppm→48k and 44.1k→48k), TH-3 ripple and TH-4 (96k→48k aliases)
- [x] TH-1 measurement repeated while `ρ` is driven by the locked loop, not only at a fixed ratio
- [x] ASRC comparison also reports a `ρ`-step click test, group delay (`H`), and allocations in `process` under a counting global allocator
- [x] Clock sim covers capture blocks 48/128/480/1024, render B 128 and 480, pairs 48→48 and 44.1→48, drift 0, ±100, ±300 ppm plus a 1 ppm/s ramp
- [x] Each clock scenario runs 60 simulated seconds and reports TH-5 to TH-12 pass/fail with margins
- [x] One loss scenario (200 ms dropout) reports TH-15
- [x] Timestamp-jitter sensitivity at 0.1, 1 and 3 ms p99 for arrival and render wake, with tolerable render-timestamp jitter stated for OI-3
- [x] Note specifies with derivations: DLL coefficients, `Kp`/`Ki` for both modes, lock criterion, mode-switch blend, slew values (tracking ≤ 10 ppm/s), phases, β, taps, transition band, `H`, and the resulting `W_low`
- [x] Note ends with "Proposed SPEC changes": exact replacement text for OI-4/5/6, §5.5.1, §5.6.2, §5.6.3 and §5.7; SPEC.md is not edited
- [ ] Fable review recorded as a Skald note

## Gate 1 decisions (Fable)

1. Rust, standalone crate `spikes/s4-clock-asrc/` with its own `[workspace]` table and lockfile; nothing added to `crates/`.
2. Graduation: write the custom resampler so 0b18ec can lift it: no allocation in `process`, f32 I/O, f64 phase and ratio, fractional phase `φ` exposed.
3. Dependencies: `rubato` and `rustfft` (or `realfft`), pinned exactly, plus a small seeded PRNG. No Python, no plotting deps; emit CSV and markdown tables.
4. THD+N: build your own in the spike (do not depend on d24d2d): f64 FFT ≥ 2^16 points, window sidelobes ≤ −120 dB (7-term Blackman-Harris or Kaiser β ≥ 20), notch the fundamental, integrate 20 Hz–20 kHz.
5. rubato criteria: per-block ratio updates without clicks, fixed output block size, zero allocation, observable `φ` and delay. §5.6.2's fill formula needs `φ`; if rubato cannot expose it, that decides.
6. Do not wait for S1; treat timestamp jitter as a parameter.
7. Not in CI and not in `cargo test --workspace`. Full matrix ≤ 5 minutes in release; a 1 h simulated run is optional and manual.

## Out of scope

- Editing SPEC.md (a fold story follows), production code in `lanmixer-dsp` or testkit, the no-alloc harness, ingest/PLC beyond the single TH-15 dropout, TH-13/14, the limiter, real-audio I/O.

## [fable] 2026-12-01 15:53 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance and decisions recorded in body. SPEC edits deferred to a fold story.

## [opus-s4] 2026-12-01 16:46 UTC · handoff
Handoff (opus-s4). Spike S4 is done: crate spikes/s4-clock-asrc (standalone workspace and lockfile, not in CI), note docs/design/clock-asrc.md, tables in spikes/s4-clock-asrc/results/ (`cargo run --release -- all`, about 31 s; output byte-identical on rerun; Linux differs only in 2 rubato len=256 cells by 0.1 dB because of rubato's runtime SIMD). fmt and clippy clean. `cargo deny check licenses` passes in rust:1.100 against the root deny.toml (cargo-deny 0.22 has no --config; it finds the root file by walking up).

Chosen parameters:
- ASRC: custom, not rubato. N 64, L 256 phases with linear interpolation, Kaiser. Stopband f_stop = min(fs_in, fs_out) - 20 kHz, A capped at 140 dB, beta = 0.1102 (A - 8.7): 14.47 at a 48k reference, 9.34 at 44.1k. Cutoff scaled by stretching the kernel when downsampling. H = ceil(N max(1, fs_in/fs_out) / 2) = 32 for fs_in <= fs_out. W_low: 608 / 256 (48k, B 480 / 128), 562 / 238 (44.1k).
- rubato 5.1.0 is zero-alloc and click-free, but phi is private (decisive under Gate 1 decision 5), it has no Kaiser window, it fails TH-3 at 64 taps (-14.9 dB at 48k, -44.8 dB at 44.1k at 20 kHz), and it needs len 256 (129-frame, 2.7 ms delay) to pass.
- DLLs: per-unit-time 2nd order, f3dB 0.02 Hz, zeta 0.7, least-squares start-up gains, arrival burst merge 0.5 ms. Shifted by -fd (not re-seeded) on a timeline reset.
- PI: acquisition 1 Hz, zeta 0.8 (Kp 4603 ppm/ms, Ki 8277). Tracking design 0.065 Hz, zeta 1.2 with a 1 s error low-pass (Kp 349, Ki 21.1); it measures 0.085 Hz with equivalent zeta 0.91. Clamps 2000/500 ppm, slew 20000/8 ppm/s. Lock = DLL rate standard error <= 3 ppm, |e| <= 0.05 ms, then a 3 s blend with the integrator seeded from the DLL rate ratio; lock is the end of the blend. After lock the PI follows an effective target (bumpless at lock, slewed 0.002 ms/s, re-acquire on a > 2 ms rise). Priming exit discards the excess above target. A locked re-prime resumes in tracking.

Threshold results (96 scenarios, 1 ms p99 arrival / 0.1 ms p99 render jitter):
- TH-1, TH-2, TH-3: pass (N = 2^20; custom -118.9 / -106.2 dB worst; ripple 0.0003 dB).
- TH-4: passes in band (-139.9 dB). FAILS the literal wording (24.5 kHz -> 23.5 kHz at -18 dB). N = 80 with f_stop = fs_out/2 passes it literally (-110.6 dB).
- TH-5: pass. TH-8, 9, 11, 12: 96/96. TH-10: pass against the loop target (0.127 ms); FAILS against target_ms as written (1.23 ms), because target_ms jumps with jitter. TH-15: pass (0.02 s, no clamp).
- TH-6: FAIL 49/96 (worst 17.7 s). TH-7: FAIL 59/96 (worst 18.5 ppm peak). Both hit the least-squares information limit sigma_r = sigma_t sqrt(12 T_b) / T^1.5 at 1 ms p99 with 10-21 ms bursts. At 0.1 ms arrival jitter they pass (5.3 s, 2.9 ppm).
- Loop-driven TH-1: FAILS with the +-12-bin notch (-84.7 dB, close-in FM from trim noise at 0.55-2 Hz, identical for rubato); passes with a +-2 Hz notch (-112.5 dB).
- OI-3: render-timestamp jitter up to 1 ms p99 is tolerated; a device-clock position is preferred.

Proposed threshold changes (note section 8.9): TH-4 in band; TH-6 <= 20 s at <= 1 ms p99 arrival jitter (or a jitter budget of about 0.66 ms p99); TH-7 <= 20 ppm peak and <= 10 ppm rms (96/96); TH-10 and TH-15 against the effective target; the loop-driven TH-1 with a +-2 Hz notch and the 0.55-2 Hz level reported. Analyzer warning folded in: N = 2^20 everywhere, +5 Hz -40 dBc self-test (-40.00 dB; 2^16 misses it), the blind zone documented, band guards added.

Item 13 (Fable review) is left open for the orchestrator.
