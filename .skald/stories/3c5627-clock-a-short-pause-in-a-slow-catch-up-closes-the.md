---
title: "Clock: a short pause in a slow catch-up closes the post-catch-up window on a late point"
status: "ready"
rank: 730
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["2dab45", "709261", "7e8817", "dcf2fb"]
created_at: "2026-12-07T16:20:38Z"
updated_at: "2026-12-08T14:07:17Z"
---
## Requirements

Split from 7e8817 at its Gate 1 (2026-12-07, `dev` at 8277d17). Blocked by 7e8817: both change `Dll::offer_catch_up` (`crates/lanmixer-dsp/src/clock.rs`), and this one uses the credit that 7e8817 adds (`CATCH_UP_PAUSE_CREDIT`). Found in 87c19f (residual limit D5, measured); not a regression. SPEC §5.6.2 "Render gap", *Limit (short pause in a slow catch-up)*.

### The defect

After a render gap, a pause shorter than `pause_len = max(0.5·min(16·S, 0.1 s), 4.5·S)` in a catch-up that gains little per block is neither a pause point nor won back within one window: the blocks after it must gain the pause (less one spacing) plus `S/2` against the reference from before it within `W`. The window closes on a point late by the backlog left, the DLL goes Live on it, and `Ŷ` stays hundreds of ms behind the device line.

Measured (`RenderDll` alone, `clock/tests.rs` `second_pause_keeps_the_device_line`, residual rows printed and not asserted; 2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end:
- 480-frame blocks at 9 ms with a 20, 30 or 45 ms pause after 100 overdue blocks: −400 to −403 ms (a point again 17.1 to 17.4 s *before* the true end)
- 480 at 8 ms with a 30 or 45 ms pause: −734, −746 ms
- 128 at 1500 µs with a 20 ms pause: −1058 ms (10 ms passes)

Wide: at a 10 ms period, in a 1 ms per block catch-up, a pause of about 15 ms or more fails in the worst alignment (the blocks after it must gain 5 ms plus the pause's 5 ms within what is left of the 100 ms window). A threshold below `pause_len` on the interval alone collides with burst callbacks (SPEC §5.6.2 *Pause*): the first callback of a burst of 2 to 4 follows its predecessor by 2 to 4 periods, exactly like these pauses.

### Proposed rule (Gate 1 of 7e8817, derived by hand, not run; this story's own Gate 1 confirms or replaces it)

The pause point of a short pause and the first callback of a burst look the same. The point after it does not: a burst's next callback comes back to back (tens of µs), while in a slow catch-up the next block comes about a spacing later.

* A *drop point* follows its predecessor by `1.5·S` or more (half a period more late than its predecessor) and is not re-based by the pause rule.
* If the point after a drop point follows it by `S/2` or more and by less than `1.5·S` (not back to back, and not a drop itself), the drop was not a burst: that point re-bases the open window on credit (it becomes the reference and restarts the window), using the same credit as 7e8817 (`CATCH_UP_PAUSE_CREDIT` re-bases between two gains of half a period in the best point). From there the ordinary draining test carries the slow catch-up.
* Everything else is unchanged; in particular a drop point does not delay the close test (a burst device closes its window at a burst's first callback, and that must stay the same block).
* One more flag of state ("the previous point was a drop point"), O(1), no allocation, lock or blocking (render thread, PLAN §6 item 11). Termination is the credit's (7e8817).

Checked by hand at Gate 1: the six failing rows re-base at the block after the pause, before their window runs out (at most 90 ms after the window's last start at 480 frames, 23 ms at 128). Uniform bursts, paired callbacks, a device back on its period, a pause on period followed by back-to-back overdue blocks, and every existing irregular row have no drop point followed by a block `S/2` to `1.5·S` later, so they should be unchanged. Known gaps to measure and state: a pause between about `1.45·S` and `1.5·S`; a catch-up near the *Limit* speed (about 9.4 ms at a 10 ms period), where the window can close at the pause point itself; a second short pause before the first is won back (credit spent).

### Tests and SPEC

* `second_pause_keeps_the_device_line`: the six failing short-pause rows and the passing 10 ms row move to the asserted set. Add rows that move the pause against the every-fifth-block restart (480 at 9 ms, 30 ms after 101, 102, 103, 104) and the printed (not asserted) gap rows above.
* The burst tests of 7e8817 (`burst_callbacks_leave_the_catch_up`, `mixed_bursts_leave_the_catch_up`, `paired_callbacks_leave_the_catch_up`) and every other clock test unchanged; `clock_sim` and `pipeline_sim` logs identical to the base apart from new cases. Add one irregular sim case (render 480, 2 s stall, 9000 µs or 8000 µs, one 30 ms pause after 100 overdue blocks), seeds 1 to 20.
* SPEC §5.6.2 (*Pause* or a new bullet; *Limit (short pause in a slow catch-up)* replaced by what is left, with numbers), §7 M1 item 5 (case count), B.1 "Render gap" row, `clock.rs` docs.

Runs: machine A only, agent-run, no human step, no machine C; the full sim sets need the `lane:a-load` slot.

## Acceptance

- [ ] This story's Gate 1 confirms the rule or replaces it (decision note), against the code as 7e8817 left it
- [ ] Before the fix (numbers in the handoff): the six short-pause rows fail as recorded (−400 to −403, −734, −746, −1058 ms)
- [ ] After the fix: `second_pause_keeps_the_device_line` asserts and passes the six rows, the 10 ms row and the alignment rows: a point again within 0.25 s after the true end and none before it, `|Ŷ − Y|` ≤ 0.25 ms from that block to the end of the run, no loop step before the phase is set
- [ ] Bursts of 4 callbacks at 128, 480 and 960 frames still never restart the open window; every existing clock test passes with no bound or expected value edited and identical printed tables; `mixed_bursts_leave_the_catch_up` still passes its 0.6 s bound
- [ ] `clock_sim` full and default sets and the `pipeline_sim` release set: logs identical to the base apart from the new case, which passes bounds (a) to (e), TH-9 and TH-11 for seeds 1 to 20
- [ ] The remaining gaps are printed as residual rows and stated in SPEC §5.6.2 with their numbers; §7 M1 item 5 and B.1 updated
- [ ] `offer_catch_up` stays O(1) with no allocation, lock or blocking; new state cleared with the other catch-up state
- [ ] fmt, clippy `-D warnings`, `cargo doc` `-D warnings`, `cargo test --workspace` pass on A; CI green

## [fable] 2026-12-07 16:21 UTC
Filed by Gate 1 of 7e8817 (Fable). The rule in the body is a proposal derived by hand (no code was run): it has had no Gate 1 of its own. It rests on 7e8817's credit, so run this story's Gate 1 against the code as 7e8817 leaves it, and treat the "checked by hand" claims (which rows re-base in time, which existing rows have no drop point followed by a block S/2 to 1.5·S later) as to be measured first.

## [fable] 2026-12-08 13:00 UTC
From 709261 Gate 1 (Fable, 2026-12-08): now also blocked by 709261 (decision 9 there: same files, case counts and CI grep numbers, and both prove identical sim logs against a base; 709261 goes first). PR #145 edits this story's blocked_by line too; the merged value is 2dab45, 709261, 7e8817. For this story's own Gate 1: 709261 adds a fill bound that re-primes a stream whose filtered fill error stays above 10 ms for 0.5 s (at most once per 10 s). The residual rows here leave the render estimate hundreds of ms off, so with 709261 they cost re-primes; the new irregular sim case should assert rebuffers == 0, and the residual rows should say how many fill-bound re-primes they would cost.

## [orchestrator] 2026-12-08 13:48 UTC · decision
Context from 709261's Gate 2: five slow catch-up cases (2 s stall at 4900, 5000 and 8000 µs, the last also with one and two 70 ms pauses) have a one-block `|e_f|` peak of 8.2 to 74.4 ms. It is the Primed block before a `Reset`: the loop updates once with a stale fill of 0.82 to 7.5 s. 709261's hold (0.5 s) never sees it, but if 3c5627 changes when that block takes a point, re-check the fill-bound hold on these five cases and assert `rebuffers == 0` there.
