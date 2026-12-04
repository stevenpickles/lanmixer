---
title: "Master bus summing and soft limiter"
status: "done"
rank: 80
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d"]
assignee: "opus-limiter"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Sum active slots in f32, master gain, stereo-linked sample-peak soft limiter (zero lookahead,
instant attack, ~100 ms release) plus final hard clamp; FTZ/DAZ on the DSP thread.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] |out| ≤ `10^(C/20)` every sample for: 8 summed 0 dBFS sines, ±4.0 steps, `f32::MAX`, ±Inf, NaN, and a seeded random loop at 44.1/48/192 kHz; output always finite, gain state never NaN/Inf
- [x] Static curve matches §5.9 (f64 reference) within 0.01 dB, swept C−6..C+40 dB in 0.1 dB steps (first-frame output, fresh limiter); zero peak gives 0 dB reduction
- [x] Transparency at C = −0.3, master 0 dB: 997 Hz sine at −6.00 dBFS peak, N = 2^16, bit-exact in/out, and `analysis::tone_level_db` difference ≤ 0.01 dB; after a +18 dBFS burst, the same tone is within 0.01 dB by 1.0 s
- [x] Release: reduction falls to 1/e (±2 %) in `0.1·fs` frames; attack in the same frame
- [x] Stereo link: L hot, R at −20 dBFS → `out_R/in_R == out_L/in_L` every frame (pre-clamp, within 1e-6)
- [x] Denormals (CI): after a burst, 30 s of zeros in 1-frame blocks; every frame the state is `0.0` or `is_normal()`, exactly `0.0` by 3 s; output exactly 0
- [x] Denormals (timed, `#[ignore]`): tail seconds 5–25 vs. same length on a fresh limiter, best of 5 with `std::time::Instant`, ratio ≤ 2; numbers in the handoff note
- [x] `assert_no_alloc` around `mix_into` + `process` in three states (limiting, releasing, idle) in `tests/no_alloc_limiter.rs`
- [x] No manifest or `Cargo.lock` change; fmt, clippy -D warnings, test, doc pass with `--locked`

## Gate 1 decisions (Fable)

1. Files: `crates/lanmixer-dsp/src/limiter.rs` (SPEC §2 layout); tests `tests/limiter.rs` and `tests/no_alloc_limiter.rs`. Reuse `ringbuf::Frame`, `channel::db_to_lin`, `channel::lin_to_db`.
2. API: `pub fn mix_into(bus: &mut [Frame], src: &[Frame])` (adds over zipped min length; never panics; caller zeroes the bus and picks active slots). `MasterBus::new(fs_out: u32, ceiling_db: f32, master_gain_db: f32)`, `process(&mut self, bus: &mut [Frame])` in place, `gain_reduction_db(&self) -> f32` (max reduction, positive dB, during the last `process`, for §5.12 telemetry), `reset()`.
3. Constructor: non-finite inputs fall back to defaults (−0.3, 0.0); clamp to config ranges (−20..0, −60..+6); `fs_out.max(1)`.
4. Per-frame order: (1) sanitize each bus sample: NaN → 0, else `clamp(±32768.0)` (bounds ±Inf and overflowed sums); (2) × master linear gain; (3) `peak = max(|L|, |R|)`; (4) target gain; (5) attack/release; (6) × `db_to_lin(g)` both channels; (7) `clamp(±ceil_lin)`.
5. Gain computer in the dB domain exactly as §5.9; guard `if !(peak >= knee_lin) { g_t = 0.0 }` with `knee_lin = 10^((C−2)/20)` (covers zero peak).
6. Release: `g = g_t + (g − g_t)·a`, `a = exp(−1/(0.1·fs))` computed once in f64 in `new`, stored f32; per-sample math f32.
7. Denormals: no `unsafe`, no signal flushing (FTZ/DAZ stays in `lanmixer-audio`). Only recursive state is `g`: when `g_t == 0` and `g > −1e-6` dB, snap `g = 0.0`.
8. Fast path: when `g == 0` and peak below knee, skip log/pow; gain exactly 1.0 (makes the bit-exact test valid).
9. Master gain fixed at construction, no ramp (static config key in v1).
10. NaN-proofing required (decision 4.1) — defence in depth for TH-13; do not rely on ingest.
11. SPEC gaps → handoff note for 52b81c: snap threshold, ±32768 bus bound, non-finite rule, and that "transparent ≤ −6 dBFS" holds only for C > −4 dB. Do not edit SPEC.

## Out of scope

- Slot iteration/active-slot selection, a render-thread FTZ/DAZ setter, runtime master-gain changes/ramp, telemetry plumbing and bus meters, true-peak/look-ahead, criterion or any new dependency, SPEC edits.

## [fable] 2026-12-01 16:59 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body (subnormal gain state and 0*Inf defects in literal §5.9 designed around).

## [opus-limiter] 2026-12-01 17:05 UTC · handoff
Implemented in b510461. Ready for Gate 2.

API (crates/lanmixer-dsp/src/limiter.rs):
- `mix_into(bus: &mut [Frame], src: &[Frame])`: adds over the zipped min length. The caller zeroes the bus and picks the slots.
- `MasterBus::new(fs_out, ceiling_db, master_gain_db)`: non-finite values fall back to -0.3 / 0.0; values are clamped to -20..0 / -60..+6; `fs_out.max(1)`.
- `process(&mut [Frame])` works in place.
- `gain_reduction_db()` is the max reduction during the last process, in positive dB (0 for an empty block).
- `reset()`.
- Small additions beyond Gate 1 decision 2: getters `gain_db()` (the current state g, used by the tests for the finite/normal checks), `ceiling_db()` and `master_gain_db()` (the effective clamped values), and pub consts for the defaults, ranges, KNEE_DB, RELEASE_S, BUS_BOUND = 32768 and SNAP_DB = 1e-6.
- Per-frame order is exactly as in Gate 1 decision 4.
- The ceiling clamp value is 10^(C/20) computed in f64 and rounded down to f32, so |out| <= the exact ceiling.
- The knee guard is written as `peak < knee_lin || peak.is_nan()`. This is the same as `!(peak >= knee_lin)`; clippy's neg_cmp_op_on_partial_ord rejects the negated form.

Measured (tests/limiter.rs, --nocapture):
- Static curve, max error against the f64 §5.9 reference: 3.75e-6 dB. Swept C-6..C+40 in 0.1 dB steps for C in {-0.3, 0, -6, -20}.
- Transparency (C -0.3, 997 Hz at -6 dBFS, N 2^16, 48 kHz): output is bit-exact and the tone_level_db difference is 0.000 dB. 1.0 s after a 0.1 s +18 dBFS burst the difference is -1.3e-6 dB.
- Release: g/g0 after 0.1*fs frames is 0.367872 at 44.1 kHz (-0.002 % from 1/e), 0.367867 at 48 kHz (-0.003 %) and 0.367792 at 192 kHz (-0.024 %). Attack completes in the same frame.
- Stereo link: worst |gL - gR| is 8.7e-8 at C -0.3 and 1.0e-7 at C -6. This is measured post-clamp, which is stricter than the pre-clamp criterion.
- Denormal CI test: g reaches exactly 0.0 after 1.672 s (80265 frames at 48 kHz) following a +18 dBFS burst. g is 0 or normal on every frame, and the output is exactly 0.
- Timed denormal test (release build, Windows MSVC, 480-frame blocks, best of 5): tail seconds 5-25 took 1.868 ms against 1.888 ms on a fresh limiter, ratio 0.989.

SPEC gaps for 52b81c (SPEC not edited):
1. Release snap: §5.9 does not say what happens as g decays toward 0 dB. Taken literally, g = g*a gets stuck about 2400 ulp into the subnormal range forever (k*a rounds back to k while k*(1-a) < 0.5). This needs FTZ, or the snap rule used here (g_t == 0 and g > -1e-6 dB -> g = 0).
2. Bus bound: §5.9 has no rule for bounding bus samples. Summed slots, or ±Inf/1e30 reaching the bus despite ingest, are clamped to ±32768 before the master gain. A 0*Inf from an infinite peak would otherwise make the gain NaN.
3. Non-finite rule on the bus: NaN -> 0 and the rest clamped, which is defence in depth for TH-13. §5.2 only sanitizes at ingest (±4).
4. The §5.9 consequence "signals at or below -6 dBFS pass within 0.01 dB" holds only for C > -4 dB, because the knee starts at C-2. It also assumes 0 dB master gain and a limiter at rest.
5. Minor: the master gain is fixed at construction in v1 (static config key), so there is no ramp. Gain-reduction telemetry is defined here as the per-process-call maximum.

## [fable] 2026-12-01 17:11 UTC · decision
Gate 2 (Fable): APPROVE. 12.3M hostile frames: output always finite and <= ceiling; knee continuous; snap step 1.15e-7 linear; both departures accepted. Nits filed as 2aaff1; FTZ/DAZ requirement noted on 9e27ae.
