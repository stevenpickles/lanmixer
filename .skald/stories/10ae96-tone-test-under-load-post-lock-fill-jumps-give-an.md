---
title: "Tone test under load: fill jumps after a steady stretch give an underrun chain after a re-buffer, and a gate miss with no evidence (a71b96 runs 2, 7, 21, 124)"
status: "backlog"
rank: 450
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-09T00:50:21Z"
updated_at: "2026-12-09T00:59:16Z"
---
## Requirements

Found in a71b96's loaded batch on A (2026-12-08, `dev` at f0efa7f, debug test binary, 32 busy loops, block 1 valid: 32.5 s per run, median service passes 99). 3 of 300 runs failed `raw_socket_session_writes_the_tone_to_the_wav` (runs 2, 7 and 21 of `a71b96-batch`), none of them with a starved sender (sender worst pause 14.0, 15.3 and 6.2 ms; monitor worst 13.9, 7.1 and 6.2 ms). In all three the stream had been Streaming near its target for 7 to 15 s when the fill jumped (render side late), and the test failed on what followed. No open story covers it: d0e2a9 is the pre-lock frames-lost backlog at the acquisition clamp (it may be part of runs 7 and 21), d89766 the 90 ms gap at the start of the tone.

**Run 2: an underrun chain of about 260 underruns over 10 s after a re-buffer, with `rebuffers` still** (gap 110 ms, limit 80 ms, gap kind `chain (48 underruns)`, n 0). 1 Hz samples from the test's telemetry log (state, fill, target, burst, trim, underrun, rebuffers):

```
16 streaming  fill 24.01 T 24.00 U  5.07 d   -3.50 u   0 rb 0
17 streaming  fill 28.17 T 24.00 U  5.26 d    0.80 u   0 rb 0
18 concealing fill 51.35 T 39.77 U 16.02 d   -4.39 u   6 rb 1
19 concealing fill 43.94 T 39.77 U 16.02 d   -4.95 u  26 rb 1
20 streaming  fill 36.70 T 39.77 U 16.02 d    0.09 u  54 rb 1
21 concealing fill 31.14 T 39.77 U 16.02 d   -4.71 u  82 rb 1
22 concealing fill 44.51 T 39.77 U 16.02 d   -9.83 u 108 rb 1
23 streaming  fill 23.12 T 39.77 U 16.02 d  -15.27 u 132 rb 1
24 concealing fill 20.19 T 39.77 U 16.02 d  -20.31 u 161 rb 1
25 concealing fill 18.07 T 39.77 U 16.02 d  -25.67 u 184 rb 1
26 streaming  fill 16.37 T 39.77 U 16.02 d  -30.07 u 214 rb 1
27 concealing fill 14.96 T 39.77 U 16.02 d  -34.55 u 243 rb 1
28 streaming  fill 39.62 T 39.77 U 16.02 d   -6.32 u 266 rb 2
```

The trim moves by about 5 ppm per sample (the tracking slew), so the slot looks locked; the second re-buffer comes about 10 s after the first, which matches `FILL_REPRIME_SPACING_S` (10 s) of the fill bound (709261). About 25 underruns per second while the fill reads at or above the target (samples 18 to 22) is not explained by the records.

`STALLS tone: monitor 1 >= 10ms, 0 >= 20ms, worst 13.9 ms; sender 1 >= 10ms, 0 >= 20ms, worst 14.0 ms; WAV driver worst wake 10.5 ms, worst write 44.1 ms; 0 stall events, 268 gaps, 268 breaks; longest gap 110 ms at 18790 ms (limit 80.0 ms); target 23.0..39.8 ms, burst 16.0 ms; underrun 267, rebuffers 2, restarts 0; before the gap [-0.8 s, Concealing, target 39.8 ms, burst 16.0 ms, fill 51.4 ms, delta -4.4 ppm, setpoint 39.8 ms, underrun 6, rebuffers 1, restarts 0], after it [+1.1 s, Streaming, target 39.8 ms, burst 16.0 ms, fill 36.7 ms, delta +0.1 ppm, setpoint 39.8 ms, underrun 54, rebuffers 1, restarts 0] (mapping error 113.8 ms); gap kind chain (48 underruns), n 0, T 39.8 ms, U 16.0 ms`

**Run 21: a +52 ms fill jump with no re-buffer, then 52 underruns** (gap 90 ms, limit 80 ms, `chain (18 underruns)`, n 0):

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

The trim steps to the clamp in one sample, so this looks like the pre-lock frames-lost case of d0e2a9 (no fill bound before the lock); the underrun chain while the fill reads above the target is the part d0e2a9 does not describe. WAV driver worst wake 15.8 ms, worst write 17.8 ms.

**Run 7: gate not steady after 90 s, "with no host stall".** The fill jumped by +25 to +35 ms about every 30 s (samples 11, 42 and 72), each worked off over about 4 s at ±2000 ppm with no re-buffer, so the 5 steady sample pairs never came. The WAV driver's longest render callback was 53.3 ms (10.8 s in), but the evidence rule counts only a monitor overshoot of 20 ms, a sender pause of 50 ms or a WAV driver sleep overrun or file write of 100 ms. Message: `gate: not steady after 90.0048001s, with no host stall (...): WAV driver: worst wake-up overshoot 13.1 ms ending 10.4 s in, longest render callback 53.3 ms ending 10.8 s in, longest file write 31.8 ms ending 41.3 s in; worst monitor overshoot 7.1413ms; worst sender pause 15.3323ms`.

The full logs were `scratchpad/a71b96-batch/run-2.log`, `run-7.log`, `run-21.log` (session scratchpad; the quotes above are the record).

To decide at Gate 1: whether the render-side fill jumps are a host effect that the evidence rule should name (the WAV driver's render callback), a server defect (an underrun chain with the fill at or above the target; a 10 s chain allowed by the fill bound's spacing), or both; and what a reproduction needs (A under 32 busy loops gave 3 in 100 runs in block 1, then 0 in 200).

## [orchestrator] 2026-12-09 00:59 UTC · decision
From a71b96's Gate 2 (Fable), findings 1 to 3; corrections to the body above.

**Run 124 (block 2) is the same chain as run 2**, and passed only because its longest gap sat next to the first re-buffer and got the `restart (1)` limit:

`STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 6.7 ms; sender 4 >= 10ms, 0 >= 20ms, worst 15.7 ms; WAV driver worst wake 37.3 ms, worst write 26.6 ms; 0 stall events, 216 gaps, 217 breaks; longest gap 100 ms at 29260 ms (limit 145.9 ms); target 22.8..38.2 ms, burst 17.7 ms; underrun 216, rebuffers 2, restarts 0; before the gap [-0.3 s, Streaming, target 38.2 ms, burst 17.7 ms, fill 54.7 ms, delta +2.1 ppm, setpoint 25.3 ms, underrun 0, rebuffers 0, restarts 0], after it [+0.6 s, Streaming, target 38.2 ms, burst 17.7 ms, fill 64.3 ms, delta +1.8 ppm, setpoint 38.2 ms, underrun 8, rebuffers 1, restarts 0] (mapping error 131.2 ms); gap kind restart (1), n 1, T 38.2 ms, U 17.7 ms`

So the chain after a re-buffer occurred in 2 of 300 runs (2 and 124), in blocks 1 and 2; block 2 had no build-process sighting. The body's "3 in 100 runs in block 1, then 0 in 200" holds only for test failures. The tone test passes with 216 WAV gaps in about 10 s because it checks only the longest gap: a test-strength gap to cover here.

**Implied render callbacks.** The `STALLS` mapping error is worst wake + longest callback + longest write + 10 ms, giving a longest render callback of about 49.2 ms (run 2), 58.9 ms (run 21) and 57.3 ms (run 124), next to run 7's printed 53.3 ms. Of 67 attempts with a mapping error, only 7 imply 40 ms or more (runs 2, 7, 21, 27, 97, 124 and one more). All four bad runs have a roughly 50 ms render callback that the evidence rule does not count.

**Scope.** Only run 2 is clearly post-lock; runs 7 and 21 go straight to the ±2000 ppm acquisition clamp (d0e2a9's regime). Title changed accordingly. Gate 1 should split: (a) the chain after a re-buffer (runs 2, 124): a likely server state (about 25 Concealing entries a second for about 10 s, ending exactly at the second re-buffer, `FILL_REPRIME_SPACING_S`, with no stall event), possibly a 0.2.1 regression through 709261's fill bound or the re-buffer rules; (b) run 21 against d0e2a9; (c) run 7's evidence-rule gap (render callback duration).

**Release decision (orchestrator):** 10ae96 keeps `release:0.2.1` for a bounded triage of (a) only, not a fix: a clock_sim or pipeline_sim case (locked stream, ~16 ms burst, ~50 ms render stall, re-buffer, count underruns over the next 10 s). If it reproduces, (a) is a release blocker; if not and the cause traces to the WAV test driver, (a) joins the evidence-gap work and leaves 0.2.1. (b) and (c) do not hold 0.2.1.
