---
title: "Clock: 2 ms minimum head and TH-7 post-lock settle window (aa635f stop-rule fix)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-head"
created_at: "2026-12-01T22:19:25Z"
updated_at: "2026-12-01T22:22:22Z"
---
## Requirements

Human decisions 2026-12-01 on the aa635f stop rule (closed-loop sim: 1594/1600 loss-free runs; Fable analysis over 32,000 runs):

1. **TH-7 settle window (SPEC only).** Judge TH-7 peak and rms from **5 s after each lock switch**, with a loose **±16 ppm** peak bound inside that window (observed worst 11.6 ppm). Steady-state limits unchanged (±8 ppm peak, ≤ 3 ppm rms; ramp ±10 ppm). Cause: at the switch `δ = I = d̂`, so the error is the DLL rate estimate's own error (sd 1.6 ppm, tails to 9.8 ppm); every excursion is back under 8 ppm within 2.1 s. Fable measured 0/32,000 failures with a 5 s window (worst 5.89 ppm, ramp 8.46 ppm). Update §5.11 ("after lock" exclusions list) and B.1.
2. **Minimum head 1 ms → 2 ms (code + SPEC).** A single late arrival interval after lock raises `required` slightly over the target; the rise rule then re-adds a fresh head (1.5 × burst, min 1 ms), stepping the target ~3 ms and forcing a re-acquire (~14 % per stream-hour in simulation; ±3.5 cents for ~2 s). With the minimum head at 2 ms: 0 re-acquires in 32,000 × 60 s and 800 × 600 s runs; +0.48 ms mean target; start-up underruns halve. Change the one constant in `clock.rs` (`fresh_head`) and the §5.6.4 head formula, worked examples (recompute), head bound, ring-fit check and latency-cost text. The zero-re-acquire rule stays.

Fable also found (not in seeds 1–20; separate stories, not this one): TH-11 start-up underrun in 9/32,000 runs (t ≈ 0.1 s, mostly 44.1k 128/1024); TH-6 worst 14.48 s at 400 seeds.

## Acceptance

- [ ] SPEC §5.11: 5 s post-lock-switch settle window for TH-7 (±16 ppm inside), B.1 row; §5.6.4: 2 ms minimum head, worked examples and bounds recomputed (script in the handoff)
- [ ] `clock.rs`: minimum head 2 ms; unit tests for `fresh_head` and the worked examples updated and pinned
- [ ] Notes on aa635f with the exact window/mask definition the harness must apply
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## [steven] 2026-12-01 22:19 UTC · decision
Human decisions 2026-12-01 (aa635f stop rule): TH-7 judged from 5 s after each lock switch with ±16 ppm inside the window; minimum head raised from 1 ms to 2 ms; zero-re-acquire rule kept. Gate 1: Fable-analysed (aa635f stop-rule analysis); treated as pre-reviewed.
