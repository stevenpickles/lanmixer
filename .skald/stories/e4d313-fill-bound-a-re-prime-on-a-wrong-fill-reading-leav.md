---
title: "Fill bound: a re-prime on a wrong fill reading leaves the ring at W_low and starts an underrun chain (R2 of 10ae96: 4 to 9 a second for 9 to 23 s)"
status: "ready"
rank: 820
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-09T01:35:46Z"
updated_at: "2026-12-09T01:35:46Z"
---
## Requirements

Filed from 10ae96 (triage of the underrun chain in a71b96 loaded runs 2 and 124), outcome branch "not reproduced in R1, R2 confirms the chain". Needs its own Gate 1.

## What 10ae96 measured

`clock_sim` `full_rebuffer_chain` (48 kHz +100 ppm, capture 48, render 480, 20 seeds):

* **R1 (origin): not reproduced.** All 29 cells are healthy in 20 of 20 seeds (580 runs). The cells cover short render stalls caught up 100 µs apart (30 to 115 ms, across `RENDER_GAP`), the delay patterns of runs 2 and 124, and pauses of 27, 45 and 49 ms after 1, 2 or 5 overdue blocks after a 100 or 115 ms gap, each with 16 ms holds. Results: no fill-bound re-prime, 0 underruns in the chain window, `|Ŷ − Y|` ≤ 0.012 ms, and the DLL fill within 0.68 ms of the ring (relative to its own 10 to 30 s mean). The wrong reading in the records comes from outside what the sim models: the WAV driver's unrecorded window, or the runtime around the DSP.
* **R2 (consequence, from the 3c5627 limit G2):**
  * In 20 of 20 seeds, the fill-bound re-prime after the catch-up reads 29 to 98 ms above the ring. Its skip is clipped to `W_low`, and the ring is left within ±1 ms of `W_low`.
  * The cycle is: LowWatermark → Concealing with the debt never covered → debt limit (Stalled, 50 ms) → restart → Primed, with the skip clipped again on the same reading. There are 55 to 103 such restarts per run, and `restarts` does not count them.
  * Cost: 74 to 143 underruns after the catch-up at 4.3 to 7.4 a second, ending 14 to 23 s after it. It ends when the reading has decayed below the skip's room, not at a fill-bound re-prime.
  * With a 16 ms hold first (target about 40 ms, as in the records): 50 to 104 underruns at 4.7 to 8.8 a second, ending 9 to 14 s after the catch-up and before the next fill-bound re-prime.
  * The records showed about 25 a second for 10 s, ending at the second fill-bound re-prime. The sim's arrivals are steadier, so how the real breaks end is not reproduced.

## Candidates (named at 10ae96 Gate 1, not decided)

1. On a re-prime requested by the fill bound, limit the skip so that the ring keeps `target_frames` (`avail − target_frames` in place of `avail − W_low`). An honest backlog is skipped as now; a reading above the ring is not. Note: in the sim the chain is fed mostly by the debt-limit restarts' ordinary Primed blocks, which this candidate does not touch.
2. Treat a skip clipped by more than `FILL_BOUND_MS` as proof that the reading is wrong. In the Concealing that follows it, allow a refill without waiting for the spacing. Possibly also: do not trust the reading in the restarts' Primed skips while it stays proven wrong.

Either one needs the frames-lost cases of `render_stall.rs` (one re-prime, fill on the target 5 s later) to hold, and the R2 rows of `full_rebuffer_chain` as its before/after table.

## Also open

* The origin of the wrong reading in the real runtime: a WAV-driver window, or a delay the sim lacks. It needs loaded-batch records with the driver's render timestamps.
* Whether the sim should model arrival jitter that lets a break at `W_low` resume (the records' 25 per second).
