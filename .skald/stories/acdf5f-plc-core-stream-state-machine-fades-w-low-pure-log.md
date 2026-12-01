---
title: "PLC core: stream-state machine, fades, W_low (pure logic)"
status: "ready"
rank: 530
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c"]
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T18:51:57Z"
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

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.5.1 now fixes H = ceil(64·max(1, fs_in/fs_out)/2) (examples: W_low 608 / 256 / 562 / 1216); §5.3.4 adds Re-buffer → Priming (tested first) to the Streaming and Concealing rows and the Priming exit condition (both DLLs have a point, aligned start per §5.6.3); §5.5.2 specifies the re-buffer test and action (predicate PROVISIONAL, Appendix B.1); §5.5.3 drains events into a pending list instead of peeking. Implement against them.
