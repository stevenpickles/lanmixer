---
title: "Clock: fill stays far below the setpoint for minutes after a render-side stall (post-lock, since c11f29)"
status: "ready"
rank: 560
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: ["8e80f2"]
created_at: "2026-12-06T20:23:36Z"
updated_at: "2026-12-06T20:23:36Z"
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
