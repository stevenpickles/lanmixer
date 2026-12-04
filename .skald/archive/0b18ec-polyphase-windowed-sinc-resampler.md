---
title: "Polyphase windowed-sinc resampler"
status: "done"
rank: 190
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d", "e103f6", "f5826f"]
assignee: "opus-asrc"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Continuous-ratio resampler per S4 decision (rubato or custom), with cutoff scaling for
downsampling, sanitized input assumed.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Signals are deterministic (no seeds): tones f64 at −1 dBFS cast to f32, first 4096 output frames discarded, band 20 Hz–20 kHz, `process` in blocks of 480 unless stated.

- [x] TH-1: 997 Hz THD+N ≤ −100 dB (`thd_n_db`, ±12 bins) for 48k → 48k at ρ = 1.0001 (N_fft = 2^20) and 44.1k → 48k (N_fft = 2^18)
- [x] TH-2: 19 kHz THD+N ≤ −90 dB for the same two conversions and N_fft
- [x] Handoff reports all four figures vs S4 (−141.5, −118.9, −112.0, −106.2 dB); any figure > 3 dB worse is explained
- [x] TH-3: gain by least-squares sine fit at the 31 one-third-octave centres 20 Hz–20 kHz, max − min ≤ 0.1 dB, for 48k+100 ppm → 48k, 44.1k → 48k, 96k → 48k, 48k → 44.1k
- [x] TH-4: 96k → 48k, N_fft = 2^16, one tone at a time at 24.5, 25, 26, 28, 30, 34, 40, 47 kHz plus a 1 kHz pilot at −20 dBFS: `max_spur_db` over 20 Hz–20 kHz excluding the pilot ≤ −90 dB re the tone; pilot level within 0.01 dB; 20–24 kHz level reported, not asserted
- [x] Rate matrix: all 36 §4.C pairs at 997 Hz, N_fft = 2^16: finite output, THD+N ≤ −90 dB, gain within 0.01 dB; values reported
- [x] Step test (997 Hz, 48k+100 ppm → 48k, block 480): ρ steps of +500, +2000, −2000 ppm; peak residual vs ideal `A·sin(2πf·P_k/fs_in)` within ±2048 frames ≤ −120 dBFS and within 3 dB of the residual away from the step
- [x] Per-block ρ change (triangle ±5 ppm at 8 ppm/s) meets the same residual bound for blocks 48, 128, 480, 1024
- [x] Position agreement with `plc`: property test over random (R, φ, ρ ∈ ρ_nom × [0.5, 2], n ≤ 4096): `R' − R = floor(φ + ρ·n)`; `out_frames_until(R, φ, ρ, R') ≤ n < out_frames_until(R, φ, ρ, R'+1)`; φ′ ∈ [0, 1)
- [x] Seek/history: a tone rendered straight through is bit-identical to the same tone with `seek(R, φ)` inserted between blocks; after a forward seek by d, output equals a fresh instance fed the same absolute frames; `reset` gives zero history
- [x] `zero_from`: output equals a reference whose input is zero from `at`; a short input is accepted only when missing frames are ≥ `at`; frames ≥ `at` stay intact for a later `seek` (non-destructive mask)
- [x] ρ guard: non-finite or ≤ 0 → ρ_nom, else clamp to ρ_nom × [0.5, 2] (as `BlockPlan::rho`); no panic; finite output for input within ±4.0
- [x] `crates/lanmixer-dsp/tests/no_alloc_asrc.rs`: `process`, `seek`, `reset` under `assert_no_alloc`, 1000 blocks with ρ changing each block, for 48→48, 44.1→48, 96→48, 192→44.1
- [x] Render path: no locks, syscalls, logging or `Arc` drops; checked indexing; `#![forbid(unsafe_code)]` kept
- [x] Performance: `#[ignore]` release test prints ns per stereo output frame at B = 480 (reported, not CI-gated). Targets: ≤ 60 ns for 64 taps; ≤ 2× the 64-tap per-tap cost when downsampling (≈125 ns 96→48, ≈250 ns 192→48). One `floor` per output frame, no per-tap f64 work
- [x] No new dependencies; testkit additions have their own tests incl. the spike's blind-zone self-test (spur at f0 + 5 Hz, −40 dBc, read within 0.1 dB at 2^20)
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; report quality-test run time in debug (if > ~60 s, propose `#[ignore]` + release CI step; never lower N_fft)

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

## [opus-asrc] 2026-12-01 20:14 UTC · handoff
Implementation done; all 17 acceptance items verified. Ready for Gate 2.

What changed
- crates/lanmixer-dsp/src/asrc.rs: AsrcDesign (SPEC 5.7 rule), AsrcKernel (one (L+1) x 2H polyphase table for every ratio, row q = s*h((j+1-H-q/L)*s), f64 design, f32 storage, unit mean DC gain), Asrc state (R: u64, phi: f64, history buffer, next_input), const fn lookahead_frames, guard_rho, seek, reset, input_needed, process(kernel, rho, input, zero_from, out). Ported from the spike: design, proto, bessel_i0, dot2, run_poly structure. Not ported: run_flat, StopRule::StrictNyquist.
- crates/lanmixer-testkit/src/analysis.rs: thd_n_db_notch, close_in_dbc, sine_fit (SineFit: amplitude, phase, offset, peak_residual). thd_n_db unchanged (its body moved into a shared helper, so the result is identical). Each has its own tests, including the S4 blind-zone self-test at 2^20.
- crates/lanmixer-dsp/tests/asrc.rs (quality, behaviour, timing) and tests/no_alloc_asrc.rs.

Measured (debug and release give the same figures)
- TH-1/TH-2 against S4:
  - 48k+100ppm->48k at 2^20: 997 Hz -141.5 dB (S4 -141.5); 19 kHz -112.0 dB (S4 -112.0).
  - 44.1k->48k at 2^18: 997 Hz -118.9 dB (S4 -118.9); 19 kHz -106.2 dB (S4 -106.2).
  - All four equal S4.
- TH-3 ripple, 31 third-octave centres (19.95 Hz to 19.95 kHz), sine fit:
  - 48k+100ppm->48k: 0.0001 dB
  - 44.1k->48k: 0.0001 dB
  - 96k->48k: 0.0000 dB
  - 48k->44.1k: 0.0001 dB
- TH-4, 96k->48k at 2^16, max spur 20 Hz-20 kHz in dB re tone:
  - 24.5 kHz: -157.3; 25: -148.5; 26: -153.4; 28: -141.4; 30: -151.6; 34: -150.4; 40: -152.6; 47: -150.6. Worst -141.4.
  - Pilot -20.0000 dBFS every time.
  - 20-24 kHz level in dB re tone (reported, not asserted): -18.2, -27.8, -58.6, -143.2, -148.2, -154.6, -152.4, -151.4. This matches S4: the alias of tones at 24-26.9 kHz lands in the transition band at 20-24 kHz.
- Rate matrix, 36 pairs at 2^16:
  - All outputs finite.
  - THD+N from -115.7 dB (48k->44.1k) to -152.0 dB (192k->192k). 44.1k->48k is -118.9 dB; every other pair is below -130 dB.
  - |gain| <= 0.00004 dB.
  - Taps range from 64 to 280 (192k->44.1k).
- Step test, 48k+100ppm, block 480. Constant-ratio residual is -129.4 dBFS.
  - +500 ppm: -131.2 dBFS near the step, -131.3 away
  - +2000 ppm: -130.8 near, -131.3 away
  - -2000 ppm: -131.1 near, -131.3 away
- Per-block rho, triangle ±5 ppm at 8 ppm/s, one 2.5 s period. Constant-rho baseline is -129.4 dBFS.
  - Block 48: -128.7 dBFS
  - Block 128: -128.9
  - Block 480: -129.1
  - Block 1024: -128.9
- zero_from vs a reference with zeroed input: max |diff| is 6e-8, one f32 ulp. The two differ only in how the dot product's partial sums are grouped. When no tap is masked, the output is bit-identical.
- rho guard, alternating ±4.0 input at every guarded rho: finite, peak |out| 0.98.

Performance, release, this machine, best of 5, B = 480, ns per stereo output frame:
- 48->48: 32.1 ns (64 taps)
- 44.1->48: 34.2 ns (64 taps)
- 48->44.1: 38.5 ns (70 taps)
- 96->48: 53.7 ns (128 taps; target about 125)
- 192->48: 97.9 ns (256 taps; target about 250)
- 192->44.1: 109.5 ns (280 taps)
- Per tap: 0.50 ns at 64 taps, 0.38-0.42 ns when downsampling.
- One floor per output frame. Per-tap work is f32 only: blend, then dot2.

Run times
- tests/asrc.rs in debug: 15.5 s with the default parallel threads, 36 s with --test-threads 1.
- no_alloc_asrc in debug: 5 s.
- Workspace `cargo test` in debug: 59 s wall, including the build. In release: 41 s.
- Quality tests are under 60 s, so they are not #[ignore]d and no CI change is needed. The timing test is #[ignore] (run with `cargo test --release -p lanmixer-dsp --test asrc timed -- --ignored --nocapture`).

Verification: cargo fmt --check, clippy --workspace --all-targets --locked -D warnings, test --workspace --locked (debug and release), and doc with RUSTDOCFLAGS=-D warnings. All clean. The only warnings are the existing manifest unused-dependency warnings.

Interpretations and small departures from the decisions
1. Unbound state (decision 12). Asrc::new(max_out) binds no kernel. process and seek return Err(NotBound), and input_needed returns 0, until the first reset(kernel, to, phi). After a reset, every index below `to` reads as zero, including negative indices when to < H-1.
2. input_needed(n, rho) keeps the decision-10 signature. It takes H and rho_nom from the kernel bound at reset, since Asrc never owns the kernel. process checks that the kernel it is given matches the bound one (fs_in, fs_out, H, T, rho_nom) and otherwise returns KernelMismatch. A format change therefore goes through reset.
3. seek returns Result: NotBound, or SeekBackward if to < R. AsrcKernel::new and AsrcDesign::new return Result::Err(UnsupportedRates) in three cases: a rate is 0, min(fs_in, fs_out) <= 40 kHz (no room for the 20 kHz pass band), or fs_in/fs_out > 192/44.1. The last keeps H <= 140 and rho <= MAX_RHO = 2*192/44.1, the sizes decision 12 allocates for.
4. Errors leave the state unchanged and do not write `out`. A short input is accepted only when next_input + len >= zero_from. Frames that were not supplied are asked for again in the next input_needed call.
5. When R passes next_input (a short input followed by a long advance), next_input jumps to R-H+1, as seek does. The caller skips its ring to match.
6. The guard test checks the rule (NaN/inf/<=0 -> rho_nom, clamp to rho_nom x [0.5, 2]) through AsrcKernel::guard_rho. It does not compare against a PlcCore-generated BlockPlan::rho.

SPEC wording to change (no edits made here)
- §5.7 Phases: "(L + 1) × N f32 coefficients, 64 KiB" holds only for fs_in <= fs_out. In general the table is (L + 1) × 2H. That is 64.25 KiB for upsampling, 70.3 KiB for 48->44.1, 128.5 KiB for 96->48, 257 KiB for 192->48, and 281 KiB for 192->44.1 (the largest).
- §5.7 Cutoff scaling: state that each row is s·h((j - φ)·s) at integer tap offsets j from -H+1 to H. This is the single table used for every ratio (decision 2), not per-tap evaluation of the prototype.
- §5.7 Interface: add that ratios fs_in/fs_out above 192/44.1, or a reference rate at or below 40 kHz, are unsupported. No §4.C pair hits this.

## [opus-asrc] 2026-12-01 21:09 UTC
Gate 2 fixes (B1, N1-N5).

B1. Seeking to, or advancing past, u64::MAX no longer overflows. In `drop_front`, the new window start is now `to.saturating_add(1).saturating_sub(H)`, and `max` stops `next_input` from moving backwards. `next_input += got` became a saturating add. I checked the other u64 sums: `needed_end` and the `R` advance already saturate, `seek` uses `checked_sub`, and the window start is computed in i128. New test `positions_near_u64_max_saturate_without_panic` covers `seek(MAX)` after `reset(0)`, and `reset` to MAX-10, MAX-600 and MAX-2000 followed by three blocks each. It asserts there is no panic, `next_input <= R + H + 1`, `input_needed` stays bounded and the output is finite. Without the fix it fails: in debug with "attempt to add with overflow" at asrc.rs:534, and in release on the `next_input` bound.

N1. The TH-4 pilot moved to 3 kHz, and the test asserts that no tone aliases within 100 Hz of the pilot. Max spur over 20 Hz-20 kHz, dB re tone: 24.5 kHz -155.8, 25 -148.9, 26 -151.9, 28 -141.5, 30 -147.7, 34 -150.9, 40 -151.1, 47 -153.3. Worst is -141.5 dB, at 28 kHz. The 47 kHz alias at 1 kHz is now measured: -153.3. The pilot reads -20.0000 dBFS every time.

N2. The position property test now has 450 cases, one third each with R < 2^40, R from 2^53 to 2^62, and R in MAX-40000-2^20 .. MAX-40000. None of them reach saturation.

N3. The error paths (short input, short input with `zero_from` past the end, long input, `KernelMismatch`, `BlockTooLong`, `SeekBackward`) now run on the instance itself, not a clone. The test asserts that `position`, `next_input` and `input_needed` are unchanged and that both output buffers still hold their sentinel values.

N4. `no_alloc_asrc` now covers, inside `assert_no_alloc`, both `NotBound` errors, `SeekBackward`, `KernelMismatch`, `BlockTooLong`, long and short `InputLength`, a short input accepted under `zero_from`, and a far seek of 100 000 frames (d >= fill).

N5. New unit test `kernel_is_centred`. For 48->48, 44.1->48, 96->48 and 192->44.1, the peak of row 0 is at tap H-1 and equals s*2*fc/fs_ref within 1e-3. Row L/2 is symmetric within 1e-6.

For 6e253b (wiring):
- Re-read `next_input()` after every `process` and `seek`, and discard the ring up to it. Both calls can move it forward: a short input followed by a long advance, or a seek past the buffered frames.
- `seek` returns `Err(SeekBackward)` when `to < R`. Handle or count it; never unwrap it on the render thread.

Verification, all with --locked: fmt, clippy -D warnings, test in debug and release (workspace), doc -D warnings. All clean. The other figures are unchanged (TH-1/TH-2 equal S4).

## [fable] 2026-12-01 21:17 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 fixed and recoverable after saturation; N1-N5 real assertions; mutants caught; merge with dev (incl. #50) tested. Non-blocking: 901ac0.
