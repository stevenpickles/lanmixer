---
title: "Clock: frames-lost render stall before the first lock (backlog at the acquisition clamp, TH-6 missed)"
status: "ready"
rank: 770
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["709261", "dcf2fb"]
created_at: "2026-12-08T12:59:36Z"
updated_at: "2026-12-08T20:11:31Z"
---
## Requirements

Split from 709261 at its Gate 1 (Fable, 2026-12-08). Blocked by 709261: it adds the fill bound after the first lock in `SlotClock` (`crates/lanmixer-dsp/src/clock.rs`), and this story decides whether and how the same rule applies before it. This text has had no Gate 1 of its own.

### The defect

A frames-lost render stall (a WASAPI-style loop: the stalled frames stay in the slot ring as a backlog) before the first lock is worked off by the acquisition loop at its 2000 ppm clamp (2 ms/s), and the lock waits for it. Measured in `clock_sim` (`full_prelock_render_stall`, printed only; 9a7ea3 worker note on 709261; 48 kHz +100 ppm, 480/480, 60 s, seeds 1 to 20, stall 1.0 s after the first Primed block):

* 115 ms: `δ` at the clamp for 54.2 to 55.0 s; first lock 57.95 to 58.91 s after the first Primed block in 19 seeds, none within 60 s in seed 2 (TH-6: 15 s).
* 500 ms: `δ` at the clamp for 58.2 to 58.5 s; no seed locks within 60 s.

SPEC §5.6.3 "Render stalls before the first lock" states this limit.

### To decide at Gate 1

* Whether the fill bound of 709261 (10 ms, 0.5 s hold, 10 s spacing, a re-buffer request) is extended to acquisition, and with which error (acquisition has no error low-pass, so `e_f = e`).
* The pre-lock target is not held: before the first lock the setpoint is the target in every block, so a target rise of more than the bound steps `e` at once (c11f29 burst-step and hold runs before the lock; dcf2fb). The rule must not turn those into re-primes, or the choice needs the human (a break of about the rise against seconds at the acquisition clamp).
* §5.5.2 says there is never a re-buffer before the first lock; §5.6.4's pre-lock target rules and TH-6 (counted from the start of Streaming: from which one after a re-prime) are touched.

## Acceptance

- [ ] Gate 1 decision (rule, bound, the pre-lock target-rise case), with a question to the human if the choice is a trade of a break against a pitch excursion
- [ ] `clock_sim` pre-lock frames-lost cases (115 and 500 ms, seeds 1 to 20) asserted: first lock within TH-6 as Gate 1 defines it, `δ` at the clamp for a stated bound, every added break counted
- [ ] The existing pre-lock runs (`clock_sim_startup`, the c11f29 matrices, the pre-lock catch-up stall cases) keep their counts and tables
- [ ] SPEC §5.6.3, §5.5.2, §5.11 and Appendix B.1 updated; no allocation, lock or blocking added on the render path

## [opus-worker] 2026-12-08 20:11 UTC
Evidence from dcf2fb (opus-worker, 2026-12-08) for this story's question: should a playing stream be re-buffered before the first lock? dcf2fb's pre-lock refill re-buffers only from Concealing. After one re-buffer the target covers the hold that caused it. A later, longer hold that raises the target again without draining the ring is still followed at the acquisition clamp (2 ms/s).

`clock_sim` `full_prelock_hold`, case H3: holds of 20, 30 and 40 ms at 0.9, 2.4 and 3.9 s after the first Primed block; 48k +100 ppm, 480/480, unseeded; 20 seeds. In 6 seeds the last rise (3.94 s, the 40 ms hold) comes in Streaming after the last pre-lock re-prime, with no underrun after it:
- seeds 10, 14, 17, 18, 19: one re-buffer (re-prime 2.45 s); `δ` at the clamp 5.95–5.96 s (0.00–0.01 s without holds; 17.5–17.7 s without the rule); first lock 11.04–11.05 s (8.6 s after the re-prime).
- seed 13: one re-buffer (re-prime 0.94 s; the 30 and 40 ms holds both rose in Streaming); 9.50 s at the clamp (0.23 s without holds); first lock 14.28 s, 0.72 s inside TH-6.

The other 14 seeds re-buffer twice: about 1.44 s at the clamp, lock about 7.0 s. H5 (one 15 ms hold, printed only) is the pure form of this regime: 17 of 20 seeds do not underrun and keep `δ` at the clamp for 4.5–4.7 s, with or without the rule.

dcf2fb asserts that any H3 seed over the +2.0 s clamp allowance is exactly this regime (orchestrator decision on dcf2fb's question). A rule here would turn those seeds' clamp time into a break of about the rise. Logs: scratchpad\hw-dcf2fb\sims\final2-prelock.log ("Pre-lock hold residual").
