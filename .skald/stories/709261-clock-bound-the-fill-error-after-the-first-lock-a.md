---
title: "Clock: bound the fill error after the first lock (a backlog or deficit of tens of ms takes minutes at the trim clamp)"
status: "ready"
rank: 620
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["a00397"]
created_at: "2026-12-07T01:44:57Z"
updated_at: "2026-12-08T04:34:46Z"
---
## Requirements

Split from a00397 at its Gate 1 (Fable, 2026-12-07). a00397 fixes the
render DLL, so that the fill is right again within 0.25 s of a render
stall. This story is about a fill that is *truly* far from the setpoint
after the first lock.

Since c11f29 the loop stays in tracking after the first lock (SPEC
§5.6.3): 8 ppm/s slew, ±500 ppm clamp. A fill error of D ms is answered
by a slew-limited swing: the first zero crossing comes after `√(250·D)` s
(D ≤ 15.6 ms) or `62.5 + (D − 15.6)/0.5` s, the loop then overshoots by
about D, and the swing decays by only 0.6 to 0.9 per half-cycle (8e80f2
analysis, item B.5 and B.6: a 20 to 40 ms deficit took more than 583 s).
For all that time the stream has the wrong latency (a backlog) or the
wrong margin (a deficit) and a pitch offset of up to 500 ppm.

Known ways to get such an error after a00397:

* a render stall on a backend that does not catch up (WASAPI: the device
  plays silence, the render loop writes one buffer afterwards). A stall
  shorter than the 1.2 s slot ring overruns nothing, so no timeline
  restarts, and the frames that arrived during the stall stay in the
  ring as a backlog of about the stall length: 300 ms would be worked
  off at 0.5 ms/s, 10 minutes at +500 ppm. a00397's frames-lost
  simulation run prints the numbers (copied here by its worker);
* any other step of the true fill of more than a few ms that the
  existing rules do not turn into a re-buffer or a timeline restart.

To do:

1. Measure first. In `clock_sim` (a00397's render-stall generator, the
   frames-lost pattern, stalls of 0.15 to 1 s) record the fill error,
   the time at the clamp and the time back within TH-10. On A (agent
   run, no human step): suspend the running server process for 300 ms
   and for 1 s while a client streams (for example `NtSuspendProcess` /
   `NtResumeProcess` from a script; it changes nothing on the machine)
   and record fill, trim and counters from the 1 Hz telemetry. Note
   that this also stops the network thread, so the backlog then comes
   out of the socket buffer; say in the note what it shows and what it
   does not.
2. Decide and specify the recovery, for example: an ordinary re-prime
   (aligned exit, resume in tracking with the last locked trim) when
   the filtered fill error stays beyond a bound for a stated time, or a
   re-prime of every Streaming slot at a render gap (the backlog is
   stale, as after a device (re)open, §5.6.2). It must not bring back
   re-acquires or re-buffers in the loss-free and hold matrices of
   c11f29, and it must not fire on the setpoint ramp (0.05 ms/s) or on
   the post-re-phase step (up to 0.93 ms).
3. Every break this adds is counted in the telemetry (SPEC §5.12), so
   the skeleton gate and the soak see it (see 2161ad for the uncounted
   restarts that exist today).
4. SPEC §5.6.3, §5.5.2, §5.11, §5.12 and Appendix B.1 updated; real-time
   rules kept (PLAN §6 item 11).

## Acceptance

- [ ] Measurements of step 1 recorded in a note (simulation and A), with the largest error, the time at the clamp and the time back within ±0.5 ms
- [ ] The chosen rule is specified with its bound and hold time, and the human's answer to Q1 is recorded
- [ ] `clock_sim` run (frames-lost render stall of 0.15, 0.3 and 1 s after the first lock, 20 seeds): fill back within ±0.5 ms of the setpoint within 5 s of the stall's end, `δ` never at the clamp, each added break counted exactly once
- [ ] The c11f29 matrices and every loss-free run keep `rebuffers`, `reacquires` and underrun counts; `clock-sim` and `pipeline-sim` CI jobs pass
- [ ] SPEC updated; no allocation, lock or blocking added on the render path

## [fable] 2026-12-07 01:45 UTC · question
For the human (asked at a00397's Gate 1, Fable, 2026-12-07; needed before this story's design, not before a00397): when the fill is truly tens of ms or more away from the setpoint after the first lock (for example a 300 ms backlog after a WASAPI render stall), which is preferred? (a) One short break: the stream re-primes (about 50 to 150 ms of silence, 2 ms fades) and is back at its target latency at once; or (b) no break: the loop works it off at up to 500 ppm (0.5 ms/s, so 300 ms takes 10 minutes of raised latency and a pitch offset of under 1 cent). A bound could also choose by size, for example (b) below 10 ms and (a) above.

## [opus-worker] 2026-12-07 02:44 UTC
From a00397 (opus-worker, 2026-12-07): the `clock_sim` "render stall" run, frames-lost pattern (a WASAPI-style loop: one block at the end of the stall, then the period, so the device line moves by the stalled frames), 48 kHz +100 ppm, 480/480, stall at t = 30 s, 60 s run, 20 seeds, with the a00397 render-gap rule in place. These are printed, not asserted (a00397 acceptance 5).

* Bound (a) holds in both cases: the render DLL has a point again 0.10 to 0.11 s after the catch-up ends and `|Ŷ − Y|` ≤ 0.0039 ms (0.5 s) / 0.0050 ms (2 s) against the moved line from then on (the bound is 0.25 ms).
* **0.5 s stall** (shorter than the 1.2 s ring, no overrun): the ring keeps the stalled 0.5 s as a backlog. True fill minus setpoint at the end of the run (30 s after the stall): +486.7 to +496.4 ms; largest `|e_f|` from 5 s after the stall 489.9 to 499.6 ms. Largest `|δ|` 334.2 to 335.7 ppm (drift +100 ppm, so `δ − d` 234 to 236 ppm, still slewing at 8 ppm/s); time at the ±500 ppm clamp within the run: 0.00 s (the slew reaches the clamp about 62 s after it starts). No underrun, re-buffer or re-acquire. This is the large-signal case of this story: about 0.5 s of backlog at 400 ppm net is about 20 minutes.
* **2 s stall** (overruns the ring): the timeline restarts and the aligned Priming exit, now with a correct `Ŷ`, restarts at the target: true fill error at the end ≤ 0.005 ms, `|e_f|` ≤ 0.0061 ms from 5 s after the restart, largest `|δ|` 102.4 ppm, `|δ − d|` ≤ 1.16 ppm from 15 s on.
Log: a00397's session scratchpad, `a00397-out/fix2_render_stall.txt` (the final full run is in a00397's handoff note).

## [opus-worker] 2026-12-07 03:57 UTC
From 9a7ea3 (opus-worker), for information: the same frames-lost backlog **before** the first lock, in `clock_sim` (`full_prelock_render_stall`, printed only), on dev at f4e93d3 with the a00397 render-gap rule. 48 kHz +100 ppm, 480/480, 60 s, seeds 1 to 20, one frames-lost render stall 1.0 s after the first Primed block (the run without a stall locks 3.40 to 6.71 s after it).

* 115 ms: before the lock the setpoint is the target, so the acquisition loop works the backlog off at its 2000 ppm clamp (2 ms/s): `δ` at the clamp for 54.2 to 55.0 s of the run; first lock 57.95 to 58.91 s after the first Primed block in 19 seeds, none within 60 s in seed 2 (TH-6: 15 s). End target within 0.25 ms of the run without a stall in 3 of 20 seeds (1.54 ms at worst). No Concealing entry, underrun, re-buffer or re-acquire; `|Ŷ − Y|` ≤ 0.011 ms against the moved line.
* 500 ms: `δ` at the clamp for 58.2 to 58.5 s; no seed locks within 60 s.

Catch-up stalls before the lock (20 ms to 0.5 s) leave no backlog and are harmless (9a7ea3). If this story's rule is chosen, it may want to cover the pre-lock case too (there the cost is the lock time, about the stall length / 2 ms/s, rather than minutes at the tracking clamp).

## [claude] 2026-12-07 04:14 UTC · context
From the 9a7ea3 Gate 2 (2026-12-07): the frames-lost pattern also fails before the first lock. A 115 ms stall locks only about 58 s after the first Primed block (one seed not within 60 s), and a 500 ms stall does not lock within 60 s; δ sits at the 2000 ppm clamp for 54–58 s. That is a TH-6 miss. This story's acceptance (Gate 1 when it is claimed) must cover the pre-lock case too, not only after the first lock, or a separate story must be filed. The numbers are in the 9a7ea3 note on this story.

## [orchestrator] 2026-12-08 04:34 UTC · decision
Human answer to the question above (2026-12-07): by size. A small offset after the first lock (the example bound: under 10 ms) is worked off by the loop with no break; a large one (tens of ms or more, e.g. a 300 ms backlog after a render stall) takes one short break, re-priming the stream (about 50 to 150 ms of silence with 2 ms fades) so it is back at its target latency at once. The threshold is for this story's Gate 1 to fix.
