---
title: "PLC core: stream-state machine, fades, W_low (pure logic)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c"]
assignee: "opus-plc"
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T18:33:11Z"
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

- [ ] To be set at Gate 1 (claim time)
