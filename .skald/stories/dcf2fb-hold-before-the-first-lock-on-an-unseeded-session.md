---
title: "Hold before the first lock on an unseeded session: underrun and 2000 ppm excursion"
status: "backlog"
rank: 330
tags: ["epic:m2-windows", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-08T13:12:55Z"
---
## Requirements

Found while specifying `c11f29` (Gate 1 note, "not fixed here"). A network hold that arrives before the first lock of a session that has no burst seed (a new client name, or the first session after a server restart) is not covered by the target: it underruns, and the acquisition loop answers the fill step at its +-2000 ppm clamp for about 4 s (an audible pitch excursion). The pre-lock rules were kept unchanged by `c11f29` (D6).

Options to weigh: a larger pre-lock head, holding the target rise without a loop restart before the lock, or a slower acquisition response to a fill step caused by a late burst. The persisted burst memory (`9c2f1b`) covers the restart case for known names only.

## Acceptance

- [ ] A clock_sim run with a hold 5 s after the start of an unseeded session shows the current behaviour (underrun, trim at the clamp) and the chosen fix removes or bounds it
- [ ] SPEC §5.6.3/§5.6.4 updated for any rule change; the loss-free matrix and the c11f29 hold runs still pass

## [opus-worker] 2026-12-07 03:57 UTC
From 9a7ea3 (opus-worker): the PR #74 pattern in `clock_sim` (`full_prelock_render_stall`, `clock_sim/prelock_stall.rs`, printed only), on dev at f4e93d3 with the a00397 render-gap rule. 48 kHz +100 ppm, capture and render blocks 480, unseeded session (`burst_seed_ns = 0`), 60 s, seeds 1 to 20. Three 40 ms network holds (`sim::Hold`) at 0.9, 2.4 and 3.9 s after the first Primed block, each followed 0.1 s later by a 115 ms render stall (catch-up, overdue blocks 100 µs apart). The run without holds or stalls locks 3.40 to 6.71 s after the first Primed block.

* With the stalls: first lock 20.80 to 21.49 s after the first Primed block (median 21.07 s; 14.78 to 17.79 s later than without), `δ` at the 2000 ppm acquisition clamp for 17.33 to 17.79 s, the target raised from about 26.5 ms to 63.73 ms in every seed (end target +37.08 to +37.58 ms against the run without), 3 Concealing entries and 3 underruns in every seed, 0 re-buffers and re-acquires, TH-9 met (`|δ|`/clamp = 1.000).
* **The same holds without the stalls:** first lock 20.73 to 21.39 s (14.68 to 17.73 s later), `δ` at the clamp 17.49 to 17.92 s, target 63.73 ms, 3 Concealing entries and 3 underruns in every seed.

So the PR #74 outcome is the arrival side: the render stalls add nothing measurable (lock within 0.1 s of the holds-only run). Render stalls alone before the first lock (20 ms to 0.5 s, catch-up) were measured harmless by 9a7ea3: first lock at most 7.05 s, at most 1.46 s later, target unchanged within 0.042 ms, no underrun. The 15 s TH-6 bound is missed by the holds alone in 20 of 20 seeds.

## [fable] 2026-12-08 13:12 UTC
From 7fd335's Gate 1 (Fable, 2026-12-08): evidence from the loaded tone test (be2d1b's batches on A, 32 busy loops, debug). Under that load the test sender's 2 ms naps take about 17 ms, so the server sees a sender in 17 ms bursts with pauses of 30 to 70 ms: the hold-before-the-first-lock case of this story, on the real server path. The session is unseeded (a new name each run).

What the 1 Hz telemetry of the failed attempts shows before the first lock:
* The target follows the bursts at once (22 ms to 42, 57, 62, 72 ms within 1 to 3 samples); `delta_ppm` sits at -2000 and the fill climbs 2 ms per second. Batch run 241: 25 samples at the clamp, fill 22.8 to 71.0 ms under a target of 71.7 ms. Run 213: 21 samples.
* Meanwhile every burst underruns: run 213 counted 179 underruns in its first 14 s (up to 27 a second, `concealing` in five samples in a row); run 271 64 in 3 s; run 29 24 in 6 s. No re-buffer (none before the first lock, SPEC §5.5.2) and no restart.
* The underruns chain into gaps of 90 to 140 ms in the WAV (10 ms windows): 10 over-limit lines (batch 29, 129, 213, 220, 261, 271; regression 26, 129, 184, 247), which is every tone gap failure under the specified load (29 and 129). The table is in 7fd335. Its limit is not raised for this kind.
* Not explained: in runs 29, 129, 184 and 271 the fill is at the target one sample after the chain (29.8 to 66.7 ms, 22.7 to 64.8, 26.1 to 73.5, 31.0 to 71.2) with `rebuffers` and `restarts` unchanged and `delta_ppm` off the -2000 clamp. 2 ms per second cannot do that, so either a path re-primes without a count or the fill estimate moved (an arrival re-phase). Worth settling in this story's simulation, because the tone test counts its breaks from these counters.

The device-loss session test hits the same regime after a reopen, which starts the slot not yet locked (123304, a71b96). The lines are in the session scratchpad (`be2d1b-batch/run-N.log`, `be2d1b-reg/run-N.log`) and may be cleared; the figures above are the record.
