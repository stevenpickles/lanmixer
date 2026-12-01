---
title: "Spike S4: clock recovery and ASRC design note with simulation"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-s4"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:53:40Z"
---
## Requirements

Design note (docs/design/clock-asrc.md) plus a simulation: timestamp DLLs on both sides,
fill at a common instant including ASRC fractional phase, PI gains for the PLAN §6 loop
bandwidths, clamp and slew. Evaluate rubato (verify no-alloc process_into_buffer) vs a custom
polyphase windowed-sinc against the THD+N thresholds.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `spikes/s4-clock-asrc/` builds with fmt and clippy clean, and `cargo deny check licenses` passes there against the root `deny.toml`
- [ ] `docs/design/clock-asrc.md` lists exact commands; committed summary tables are reproducible from fixed seeds
- [ ] Analyzer self-test: pure f64 997 Hz sine at −1 dBFS measures THD+N ≤ −130 dB
- [ ] ASRC table: rubato and custom resampler against TH-1 and TH-2 (48k+100 ppm→48k and 44.1k→48k), TH-3 ripple and TH-4 (96k→48k aliases)
- [ ] TH-1 measurement repeated while `ρ` is driven by the locked loop, not only at a fixed ratio
- [ ] ASRC comparison also reports a `ρ`-step click test, group delay (`H`), and allocations in `process` under a counting global allocator
- [ ] Clock sim covers capture blocks 48/128/480/1024, render B 128 and 480, pairs 48→48 and 44.1→48, drift 0, ±100, ±300 ppm plus a 1 ppm/s ramp
- [ ] Each clock scenario runs 60 simulated seconds and reports TH-5 to TH-12 pass/fail with margins
- [ ] One loss scenario (200 ms dropout) reports TH-15
- [ ] Timestamp-jitter sensitivity at 0.1, 1 and 3 ms p99 for arrival and render wake, with tolerable render-timestamp jitter stated for OI-3
- [ ] Note specifies with derivations: DLL coefficients, `Kp`/`Ki` for both modes, lock criterion, mode-switch blend, slew values (tracking ≤ 10 ppm/s), phases, β, taps, transition band, `H`, and the resulting `W_low`
- [ ] Note ends with "Proposed SPEC changes": exact replacement text for OI-4/5/6, §5.5.1, §5.6.2, §5.6.3 and §5.7; SPEC.md is not edited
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
