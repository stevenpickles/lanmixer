---
title: "Clock: a second pause before the first is won back closes the post-catch-up window on a late point"
status: "done"
rank: 250
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T08:34:00Z"
updated_at: "2026-12-07T20:28:29Z"
---
## Requirements

**As built (Gate 2):** R1's credit trigger and constant count below are the Gate 1 form. The taken form (predecessor `0.05·S` or more from `catch_up_pause_best`, either way; second constant `CATCH_UP_PAUSE_CREDIT_SPACINGS`) is in the worker's decision note and was accepted at Gate 2.

Rewritten at Gate 1 (2026-12-07, against `dev` at 8277d17; `clock.rs` `offer_catch_up` at lines 655-714, SPEC §5.6.2 "Render gap" at lines 2323-2460). The story is split: this one keeps the **close second pause** (a second pause of `pause_len` or more before the first is won back) and the two nits of PR #123 round 3; the **short pause in a slow catch-up** (a pause below `pause_len`) is story 3c5627, blocked by this one. Both are limits recorded by 87c19f (SPEC §5.6.2, the two *Limit* bullets); neither is a regression.

Code: `crates/lanmixer-dsp/src/clock.rs` (`Dll` fields, `offer_catch_up`, `render_gap`, `rephase`, `shift`, the constants' docs), `crates/lanmixer-dsp/src/clock/tests.rs`, `crates/lanmixer-dsp/tests/clock_sim/{render_stall,main}.rs` (two cases and the module docs), `docs/SPEC.md`. No public API change apart from one new `pub const`. `RENDER_GAP_NS`, `CATCH_UP_RESTART_SPACINGS`, `CATCH_UP_PAUSE_WINDOWS`, `CATCH_UP_PAUSE_SPACINGS`, the window length and the Live-phase path are unchanged.

### The defect (from 87c19f, Gate 2 round 2 of PR #123; checked against the code)

A second pause point (interval of `pause_len` or more) that comes before the catch-up has won back the first is refused the re-base by the gain test (`gained`: the best point has not gained half a period on `catch_up_pause_best`), it is not draining, and the window closes on a point late by the backlog left: at the pause point itself when the pause is a window long or the time since the window's last start plus the pause reaches `W`, else `W` after that start, because the blocks cannot win back the pause against the reference from before it.

`RenderDll` alone (`second_pause_keeps_the_device_line`, residual rows, printed and not asserted; 2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end:
- 128 at 300 µs, 50 ms pauses after 200 and 210 overdue blocks: −1108 ms
- 256 at 300 µs, 90 ms after 100 and 110: −1107 ms
- 480 at 5000 µs, 60 ms after 50 and 55: −1176 ms
- 480 at 9000 µs, 70 ms after 100 and 130: −400 ms

Passing controls (asserted today): the second pause after 225 or 400 (128), after 53 or 60 (480 at 1000 µs), after 170 (480 at 9000 µs).

Tried and dropped in 87c19f, option (a): also re-base when the pause point's predecessor is still half a period or more behind the best point. It fixes the four rows, but a device with bursts of mixed size defeats it: a short burst ends behind the long burst's best point, exactly like a pause not yet won back, so every long burst after a short one re-bases and the window never closes (alternating 6 and 9 callbacks at 480 frames never has a point again at any jitter; [7,16,9] at 128 and [32] at 64 slow to 0.34 and 0.51 s, [5,8] at 480 to 0.83 s with 3 ms start jitter). Its code is in the session scratchpad, `wt/87c19f-logs/clock.rs.option-a`; the reviewer's probe with both the pause rows and the burst rows is `zz_g2probe2.rs` in the same scratchpad (copy what is needed into committed tests: the scratchpad does not last).

### R1. Fix: one pause re-base on credit (decision D1)

At the second pause point the two cases cannot be told apart: "ten overdue blocks 300 µs apart, then a 50 ms pause" is the same sequence as "a burst of ten, then a 50 ms interval". What tells them apart comes later: a draining catch-up goes on to pass its best point, a burst device never does. So the rule gives the benefit of the doubt once, and renews it only when the doubt is resolved.

In `offer_catch_up`, for a point that follows its predecessor by `pause_len` or more:

1. If `gained` holds (as today: no pause re-base since the gap, or the best point has gained `r·CATCH_UP_RESTART_SPACINGS·S` on `catch_up_pause_best`): re-base as today. Wherever `catch_up_pause_best` is set today, also reset the credit.
2. Else, if fewer than `CATCH_UP_PAUSE_CREDIT` re-bases on credit have been made since the last re-base of kind 1, **and** the pause point's predecessor (the point offered just before it, since the gap) is `r·CATCH_UP_RESTART_SPACINGS·S` or more behind the best point in `X − r·t`: re-base exactly as kind 1 does (the pause point becomes the reference and (re)starts the window; in the open window `draining` still takes precedence and uses no credit), count one credit, and leave `catch_up_pause_best` unchanged (the gain is still measured from the last re-base of kind 1).
3. Else: as today (no re-base).

`CATCH_UP_PAUSE_CREDIT`: a new `pub const`, value 1, *provisional*, beside `CATCH_UP_PAUSE_SPACINGS`, documented. New state in `Dll`: the previous point since the gap (one `Option<Point>`, as in option (a)) and the credit count (a small integer). Both are cleared wherever `catch_up_pause_best` is cleared (render gap, re-phase, re-initialisation, window close), and `Dll::shift` moves the stored point. O(1), no allocation, lock or blocking: the function runs on the render thread (PLAN §6 item 11).

Why this terminates (put it in the doc comment and in SPEC): a re-base of kind 1 needs half a period of gain in the best point, which is bounded on any device that is back on its period; between two of them there is at most `CATCH_UP_PAUSE_CREDIT` re-bases of kind 2; and between re-bases the reference only moves up by half a period per draining restart, bounded by the best point. So the restarts stop and the window closes `W` after the last one. On a mixed-burst device the cost is bounded: one more re-base, so a point again later by at most about one burst pattern.

Why the predecessor test stays in kind 2: on a device with uniform bursts every burst ends on the best point, so kind 2 never fires there and every uniform-burst row is unchanged.

What it does not fix (state in SPEC as the residual limit, with the measured rows): a third pause of `pause_len` or more before the best point has gained half a period on the best point at the first.

Gate 1 could not run code (machine A was in an exclusive timing batch), so the rule is derived by hand from the code, option (a)'s recorded results and the probe figures. If the unit rows or the sims do not support the form or the value 1, change them and record why in a `--kind decision` note; the acceptance bounds below hold either way. If no O(1) form meets acceptance items 2 to 5 together, stop with a `--kind blocker` note that gives the rows each tried form fails: do not trade one item for another.

### R2. Tests

Unit (`clock/tests.rs`). The generator gains a third pause (`Comeback::CatchUpPauses` with three entries, or a slice); the existing rows must produce the same blocks as before.

* `second_pause_keeps_the_device_line`: move the four close-second-pause rows from the residual set to the asserted set, and add asserted rows that move the second pause: 128 at 300 µs, 50 ms after 200 and 201, 205, 215, 220; 480 at 9000 µs, 70 ms after 100 and 101, 150, 160. Judged as the other asserted rows (from the true end: a point again within 0.25 s and none before it, `|Ŷ − Y|` ≤ `GAP_BOUND` from there to the end of the run, no loop step before the phase is set).
* Residual rows, printed and not asserted (three pauses of `pause_len` or more before the first is won back): 128 at 300 µs, 50 ms after 200, 205 and 210; 480 at 9000 µs, 70 ms after 100, 120 and 140. The six short-pause rows and the 10 ms row stay in the residual set unchanged (story 3c5627).
* New `mixed_bursts_leave_the_catch_up` (the burst rows of `zz_g2probe2.rs`, deterministic: a fixed-seed or arithmetic jitter as `burst_run` uses): burst patterns [5,8] and [6,9] at 480 frames, [8,12] and [7,16,9] at 128, [4,8] at 256, [8,1,1,1] at 128, [6,1,1] at 480, [9,2] at 256, and uniform [8] and [16] at 128, [6] and [9] at 480, [5] at 960, [32] at 64, each with burst start jitter 0, 300 µs and 3 ms ([5] at 960 with jitter 0 only: with jitter its 100 ms burst interval is itself a render gap, see "Recorded, not required"), after a 500 ms frames-lost gap. Asserted: the DLL has a point again within 0.6 s of the gap block in every row. Printed: the time per row. The handoff gives the same table on the base (the `dev` code path) next to it.
* `burst_callbacks_leave_the_catch_up`, `paired_callbacks_leave_the_catch_up`, `pause_on_period_costs_at_most_a_window`, `irregular_catch_up_keeps_the_device_line` and every other existing test: unchanged, no bound or expected value edited, printed tables identical to the base.
* `shift_moves_the_catch_up_reference`: also asserts the new stored point.
* Nit from Gate 2 round 3 of PR #123: the two asserted controls "two 480, 1000 us, 70 ms after 50 and 53" and "... and 60" also pass without the gain test (draining restarts carry them); say so in the test's comment or replace them with rows that fail without it.

Sim (`clock_sim`): add to `render_stall::irregular_cases()` (the existing `second` pause of `StallPattern::CatchUpPause`, no new RNG draw, every existing case bit-identical):
* render 128, 2 s stall, 300 µs, 50 ms pauses after 200 and 210 overdue blocks;
* render 480, 2 s stall, 8000 µs, 70 ms pauses after 100 and 120 overdue blocks.
Both run seeds 1 to 20 in `full_render_stall_irregular` with bounds (a) to (e), TH-9 and TH-11 from the true end (12 cases × 20 seeds). The default set does not grow.

### R3. SPEC

* §5.6.2 "Render gap", *Pause* bullet: the credit rule (kind 2, the constant, the predecessor test, why one credit, the termination statement, the mixed-burst cost with the measured figures); "two stored points" becomes the real count. Rewrap the overlong line ("...alternating 5 and 8 at 480 frames, 0.31 s). Two stored points, O(1). Cost: a").
* *Limit (close second pause)*: replace with the residual limit (a third pause before the best point has gained; the printed rows' numbers). The "three limits" count stays right.
* §7 M1 item 5, "Irregular catch-ups": the two new cases and the count 12 × 20.
* Appendix B.1 "Render gap" row: the rule, `CATCH_UP_PAUSE_CREDIT` as **PROVISIONAL**, before and after figures in at most three sentences.
* The module docs of `clock_sim/render_stall.rs` and `clock_sim/main.rs` that list the irregular cases; the doc comments of `offer_catch_up` and the constants in `clock.rs`.

### Recorded, not required

Bursts at a `RENDER_GAP` interval with jitter (5 callbacks at 960 frames, 100 ms per burst, 3 ms start jitter) never recover: some burst intervals reach `RENDER_GAP`, so each is a new render gap. The device delivers audio only every 100 ms, beyond the 40 ms period §6.1 accepts. No change here.

### Runs

Machine A only, agent-run; no human step and no machine C. Unit work (`cargo test -p lanmixer-dsp --lib clock`) is light. The full sim sets (`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`, and the `pipeline_sim` release set) use every core for minutes: run them only when the orchestrator confirms that no timing batch is active on A (`lane:a-load`). Base logs come from `dev` at the branch point, built the same way.

## Acceptance

- [x] Before the fix (the base, numbers in the handoff): the four close-second-pause rows fail with `Ŷ − Y` 1 s after the true end of about −1108, −1107, −1176 and −400 ms; the new alignment rows of R2 are measured and reported (fail or pass)
- [x] After the fix: `second_pause_keeps_the_device_line` asserts and passes the four rows and the eight alignment rows of R2: a point again within 0.25 s after the true end and none before it, `|Ŷ − Y|` ≤ 0.25 ms from that block to the end of the run, no loop step before the phase is set
- [x] `mixed_bursts_leave_the_catch_up` passes: every row of R2 (40 rows) has a point again within 0.6 s of the gap block; the handoff has the per-row times on the base and on the branch, and explains every row that is slower than on the base by more than its burst pattern's length plus 0.1 s
- [x] Bursts of 4 callbacks at 128, 480 and 960 frames still never restart the open window; every existing test of `clock/tests.rs` passes with no bound or expected value edited, and the printed tables of `burst_callbacks_leave_the_catch_up`, `irregular_catch_up_keeps_the_device_line`, `pause_on_period_costs_at_most_a_window` and the previously asserted rows of `second_pause_keeps_the_device_line` are identical to the base
- [x] `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`: `full_render_stall_irregular` passes all bounds for 12 cases × 20 seeds; its log differs from the base only by the two new cases; every other `clock_sim` table (full and default sets) and the `pipeline_sim` release-set log are identical to the base (diff in the handoff)
- [x] The three-pause residual rows are printed, and SPEC §5.6.2 states the residual limit with their numbers
- [x] The new state is cleared at a render gap, re-phase, re-initialisation and window close; `Dll::shift` moves the stored point, with a unit assertion; `offer_catch_up` stays O(1) with no allocation, lock or blocking, and the no-alloc tests pass
- [x] SPEC §5.6.2 (*Pause*, the replaced *Limit*), §7 M1 item 5 and the B.1 "Render gap" row are updated and agree with the constants in `clock.rs`; the overlong §5.6.2 line is rewrapped; the comment on the two 480 at 1000 µs controls is corrected (or the rows replaced)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A; CI green with the new cases in the clock-sim logs

## [agent] 2026-12-07 09:26 UTC
From Gate 2 round 3 of PR #123 (87c19f): (1) two of the five asserted two-pause controls in `second_pause_keeps_the_device_line` ("480, 1000 us, 70 ms after 50 and 53" and "...and 60") also pass on dev (draining restarts carry them), so they do not test the gain gate; say so in the comment or replace them. (2) Rewrap the overlong line in SPEC §5.6.2 *Pause* ("...alternating 5 and 8 at 480 frames, 0.31 s). Two stored points, O(1). Cost: a").

## [fable] 2026-12-07 16:21 UTC · decision
Gate 1 verdict: APPROVE after a split and with the rule chosen (`dev` at 8277d17: `clock.rs` `offer_catch_up`, `clock/tests.rs`, SPEC §5.6.2 "Render gap" and B.1, 87c19f's notes and its three rounds, option (a)'s code and the reviewer's probe in the scratchpad read; no code run, machine A was in an exclusive timing batch). Opus and `lane:a-load` stay.

Split: this story keeps the close second pause (a second pause of `pause_len` or more before the first is won back) and the two nits of PR #123 round 3. The short pause in a slow catch-up is story 3c5627, blocked by this one. The two need different triggers (a pause point decided at once; a short pause decided one block later), both in `offer_catch_up`, and 87c19f took three review rounds for one trigger: one PR each.

Decisions:
* D1, the rule is a credit, not a discriminator. At the second pause point the two cases are the same sequence ("ten overdue blocks 300 µs apart, then 50 ms" is "a burst of ten, then a 50 ms interval"); no O(1) test on the points so far can tell them apart, which is why option (a) had to fail on mixed bursts. What differs is what comes later: a draining catch-up passes its best point, a burst device does not. So a pause point that the gain test refuses, and whose predecessor is still half a period behind the best point (option (a)'s test), may re-base once on credit (`CATCH_UP_PAUSE_CREDIT` = 1, provisional); the credit comes back only with the next re-base that the gain test allows. Termination then holds on any device that is back on its period, and a mixed-burst device pays one more re-base (about one burst pattern later), where option (a) lost the point for ever.
* D2, the predecessor test is kept inside the credit: on uniform bursts every burst ends on the best point, so the credit is never used there and every existing burst row and table stays identical. That identity is an acceptance item, because Gate 1 could not run anything.
* D3, the mixed-burst rows become a committed test (`mixed_bursts_leave_the_catch_up`, bound 0.6 s; base 0.056 to 0.31 s by the 87c19f round 2 review). Until now they existed only in the reviewer's scratch probe, which is how option (a) got as far as it did.
* D4, residual: a third pause before the best point has gained is refused (credit spent). Printed rows and SPEC text, not fixed. A larger credit costs a mixed-burst device one more pattern each; the worker may change the value on measurements with a decision note.
* D5, as in 87c19f D4: the form and the value are derived by hand. The worker may change them on unit and sim evidence with a decision note; the acceptance bounds stay. If no O(1) form meets items 2 to 5 together, the worker stops with a blocker note and does not trade one item for another.
* D6, two sim cases are added (12 × 20), with 8000 µs for the slow one so the catch-up fits the run as the existing 8000 µs case does.
* D7, scope: these catch-ups come only from a render side that fires its overdue blocks (the wall-clock WAV sink, SPEC §3.6); a WASAPI loop loses the frames and carries on. So this is test-host robustness on loaded A, not a C or DAC matter: A alone, agent-run, no human step. The `RENDER_GAP`-interval burst note stays recorded, not required.

No question for the human.

## [opus-worker] 2026-12-07 18:59 UTC · decision
Changed the credit's predecessor test (D5). The Gate 1 form (credit only if the pause point's predecessor is half a period or more behind the best point) fixes the four close rows but leaves a dead zone of about one period of drained backlog around the block where the first pause is won back: there the predecessor is within half a period of the best point and the best point has not yet gained half a period, so neither test fires. One of the eight R2 alignment rows falls in it: 480 at 9000 µs, 70 ms after 100 and 160 (`Ŷ − Y` −407 ms at +1 s, as on the base). Sweep of every second-pause position (2 s stall, exact 48 kHz, unit generator), positions that fail:

| row | base | Gate 1 form | taken form |
|---|---|---|---|
| 128, 300 µs, 50 ms after 200, second after 201..260 | 201-221 (21) | 221 | 221 |
| 256, 300 µs, 90 ms after 100, second after 101..160 | 101-118 (18) | 118 | none |
| 480, 5000 µs, 60 ms after 50, second after 51..90 | 51-62 (12) | 60-62 | 61 |
| 480, 8000 µs, 70 ms after 100, second after 101..160 | 101-133 (33) | 129-133 | 131 |
| 480, 9000 µs, 70 ms after 100, second after 101..190 | 101-166 (66) | 156-166 | 161 |
| 128, 1000 µs, 90 ms after 300, second after 301..360 | 301-354 (54) | 353-354 | none |

Taken form: the credit needs the predecessor to be `CATCH_UP_PAUSE_CREDIT_SPACINGS·S` = 0.05·S or more off, either way in `X − r·t`, the best point at the last re-base the gain test allowed (`catch_up_pause_best`), instead of half a period behind the current best point. Why: before the first pause is won back the predecessor is behind that point, just after it the best point has moved ahead of it; a uniform burst ends on it within its jitter. The only failing position left is the block where the backlog of the first pause is won back exactly (the predecessor ties that point: the same points as a uniform burst with no jitter, so no test on the points so far can tell them apart); it is now a printed residual row and part of the SPEC limit. Cost: uniform bursts whose start jitter exceeds 0.05·S (the 3 ms rows of `mixed_bursts_leave_the_catch_up`, and [32] at 64 frames with 300 µs) use the credit once and are up to one pattern later (+0.02 to +0.09 s); the burst table of `burst_callbacks_leave_the_catch_up` (12 µs jitter) is identical to the base. `CATCH_UP_PAUSE_CREDIT` stays 1. This adds a second `pub const` (`CATCH_UP_PAUSE_CREDIT_SPACINGS`, provisional), beside `CATCH_UP_PAUSE_CREDIT`; the requirement allowed one. New committed test `second_pause_fails_only_where_the_first_is_won_back` asserts at most one failing position per row of the sweep.

Nit of PR #123 round 3: confirmed by refusing every second pause: "two 480, 1000 us, 70 ms after 50 and 53" and "... 60" still pass (draining restarts carry them), the other three "two" rows fail. Kept, with a comment that says so.

## [opus-worker] 2026-12-07 20:10 UTC · handoff
Handoff (opus-worker). Branch feature/7e8817/catch-up-pause; origin/dev (27a1268) merged in. Not pushed.

**Code** (`clock.rs`): the pause re-base on credit. A pause point that the gain test refuses re-bases once (`CATCH_UP_PAUSE_CREDIT` = 1) if its predecessor is `CATCH_UP_PAUSE_CREDIT_SPACINGS·S` = 0.05·S or more off `catch_up_pause_best`, in either direction. Both constants are provisional and `pub`. This changes the predecessor test from the Gate 1 form; the decision note gives the sweep and the reasons. New state: `catch_up_prev` and `catch_up_credit_used`. Both are cleared at a render gap, a re-phase, a re-initialisation, a device open and the window close, and `shift` moves `catch_up_prev`. O(1), no allocation. Doc comments are updated.

**Harness fix** (`clock_sim/render_stall.rs` `marks`): the gap block is now the first block at or after 30 s that follows its predecessor by `RENDER_GAP` or more. Before, it was the first block at or after 30 s. With the sim's exponential wake jitter, the block due just before the stall can wake at or after 30 s. That happened in seeds 5 and 12 of the new 128-frame case, which then failed (a) with "point again −2.365 s" while the DLL itself was fine (Ŷ−Y at +1 s: −0.006 and −0.003 ms). The existing cases are unaffected: their logs are identical.

**Tests** (`clock/tests.rs`):
- The generator takes three pauses. Existing rows are unchanged.
- `second_pause_keeps_the_device_line` asserts the 4 close rows and 8 alignment rows. R2 lists seven alignment rows; the eighth is 480 at 8000 µs, 70 ms after 100 and 120, the unit form of the slow sim case. It also prints 2 three-pause and 2 exact-won-back residual rows.
- New tests:
  - `mixed_bursts_leave_the_catch_up` (40 rows, bound 0.6 s)
  - `second_pause_fails_only_where_the_first_is_won_back` (a sweep of 6 rows; at most 1 failing position each)
  - `pause_credit_state_is_cleared`
- `shift_moves_the_catch_up_reference` now also asserts that the stored predecessor moves.
- The comment on the two 480 at 1000 µs controls is corrected. They pass even when every second pause is refused, as Gate 2 round 3 of PR #123 said.

**Unit results** (`RenderDll` alone, Ŷ−Y 1 s after the true end):

| Rows | Base | Branch |
|---|---|---|
| 4 close rows | −1107.6, −1107.4, −1175.9, −400.4 ms | point again +0.043 to +0.110 s, max \|Ŷ−Y\| ≤ 0.025 ms, Ŷ−Y ≤ 0.009 ms |
| 8 alignment rows | all fail, −406 to −1116 ms | all pass, +0.043 to +0.110 s, max \|Ŷ−Y\| ≤ 0.036 ms |
| Three-pause residual | | −1116 ms (128) and −404 ms (480) |
| Exact won-back residual (221, 161) | | −1115 and −406 ms |

Mixed and uniform bursts, point again after the gap block (s), base → branch, start jitter 0 / 0.3 / 3 ms:
- [5,8]@480 0.310/0.310/0.312 → unchanged; [6,9]@480 0.300/0.300/0.299 → unchanged
- [8,12]@128 0.107/0.107/0.109 → unchanged
- [7,16,9]@128 0.128/0.128/0.127 → 0.171/0.171/0.257 (+0.043/+0.043/+0.130)
- [4,8]@256 0.192/0.192/0.192 → 0.192/0.192/0.257 (+0.065)
- [8,1,1,1]@128 0.056 ×3 → unchanged; [6,1,1]@480 0.220/0.220/0.220 → 0.220/0.220/0.302 (+0.081)
- [9,2]@256 0.176/0.176/0.235 → unchanged
- [8]@128 0.064/0.064/0.065 → 0.064/0.064/0.084; [16]@128 0.085/0.085/0.086 → 0.085/0.085/0.129
- [6]@480 0.180/0.180/0.181 → 0.180/0.180/0.242; [9]@480 0.270/0.270/0.271 → 0.270/0.270/0.359
- [5]@960 (jitter 0 only) 0.200 → unchanged; [32]@64 0.085/0.085/0.086 → 0.085/0.128/0.129

Every slower row is slower by at most its burst pattern (2.67 ms × 32 = 85 ms for [7,16,9]@128; 20 to 90 ms for the others) plus 0.1 s. The cause is the credit, used once when a short burst, or a burst started late by jitter above 0.05·S, ends off the best point: one more re-base and window. The tables of `burst_callbacks`, `irregular_catch_up`, `pause_on_period` and the previously asserted second-pause rows are identical to the base.

**Runs on A** (logs in the scratchpad, `wt/7e8817-logs/`):
- **Full `clock_sim` set:** `full_render_stall_irregular` passes 12 cases × 20 seeds (240 runs).
  - New case, 128 at 300 µs with pauses after 200 and 210: point again 0.040 to 0.045 s, max \|Ŷ−Y\| 0.0065 ms, max \|e_f\| from 5 s on 0.030 ms.
  - New case, 480 at 8000 µs with pauses after 100 and 120: 0.080 to 0.110 s, 0.0112 ms, 0.079 ms.
  - The full-set log differs from the base only by the two new cases (diff with whitespace normalised: additions only; the summary columns get wider).
- **Default `clock_sim` set and `pipeline_sim` release set:** identical to the base.
- **`cargo test --workspace`:** green. It ran before the `marks` fix, which touches only `clock_sim`, and `clock_sim` was rerun after it.
- **Checks:** fmt, clippy -D warnings and doc -D warnings pass.

**Not met / open:**
- Acceptance item 9: CI has not run (nothing pushed).
- `CATCH_UP_PAUSE_CREDIT_SPACINGS` is a second new `pub const`; the story allowed one.
- Residual limit, in SPEC §5.6.2: a third pause before the gain, and a second pause on the exact won-back block.

## [fable] 2026-12-07 20:20 UTC · review
Gate 2 (Fable), PR #137 at 80ac2a9: APPROVE, no blocking findings, conditional on CI.

The three points beyond Gate 1, each accepted as is:
1. Credit trigger differs from the Gate 1 form. The worker's log of the Gate 1 form fails the R2 row "480, 9000 µs, 70 ms after 100 and 160" at −406.5 ms. Mutations pin the taken form: "behind only" and a 0.5·S threshold each fail the sweep test; threshold 0 fails `burst_callbacks_leave_the_catch_up`; unlimited credit fails 13 rows of `mixed_bursts_leave_the_catch_up`. Cost: D2's premise no longer holds (uniform bursts with jitter above 0.05·S use the credit; the limit of 1 bounds it). A random probe of about 3,800 burst patterns (1-4 bursts of 1-24 callbacks, 64-960 frames, jitter 0-20 ms) on base and branch: every pattern gets a point again on both, none faster on the branch; at jitter up to 5 ms branch max 0.594 s (base 0.497), largest slowdown +0.33 s; above 5 ms largest slowdown +0.42 s (12 ms), worst 0.73 s at 20 ms (base 0.37). Bounded and only after a render gap: accepted.
2. Second `pub const` `CATCH_UP_PAUSE_CREDIT_SPACINGS`: follows from 1, provisional, documented in clock.rs, SPEC §5.6.2 and B.1.
3. `marks` fix in `clock_sim/render_stall.rs`: the bug is real (seeds 5 and 12 of the new 128-frame case took the gap at 30.000 instead of 32.000 while Ŷ−Y was −0.006/−0.003 ms); the new rule matches the DLL's render-gap definition; the post-fix full log differs from base only by the two new cases.

Verified: `cargo test -p lanmixer-dsp --lib clock` 79 pass (base 76), pre-existing tables identical; every story figure matches the logs and the reviewer's runs; default clock_sim and pipeline_sim logs identical to base; `offer_catch_up` O(1), no allocation, lock or log; new state cleared at render gap, re-phase, re-init and window close.

Non-blocking findings, and what was done:
1. SPEC §5.6.2 *Credit* cost wording held only up to 3 ms jitter. Fixed by the orchestrator: the measured range is now stated as up to 3 ms, with the probe's bounds for larger jitter.
2. "On uniform bursts ... the credit is not used" (clock.rs, two places; the `mixed_bursts_leave_the_catch_up` doc) was wrong. Fixed by the orchestrator: "with start jitter below 0.05·S".
3. SPEC B.1 "Render gap" row: the short-pause limit named story 7e8817 instead of 3c5627. Fixed by the orchestrator.
4. Test gaps shown by mutation (all 79 tests pass with each): (a) removing the credit renewal on a gain-test re-base (`clock.rs` ~766); (b) a credit re-base that also sets `catch_up_pause_best`; (c) `CATCH_UP_PAUSE_CREDIT = 2`. Filed for triage.
5. The 0.6 s bound of `mixed_bursts_leave_the_catch_up` has little margin outside its 40 rows (probe reached 0.594 s at 5 ms jitter); matters if 3c5627 adds a re-base path. Filed for triage.
6. `clock.rs` ~743-744: the `if on_credit` arm in the window-not-open branch is unreachable. Filed for triage.
7. The story's R1 still gave the Gate 1 form. Fixed by the orchestrator: a line in Requirements points to the decision note.

## [orchestrator] 2026-12-07 20:28 UTC · review
CI at 2a304b2 (run 47910322097): green on Ubuntu and Windows, all jobs, including clock-sim and pipeline-sim on both OSes.
