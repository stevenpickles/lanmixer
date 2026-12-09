---
title: "Fill bound: a re-prime on a wrong fill reading clips its skip to W_low and the ring stays there (underrun chain; R2 of 10ae96: 4 to 9 a second for 9 to 23 s)"
status: "ready"
rank: 820
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-09T01:35:46Z"
updated_at: "2026-12-09T02:02:00Z"
---
## Requirements

Filed from 10ae96 (the triage of the underrun chain in a71b96 loaded runs 2 and 124). The outcome branch was "not reproduced in R1, R2 confirms the chain". This story needs its own Gate 1. The text below was rewritten after 10ae96's Gate 2 (PR #157), which split R2's breaks by phase.

## What 10ae96 measured

`clock_sim` `full_rebuffer_chain` (48 kHz +100 ppm, capture 48, render 480, 20 seeds):

* **R1 (origin): not reproduced.** All 29 cells are healthy in 20 of 20 seeds (580 runs). The cells are:
  * short render stalls caught up 100 µs apart (30 to 115 ms; 99 and 100 ms are not a clean pair around `RENDER_GAP`, since a stall of `len` gives a gap of `len` to `len` + 10 ms);
  * the delay patterns of runs 2 and 124;
  * pauses of 27, 45 and 49 ms after 1, 2 or 5 overdue blocks, following a 100 or 115 ms gap;
  * each with 16 ms holds.

  Results: no fill-bound re-prime, 0 underruns in the chain window, `|Ŷ − Y|` ≤ 0.012 ms, and the DLL fill within 0.68 ms of the ring (relative to the run's own 10 to 30 s mean). The origin of the wrong reading in the records is open.
* **R2 (consequence, from the 3c5627 limit G2).** Counts are by phase: UR underruns, DL debt-limit restarts, res resumes, clip Primed blocks with a clipped skip.
  * *During the slow catch-up:* 63 to 67 UR, all of them DL (0 res), each restart's Primed skip clipped to `W_low` on the wrong reading. **The ring is at `W_low` before the fill bound re-primes, and the chain is already running.**
  * *From the end of the catch-up to the first fill-bound re-prime after it:* 5 to 58 UR (DL 2 to 29, res 0 to 50).
  * *That re-prime* comes 3.6 to 8.7 s after the catch-up and reads 29 to 98 ms above the ring. Its skip is clipped to `W_low` in 20 of 20 seeds.
  * *After that re-prime:* 22 to 106 UR, mostly resumes (res 20 to 95, DL 1 to 28).
  * *Totals after the catch-up:* 74 to 143 UR at 4.3 to 7.4 a second.
  * *Timing:* the last clipped Primed block is 7.0 to 14.3 s after the catch-up, and the last underrun 14.2 to 22.6 s after it. So resumed breaks continue for up to 13.7 s (4.9 s or more in 19 seeds) with no clipped skip. At the last underrun the reading is within −1.4 to +6.5 ms of the ring and `e_f` is negative. What ends the breaks is not determined.
  * *Held variant (a 16 ms hold first, target about 40 ms as in the records):* 50 to 104 UR after the catch-up, at 4.7 to 8.8 a second. The runs are bimodal:
    * in 8 seeds every break after the fill-bound re-prime (one resume aside) is a debt-limit restart, and the chain ends 0.2 s after the last clipped skip, at a restart whose skip is no longer clipped;
    * in the other 12, the breaks mostly resume and continue 1.4 to 8.8 s after the last clipped skip.
  * The records showed about 25 a second for 10 s, ending at the second fill-bound re-prime. The sim reproduces neither that rate nor that end.

## Candidates (named at 10ae96 Gate 1, not decided)

1. On a re-prime requested by the fill bound, limit the skip so that the ring keeps `target_frames` (`avail − target_frames` in place of `avail − W_low`). An honest backlog is skipped as now; a reading above the ring is not. **R2 is not a clean before/after case for this candidate:** in G2 the ring is at `W_low` before the fill-bound re-prime (from the catch-up's own debt-limit restarts), so a test for it needs a case where the wrong reading arrives with the ring on the target.
2. Treat a skip clipped by more than `FILL_BOUND_MS` as proof that the reading is wrong. In the Concealing that follows it, allow a refill without waiting for the spacing.

Either one needs the frames-lost cases of `render_stall.rs` (one re-prime, fill on the target 5 s later) to hold.

## Also open

* The origin of the wrong reading. It needs loaded-batch records with the driver's render timestamps.
* What ends the resumed breaks after the last clipped skip (not measured in 10ae96).
