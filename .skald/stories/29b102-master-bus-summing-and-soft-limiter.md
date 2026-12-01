---
title: "Master bus summing and soft limiter"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "d24d2d"]
assignee: "opus-limiter"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T16:59:11Z"
---
## Requirements

Sum active slots in f32, master gain, stereo-linked sample-peak soft limiter (zero lookahead,
instant attack, ~100 ms release) plus final hard clamp; FTZ/DAZ on the DSP thread.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] |out| ≤ `10^(C/20)` every sample for: 8 summed 0 dBFS sines, ±4.0 steps, `f32::MAX`, ±Inf, NaN, and a seeded random loop at 44.1/48/192 kHz; output always finite, gain state never NaN/Inf
- [ ] Static curve matches §5.9 (f64 reference) within 0.01 dB, swept C−6..C+40 dB in 0.1 dB steps (first-frame output, fresh limiter); zero peak gives 0 dB reduction
- [ ] Transparency at C = −0.3, master 0 dB: 997 Hz sine at −6.00 dBFS peak, N = 2^16, bit-exact in/out, and `analysis::tone_level_db` difference ≤ 0.01 dB; after a +18 dBFS burst, the same tone is within 0.01 dB by 1.0 s
- [ ] Release: reduction falls to 1/e (±2 %) in `0.1·fs` frames; attack in the same frame
- [ ] Stereo link: L hot, R at −20 dBFS → `out_R/in_R == out_L/in_L` every frame (pre-clamp, within 1e-6)
- [ ] Denormals (CI): after a burst, 30 s of zeros in 1-frame blocks; every frame the state is `0.0` or `is_normal()`, exactly `0.0` by 3 s; output exactly 0
- [ ] Denormals (timed, `#[ignore]`): tail seconds 5–25 vs. same length on a fresh limiter, best of 5 with `std::time::Instant`, ratio ≤ 2; numbers in the handoff note
- [ ] `assert_no_alloc` around `mix_into` + `process` in three states (limiting, releasing, idle) in `tests/no_alloc_limiter.rs`
- [ ] No manifest or `Cargo.lock` change; fmt, clippy -D warnings, test, doc pass with `--locked`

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
