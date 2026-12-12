---
title: "Pre-lock: the fill reading jumps by a render callback's length and decays with the DLL; the acquisition clamp follows it and the slot underruns (a71b96 runs 21, 7)"
status: "ready"
rank: 800
tags: ["epic:m1-core", "model:opus"]
blocked_by: ["10ae96"]
created_at: "2026-12-09T01:20:46Z"
updated_at: "2026-12-09T01:20:46Z"
---
## Requirements

Split from 10ae96 at its Gate 1 (Fable, 2026-12-08), part (b). Not tagged for 0.2.1 (orchestrator's decision on 10ae96). Blocked by 10ae96: it builds the `clock_sim` stall-and-hold cases this story reuses, and its result says whether a stall below `RENDER_GAP_NS` can set the render DLL's phase late.

**Records** (a71b96 loaded batch on A, 2026-12-08, `dev` at f0efa7f, 32 busy loops; `raw_socket_session_writes_the_tone_to_the_wav`). Both runs are before the first lock (the trim steps to the ±2000 ppm acquisition clamp in one sample).

Run 21 (failed: gap 90 ms, limit 80 ms, `chain (18 underruns)`; 53 underruns, no re-buffer; implied longest render callback 58.9 ms; sender worst pause 6.2 ms). 1 Hz samples:

```
 7 streaming  fill 23.26 T 23.25 d    13.31 u  0 rb 0
 8 streaming  fill 75.37 T 25.25 d  2000.00 u  0 rb 0
 9 streaming  fill 77.54 T 25.25 d  2000.00 u  0 rb 0
10 streaming  fill 55.94 T 25.25 d  2000.00 u  0 rb 0
11 streaming  fill 40.69 T 25.50 d  2000.00 u  0 rb 0
12 concealing fill 30.92 T 25.50 d  2000.00 u 16 rb 0
13 streaming  fill 25.81 T 25.50 d  2000.00 u 34 rb 0
14 streaming  fill 23.04 T 25.50 d -2000.00 u 51 rb 0
```

Run 7 (failed: gate not steady after 90 s): the fill reading jumped by +25 to +35 ms about every 30 s (samples 11, 42 and 72), each gone in about 4 s at ±2000 ppm with no re-buffer; the WAV driver's longest render callback was 53.3 ms.

**Reading at Gate 1 (not measured).** d0e2a9 covers a real backlog before the lock (a frames-lost stall: the ring holds the extra frames and the clamp works them off at 2 ms/s). These records are something else. In run 21 the reading falls by 20 ms/s while +2000 ppm removes 2 ms/s, and the steps (from 21 ms: 56.5, 34.9, 19.7, 9.9, 4.8) shrink by 0.4 to 0.6 per second, the rate of a young DLL's least-squares gain. So the fill reading (`SlotClock::fill_ms`, the DLL fill) was above the ring by about the render callback's length and decayed with the DLL, as in 10ae96's runs 2 and 124 after the lock. The cost before the lock is different: there is no fill bound (SPEC §5.6.3 Limits (3)), so no re-prime, but the acquisition loop follows the reading to the clamp and plays about 2 ms of real audio per second out of the ring; after 4 s the ring is near `W_low` and the slot underruns (16 to 18 a second in run 21) until the reading is right and the loop has refilled. In run 7 the same excursion keeps the gate from seeing 5 steady pairs.

**To do.**

1. In `clock_sim` (`prelock_stall.rs`, with the case builders of 10ae96's `rebuffer_chain.rs`): the patterns that 10ae96 found to give a late phase (or, if it found none, the limit case it used for the consequence), placed 1 to 8 s after the first Primed block and before the first lock. Count per run: the largest DLL fill minus ring fill, the time at the clamp, the ring's lowest margin over `W_low`, the underruns, and the time from the stall to the first lock.
2. Decide with the table whether a rule is needed before the lock (for example: no loop update while the reading and the ring disagree by more than a bound; or the pre-lock refill of dcf2fb extended to this case), or whether the fix of the origin (10ae96 or its follow-up) removes it. A rule gets its own story and Gate 1.
3. Say how this relates to d0e2a9: same rule, or two.

No hardware is needed.

## Acceptance

- [ ] Gate 1 decision at claim time, after 10ae96's result is known
- [ ] The `clock_sim` cases are committed (asserted where healthy, printed where they show the defect) and their table is in a decision note
- [ ] Outcome: a rule story filed with the reproducing cells, or a closing note that the origin's fix removes the case (with the before/after rows), or a closing note with what the reproduction lacks
