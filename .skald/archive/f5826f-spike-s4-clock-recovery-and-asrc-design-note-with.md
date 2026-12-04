---
title: "Spike S4: clock recovery and ASRC design note with simulation"
status: "done"
rank: 120
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-s4"
released: "0.1.0"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-04T15:04:21Z"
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
- [x] Fable review recorded as a Skald note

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

## [opus-s4] 2026-12-01 17:36 UTC · handoff
Gate 2 round 1 rework (opus-s4), commit 3f84c70. The story stays in review.

B1, the information limit:
- The round-1 bound was the Gaussian least-squares bound, so it was not fundamental. Both DLLs now have a min-delay prefilter: per window of min(16 bursts, 0.1 s), only the earliest point updates the DLL. This relies on one-sided delays. On a LAN, scheduling, queuing and wake delays add to a stable floor and are never negative; if the floor moves, the DLL sees a phase step. A sender timestamp would need a header change (not proposed).
- Ramp lag is isolated from jitter: at 0.01 ms jitter the round-1 design still had 8.1 ppm on the ramp. The cause was a 0.02 Hz DLL staying on growing-memory gains for about 46 s, giving a lag of about a T/2. With a 0.05 Hz DLL that phase ends at about 4/K1 = 18.6 s, which gives the bound a/(zeta w) = 9.3 ppm. Measured worst: 7.0 ppm at budget, 9.5 ppm at 1 ms. Capping least squares earlier was tested and is worse.
- The 3 s blend is replaced by a direct switch at lock: trim = integrator = DLL rate ratio. Lock overhead is now 1 s (0.5 s minimum + 0.5 s hold); median lock is 5.7 s.
- Added: ramp rows in the jitter grid, the deployed C336/B336 table (all pass at 0.6/0.1, 0.6/0.6 and 1.0/0.1), the ablation, and acquisition wobble (rms worst 1279 / median 483 ppm at budget; up to 26 % of acquisition blocks at the clamp; discarded at lock; open point).

B2, target:
- The slewed effective target is withdrawn. target_ms itself gets hysteresis: headroom max(1 ms, 1.5 x jitter excess), immediate rise, fall after 20 s below twice the headroom (at most about 30 s after a burst decrease), re-lock on any change after lock, and a re-buffer to Priming on a rise > 2 ms. Without the re-buffer, a 480 -> 1024 burst increase gave 1229 underruns under either policy.
- TH-10 and TH-15 are measured against target_ms: 96/96, worst 0.055 ms; TH-15 0.02 s.
- Burst steps: up +11 ms re-buffers, back in tracking after 3.5 s; down -11 ms falls at 30 s; +-1 ms steps stay inside the headroom.
- Cost: target_ms up to 3.9 ms (0.6 ms jitter) or 5.0 ms (1.0 ms) above the as-written requirement.

Results (96-scenario matrix, render 0.1 ms p99):
- Arrival 0.6 ms p99 (budget from S1's 115-125 us rms): TH-6 96/96 (worst 9.9 s); TH-7 constant drift 80/80 (worst 4.8 ppm, thin margin); ramps 11/16 (worst 7.0); TH-8 to TH-12 96/96.
- Arrival 1.0 ms p99: TH-6 91/96 (11.7 s); TH-7 constant 76/80 (7.4).
- First draft at 1.0 ms: TH-6 32/96.
- Loop-driven: with the +-2 Hz notch TH-1 -116.1 dB and TH-2 -93.0 dB; close-in 0.55-2 Hz is -87.8 dBc at 997 Hz and -62.0 dBc at 19 kHz.

Proposed thresholds:
- TH-4: in band, with the 20-24 kHz level reported (N = 80 option).
- TH-6: 10 s at arrival <= 0.6 ms and render <= 0.1 ms p99; degraded bound 20 s up to 3 ms.
- TH-7: +-5 ppm constant drift at budget; +-10 ppm for ramps <= 1 ppm/s.
- TH-10 and TH-15: wording unchanged, with target_ms redefined.
- Loop-driven TH-1/TH-2: +-2 Hz notch plus a close-in limit of <= -80 dBc at 997 Hz and <= -54 dBc at 19 kHz.

Other changes:
- Checked indexing in the ASRC hot loops.
- run_flat costs about 8x the polyphase path per tap (1.06 us per frame at 192k, 5 % of a core); port note in section 3.9.
- Analyzer N rule fixed, and the peak search widened for loop-driven 19 kHz.

Checks: fmt and clippy clean; cargo deny licenses ok (rust:1.100); Linux reproduces every table except 2 rubato len=256 cells (0.1 dB); `all` runs in about 50 s.

## [fable] 2026-12-01 18:20 UTC · decision
Gate 2 round 2 (Fable): CHANGES REQUIRED — headline TH-6/TH-7 pass counts were seed-specific (multi-seed: ~1% over 10 s / 5 ppm at budget), and every post-lock target rise re-buffers (uncounted audible gaps). Design itself (min-delay DLLs, direct lock switch, custom ASRC) sound. Fix rounds exhausted -> escalated.

## [steven] 2026-12-01 18:20 UTC · decision
Human decision 2026-12-01: merge S4 as-is and bind Fable's corrections into the fold story e103f6 (thresholds: TH-6 15 s at budget; TH-7 ±8 ppm peak + ≤3 ppm rms constant, ±10 ppm ramps ≤0.3 ppm/s; TH-4 in-band; re-buffer counter + zero in loss-free CI; re-buffer only when an underrun would otherwise occur; accept +4–5 ms latency headroom). See e103f6 body.
