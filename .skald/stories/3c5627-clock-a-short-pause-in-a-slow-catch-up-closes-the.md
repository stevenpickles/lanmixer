---
title: "Clock: a short pause in a slow catch-up closes the post-catch-up window on a late point"
status: "done"
rank: 350
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["2dab45", "709261", "7e8817", "dcf2fb"]
assignee: "opus-worker"
created_at: "2026-12-07T16:20:38Z"
updated_at: "2026-12-08T21:28:36Z"
---
## Requirements

Split from 7e8817 (Clock: a second pause before the first is won back closes the post-catch-up window on a late point) at its Gate 1. Rewritten by this story's own Gate 1 (Fable, 2026-12-08) against `dev` at bb03749 (after 7e8817, 2dab45 and 709261): the proposed rule was built as a probe and measured; it is confirmed with the precisions below. Found in 87c19f (residual limit D5, measured); not a regression. SPEC §5.6.2 "Render gap", *Limit (short pause in a slow catch-up)*.

Order: the base of this story is `dev` after dcf2fb (Hold before the first lock on an unseeded session) merges (orchestrator's order for `clock.rs`: 709261, dcf2fb, 3c5627). dcf2fb changes `SlotClock::pre_block`, this story `Dll::offer_catch_up`; the only coupling is that both prove sim logs identical to a base, so the worker takes the base logs from `dev` after dcf2fb.

### The defect

After a render gap, a pause shorter than `pause_len = max(0.5·min(16·S, 0.1 s), 4.5·S)` in a catch-up that gains little per block is neither a pause point nor won back within one window: the blocks after it must gain the pause (less one spacing) plus `S/2` against the reference from before it within `W`. The window closes on a point late by the backlog left, the DLL goes Live on it, and `Ŷ` stays hundreds of ms behind the device line.

Measured again at Gate 1 on bb03749 (`second_pause_keeps_the_device_line`, residual rows; 2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end: 480 at 9000 µs with a 20, 30 or 45 ms pause after 100: −399.9, −402.0, −403.0 ms (a point again 17.1 to 17.4 s before the true end); 480 at 8000 µs with 30 or 45 ms: −734.3, −746.4 ms; 128 at 1500 µs with 20 ms after 300: −1058.1 ms (10 ms passes, +0.045 s). In `clock_sim` (probe, seeds 1 to 20, base): 480 at 9000 µs / 30 ms fails 20 of 20 seeds with 206 to 263 underruns and one fill-bound re-prime in 2 seeds; 480 at 8000 µs / 30 ms fails 20 of 20 (149 to 210 underruns, one re-prime in 1 seed); render 128 at 1500 µs / 20 ms after 300 fails 7 of 20 (1787 to 2315 underruns and 2 re-primes each).

### The rule (confirmed by Gate 1; `Dll::offer_catch_up`, `crates/lanmixer-dsp/src/clock.rs`)

The pause point of a short pause and the first callback of a burst look the same. The point after it does not: a burst's next callback comes back to back, in a slow catch-up the next block comes about a spacing later.

1. New constant `CATCH_UP_DROP_SPACINGS: f64 = 1.5` (pub, *provisional*, documented like its neighbours). New field `catch_up_drop: bool` in `Dll`: "the previous point offered since the gap was a drop point".
2. A *drop point* is a point offered in `CatchUp` that follows its predecessor by `CATCH_UP_DROP_SPACINGS·S` or more and that neither re-based nor restarted the window (not a pause re-base, not a draining restart, not a drop re-base) and did not close it. That includes a pause point that the gain test and the credit refuse, and a point of that interval that opens the window without being a pause point. There is no upper bound on the interval (Gate 1 measured the variant with `< pause_len`: decision D2).
3. *Drop re-base.* With the window open: if the previous point was a drop point, this point follows it by `0.5·S` or more and by less than `CATCH_UP_DROP_SPACINGS·S`, it is not draining and not a pause re-base, and (`gained` or `catch_up_credit_used < CATCH_UP_PAUSE_CREDIT`), then it restarts the window and becomes the reference (`catch_up_win = Some(pt.t)`, `catch_up_ref = Some(pt)`, `keep_if_best(pt)`), exactly as a pause re-base does. With `gained` it is a gain-test re-base (`catch_up_pause_best = self.best`, `catch_up_credit_used = 0`); otherwise it is on credit (`catch_up_credit_used += 1`, `catch_up_pause_best` unchanged). `gained` is the existing value (true while `catch_up_pause_best` is `None`). There is no predecessor test (`CATCH_UP_PAUSE_CREDIT_SPACINGS`) on this path: the interval test of this point does that job.
4. Order in the open-window branch: draining or pause re-base (unchanged), then the drop re-base, then the close test (unchanged), then the fall-through. The flag is read and cleared at the start of every offer in `CatchUp` and set only on the two paths where the point is kept without a re-base (the fall-through of the open window, and the window-opening block when it is not a pause point). A drop point does not delay the close test: a window that is due closes at the drop point itself (Gate 1 measured the deferred close: decision D3).
5. The flag is cleared wherever the other catch-up state is cleared (`rephase`, `render_gap`, the close, `Dll::new`). `shift` needs no change (a flag, no point).
6. O(1), one more flag, no allocation, lock or blocking (render thread, PLAN §6 item 11). Termination is the credit's: a drop re-base needs a gain of half a period in the best point or one of the `CATCH_UP_PAUSE_CREDIT` credits, which the pause rule shares.

The Gate 1 probe (this rule as a diff against bb03749, with a mode switch that is not for the PR) is in the orchestrator's scratchpad, `g1-3c5627/probe.diff`, with its logs; it is a reference, the worker writes the code.

### What Gate 1 measured with the rule (probe on bb03749, machine A; the worker re-measures on the base after dcf2fb)

* The six failing rows pass: a point again +0.040 to +0.110 s after the true end, `|Ŷ − Y|` ≤ 0.034 ms; the 10 ms row stays (+0.043 s). Alignment rows 480 at 9000 µs, 30 ms after 101, 102, 103, 104: +0.060 to +0.090 s, 0.044 ms.
* One short pause, sweep (0.4 s stall; 128, 256, 480 frames; spacing 0.30 to 0.96 of the period; pause 1.2 to 7.9 periods and below `pause_len`; 20 positions each; 599 rows): 259 rows fail on the base, 70 with the rule, no row fails that passed before. What is left is G1, G2 and the *Limit* speed below.
* Two short pauses (second 1 to 60 blocks after the first; 480 at 9000 µs / 20 ms, 8000 µs / 30 ms, 7000 µs / 45 ms; 128 at 1500 µs / 20 ms): every position fails on the base, none with the rule. A short pause after a long one and a long one after a short one (480 at 9000 µs, 30 and 70 ms after 100 and 110, both orders) pass.
* Existing unit tables (`cargo test -p lanmixer-dsp --lib clock -- --nocapture --test-threads=1`, 86 tests pass): identical except
  * `mixed_bursts_leave_the_catch_up`: `[8, 1, 1, 1]` at 128 frames 0.0560, 0.0560, 0.0562 s become 0.1147, 0.1148, 0.1156 s (jitter 0, 300, 3000 µs); `[6, 1, 1]` at 480 frames 0.2200, 0.2200 s become 0.3000, 0.3002 s (0, 300 µs; the 3000 µs row is unchanged). All 40 rows stay within `MIXED_BURST_AGAIN_S` = 0.6 s. The two margin rows are unchanged: 0.5939 s and 0.6335 s.
  * `second_pause_fails_only_where_the_first_is_won_back`: 480 at 8000 µs and at 9000 µs fail at `[]` instead of `[131]` and `[161]` (the refused pause point is a drop point and the next block takes the credit); the 128 and 256 rows and 480 at 5000 µs are unchanged.
  * `second_pause_keeps_the_device_line` residual rows: the seven short-pause rows as above; "480, 9000 us, 70 ms after 100 and 161" passes (+0.070 s, 0.013 ms); the two three-pause rows and "128, 300 us, 50 ms after 200 and 221" are unchanged.
* Cost on burst devices (`mixed_burst_run`, random patterns, frames-lost gap). The hand claim of 7e8817's Gate 1 that burst rows have no drop point followed by a block `S/2` to `1.5·S` later is wrong for patterns with single callbacks after a burst. 1 to 4 bursts of 1 to 24 callbacks (the 7e8817 Gate 2 generator, 1369 patterns): 23 change, the latest stays 0.5939 s, largest slowdown +0.20 s. With small bursts (3 or 4 bursts of 1 to 6 callbacks, 1903 patterns): 482 change (469 later), the latest 0.56 s (`[3, 4, 1]` at 960 frames, 0.24 s before; base latest 0.5405 s), largest slowdown +0.32 s; every pattern gets a point again.
* `clock_sim` default set (24 tests, debug): log identical to the base. `full_render_stall_irregular` (release, seeds 1 to 20): the twelve existing cases identical to the base, so the five slow cases of 709261's Gate 2 take their point at the same block (their one-block `|e_f|` peaks are unchanged: 8.2, 8.9, 68.3, 71.3, 74.4 ms; rebuffers 0). Probe cases added there: 480 at 9000 µs / 30 ms after 100, 480 at 8000 µs / 30 ms after 100 and render 128 at 1500 µs / 20 ms after 300 pass 20 of 20 with 0 rebuffers (one-block `|e_f|` peak at the Primed block 169.5, 69.6 and 3.9 ms, which the 0.5 s hold does not see). Not run at Gate 1: the other `--ignored` clock_sim tests and the `pipeline_sim` release set (their render jitter is 0.1 ms p99 and their pauses are followed by blocks closer than `S/2`, so no drop re-base is expected).
* Not for CI, recorded for the SPEC: 480 at 9000 µs with 30 ms pauses after 100 and 110 passes bounds (a) in 20 of 20 seeds but seed 16 misses (b) (`|e_f|` 0.60 ms against 0.5 ms from +5 s, back within 0.5 ms after 8.57 s, 1 underrun); `Ŷ` is on the line (0.015 ms), so this is the loop's recovery after an 18 s catch-up, not the DLL.

### What is left (print as residual rows, state in SPEC with the worker's numbers)

* G1, a pause below `1.5·S` in a catch-up slower than about 0.91·S per block (480 frames: 9100 µs or more; 128 and 256: 0.94 of the period or more): not a drop point; all 20 positions fail, as on the base (e.g. 480 at 9300 µs, 14 ms pause). Faster catch-ups win such a pause back by draining. In `clock_sim` 480 at 9100 µs / 14 ms after 100 failed 1 of 20 seeds (214 underruns, 0 re-primes).
* G2, a catch-up near the *Limit* speed (0.92 to 0.95 of the period at 480 frames, 0.95 and 0.96 at 128 and 256): the window is due at the drop point itself and closes there; 1 to 9 of 20 positions fail (480 at 9400 µs, 45 ms: 6 of 20; at 9500 µs: 4 to 9 of 20).
* G3, a third short pause before the best point has gained half a period on the best point at the first (the credit is spent): fails as the *Limit (third pause)* rows do (e.g. 480 at 9000 µs, 20 ms after 100, 102 and 104).
* Each residual pattern leaves `Ŷ` hundreds of ms behind; with the fill bound of 709261 it costs underruns for the rest of the catch-up and 0 to 2 fill-bound re-primes (the base figures above).

### Tests

* `clock/tests.rs`, `second_pause_keeps_the_device_line`: move to the asserted set the six failing short-pause rows, the 10 ms row and "480, 9000 us, 70 ms after 100 and 161"; add asserted rows 480 at 9000 µs, 30 ms after 101, 102, 103 and 104, two short pauses (480 at 9000 µs, 30 ms after 100 and 110; 128 at 1500 µs, 20 ms after 300 and 310) and the mixed pairs (480 at 9000 µs, 30 ms after 100 then 70 ms after 110, and 70 then 30). Add printed residual rows for G1, G2 and G3 (G2 needs a stall short enough for the catch-up to end within the run: `gap_blocks_with` with 400 ms, as the probe did; `judge_irregular` takes the stall as a parameter or gets a sibling).
* New state test (the lesson of 2dab45: behaviour rows do not pin the credit), e.g. `drop_re_base_shares_the_pause_credit`: on 480 at 9000 µs with 20 ms pauses after 100, 102 and 104, at the block after each pause point: first, `catch_up_ref` is that block's point, `catch_up_pause_best` is the best point and `catch_up_credit_used == 0`; second, `catch_up_ref` is the block's point, `catch_up_credit_used == 1` and `catch_up_pause_best` unchanged; third, no re-base (`catch_up_ref` is not the block's point) and the count is still 1. Also assert that the flag is false after a back-to-back successor (a burst) and after the close.
* `pause_credit_state_is_cleared` (or a sibling) covers `catch_up_drop` for `rephase`, a new gap, `reinit` and the device open.
* Mutations, each applied alone, run (`cargo test -p lanmixer-dsp --lib clock`) and reverted, with the failing test and assertion named in the handoff: (a) the drop re-base always allowed (no gain test, no credit); (b) the drop re-base on credit also sets `catch_up_pause_best`; (c) the lower bound `0.5·S` removed (a back-to-back successor re-bases); (d) drop points limited to intervals below `pause_len`. Expected: (a) and (b) fail the new state test, (c) fails `burst_callbacks_leave_the_catch_up` (bursts of 4 restart the window), (d) fails the asserted "70 ms after 100 and 161" row. If one of them passes every test, add the assertion that kills it.
* `mixed_bursts_leave_the_catch_up`: no bound edited; the doc comments of the test and of `MIXED_BURST_AGAIN_S` say that 3c5627 re-checked the two margin rows (values as measured) and name the five changed rows.
* `clock_sim`: two new irregular cases in `render_stall::irregular_cases()`, `paused(480, 8000, &[(100, 30)])` and `paused(128, 1500, &[(300, 20)])` (fourteen cases, 280 runs), seeds 1 to 20 in `full_render_stall_irregular`, with the existing checks (bounds (a) to (e), TH-9, TH-11; (d) is `rebuffers == 0`). The 8000 µs case is used instead of 9000 µs because its catch-up ends near 40 s, so bound (c) from +15 s is inside the 60 s run (at 9000 µs it ends near 50 s). Module docs of `clock_sim/main.rs` and `render_stall.rs` updated.

### SPEC and docs

* SPEC §5.6.2: a new *Drop* paragraph after *Credit* (the rule, why the next point tells a burst from a pause, the shared credit, the cost on burst devices with the measured figures, the changed rows); *Limit (short pause in a slow catch-up)* replaced by what is left (G1, G2, G3 with numbers and the underrun and re-prime cost); *Limit (third pause)*: the won-back-exactly block now fails only where the next block comes closer than `S/2` (128 at 300 µs after 200 and 221 stays; 480 at 9000 µs after 100 and 161 passes); *Credit*: the figures for `[8, 1, 1, 1]` and `[6, 1, 1]` and the sentence on the margin rows; the "three limits" sentence and "Three stored points and a count" (now also a flag).
* SPEC §7 M1 item 5: the two cases, "fourteen cases (280 runs)". Appendix B.1 "Render gap" row: the drop rule and `CATCH_UP_DROP_SPACINGS` = 1.5 as provisional.
* `clock.rs`: the doc comment of `offer_catch_up`, the new constant and field, the `CATCH_UP_PAUSE_CREDIT` doc (the drop re-base shares it).
* `## Changelog` section in this story (one or two sentences for users).

Runs: machine A only, agent-run, no human step, no machine C; the full sim sets need the `lane:a-load` slot.

## Acceptance

- [x] This story's Gate 1 confirms the rule or replaces it (decision note), against the code as 7e8817 left it (confirmed with precisions, 2026-12-08, bb03749)
- [x] Base logs taken on `dev` after dcf2fb (commit named in the handoff): `cargo test -p lanmixer-dsp --lib clock -- --nocapture --test-threads=1`, the `clock_sim` default and full (`--release -- --ignored`) sets and the seven `pipeline_sim` release-set tests
- [x] Before the fix (numbers in the handoff): the six short-pause rows fail as recorded (−400 to −403, −734, −746, −1058 ms)
- [x] After the fix: `second_pause_keeps_the_device_line` asserts and passes the six rows, the 10 ms row, the four alignment rows, the two-short-pause and mixed-pair rows and "480, 9000 us, 70 ms after 100 and 161": a point again within 0.25 s after the true end and none before it, `|Ŷ − Y|` ≤ 0.25 ms from that block to the end of the run, no loop step before the phase is set
- [x] The new state test passes (first drop re-base by the gain test, second on credit, third refused; flag false after a back-to-back successor and after the close), and `catch_up_drop` is covered by the cleared-state test
- [x] Mutations (a) to (d) each fail a named test and assertion (handoff); none passes all tests
- [x] Bursts of 4 callbacks at 128, 480 and 960 frames still never restart the open window (`burst_callbacks_leave_the_catch_up`, `paired_callbacks_leave_the_catch_up` unchanged)
- [x] Every existing clock unit test passes with no bound or expected value edited. The diff of the printed tables against the base shows only: the five `mixed_bursts_leave_the_catch_up` rows (`[8, 1, 1, 1]` at 128 frames, three rows, at most 0.12 s; `[6, 1, 1]` at 480 frames at 0 and 300 µs, at most 0.31 s), the two `second_pause_fails_only_where_the_first_is_won_back` rows (480 at 8000 and 9000 µs, now `[]`), the residual and moved rows of `second_pause_keeps_the_device_line`, and new rows and tests. Any other changed row is reported and explained before review
- [x] `mixed_bursts_leave_the_catch_up` passes its 0.6 s bound on all 40 rows; the margin rows print 0.5939 s and 0.6335 s (or the handoff gives the new values and the SPEC sentence is corrected)
- [x] `clock_sim` default and full sets and the `pipeline_sim` release set: logs identical to the base apart from the two new cases, which pass bounds (a) to (e) with `rebuffers == 0`, TH-9 and TH-11 for seeds 1 to 20. The five slow cases named by 709261's Gate 2 (2 s at 4900, 5000 and 8000 µs, the last also with one and two 70 ms pauses) have `rebuffers == 0` and the same one-block `|e_f|` peaks as the base
- [x] G1, G2 and G3 are printed as residual rows and stated in SPEC §5.6.2 with their numbers and their cost in underruns and fill-bound re-primes; §7 M1 item 5 (fourteen cases, 280 runs) and B.1 updated
- [x] `offer_catch_up` stays O(1) with no allocation, lock or blocking; `catch_up_drop` is cleared with the other catch-up state
- [x] fmt, clippy `-D warnings`, `cargo doc` `-D warnings`, `cargo test --workspace` pass on A; CI green

## Changelog

After a render stall, a short pause while the output device catches up slowly no longer leaves the server's view of the output clock hundreds of milliseconds behind for many seconds (which caused hundreds of underruns); the clock is back on the device within about 0.1 s of the catch-up's end.

## [fable] 2026-12-07 16:21 UTC
Filed by Gate 1 of 7e8817 (Fable). The rule in the body is a proposal derived by hand (no code was run): it has had no Gate 1 of its own. It rests on 7e8817's credit, so run this story's Gate 1 against the code as 7e8817 leaves it, and treat the "checked by hand" claims (which rows re-base in time, which existing rows have no drop point followed by a block S/2 to 1.5·S later) as to be measured first.

## [fable] 2026-12-08 13:00 UTC
From 709261 Gate 1 (Fable, 2026-12-08): now also blocked by 709261 (decision 9 there: same files, case counts and CI grep numbers, and both prove identical sim logs against a base; 709261 goes first). PR #145 edits this story's blocked_by line too; the merged value is 2dab45, 709261, 7e8817. For this story's own Gate 1: 709261 adds a fill bound that re-primes a stream whose filtered fill error stays above 10 ms for 0.5 s (at most once per 10 s). The residual rows here leave the render estimate hundreds of ms off, so with 709261 they cost re-primes; the new irregular sim case should assert rebuffers == 0, and the residual rows should say how many fill-bound re-primes they would cost.

## [orchestrator] 2026-12-08 13:48 UTC · decision
Context from 709261's Gate 2: five slow catch-up cases (2 s stall at 4900, 5000 and 8000 µs, the last also with one and two 70 ms pauses) have a one-block `|e_f|` peak of 8.2 to 74.4 ms. It is the Primed block before a `Reset`: the loop updates once with a stale fill of 0.82 to 7.5 s. 709261's hold (0.5 s) never sees it, but if 3c5627 changes when that block takes a point, re-check the fill-bound hold on these five cases and assert `rebuffers == 0` there.

## [fable] 2026-12-08 14:21 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at bb03749): APPROVED for kickoff once dcf2fb is merged. The hand-derived rule of 7e8817's Gate 1 is CONFIRMED with precisions; it was built as a probe (a diff against bb03749, not committed; orchestrator scratchpad `g1-3c5627/probe.diff` with logs) and run on machine A: the clock unit tables, three probe sweeps, the `clock_sim` default set (debug) and `full_render_stall_irregular` (release, seeds 1 to 20). The body carries the figures.

Decisions:
* D1, the rule stands: a drop point (interval of 1.5·S or more, kept without a re-base) followed by a point 0.5·S to 1.5·S later re-bases the open window, by the gain test if the best point has gained half a period since the last gain-test re-base (always the first time) and otherwise on the one credit it shares with the pause rule. "Using the same credit" in the proposal was ambiguous; this is the reading that was measured. The six rows pass (+0.040 to +0.110 s), no row of a 599-row sweep that passed before fails, and two short pauses pass at every position tried.
* D2, a drop point has no upper interval bound: a pause point that the gain test and the credit refuse is a drop point too. Measured against the variant "below `pause_len` only": the wide form also passes the won-back-exactly block of 7e8817's limit at 480 frames (8000 and 9000 µs) and changes two more burst rows (`[6, 1, 1]` at 480, 0.22 to 0.30 s); the narrow form still changes `[8, 1, 1, 1]` at 128 (a burst of 8 is 8·S, just under `pause_len`). The burst probe is the same for both (latest 0.56 s). Wide is simpler and fixes more.
* D3, no deferred close. Letting a drop point wait one block before the window closes removes gap G2 (0 of 20 positions fail) but changes 1179 of 1903 small-burst patterns (latest 0.74 s, 4 over 0.6 s) and 725 of 1369 of the 7e8817 probe patterns. G2 only exists between 0.92 of the period and the *Limit* speed (0.95), so it is stated, not fixed.
* D4, the hand claim "existing burst rows have no drop point followed by a block S/2 to 1.5·S later" is wrong: a burst followed by single callbacks has exactly that shape. Cost measured: five rows of `mixed_bursts_leave_the_catch_up` move by +0.06 and +0.08 s (all 40 stay under 0.6 s), random small-burst patterns by up to +0.32 s (latest 0.56 s), every pattern still gets a point again, and the credit bounds it. Accepted: the defect it removes is hundreds of ms of `Ŷ` error for 7 to 17 s with 150 to 260 underruns. The acceptance item "identical printed tables" is replaced by a named list of the rows that may change.
* D5, 2dab45's margin rows re-checked: `[16, 13, 8]` at 256 frames 0.5939 s and `[21, 7, 16, 17]` at 128 frames 0.6335 s, both unchanged by the rule.
* D6, 709261's Gate 2 note re-checked: the twelve existing irregular sim cases are identical to the base with the rule (same block takes the point; one-block `|e_f|` peaks 8.2 to 74.4 ms unchanged; rebuffers 0). The new cases have the same kind of one-block peak at the Primed block (69.6 ms at 8000 µs, 169.5 ms at 9000 µs, 3.9 ms at render 128) and 0 rebuffers in 20 seeds; acceptance asserts `rebuffers == 0` there.
* D7, two sim cases instead of one: 480 at 8000 µs / 30 ms after 100 and render 128 at 1500 µs / 20 ms after 300 (the next block comes 0.56·S later, the thin side of the 0.5·S bound). 9000 µs is not used in CI: its catch-up ends near 50 s of a 60 s run, so bound (c) from +15 s would be empty.
* D8, a state test and four mutations are required (2dab45 showed that behaviour rows do not pin the credit). The mutation outcomes in the body are predictions, not runs.
* D9, order: blocked by dcf2fb (orchestrator's order for `clock.rs`); `blocked_by` is 2dab45, 709261, 7e8817 (all done) and dcf2fb. The base for "identical logs" is `dev` after dcf2fb. What may change after dcf2fb: nothing in the `RenderDll` unit figures (dcf2fb is in `SlotClock::pre_block`); the sim figures quoted here (underrun and rebuffer counts, `|e_f|` peaks, the seed that misses (b)) may shift if dcf2fb changes pre-lock behaviour in those runs, so the worker re-measures them and the base logs. Not measured at Gate 1: the other `--ignored` clock_sim tests and the `pipeline_sim` release set.

Observation outside this story (not filed): with the rule, 480 at 9000 µs with 30 ms pauses after 100 and 110 has `Ŷ` on the line in 20 of 20 seeds, but seed 16 misses bound (b) (`|e_f|` 0.60 ms from +5 s, 8.57 s to come back, 1 underrun) after an 18 s catch-up. That is the loop's recovery after a long catch-up, not the DLL; the case is not added to CI. The orchestrator decides whether it wants a story.

No question for the human.

## [opus-worker] 2026-12-08 21:11 UTC · handoff
Handoff (opus-worker, Opus 5.5), 2026-12-08. All runs on machine A. Base = `dev` after dcf2fb, 7882fe5 (Merge PR #151), in the detached worktree `scratchpad\wt\3c5627-base`. Logs are in `scratchpad\hw-3c5627\sims`: `base-*` and `final-*` for unit (debug), clock_sim default (debug and release), clock_sim full (release `--ignored`) and the seven pipeline_sim release-set tests; the script is `hw-3c5627\sims.sh`.

**Code** (`crates/lanmixer-dsp/src/clock.rs`)
- New `CATCH_UP_DROP_SPACINGS` = 1.5 (pub, provisional).
- New field `Dll::catch_up_drop`. It is read and cleared at the start of every `offer_catch_up`. It is set only on the open-window fall-through and on the window-opening block when that block is not a pause point. It is also cleared in `Dll::new`, `rephase`, `render_gap` and at the close.
- The drop re-base comes after draining or pause, before the close test. It needs an interval of at least `0.5·S` and below `1.5·S`, and either `gained` or credit left. With `gained` it is a gain-test re-base; otherwise it uses one credit and leaves `catch_up_pause_best` unchanged.
- Docs: `offer_catch_up`, `CATCH_UP_PAUSE_CREDIT`, the new constant and the new field.
- O(1): one bool, no allocation, lock or blocking.

**Tests** (`clock/tests.rs`)
- `second_pause_keeps_the_device_line` now asserts 16 more rows:
  - the six short-pause rows and the 10 ms row;
  - 30 ms after 101 to 104;
  - two short pauses (480 at 9000 µs, 30 ms after 100 and 110; 128 at 1500 µs, 20 ms after 300 and 310);
  - the mixed 30/70 pairs in both orders;
  - "70 ms after 100 and 161".
- Residual rows, printed:
  - the two three-pause rows;
  - "128, 300 us, 50 ms after 200 and 221";
  - G3: 480 at 9000 µs, 20 ms after 100, 102 and 104;
  - G1 and G2, through the new `judge_irregular_stall` with a 400 ms stall: G1 is 480 at 9300 and 9100 µs, 14 ms after 30; G2 is 480 at 9400 µs, 45 ms after 26, and 9300 µs after 24.
- New `drop_re_base_shares_the_pause_credit`:
  - Row 1, pauses after 100, 102 and 104: the first re-base is by the gain test, the second on credit, the third is refused.
  - Row 2, pauses after 100, 114 and 128: pins the renewal; the third is a gain-test re-base because the credit re-base left the pause best point where it was. This row was needed to kill mutation (b).
  - Bursts of 4 at 480: the flag is set only on the first callback of a burst, and its back-to-back successor clears it without restarting the window.
  - The flag is false after the close.
- New `drop_flag_is_cleared`: gap, rephase, reinit and device open.
- Doc comments changed only: `mixed_bursts_leave_the_catch_up`, `MIXED_BURST_AGAIN_S` and `second_pause_fails_only_where_the_first_is_won_back`. No bound or expected value was edited.

**Before the fix** (base unit log), `Ŷ − Y` at +1 s:
- −399.9392, −401.9837, −402.9561, −734.3362, −746.4465 and −1058.0758 ms;
- the 10 ms row passed (+0.045 s);
- "70 ms after 100 and 161": −406.3843 ms.

**After the fix**
- All asserted rows: a point again +0.040 to +0.110 s after the true end, `|Ŷ − Y|` ≤ 0.0435 ms.
  - The six rows: +0.040 to +0.110 s, ≤ 0.0334 ms.
  - 101 to 104: +0.060 to +0.090 s, 0.0435 ms.
  - "after 100 and 161": +0.070 s, 0.0132 ms.
- Residual, `Ŷ − Y` at +1 s: G1 −186.4 and −204.2 ms; G2 −170.9 and −182.7 ms; G3 −397.4 ms.

**Diff of the unit tables against the base** (`base-unit.log` vs `final-unit.log`). This is exactly the allowed list:
- `[8, 1, 1, 1]` at 128 frames: 0.0560, 0.0560, 0.0562 → 0.1147, 0.1148, 0.1156 s.
- `[6, 1, 1]` at 480 frames: 0.2200, 0.2200 → 0.3000, 0.3002 s.
- `second_pause_fails_only…`: 480 at 8000 and 9000 µs, `[131]` and `[161]` → `[]`.
- The moved and residual rows, and the two new tests.
- Margin rows unchanged: 0.5939 and 0.6335 s. All 40 mixed rows are within 0.6 s.
- Bursts of 4 and paired callbacks: unchanged.

**Mutations** (each applied alone with `hw-3c5627\mut.py`, then reverted)
- (a) Drop re-base always allowed: fails `drop_re_base_shares_the_pause_credit` ("third: no re-base") and `mixed_bursts_leave_the_catch_up` (five rows over 0.6 s).
- (b) Credit re-base also sets `catch_up_pause_best`: fails `drop_re_base_shares_the_pause_credit`, renewal row (`[(true,0,true),(true,1,true),(false,1,false)]`). Before row 2 was added, (b) passed every test.
- (c) No `0.5·S` lower bound: fails `burst_callbacks_leave_the_catch_up` ("bursts of 4, B480: the open window restarted", 6), `paired_callbacks_leave_the_catch_up` ("the open window restarted") and `drop_re_base_shares_the_pause_credit` ("and does not restart the window").
- (d) Drop points only below `pause_len`: fails `second_pause_keeps_the_device_line` ("short 480, 9000 us, 70 ms after 100 and 161").

**Sims**
- clock_sim default (debug and release) and the pipeline_sim release set (7 tests): identical to the base.
- clock_sim full: identical apart from the two new cases. Their margin and `|e_f|` table rows are new; one thin-margin row is new (8000/30 at 0.130 s, 48 % margin).
- New case 480 at 8000 µs, 30 ms after 100: 20 of 20 pass. Point again 0.080 to 0.130 s; `|Ŷ−Y|` ≤ 0.0061 ms; `|e_f|` +5 s ≤ 0.110 ms; 0 underruns and 0 re-buffers. The one-block Primed peak is 69.59 ms.
- New case render 128 at 1500 µs, 20 ms after 300: 20 of 20 pass. Point again 0.040 to 0.045 s; ≤ 0.0038 ms; ≤ 0.027 ms; at most 1 underrun (inside the catch-up); 0 re-buffers. Peak 3.86 ms.
- Base of the same two cases (probe on the base tree): 0 of 20 pass (149 to 210 underruns; 1 seed with a re-prime) and 13 of 20 pass (failing seeds 1787 to 2315 underruns, 2 re-primes each).
- The five slow cases of 709261 Gate 2: 0 re-buffers. Peaks unchanged: 8.23, 8.93, 68.32, 71.32 and 74.43 ms.

**Residual cost in clock_sim** (probe, not committed: `base-probe.log`, `final-probe.log`, identical for G rows)
- G1, 9300 µs, 14 ms after 30, 0.4 s stall: 0 of 20 pass, 75 to 107 underruns, 1 to 2 re-primes.
- G1, 9100 µs, 14 ms after 100, 2 s stall: 19 of 20 pass; one seed has 214 underruns and 0 re-primes.
- G2, 9400 µs, 45 ms after 26: 0 of 20, 78 to 139 underruns, 1 to 3 re-primes.
- G2, 9300 µs, 45 ms after 24: 0 of 20, 79 to 145 underruns, 1 to 3 re-primes.
- 480 at 9000 µs, 30 ms after 100 and 110: 19 of 20 pass with the rule (0 of 20 on base). The failing seed has 1 underrun, as Gate 1 recorded for its seed 16.

**Burst probes** (Gate 1 generators, re-run on base and final)
- 1369 patterns: 23 change; the latest is 0.5939 s in both; the largest slowdown is +0.20 s.
- 1903 small-burst patterns: 482 change; the latest goes from 0.5405 to 0.56 s; the largest slowdown is +0.32 s (`[3, 4, 1]` at 960 frames); none is left without a point.
- This is the same as Gate 1.

**Docs**
- SPEC §5.6.2:
  - new *Drop* paragraph;
  - *Credit* figures and margin sentence;
  - "within the three limits";
  - *Limit (short pause)* rewritten for G1 to G3 with numbers and cost;
  - *Limit (third pause)* now has the `S/2` condition and the 480 rows passing;
  - "Three stored points, a count and a flag".
- §5.6.3 fill-bound limit sentence.
- §7 M1 item 5: two cases, fourteen cases (280 runs).
- B.1 Render gap row: the drop rule with `CATCH_UP_DROP_SPACINGS` = 1.5 provisional, the residual limit, and a `3c5627` results paragraph.
- `clock_sim` module docs (`main.rs`, `render_stall.rs`).
- Story `## Changelog`.

**Checks** (A): `cargo fmt --all --check`, clippy `-D warnings` and `cargo doc --no-deps` with `-D warnings` are clean; `cargo test --workspace` passes (41 result lines, all ok).

**Unmet:** CI is not ticked (not pushed).

## [fable] 2026-12-08 21:19 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #153: APPROVE, conditional on CI. No blocking findings.

**What the reviewer re-ran on A:**
- Clock unit tables: 92 passed, log identical to the worker's. Against base, only the rows Gate 1 named changed. Margin rows are unchanged at 0.5939 and 0.6335 s.
- `clock_sim` default set: identical to base.
- `clock_sim` full set: identical to base apart from the two new cases. Both pass 20 of 20 with 0 rebuffers.
- fmt, clippy and doc are clean.
- The worker's mutations (a) to (d) are confirmed from the logs. Four of the reviewer's own mutations are killed; three survive (findings 1 to 3).
- The residual cost table (G1 and G2 at 0.4 s: 20 of 20 seeds fail, up to 145 underruns, 1 to 3 fill-bound re-primes; G1 at 9100 µs, 2 s: 1 of 20) matches SPEC §5.6.2 and B.1.

**Code (`offer_catch_up`):** RT-safe, O(1).
- The flag lifecycle is complete on every path.
- The pause credit is shared correctly with 2dab45's renewal and bounded by the guard.
- `pause` cannot be true on the drop interval.
- 709261's fill bound is unaffected.

**Non-blocking findings.** Finding 4 is fixed by the orchestrator: SPEC §5.6.3 no longer says G1 to G3 "cost the same"; it gives the measured G1 and G2 cost and says G3 was not run in the sim. The rest are filed as a triage story:
1. The drop re-base's upper bound (`clock.rs:804`, `d < 1.5·S`) is unpinned; removing it passes all 92 tests.
2. The window-opening drop point (`clock.rs:823-825`) is unpinned.
3. `CATCH_UP_DROP_SPACINGS` is pinned only from above: 1.1 passes all unit tests.
5. SPEC §5.6.2 omits two things:
   - Gate 1's seed-16 observation: 480 at 9000 µs, 30 ms after 100 and 110; `|e_f|` 0.60 ms against bound (b), back after 8.57 s, 1 underrun.
   - The G2 9300 µs sim row.
6. `drop_flag_is_cleared` cannot detect a missing clear in `render_gap` (an equivalent mutant). Say so in the test comment, or assert through `render_gap()`.
7. `render_stall.rs:29` and some edited SPEC lines are overlong.

The reviewer's logs are in the orchestrator's scratchpad `g2-3c5627`.

## [orchestrator] 2026-12-08 21:28 UTC · decision
CI green on Ubuntu and Windows for 2b43e58 (PR #153): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok.
