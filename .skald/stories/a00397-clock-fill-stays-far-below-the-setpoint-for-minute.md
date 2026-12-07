---
title: "Clock: fill stays far from the setpoint for minutes after a render-side stall (post-lock)"
status: "ready"
rank: 560
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: ["8e80f2"]
created_at: "2026-12-06T20:23:36Z"
updated_at: "2026-12-06T23:34:58Z"
---
## Requirements

Filed at Gate 1 of 8e80f2 (Fable, 2026-12-06) from the log of the failed
skeleton run (https://github.com/stevenpickles/lanmixer/actions/runs/47682586662,
attempt 1, `two_clients_mix_to_the_wav`, windows-latest, commit c552419).
8e80f2 owns the root-cause analysis and the test; this story owns any
change to the product's behaviour. Do not start it before 8e80f2's
analysis note exists: it may show that the behaviour below is correct as
specified, in which case this story is closed with that reason.

What the 1 Hz telemetry of that run shows (both slots, locked, target and
setpoint 52 ms, no drift):

* about 17 s in, the render side stopped consuming for about a second:
  `overrun` rose by 772 and 729 datagrams (1 ms each), `timeline_reset`
  to 1, and the reported fill went from 52 ms to 341 / 334 ms;
* over the next 12 s the reported fill fell through the setpoint with 3
  to 4 underruns per slot (one brief Priming and one Stalled sample), and
  the streams settled in Streaming at 13 ms (slot 1) and 31 ms (slot 0)
  of fill, 20 to 39 ms under the setpoint, with `rebuffers == 0`;
* from there the loop stayed in tracking and the trim slewed at the
  8 ppm/s limit to the -500 ppm clamp (reached about 78 s after the
  stall); slot 1 had one more underrun at 13 to 18 ms of fill; 104 s
  after the stall slot 1 was still at -500 ppm and 6 ms under the
  setpoint, and slot 0 had overshot it (61 ms at -295 ppm).

So after one render-side stall the stream ran for minutes with less
margin than its target (more underruns under jitter) and a trim at the
clamp. Before c11f29 a re-acquire ended such a state in seconds. Since
c11f29 (SPEC §5.6.3, Appendix B.1 "Re-buffer request") the clock never
re-acquires after the first lock and requests a re-buffer only in
Concealing when `target_frames - setpoint_frames >= 1 ms`; a fill far
below an unchanged setpoint meets neither rule.

To do, once 8e80f2 has confirmed the mechanism:

1. Reproduce it in the closed-loop simulation (`clock_sim` or
   `pipeline_sim`): a locked stream, a consumer stall long enough to
   overrun the ring, then normal operation. Record the fill, trim and
   underruns against time.
2. Decide and specify the recovery (for example an aligned re-prime when
   the fill error after an overrun or a timeline reset exceeds a bound,
   or a re-buffer request in Concealing when `setpoint - fill` exceeds
   a bound), without bringing back re-acquires or re-buffers in the
   loss-free and network-hold matrices of c11f29.
3. SPEC §5.5.2 / §5.6.3 / Appendix B.1 updated; real-time rules kept
   (PLAN §6 item 11).

Related: 9a7ea3 (the same question before the first lock), 2161ad
(uncounted timeline restarts).

## Acceptance

- [ ] 8e80f2's analysis note confirms or corrects the mechanism above; if it is not a defect, this story is closed with the reason and the remaining items are dropped
- [ ] A simulation scenario "render stall after lock" reproduces the slow recovery on `dev` (numbers recorded) and, with the change, returns the fill to within the TH-10 bound of the setpoint within a stated time (proposed: 15 s after the stall ends), with at most the underruns the stall itself causes
- [ ] The c11f29 matrices (loss-free, burst-step, "A trace", "random holds", "capped", "holds then quiet") keep their re-buffer and re-acquire counts; `clock-sim` and `pipeline-sim` CI jobs pass
- [ ] SPEC updated; no allocation, lock or blocking added on the render path (no-alloc harness passes)

## [opus-worker] 2026-12-06 21:33 UTC · decision
From 8e80f2's analysis (opus-worker, 2026-12-06). The full analysis is in 8e80f2's decision note "Analysis (opus-worker, 2026-12-06)". This note **confirms the symptom and corrects the mechanism**. It is a defect, so this story stays open.

Corrections to the Requirements above:

1. **It predates c11f29.** The same injected stall on 340f731 (the commit before c11f29's merge) gives the same sequence, the same deficit and the same slow recovery: in 5 of 5 runs on each commit, no gate within 583 s of the stall (table in 8e80f2). Before c11f29 a re-acquire or re-buffer after lock needed a *target change*, and the failed run's target never moved. The title's "since c11f29" is dropped.
2. **The ring is 1.2 s (57,600 frames), not about 341 ms.** The 341 ms is the DLL fill estimate. The stall in the failed run was about 1.9 s, and a 1 s render stall does not overrun the ring at all.
3. **The deficit comes from the render DLL, not from the arrival side or the ring.** In the wall-clock mock, after a render stall the driver delivers the about 190 overdue blocks back to back, each stamped with its wake time. The render DLL's mean spacing `S` collapses (EMA 0.05 per point, × 0.95^190), so the min-delay window `min(16·S, 0.1 s)` closes on almost every point, and the late points step the loop one by one. `Ŷ` ends up 300 to 530 ms behind the true output count for a 2 s stall, and 0 to 60 ms for a 1 s stall (simulation of `RenderDll` alone, overdue blocks 20 to 300 µs apart). It decays at K1 (×0.81/s), which is the "fill falls about 20 % per second". The fill is too high by that error. The aligned Priming exit (`skip = min(fill − target, (W − R') − W_low)`) therefore skips real frames down to `W_low`, and each later re-prime (after Stalled) skips down to about `target − E(t)`. The stream restarts 20 to 40 ms under the setpoint, and underruns while it sits near `W_low` (once 465 underruns in 40 s on a 44.1 kHz slot, 340f731).
4. **The slow part is a lightly damped slew-limited swing, not a one-way slew.** With an error of −20 to −40 ms the tracking PI saturates (Kp·e is about −10,000 ppm), slews at 8 ppm/s to the −500 ppm clamp, and turns back only within about 1.4 ms of the setpoint. It then overshoots by about the deficit, and the swing decays only by 0.6 to 0.9 per half-cycle (half-period about 2 min at 20 to 40 ms). In `repro-dev-2s` the gate opened 488 s after the stall, and only because an underrun with a target rise re-buffered one slot. The first zero crossing comes after `√(250·D)` s (D ≤ 15.6 ms) or `62.5 + (D − 15.6)/0.5` s.

Open questions for this story's design (not decided here):

* Does a real backend produce the same render-DLL burst? WASAPI does not catch up with back-to-back blocks after a stall: the frames are lost, `Y` jumps less than the wall clock, and the DLL sees a phase step of late points. That is a different but related input. The fix may belong in the render DLL (robustness to a burst of points, or to a spacing collapse), in the mock (stamping overdue blocks with their due time; a mock-only change, and the simulation shows `Ŷ − Y = 0` then), or in the aligned exit (not trusting a fill whose render DLL has just taken a large step).
* The large-signal swing of the slew-limited tracking loop is independent of how the deficit arose. Any post-lock fill error of tens of ms takes minutes to settle and swings through the setpoint by about the error. A bound on the error after which the stream re-primes (as the Requirements propose) would cover both.
* Simulation hint for acceptance 2: feed the render DLL the mock's catch-up pattern (a stall of 1.5 to 3 s, then the overdue blocks 20 to 300 µs apart). The 1 s case barely shows it.

Test side (8e80f2): `two_clients_retry_after_a_render_stall` expects the first attempt to miss its gate after a 2 s stall. If this story makes recovery fast, that test must change with it (its doc comment says so).

## [claude] 2026-12-06 23:34 UTC · context
From the 8e80f2 (skeleton retry on a host stall) Gate 2, 2026-12-06: `two_clients_retry_after_a_render_stall` passes only while recovery from a 2 s render stall takes longer than the gate. The fix here must change that test (e.g. a longer or repeated stall, or assert the retry differently); add this to the acceptance at Gate 1.
