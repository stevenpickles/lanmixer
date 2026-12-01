---
title: "Render-side stream consumer wiring (ring + ASRC + PLC + clock)"
status: "ready"
rank: 540
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "a24577", "acdf5f"]
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T18:51:56Z"
---
## Requirements

Split from 42cc2c at Gate 1. Wire the per-slot render-side consumer: frame ring + event queue drain (no peek: snapshot available frames, then drain events into a fixed pending buffer) + ASRC (0b18ec) + PLC core + clock recovery (a24577). Covers gap-window alignment to the ASRC window (H, φ), ASRC history refill after Reset, and concealment debt advancing at ρ.

Gate 1 for this story runs at claim time.

## Acceptance

- [ ] To be set at Gate 1 (claim time)

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): the render-side wiring is now specified in SPEC §5.3.4 (Priming exit needs both DLLs to have a point and uses the aligned start; Streaming and Concealing rows test Re-buffer → Priming first), §5.5.1 (W_low with H = 32/35/64/128), §5.5.2 (re-buffer test at block start, before the low watermark and Concealing check 1; fade-out in Streaming, debt dropped in Concealing, R kept, `rebuffers` counted, loop resumes in tracking), §5.5.3 (events are drained into a pending list each block), §5.6.3 (Start of Streaming alignment; target-change effects by state) and §5.6.4 (target_frames hysteresis updated every render block before the §5.5 state checks). Implement against them.
