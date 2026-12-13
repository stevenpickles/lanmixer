---
title: "USB DAC render line slips one 48-frame packet every 12 to 15 min; tracking loop answers with a 1 ms fill transient"
status: "ready"
rank: 860
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-13T16:17:30Z"
updated_at: "2026-12-13T16:37:54Z"
---
## Found by

3e2d19 (Repeat the c59652 wake-log run on A's USB DAC), 2026-12-13: the wake-log run on "Speakers (Mesh Card)" (A's USB DAC, `IAudioClient3` at 336 frames, release build `af80256`) reproduced the 2026-12-05 common-mode event and found a render-side cause (H1). Evidence: the 3e2d19 notes (hardware report, analysis, decision, and the Gate 2 correction note) and SPEC §6.1, the Mesh Card bullet of 3e2d19. Corrected after 3e2d19's Gate 2 (2026-12-13): every step lasts; none is taken back.

## What was measured

- In 75 min of R1 plus the 5 min pilot, the endpoint's render line (cumulative frames written against wake time) stepped by **+1 ms (48 frames, the size of one USB packet at 48 kHz)** 7 times: six times in R1 (15:02:10Z, 15:14:47Z, 15:27:10Z, 15:39:30Z, 15:53:01Z, 16:08:31Z) and once in the pilot (14:56:54Z). Spacing 12.3 to 15.5 min, in all three segments (quiet, second stream, 100 % CPU); no step was joined to an S2 open or close, a wake of 10.5 ms or more, or load.
- In both S1 processes the first step came about 100 s after the open (104 s in the pilot, 95 s in R1).
- What a step looks like in the wake log: one wake 1.00 ms early (an interval of 5.96 to 6.01 ms instead of 7.00 ms) with the padding unchanged at 402 frames and 336 frames written.
- **Every step lasts.** Against a 48,000.588 frames/s line the R1 phase is a staircase 7.11 → 8.10 → 9.11 → 10.13 → 11.09 → 12.10 → 13.09 ms. Two steps (15:02 and 15:14) **toggled** before they settled: at 15:02:10 the line went +1 ms for 2.8 s, back for about 2.8 s, then toggled for about 17 s (115 intervals off 7 ms, 58 of about 6 ms and 57 of about 8 ms) and stayed +1 ms from 15:02:33; at 15:14:47 back after 3.6 s, +1 ms again from about +7.6 s, toggling until 15:15:09.9 (91 such intervals). A detector must cope with this: tens of toggles over about 20 s before the step holds.
- Between steps the render line ran at 48,000.58 to 48,000.59 frames/s on QPC (+12.2 ppm) in the quiet and second-stream segments; after the 16:08 step (last 7 min, full load) 48,000.54. The six steps add 6 ms in 75 min (about 1.3 ppm). That looks like one packet slipped between two clocks that differ by that much (the driver's packet pacing and the engine's clock); not proven.
- Every step gave a common-mode event on both slots (7 of 7; no other event). For the five clean steps: `fill_ms − setpoint_ms` about −0.8 ms 6 to 8 s after the step, then an overshoot to +0.90 to +0.94 ms about 30 s after it; trim about −120 ppm at the 8 ppm/s slew, then swings of about +106, −75 and +45 ppm, within ±8 ppm 86 to 96 s after the step. At the two toggling steps the response was smaller (−0.48 / −0.56 ms, about −105 ppm, about 37 s), because the step arriving twice partly cancelled the ringing. The 2026-12-05 event (both slots about −0.5 ms, trim −100 / +60 ppm) is of the same kind; whether it was a toggling step is not known. No counter moved (no underrun, rebuffer, reacquire or render fault).
- The measured response is **not** the §5.6.3 model's: the model gives, for a 0.9 ms fill step, a raw fill trough of −0.49 ms, +106 / −74 ppm and 55 s to ±8 ppm; measured for about 1 ms at the render side: overshoot +0.94 ms, trim swings 124 / 103 / 73 / 39 ppm, about 90 s to settle. Part of the difference may be where the step enters (render side, all slots at once, against the fill measured from the render timeline) rather than at the arrival side; not examined. The peak |fill − setpoint| (0.94 ms) exceeds TH-10 (0.5 ms), and the trim breaks TH-7 (±8 ppm), for about 1.5 min every 12 to 15 min on this DAC.

## Requirements

To be written at Gate 1. Options to weigh (not decided here):

1. Accept and document: the step is a real 1 ms phase change at the endpoint, nothing underruns, ±120 ppm is a pitch change of about 0.2 cent. Then only SPEC text (a stated limit for USB endpoints) and perhaps excluding the transient from TH-7 / TH-10 as for a re-phase. **Before this option can be chosen**, a `clock_sim` (or model) run of a 1.0 ms render-side step on all slots must reproduce the measured response (overshoot about +0.9 ms, swings about 120 / 105 / 75 / 40 ppm, about 90 s) or explain the difference from the §5.6.3 table.
2. Detect a render-side phase step in the server's own render timing (a wake a whole packet early or late with the padding unchanged, the data the wake log records) and re-phase all slots' fill reference by the step instead of slewing the trim. The detector must cope with a step that toggles: tens of 6 ms / 8 ms pairs over about 20 s before the new phase holds, and must neither correct each toggle nor leave a 1 ms error when it settles. Real-time rules apply (CONTRIBUTING.md): the detection runs on the render thread without allocation or locks.
3. Something at the render side's clock model (for example estimating the endpoint's rate including the slips) if the reviewer prefers.

Any change needs a hardware check on the Mesh Card (a new slot on A) and a regression check that Realtek (no steps) is unchanged.

## Acceptance

- [ ] Gate 1 picks an option and writes the requirements and acceptance.

## [orchestrator] 2026-12-13 16:37 UTC · decision
Human decision 2026-12-13 (in the orchestrator session): "Known limit, decide". 66ca91 is on 0.2.1 as a decision only, with no code fix in 0.2.1. Steps: the `clock_sim` or model run of a 1.0 ms render-side step (precondition of option 1), then a Gate 1 that proposes how the M2 soak (7793e1, "fill within TH-10") treats an identified render line step: an exclusion window or a criterion naming the limit. The human approves that proposal before 7793e1 runs. The release notes list the behaviour as a known limit. Reviewer's context (Gate 2, PR #175): no counter moved in 80 min and seven events; fill moves under 1 ms against a 24.6 ms target; not a regression (present in 0.2.0); a 1 h soak on the Mesh Card would see about five excursions of 0.8 to 0.94 ms against TH-10's 0.5 ms and TH-7 broken for about 90 s each.
