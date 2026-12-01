---
title: "PLC core: stream-state machine, fades, W_low (pure logic)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c"]
assignee: "opus-plc"
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T18:39:42Z"
---
## Requirements

Split from 42cc2c at Gate 1. Implement in `crates/lanmixer-dsp/src/plc.rs` the render-side concealment logic of SPEC §5.5 as pure, allocation-free logic that moves no audio:
- fade envelope with `F = round(fs_out × 0.002)` frames and the min-of-two-ramps rule for overlapping fades;
- `W_low` in the §5.5.1 integer form, with `H` as a parameter;
- the stream-state decision machine (Priming / Streaming / Concealing / Stalled / Idle) with the §5.5.2 per-block check order, setting `restart_request` when entering Stalled;
- EOS/Reset handling per §5.5.3 (including Priming and the watermark exemption up to a pending `at`).

Inputs per render block: `rho`, `target_frames`, `H`, `B` (block size), available frames, pending events. Owns TH-14 and the "2 ms ramp" and "stall fades out / resume fades in" acceptance from the original 42cc2c.

Gate 1 for this story runs at claim time (it should incorporate the S4 outcome if available).

## Acceptance

- [ ] Only `crates/lanmixer-dsp/src/plc.rs` changes; no manifest, `ingest.rs` or `ringbuf.rs` edits
- [ ] `fade_frames(fs_out)` gives 88 / 96 / 192 / 384 (44.1/48/96/192 kHz)
- [ ] `w_low_frames(fs_in, fs_out, B, H)` in the u64 integer form gives 608, 256, 562, 1216, 2432 (192 k → 48 k, B 480), and 611 for 48 k → 44.1 k, B 441, H 35 (exact product must not round up)
- [ ] TH-14 holds structurally: over seeded random event/command sequences (B ∈ {48, 128, 480, 1024}, all four F), consecutive gains differ by ≤ 1/F (checked on integer numerators), and gain is 0 in every non-Streaming state
- [ ] §5.5.2 order table tests: late burst tail + EOS resumes (check 1 before check 2); EOS with `at ≤ R + debt` → Idle; Reset → Priming; debt > G → Stalled, discards to W, reports `restart_request = generation` exactly once, incl. while frames keep arriving
- [ ] Final-segment exemption: no Concealing while `R < at`; fade reaches 0 at `at`; a segment shorter than 2F uses the min of the two ramps and never reaches unity
- [ ] EOS and Reset handled in all five states; a foreign-generation Reset rebinds; the EOS-marker timeline in Priming goes Idle
- [ ] Re-buffer input: Streaming → fade → Priming and Concealing → Priming, R kept, counted once; ignored in other states and during a final segment
- [ ] Priming exit needs `avail ≥ target_frames` and `clocks_ready`
- [ ] Every public entry point runs under `assert_no_alloc` and never panics for any input (non-finite or ≤ 0 `rho`, `at < R`, full pending buffer)
- [ ] Handoff lists differences against the merged e103f6 SPEC text (re-read §5.5 and §5.3.4 before Gate 2)

## Gate 1 decisions (Fable)

1. Do not wait for e103f6: implement against `docs/design/clock-asrc.md` plus the binding corrections in story e103f6 (`skald show e103f6`). The re-buffer predicate stays outside this module as a boolean input.
2. API: `PlcCore::push_event(IngestEvent)` into a fixed buffer of `SLOT_EVENT_CAPACITY`, and `block(&BlockInput) -> BlockPlan`. Input: `w` (snapshot taken before the drain, per 42cc2c decision 13), `r`, `phi`, `rho`, `b`, `target_frames`, `h`, `clocks_ready`, `rebuffer`; `W_low` computed inside. Plan: `discard_to: Option<u64>` before rendering with `refill_history`; `render_frames` then `silent_frames` (prefix and suffix suffice); `discard_after`; state before/after with cause; `underrun`, `rebuffered`, `restart_request: Option<u32>`; `rebind: Option<(generation, fs_in, channels, epoch)>`; untouched `Gap`s passed through. Gains via `gains(&mut [f32])` or a per-frame call. The module is pure; 6e253b calls `StreamShared::request_restart`.
3. Position mapping: one canonical `out_frames_until(r, phi, rho, x)` = smallest k with `r + floor(phi + rho·k) ≥ x`. 6e253b proves the ASRC agrees.
4. Fade envelope: integer level 0..=F, gain = level/F; `fade_in`, `fade_out`, `fade_out_by(deadline)`; gain = min of up and down ramps; a started fade-out is latched (never re-timed when `rho` changes); no instant cut — a foreign-generation Reset, or an event with `at ≤ R` while audible, fades over F first. When B < F the fade spans blocks; Concealing or Priming begins when the level reaches 0.
5. Debt: f64, `+= rho × silent frames`. G reuses `ingest::gap_limit_frames`.
6. `StreamState` (five variants) lives in `plc.rs`. Clock freeze/resume is derived by 6e253b from reported transitions. Provide pure helper `prime_skip(fill_minus_target, avail, w_low)`.
7. Tests in-module only, local seeded PRNG, a model consumer advancing `R` by `floor(phi + rho·n)`. No new dependencies.

## Out of scope

- Gap fade alignment, ASRC history refill, ring/queue I/O (6e253b); the re-buffer predicate, target and DLLs (a24577); atomic telemetry (a34ce8); Releasing and device loss (891428); 5 ms strip ramps.

## [fable] 2026-12-01 18:39 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance and decisions in body; implement now against the S4 note + e103f6 binding corrections.
