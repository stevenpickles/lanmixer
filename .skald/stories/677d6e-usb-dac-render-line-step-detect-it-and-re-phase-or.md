---
title: "USB DAC render line step: detect it and re-phase (or change the clock model) instead of slewing the trim"
status: "backlog"
rank: 570
tags: ["epic:m2-windows", "hw:win-a", "model:opus"]
blocked_by: ["66ca91"]
created_at: "2026-12-13T16:57:59Z"
updated_at: "2026-12-13T16:57:59Z"
---
## Requirements

## Found by

Gate 1 of 66ca91 (USB DAC render line steps of 1 ms on A's Mesh Card), 2026-12-13. The human decided on 2026-12-13 that 0.2.1 carries the behaviour as a known limit with no code fix; the fix is this story. It has **no release tag**: a release is chosen when it is taken up, and it needs its own Gate 1 then.

## Problem

On "Speakers (Mesh Card)" (A's USB DAC, `IAudioClient3` at 336 frames) the render line steps by +1 ms (48 frames, the size of one USB packet at 48 kHz) every 12.3 to 15.5 min: one wake 1.00 ms early with the padding unchanged and 336 frames written. Every step lasts; two of seven toggled for about 20 s first (tens of 6 ms / 8 ms wake intervals) before the new phase held. The tracking loop (SPEC §5.6.3) answers each step at its slew limit: `fill_ms − setpoint_ms` about −0.8 ms then +0.9 ms, trim about −120 / +106 / −75 / +45 ppm, back within ±8 ppm after 86 to 96 s. No counter moves. Evidence: 3e2d19 (notes, the Gate 2 correction note) and SPEC §6.1, the Mesh Card bullet. 66ca91 adds a `clock_sim` run of the step (the render-step injection in the test harness) and the rule by which the hardware soaks treat it; read its notes first.

## Requirements

To be written at this story's Gate 1, after 66ca91 is done. Options carried over from 66ca91:

1. **Detect and re-phase.** Detect a render-side phase step in the server's own render timing (a wake a whole packet early or late with the padding unchanged, the data the wake log records) and move the render timeline or every slot's fill reference by the step instead of letting the trim slew. The detector must cope with a step that toggles (tens of 6 ms / 8 ms pairs over about 20 s before the new phase holds): it must neither correct each toggle nor leave a 1 ms error when the phase settles. It runs on the render thread: no allocation, lock or blocking call (CONTRIBUTING.md "Real-time rules", PLAN §6 item 11).
2. **Clock model change.** For example a render DLL or fill estimate that takes a whole-packet step as a phase offset, or 00a8b9's fill offset (Absorb re-phase correction outside the PI loop) extended to the render side. 00a8b9 is the arrival-side analogue; decide at Gate 1 whether the two share one mechanism.
3. Whatever is chosen is first shown in `clock_sim` with the render-step cases of 66ca91 (single step, the two replayed toggling steps, the pulse sweep), then on hardware.

Constraints: no audible discontinuity at the step (TH-8, TH-9, TH-14 hold); Realtek (no steps) is unchanged; the 66ca91 soak rule (SPEC §5.11) is narrowed or removed in the same PR if the fix makes it unnecessary.

## Acceptance

- [ ] Gate 1 picks the mechanism and writes the requirements and acceptance.
- [ ] `clock_sim`: the 66ca91 render-step cases pass TH-10 (and TH-7) without the render-line-step window, or with a stated shorter one.
- [ ] Hardware (a slot on A, the Mesh Card, wake log on): at least 3 render line steps observed, each with peak `|fill_ms − setpoint_ms|` within TH-10 and no counter moved; a Realtek regression run shows no change.
