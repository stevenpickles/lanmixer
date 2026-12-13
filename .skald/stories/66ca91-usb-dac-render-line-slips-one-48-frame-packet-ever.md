---
title: "USB DAC render line slips one 48-frame packet every 12 to 15 min; tracking loop answers with a 1 ms fill transient"
status: "ready"
rank: 860
tags: ["epic:m2-windows", "hw:win-a", "model:opus"]
blocked_by: []
created_at: "2026-12-13T16:17:30Z"
updated_at: "2026-12-13T16:17:30Z"
---
## Requirements

## Found by

3e2d19 (Repeat the c59652 wake-log run on A's USB DAC), 2026-12-13: the wake-log run on "Speakers (Mesh Card)" (A's USB DAC, `IAudioClient3` at 336 frames, release build `af80256`) reproduced the 2026-12-05 common-mode event and found its cause on the render side (H1). Evidence: the 3e2d19 notes (hardware report, analysis, decision) and SPEC §6.1, the Mesh Card bullet of 3e2d19.

## What was measured

- In 75 min of R1 plus the 5 min pilot, the endpoint's render line (cumulative frames written against wake time) stepped by **+1 ms (48 frames, one USB packet at 48 kHz)** 7 times: pilot 14:56:54Z; R1 15:02:10Z, 15:14:47Z, 15:27:10Z, 15:39:30Z, 15:53:01Z, 16:08:31Z (UTC). Intervals 12.3 to 15.5 min, in all three segments (quiet, second stream, 100 % CPU); no step was joined to an S2 open or close, a late wake or load.
- Each step is one wake 1 ms early (interval about 6.0 ms instead of 7.0 ms) with padding unchanged at 402 frames and 336 frames written: the endpoint took 48 frames more than its clock. Two of the seven (15:02, 15:14) were pulses: an 8.0 ms interval 2.8 s and 3.6 s later took the 48 frames back.
- Between steps the render line ran at a steady 48,000.58 to 48,000.59 frames/s on QPC (+12.2 ppm). The steps add about 1 ms per 12.5 min (about 1.3 ppm), which looks like one packet slipped between two clocks that differ by that much (the driver's packet pacing and the engine's clock); not proven.
- Every step gave a common-mode event on both slots (7 of 7; no other event): `fill_ms − setpoint_ms` about −0.8 ms 6 to 8 s after a step, then an overshoot to +0.90 to +0.94 ms 30 s after it, settled after 80 to 93 s; trim at the 8 ppm/s slew, about −120 ppm from its median. For the 3 s pulses: −0.48 / −0.56 ms, about −105 ppm, 36 s (this is the shape of the 2026-12-05 event: −0.5 ms, −100 / +60 ppm). No counter moved (no underrun, rebuffer, reacquire or render fault).
- This is the designed §5.6.3 tracking response to a fill step of about 1 ms (SPEC §5.6.3 table: 0.9 ms step → +106 ppm peak, −74 ppm undershoot, 55 s to ±8 ppm). The peak |fill − setpoint| (0.94 ms) exceeds TH-10 (0.5 ms), and the trim excursion breaks TH-7 (±8 ppm), for about 1.5 min every 12 to 15 min on this DAC.

## Requirements

To be written at Gate 1. Options to weigh (not decided here):

1. Accept and document: the step is a real 1 ms phase change at the endpoint, the loop answers it as designed, nothing underruns, ±120 ppm is a pitch change of about 0.2 cent. Then only SPEC text (a stated limit for USB endpoints) and perhaps excluding the transient from TH-7 / TH-10 as for a re-phase.
2. Detect a render-side phase step in the server's own render timing (a wake a whole packet early or late with the padding unchanged, seen in the same data the wake log records) and re-phase all slots' fill reference by the step instead of slewing the trim; with a hold so that a pulse that is taken back within seconds is not corrected twice. Real-time rules apply (CONTRIBUTING.md): the detection runs on the render thread without allocation or locks.
3. Something at the render side's clock model (for example estimating the endpoint's rate including the slips) if the reviewer prefers.

Any change needs a hardware check on the Mesh Card (a new slot on A) and a regression check that Realtek (no steps) is unchanged.

## Acceptance

- [ ] Gate 1 picks an option and writes the requirements and acceptance.
