---
title: "Render-side stream consumer wiring (ring + ASRC + PLC + clock)"
status: "ready"
rank: 540
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "a24577", "acdf5f"]
created_at: "2026-12-01T17:34:46Z"
updated_at: "2026-12-01T17:34:46Z"
---
## Requirements

Split from 42cc2c at Gate 1. Wire the per-slot render-side consumer: frame ring + event queue drain (no peek: snapshot available frames, then drain events into a fixed pending buffer) + ASRC (0b18ec) + PLC core + clock recovery (a24577). Covers gap-window alignment to the ASRC window (H, φ), ASRC history refill after Reset, and concealment debt advancing at ρ.

Gate 1 for this story runs at claim time.

## Acceptance

- [ ] To be set at Gate 1 (claim time)
