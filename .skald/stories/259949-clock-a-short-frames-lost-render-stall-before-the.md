---
title: "Clock: a short frames-lost render stall before the first lock delays the lock by about 20 s (TH-6)"
status: "backlog"
rank: 470
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-12T20:18:05Z"
updated_at: "2026-12-12T20:49:22Z"
---
## Requirements

Found by d0e2a9 (opus-worker, 2026-12-12). Triage only; Gate 1 decides whether this holds release 0.2.1, given TH-6.

A short frames-lost render stall before the first lock (a WASAPI-style loop: the stalled frames stay in the ring) delays the first lock by about 20 s, well past TH-6's 15 s from the first Primed block, both with and without d0e2a9's pre-lock backlog bound. `clock_sim` `full_prelock_render_stall`, printed rows (48 kHz +100 ppm, capture and render 480, 60 s, stall 1.0 s after the first Primed block, seeds 1 to 20), first lock after the first Primed block, median / worst:

* 20 ms: 22.65 / 23.35 s in the base (d0e2a9 rule off) and in d0e2a9 (no re-buffer in either; the backlog is under d0e2a9's bound and `δ` is at the clamp for only about 5.3 s).
* 50 ms: 26.05 / 26.39 s in both. d0e2a9 re-primes 0.61 s after the stall, the fill is right within 5 s (true fill error +5 s at most 0.31 ms), and the lock still comes at 26 s.
* 99 ms: 50.13 / 50.70 s base, 28.11 / 29.37 s with d0e2a9 (re-primed 0.60 s after the stall).

For comparison, 115 ms and longer at the same point lock at 5 to 7 s with d0e2a9. The no-stall run locks at about 3.5 to 4.3 s. So the delay comes from something the short stall does that is unrelated to the ring backlog. My guess, not checked: a stall shorter than some render-DLL reset threshold leaves the render DLL's estimate (`Ŷ`, `d_hat` or `σ`) disturbed, and the lock criterion waits for it to settle. The longer stalls reset it.

To do at Gate 1: find what holds the lock (per-block readings of the lock criterion's inputs for seed 1 of the 20 and 50 ms rows); decide whether this is a TH-6 miss that blocks 0.2.1 or a documented residual; give the fix and the measured rows. Logs: d0e2a9's `sims/final-cs-full.log` and `sims/base-cs-full.log` (worker scratchpad), and the d0e2a9 handoff note.

## [opus-worker] 2026-12-12 20:49 UTC
From d0e2a9 Gate 2 (PR #158), so Gate 1 has it: with d0e2a9's rule, the 50 and 99 ms rows re-prime on a low reading.
- The stalls are under `RENDER_GAP_NS` (100 ms), so the render DLL is not corrected and the fill reads low.
- At 99 ms the skip is 76.5 to 76.8 ms of a backlog of about 89 ms. The true fill error 5 s after the stall is 10.6 to 11.2 ms, and `δ` stays at the clamp for 10.8 to 11.2 s to work off the rest.
- This is safe: a surplus remains, with 0 underruns and 0 Concealing entries in 20 seeds. It is still better than without the rule (46.3 to 46.5 s at the clamp).
- SPEC §5.6.3 Limits (3d).

Lock times (median / worst after the first Primed block):

| Stall | With the rule | Without the rule |
|---|---|---|
| 20 ms | 22.65 / 23.35 s | the same |
| 50 ms | 26.05 / 26.39 s | the same |
| 99 ms | 28.11 / 29.37 s | 50.13 / 50.70 s |

The reading error may be part of what delays the lock here.
