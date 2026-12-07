---
title: "Clock: a second pause in the open post-catch-up window closes it on a late point (PR #118 Gate 2)"
status: "done"
rank: 180
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T07:44:28Z"
updated_at: "2026-12-07T09:49:58Z"
---
## Requirements

Gate 2 of PR #118 (story 9d75c4), finding 1, with findings 3 and 4 and two nits. Code: `crates/lanmixer-dsp/src/clock.rs` (`Dll::offer_catch_up`, lines 597-637 on `dev` at ad25531; `Dll::shift`, 458-466), `crates/lanmixer-dsp/src/clock/tests.rs`, `crates/lanmixer-dsp/tests/clock_sim/{sim,render_stall,report,main}.rs`, `docs/SPEC.md`. No public API change apart from the two new constants of item 1; `RENDER_GAP_NS`, `CATCH_UP_RESTART_SPACINGS`, the window length and the Live-phase path are unchanged.

### The defect (checked against the code at Gate 1)

While the window after a catch-up is open, the only test that keeps it open is "half a period less late than the reference" (`draining`), and the reference is frozen at the window's last start. A pause adds lateness: the point after a pause of `P` is about `P − S` more late than its predecessor. If that point comes a window (`min(16·S, 0.1 s)`) or more after the window's last start, it closes the window at once; if it comes earlier, the blocks after it must first win back `P − S` plus `S/2` against the stale reference before the window runs out. Either way the window closes on the best point so far, which is late by the backlog left, and `Ŷ` starts hundreds of ms behind the device line. Not a regression (the a00397 rule fails these too).

Reviewer's probe (`RenderDll` alone, exact line, 2 s stall), `Ŷ − Y` 1 s after the true end:
- P1: 480-frame blocks, 9 ms uniform catch-up, one 70 ms pause after 100 blocks: −378 ms
- P2: 480, 6 ms uniform, one 96 ms pause after 100: −527 ms
- P3: 128, 300 µs, 5 ms pause after 200, 50 ms pause after 400: −391 ms
- P4: 128, 1500 µs uniform, one 50 ms pause after 300: −476 ms
- P5: 256, 300 µs, 5 ms pause after 100, 90 ms pause after 200: −362 ms
Controls that pass: 128 at 300 µs with a single 50 ms pause; 480 at 1 ms with 6 and 30 ms pauses; 480 at 9 ms uniform.

**Correction to the first version of this story and to SPEC §5.6.2 "Limit (second pause)".** Both describe the case as "a pause at least one window long but under `RENDER_GAP`", and the first fix proposed was "a point that follows its predecessor by the window length or more must not close the window". That does not cover P1 and P2: at 480 frames the window is 0.1 s, which equals `RENDER_GAP`, so no pause is "a window long but under `RENDER_GAP`"; the 70 and 96 ms pauses close the window because the time since the window's last start plus the pause reaches 0.1 s (P1: the window restarts every fifth block, up to 45 ms before the pause), or because the 1 ms per block gained after the pause cannot win back 60 ms within the window. The rule below is on the pause itself, with a threshold below the window.

### 1. Fix: a pause re-bases the reference (decision D1)

In `offer_catch_up`, a point is a *pause point* when it follows its predecessor (`prev`, any point since the gap) by `pause_len` or more, with

`pause_len = max(CATCH_UP_PAUSE_WINDOWS · min(16·S, 0.1 s), CATCH_UP_PAUSE_SPACINGS · S)`, `CATCH_UP_PAUSE_WINDOWS` = 0.5, `CATCH_UP_PAUSE_SPACINGS` = 2.5 (new `pub const`s beside `CATCH_UP_RESTART_SPACINGS`, *provisional*, documented).

That is 21.3 ms at 128 frames, 42.7 ms at 256, 50 ms at 480 and 53.3 ms at 1024 (48 kHz). The 2.5·S floor is `RENDER_GAP` over the largest period §6.1 accepts (100 ms / 40 ms), so at long periods the rule is never more sensitive than the render gap itself.

* **Window open:** the `draining` test runs first, unchanged. Otherwise a pause point restarts the window at that point and becomes the reference (it is offered to `keep_if_best` as every point is; the best point since the gap is kept). It never closes the window.
* **Window not open:** a pause point opens the window as today (it follows its predecessor by `S/2` or more), but the reference is the pause point itself, not the best point so far. (Today the reference is the best point, which is from before the pause and `P − S` less late.)
* Everything else is unchanged: a point that is not a pause point behaves exactly as on `dev`. O(1), no new stored state beyond what the branch needs (none is expected: `prev` and `S` are at hand). The function runs on the render thread: no allocation, lock or blocking (PLAN §6 item 11).

Why a threshold and not "any point more late than the reference": a device that delivers its callbacks in pairs or bursts shows the same shape (an interval of `n·S`, then points `S` less late); re-basing on those would restart the window at every burst and the DLL would never have a point. With these constants, bursts of up to 4 callbacks at any period up to 20 ms do not reach `pause_len`.

Termination (state it in the doc comment and in SPEC): a pause restart needs an interval of `pause_len` or more, and the window closes once `min(16·S, 0.1 s)` passes without a restart. The DLL stays without a point only while such pauses recur less than a window apart (a render side that is stopped a third of the time or more), the same class as repeated render gaps today.

Gate 1 could not run code (machine A was in an exclusive timing slot), so the rule is derived by hand from the code and the probe figures. If the unit rows or the sims do not support these constants or this form, change them and record why in a `--kind decision` note; the acceptance bounds below hold either way.

### 2. Tests

Unit (`clock/tests.rs`; extend the generator: block size as a parameter, a second pause in `Comeback::CatchUpPause` or a list of pauses; the existing rows must produce the same blocks as before):
* `second_pause_keeps_the_device_line`: rows P1 to P5 and the three controls, judged as `irregular_catch_up_keeps_the_device_line` judges its rows (from the true end: a point again within 0.25 s and none before it, `|Ŷ − Y|` ≤ `GAP_BOUND` from there to the end of the run, no loop step before the phase is set), with the same printed table.
* Rows predicted at Gate 1 by arithmetic, not run; measure them before the fix and add them to the same test:
  * P6: 128 frames, 1000 µs uniform, one 90 ms pause after 300 blocks. The catch-up is faster than `S/2`, so this pause *opens* the window with a reference from before the pause; winning back about 89 ms at 1.67 ms per block takes about 53 ms, more than the 42.7 ms window. Expected to fail on `dev`.
  * P7: 480 frames, 9 ms uniform, one 70 ms pause after 102 blocks (a different alignment of P1 against the every-fifth-block restart), and after 100 blocks with an 8 ms catch-up.
* `pause_on_period_costs_at_most_a_window`: a device back on its period (after a frames-lost gap and after a caught-up catch-up) that pauses once for 60 ms while the window is open, then fires the overdue blocks 100 µs apart: a point again within 0.25 s of the true end, `|Ŷ − Y|` ≤ `GAP_BOUND` from there.
* `burst_callbacks_leave_the_catch_up`: as `paired_callbacks_leave_the_catch_up`, with bursts of 4 callbacks (three intervals of about 50 µs, then four periods) at 480 and at 128 frames: a point again within 0.25 s of the gap block, and the window, once open, never restarts.
* `paired_callbacks_leave_the_catch_up` (Gate 2 finding 3): also assert that after the window opens, `catch_up_win` does not change until the window closes.
* Residual limit, printed in the table and not asserted: a pause shorter than `pause_len` in a slow catch-up (480 at 9 ms with pauses of 20, 30 and 45 ms; 480 at 8 ms with 30 and 45 ms; 128 at 1500 µs with 10 and 20 ms). SPEC states what these show.

Sim (`clock_sim`): extend `StallPattern::CatchUpPause` (or add a pattern) with an optional second pause, drawing from the RNG exactly as today so every existing case is bit-identical, and let an irregular case set the render block. Add to `render_stall::irregular_cases()`:
* render 128, 2 s stall, 300 µs, a 5 ms pause after 200 overdue blocks and a 50 ms pause after 400 (P3);
* render 480, 2 s stall, 8000 µs, one 70 ms pause after 100 overdue blocks.
Both run seeds 1 to 20 in `full_render_stall_irregular` with bounds (a) to (e), TH-9 and TH-11 from the true end. The default set does not grow.

### 3. Findings 3 and 4, nits

* Finding 4, `render_stall.rs` about 391-398: the printed TH-11 occupancy of an irregular case is the peak of the whole seconds after the second that holds the instant (or capacity if a write at or after the instant left the ring full). Label it so in the report (decision D3: relabel, do not change what is measured). This changes the label text of the existing irregular rows in the log and nothing else.
* Nit, `Dll::shift` (clock.rs 458-466): it moves `best` and not `catch_up_ref`. Only the arrival DLL is shifted (`ArrivalClock::on_pre`, clock.rs 1131) and only the render DLL is ever in `CatchUp`, so it is unreachable today; shift `catch_up_ref` too (two lines, O(1)) and say so in the doc comment, so the invariant does not rest on the call sites.
* Nit, Appendix B.1: do not restructure the "Render gap" row in this PR. Replace its "A second limit ..." sentence and add this story's figures in at most three sentences.

### 4. SPEC

* §5.6.2 "Render gap": add the pause rule to the *Restart* bullet (definition of `pause_len`, both constants, the reference at a pause, the burst argument, the termination statement, the cost: a pause of `pause_len` or more on a caught-up device inside the window costs one more window). Replace *Limit (second pause)* with the residual limit as measured (pauses below `pause_len` in a slow catch-up, with the numbers of the printed rows), or remove it if none of those rows fails. Fix "within the two limits below" to match.
* §7 M1 item 5, "Irregular catch-ups": the two new cases and the new count (10 cases × 20 seeds).
* Appendix B.1 "Render gap" row: the rule, the constants as **PROVISIONAL**, the measured before/after numbers.
* The module docs of `clock_sim/render_stall.rs` and `clock_sim/main.rs` that list the irregular cases.

### Runs

Machine A only, agent-run; no human step and no machine C. The full sim sets use every core for minutes: before `cargo test --release ... -- --ignored`, check that no timing run is active on A (`lane:a-load`; the orchestrator confirms the slot). Base logs come from `dev` at the branch point, built the same way.

## Acceptance

- [x] Before the fix (temporary revert or a run on the base, numbers in the handoff): rows P1 to P5 of `second_pause_keeps_the_device_line` fail with `Ŷ − Y` 1 s after the true end between −300 and −600 ms; P6 and P7 measured and reported (fail or pass)
- [x] After the fix: `second_pause_keeps_the_device_line` passes for P1 to P7 and the three controls: a point again within 0.25 s after the true end and none before it, `|Ŷ − Y|` ≤ 0.25 ms from that block to the end of the run, no loop step before the phase is set
- [x] `pause_on_period_costs_at_most_a_window` and `burst_callbacks_leave_the_catch_up` (bursts of 4, 480 and 128 frames) pass; `paired_callbacks_leave_the_catch_up` asserts that the open window never restarts
- [x] Every existing test of `clock/tests.rs` passes unchanged (no bound or expected value edited), including `irregular_catch_up_keeps_the_device_line` with an identical printed table
- [x] `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`: `full_render_stall_irregular` passes all bounds for 10 cases × 20 seeds; its log differs from the base only by the two new cases and the TH-11 occupancy label; every other `clock_sim` table and the `pipeline_sim` full-set log are identical to the base (diff in the handoff)
- [x] The residual-limit rows are printed, and SPEC §5.6.2 states the limit with those numbers (or removes it if no row fails)
- [x] `Dll::shift` moves `catch_up_ref`, with a unit assertion; the TH-11 occupancy label of the irregular cases says what is measured
- [x] SPEC §5.6.2, §7 M1 item 5 and the B.1 "Render gap" row are updated and agree with the constants in `clock.rs`; the stale "a window long but under `RENDER_GAP`" wording is gone
- [x] `offer_catch_up` stays O(1) with no allocation, lock or blocking; the no-alloc tests pass
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A; CI green with the new cases in the clock-sim logs

## [fable] 2026-12-07 08:23 UTC · decision
Gate 1 verdict: APPROVE with the fix rewritten (dev at ad25531, `clock.rs` `offer_catch_up` and SPEC §5.6.2 read; no code run, machine A was in an exclusive timing slot). One PR, no split. Opus is right (clock math).

Findings against the first version of the story:
* The proposed fix ("a point that follows its predecessor by the window length or more must not close the window") cannot fix probes P1 and P2. At 480 frames the window is 0.1 s = `RENDER_GAP`, so their 70 and 96 ms pauses are shorter than the window; they close it because the time since the window's last start plus the pause reaches 0.1 s, or because the catch-up cannot win back the pause against the frozen reference within the window. SPEC §5.6.2 "Limit (second pause)" has the same wrong description ("a pause at least one window long").
* The same stale reference exists when a pause *opens* the window (the reference is the best point so far, from before the pause). Predicted failing row, by arithmetic only: 128 frames at 1000 µs with one 90 ms pause (P6). To be measured.

Decisions:
* D1: the rule is on the pause: an interval of `pause_len = max(0.5 · min(16·S, 0.1 s), 2.5·S)` or more makes the point the reference and (re)starts the window there; it never closes it. Half a window covers all five probes (70, 96, 50, 50, 90 ms against 50, 50, 21.3, 21.3, 42.7 ms). The 2.5·S floor keeps the rule no more sensitive than the render gap at long periods and above bursts of 4 callbacks at periods up to 20 ms. A lateness-based re-base without a threshold was rejected: paired or burst callbacks have the same shape and would restart the window for ever.
* D2: termination is part of the requirement (doc comment, SPEC, `burst_callbacks_leave_the_catch_up`): no point only while pauses of `pause_len` recur less than a window apart.
* D3: finding 4 is a relabel, not a change of the measurement. `Dll::shift` moves `catch_up_ref` too. B.1 is not restructured here.
* D4: the constants and the form are Gate 1's derivation, not measured. The worker may change them on sim evidence with a decision note; the acceptance bounds stay.
* D5: a residual limit is expected (a pause below `pause_len` in a catch-up that gains little per block, e.g. 480 at 9 ms with a 45 ms pause). It is measured, printed and stated in SPEC, not fixed here; if it is wide, file a story.
* D6: tagged `lane:a-load`: the full sim sets load every core of A and must not run beside the timing batches of d2a788 and 495628. Unit work can start at once.

No question for the human.

## [opus-worker] 2026-12-07 08:34 UTC · decision
Decision (D4, on unit evidence): `CATCH_UP_PAUSE_SPACINGS` = 4.5, not Gate 1's 2.5. `CATCH_UP_PAUSE_WINDOWS` = 0.5 and the form of the rule are as Gate 1 wrote them.

Why: Gate 1's claim "bursts of up to 4 callbacks at any period up to 20 ms do not reach `pause_len`" does not hold with 2.5. A burst of `n` has an interval of about `n·S`; with `pause_len = max(0.5·min(16·S, 0.1 s), 2.5·S)` a burst of 4 reaches it once `4·S ≥ 50 ms`, i.e. above 12.5 ms. Measured with `burst_run` (frames-lost gap, bursts of `n`, `clock/tests.rs`): with 2.5, bursts of 4 at 640, 720, 800, 960 and 1024 frames and bursts of 3 at 960 restart the open window at every burst, and since the bursts recur less than a window (0.1 s) apart the DLL never has a point again (termination statement D2: a liveness failure for as long as the device bursts). With 4.5 every one of those passes (point again 0.15 to 0.26 s after the gap block; 1024 frames 0.256 s, not asserted). Bursts of 4 at 1920 frames (160 ms) fail with either value because each burst interval is itself a render gap (pre-existing, not this rule).

Cost of 4.5: `pause_len` is unchanged at 128, 256 and 480 frames (21.3, 42.7, 50 ms at 48 kHz), so every probe row and P6/P7 are unaffected; between 11.1 and 22.2 ms periods `pause_len = 4.5·S` (90 ms at 960 frames), and from 22.2 ms on it is `RENDER_GAP` or more, so the rule is off there (the 2.5 rationale "never more sensitive than the render gap at long periods" still holds). `burst_callbacks_leave_the_catch_up` asserts 960 frames as well as 480 and 128 so the constant is pinned.

Test-side choices: the second pause in the unit generator is a new `Comeback::CatchUpPauses { spacing, pauses: [(after, pause); 2] }` sharing the `CatchUpPause` arm (old rows produce the same blocks: the irregular and a00397 tables are byte-identical before/after); the sim's `StallPattern::CatchUpPause` gains `second: Option<(after_blocks, pause_ns)>` (no extra RNG draw). The three controls without stated alignment use: 128 at 300 µs, 50 ms after 300; 480 at 1000 µs, 6 ms after 50 and 30 ms after 100. "Before" runs use the branch with `CATCH_UP_PAUSE_WINDOWS = ∞` (pause never fires), which is the dev code path.

Residual limit (D5) is wide (any pause of 2+ spacings in a 1 ms/block catch-up at 10 ms fails, −400 to −1058 ms at +1 s), so it is filed as story 7e8817.

## [opus-worker] 2026-12-07 08:58 UTC
Acceptance 1 ticked: P1 to P5 all fail before the fix (−407 to −1068 ms); the story's −300 to −600 ms range was the Gate 2 reviewer's probe, whose generator differs.

## [opus-worker] 2026-12-07 08:58 UTC · handoff
Handoff (Opus worker). Ready for Gate 2.

**Files changed**
- `crates/lanmixer-dsp/src/clock.rs`: `CATCH_UP_PAUSE_WINDOWS` (0.5) and `CATCH_UP_PAUSE_SPACINGS` (4.5), both `pub const`, provisional; `offer_catch_up` pause rule (O(1), no allocation, lock or loop; no new state); `Dll::shift` moves `catch_up_ref`; doc comments with the termination statement.
- `crates/lanmixer-dsp/src/clock/tests.rs`: `Comeback::CatchUpPauses`, `gap_blocks_with` (block size); tests `second_pause_keeps_the_device_line`, `pause_on_period_costs_at_most_a_window`, `burst_callbacks_leave_the_catch_up` (480, 128 and 960 frames), `shift_moves_the_catch_up_reference`; `paired_callbacks_leave_the_catch_up` asserts the open window never restarts.
- `crates/lanmixer-dsp/tests/clock_sim/`: `sim.rs` (`CatchUpPause::second`, no extra RNG draw), `render_stall.rs` (`paused`, two new irregular cases, TH-11 occupancy label for irregular cases, module docs), `main.rs` (module docs).
- `docs/SPEC.md`: §5.6.2 *Pause* bullet, residual *Limit (short pause in a slow catch-up)* replacing the wrong "Limit (second pause)", "within the two limits" fixed; §7 M1 item 5 (two cases, 10 × 20, TH-11 occupancy wording); B.1 "Render gap" row (rule, constants PROVISIONAL, second-limit sentence replaced, 87c19f figures).
- New story 7e8817 (the residual limit, wide; D5).

**Constant change (decision note):** floor 4.5·S instead of 2.5·S. With 2.5, bursts of 4 at 640 to 1024 frames and bursts of 3 at 960 restart the open window on every burst and the DLL never has a point again; with 4.5 all recover, and `pause_len` is unchanged at 128/256/480 frames.

**Acceptance 1 (before the fix; pause rule disabled by `CATCH_UP_PAUSE_WINDOWS = ∞`, i.e. the dev path).** `Ŷ − Y` 1 s after the true end: P1 −406.6 ms, P2 −1011.2, P3 −790.1, P4 −1067.9, P5 −753.6; P6 −1047.2 (fails, as Gate 1 predicted); P7 (480/9000 µs/70 ms after 102) −406.5, (480/8000 µs/70 ms after 100) −745.8 (both fail). Controls pass. All of P1 to P5 fail, but P2 to P5 are beyond the story's −300 to −600 ms range: that range was the Gate 2 reviewer's probe, whose generator differs (not available); ticked on the coordinator's instruction.

**Acceptance 2.** After the fix P1 to P7 and the three controls: point again 0.043 to 0.100 s after the true end, max `|Ŷ − Y|` ≤ 0.053 ms, `Ŷ − Y` at +1 s −0.003 to −0.045 ms, no step before the phase.

**Acceptance 3.** `pause_on_period_costs_at_most_a_window`: point again 0.190 s after the true end in both variants (0.100 and 0.110 s on the dev path), `|Ŷ − Y|` ≤ 0.027 ms. `burst_callbacks_leave_the_catch_up` passes (bursts of 4, 480/128/960). Paired assertion in place.

**Acceptance 4.** All 75 `clock::tests` pass; no existing bound edited; the printed tables of `irregular_catch_up_keeps_the_device_line` and `render_catch_up_burst_does_not_step_the_loop` are byte-identical before/after.

**Acceptance 5.** Base = ad25531 (worktree `wt/87c19f-base`), branch, both via `wt/87c19f-logs/runlogs.sh` (clock_sim full set release, clock_sim default debug, pipeline_sim release set), compared from the `running N tests` line with `finished in` lines dropped:
- `pipeline_sim`: identical (338 lines).
- `clock_sim` default: differs only in the TH-11 occupancy label (and column width) of `render_stall_2s_irregular_catch_up`; identical after mapping the label back and squeezing spaces/dashes.
- `clock_sim` full: after the same normalisation the only difference is the two new case tables (20 rows each) and their two summary rows. `full_render_stall_irregular` 200/200 pass (10 × 20). New cases: B128 300 µs + 5/50 ms: point again 0.040..0.045 s, max `|Ŷ − Y|` 0.0073 ms, max `|e_f|` +5 s 0.0119 ms; B480 8000 µs + 70 ms: 0.080..0.110 s, 0.0076 ms, 0.0583 ms; 0 underruns, rebuffers, reacquires, late Concealing. Before the rule both cases fail 20/20 (`|Ŷ − Y|` at +1 s up to 795 and 750 ms; `before-irregular.log`).

**Acceptance 6.** Residual rows printed (not asserted): 480/9000 µs with 20, 30, 45 ms −399.9, −402.0, −403.0 ms; 480/8000 with 30, 45 ms −734.3, −746.4; 128/1500 µs with 20 ms −1058.1 (10 ms passes). SPEC states them; filed as 7e8817.

**Acceptance 7–9.** `shift_moves_the_catch_up_reference`; label done; SPEC agrees with the constants and the "window long but under RENDER_GAP" wording is gone; `offer_catch_up` O(1), `tests/mixer.rs` no-alloc tests pass in the workspace run.

**Acceptance 10.** fmt, clippy `-D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A (see below). CI is for the orchestrator after the PR (not ticked).

Logs: scratch `wt/87c19f-logs/` (`before-unit.log`, `after-unit.log`, `base-*.log`, `branch-*.log`, `before-irregular.log`, `workspace-test.log`).

## [fable] 2026-12-07 09:03 UTC · review
Gate 2 (Fable, fresh reviewer), PR #123: CHANGES REQUIRED.

1. BLOCKING. A device that delivers callbacks in bursts of about 5 or more never gets a render-DLL point again after one render gap (`clock.rs` about :635 and :654, `if draining || pause`). The first callback of each burst follows its predecessor by about n·S, so it is a pause point and becomes the reference; each later callback is S less late, so it is draining and restarts the window; the window never closes. Before this PR the reference stayed the best point and the window closed after W. With either DLL lacking a point the PI loop stays frozen (§5.6.2) until the device reopens. Measured (public-API copy of `burst_run`, 500 ms frames-lost gap at 30 s, run to 60 s, 48 kHz +30 ppm, 1-12 µs jitter; base = pre-PR rule): bursts of 6/8/9 at 480, 7/8/9/12/16/32 at 128, 7/8/9/16 at 256, 8/9/16/32 at 64, 5/6/8 at 512, 6 at 441, 9/10/16 at 240, 5 at 960 recover in 0.03-0.27 s on base and never on the branch; bursts of 4 (and 3 at 1024, 5 at 480/441/240) recover on both. The effective threshold is below the nominal pause_len because S is frozen at the gap at the low point of the spacing average on a burst device (about 0.85·S for bursts of 7); bursts of 4 against 4.5·S keep about 4 % margin. Fix wanted: the pause re-base must terminate on any periodic pattern (one O(1) option: a pause point may re-base only if the best point has improved since the last pause re-base); extend `burst_callbacks_leave_the_catch_up` to n in {5, 6, 8, 9, 16} at 128, 256 and 480 and n = 5 at 960 with a bound on the time to a point; correct the termination text in SPEC §5.6.2, B.1 and the doc comments (clock.rs about 117-120, 623-626; the caught-up minimum is a third, not a quarter); P1-P7, `pause_on_period_costs_at_most_a_window` and the two sim cases must still pass.
2. Non-blocking: the doc of `second_pause_keeps_the_device_line` quotes the PR #118 probe's before-values; this generator measures −407, −1011, −790, −1068, −754 ms.
3. Non-blocking: SPEC "Bursts of up to 4 callbacks stay below pause_len at any period" should name the frozen-S effect and the real margin, or be replaced with the new rule.
4. Non-blocking: overlong module-doc line in `tests/clock_sim/render_stall.rs:20`.

What holds: 4.5·S over 2.5·S is right in direction; the corrected limit paragraph, B.1 and §7 M1 item 5 match the constants and the reviewer's runs; RT safety (O(1), no new state); `Dll::shift`; local fmt, clippy, clock::tests 75, clock_sim default 23, full_render_stall_irregular 200/200, mixer and no_alloc pass. Probe source: session scratchpad `zz_g2probe.rs`.

## [opus-worker] 2026-12-07 09:14 UTC · decision
Decision (Gate 2 finding 1, PR #123): the reviewer's suggested gain gate, with the gain measured in half a period. A pause point re-bases (opens the window as its own reference, or restarts the open window) only if the best point collected has gained `r·CATCH_UP_RESTART_SPACINGS·S` in `X − r·t` on the best point stored at the last pause re-base; the first pause re-base after a gap always may. New state: `Dll::catch_up_pause_best: Option<Point>` (cleared with the other catch-up state at a gap, re-phase, re-initialisation, device open and window close; moved by `Dll::shift`). Still O(1), no allocation, lock or loop.

Why half a period and not "any improvement": with wake jitter the best point of a burst device improves by a few µs at random, which a strict "improved" test would count; half a period is the same margin the draining test uses and is far above jitter, while a draining catch-up gains it within a few blocks.

Termination: a pause re-base needs half a period of gain in the best point, which the backlog bounds; between two of them the draining restarts can only win back the pause and the backlog. On a burst device the first burst re-bases once, its other callbacks restart as draining, and the next burst's first point is not re-based (its burst ends where the one before did), so the window closes `W` after the last callback of that burst.

Measured (`burst_callbacks_leave_the_catch_up` and the reviewer's `zz_g2probe.rs`, 1 µs jitter column): every row the reviewer listed recovers, bursts of 5 to 32 at 64 to 1024 frames get a point 0.032 to 0.300 s after the gap block (reviewer's base: 0.03 to 0.27 s). New asserted bound for bursts above 4: 0.35 s. Bursts of 16 at 480 are left out of the test (each burst interval is 160 ms, a render gap of its own). `CATCH_UP_PAUSE_SPACINGS` stays 4.5 (bursts of up to 4 pay nothing; the gate is what guarantees liveness now). P1 to P7, controls, residual rows, `pause_on_period_costs_at_most_a_window` and every other unit table are byte-identical to the previous branch head.

## [opus-worker] 2026-12-07 09:14 UTC · handoff
Handoff (Opus worker), Gate 2 round 2 (PR #123 CHANGES REQUIRED). Ready for re-review.

**Finding 1 (BLOCKING), fixed** with the reviewer's gain gate (decision note): a pause point re-bases only if the best point has gained half a period (`r·CATCH_UP_RESTART_SPACINGS·S` in `X − r·t`) on the best point at the last pause re-base; the first may always. New field `Dll::catch_up_pause_best` (cleared with the catch-up state, moved by `shift`); O(1), no allocation, lock or loop.
- `burst_callbacks_leave_the_catch_up`: bursts of 4 at 480/128/960 (0 restarts, point again 0.053 to 0.240 s); bursts of 5, 6, 8, 9, 16 at 128, 256, 480 (16 at 480 left out: 160 ms burst interval is itself a render gap) and 5 at 960, asserted ≤ 0.35 s: measured 0.053 to 0.300 s.
- Reviewer probe `zz_g2probe.rs` (copied in, run, removed; 1 µs column): every row recovers, 0.032 to 0.300 s (reviewer's base 0.03 to 0.27 s).
- P1 to P7, controls, residual rows, `pause_on_period_costs_at_most_a_window` (0.190 s) and every other unit table byte-identical to the previous branch head; `clock::tests` 75 pass.
- Sims re-run on the branch (`branch2-*.log`): clock_sim full set, clock_sim default and pipeline_sim are identical to the previous branch run (so the comparison with base ad25531 in the earlier handoff still holds: only the two new cases and the TH-11 label differ; `full_render_stall_irregular` 200/200).

**Docs**: termination text corrected in `clock.rs` (constant docs, `offer_catch_up`), SPEC §5.6.2 *Pause* (two guards: threshold with the frozen-`S` margin, gain test; termination; burst figures) and the B.1 row (gain test and burst figures). The "a quarter of the time" wording is gone (termination no longer rests on pause spacing).

**Non-blocking**: `second_pause_keeps_the_device_line` doc now quotes this generator's before-values (−407, −1011, −790, −1068, −754 ms); SPEC burst sentence replaced; `render_stall.rs` module-doc line rewrapped.

**Checks**: fmt, clippy `-D warnings`, `cargo doc` `-D warnings`, `cargo test --workspace` (41 test binaries ok) pass on A. Not pushed.

## [fable] 2026-12-07 09:18 UTC · review
Gate 2 round 2 (Fable), head 53141b9: CHANGES REQUIRED. The burst liveness defect of round 1 is fixed (termination argued and measured: uniform bursts 6-32 at 64-480 frames, mixed sizes and 0-3 ms start jitter all recover in 0.056-0.31 s; RT safety holds; round-1 nits fixed).

1. BLOCKING. A second pause that arrives before the catch-up has won back the first is refused the re-base (best has not gained half a period) and closes the window on a late point (`clock.rs` about 658-664, `gained`). SPEC §5.6.2 says "a draining catch-up gains" and lists only short pauses as the limit, so it is wrong here. Probe (RenderDll alone, 2 s stall, exact 48 kHz), Ŷ − Y at +1 s, head / pre-PR: 128 at 300 µs with 50 ms pauses after 200 and 210 blocks −1115 / −1115 ms; 256 at 300 µs, 90 ms after 100 and 110 −1089 / −1089; 480 at 5000 µs, 60 ms after 50 and 55 −1198 / −1175; 480 at 9000 µs, 70 ms after 100 and 130 −399 / −399. Controls pass (second pause after 225 or 400 at 128; after 170 at 480/9000 µs; 480 at 1000 µs with 70 ms after 50 and 53 or 60; P1; P3). Not a regression against dev, but the story's own defect class. Fix wanted: (a, preferred) also allow the re-base when the pause point's predecessor is still half a period or more behind `best` (the backlog has not returned to the line); a burst's last callback sits on best, so bursts still re-base once; O(1). Or (b, minimum) state the limit in SPEC §5.6.2, B.1 and the `offer_catch_up` doc with numbers, print the rows in the residual table, and add the case to 7e8817.
2. Non-blocking: bursts at a RENDER_GAP interval (5 at 960 frames, 100 ms, 3 ms start jitter) never recover on the head in 30 s (pre-PR: 0.6 s); outside the §6.1 40 ms period bound; note in 7e8817.
3. Non-blocking: mixed burst sizes take up to 0.31 s (alternating 5 and 8 at 480: 0.31 s vs 0.18 s pre-PR); SPEC's "0.03 to 0.30 s" was uniform bursts; say so or widen.
4. Non-blocking: three format strings in `burst_callbacks_leave_the_catch_up` contain raw line breaks where `\n` was meant.
CI: `deny` red on RUSTSEC-2026-0649 (serde_json), outside this PR; hotfix PR #124 (story d777a5). Probe: session scratchpad `zz_g2probe2.rs`.

## [opus-worker] 2026-12-07 09:21 UTC · decision
Decision (Gate 2 round 2 of PR #123, close second pause): option (a) failed, so (b) is taken.

(a), "also re-base when the pause point's predecessor is still half a period or more behind the best point", was implemented (one more stored point, O(1)). It fixed all four reviewer rows (point again 0.043 to 0.100 s after the true end, `Ŷ − Y` at +1 s 0.000 ms in `zz_g2probe2.rs`) and kept every uniform burst row, P1 to P7 and every other unit table unchanged. It fails on bursts of mixed size in `zz_g2probe2.rs`: alternating 6 and 9 callbacks at 480 frames never has a point again (jitter 0, 300 µs and 3 ms; 0.30 s on the gain gate alone), and [7,16,9] at 128 (3 ms jitter) 0.128 → 0.341 s, [32] at 64 (3 ms) 0.086 → 0.512 s, [5,8] at 480 (3 ms) 0.312 → 0.830 s. Cause: a short burst ends behind the best point set by a longer burst, which is exactly the "predecessor still behind best" shape of a pause not yet won back, so every long burst after a short one re-bases; and since the pause test runs before the close test, the window never closes when those re-bases come less than `W` apart.

(b): `offer_catch_up` is unchanged from 53141b9. The limit is stated in SPEC §5.6.2 (*Limit (close second pause)*, with the numbers and why (a) was not taken), the B.1 row and the `offer_catch_up` doc; the four rows are printed in the residual table of `second_pause_keeps_the_device_line` (−1108, −1107, −1176, −400 ms at +1 s with this generator; the reviewer measured −1115, −1089, −1198, −399), and the five passing controls are asserted there. Added to 7e8817 with the (a) attempt (its code is in the scratch logs as `clock.rs.option-a`) and the 960-frame 3 ms-jitter burst note.

## [opus-worker] 2026-12-07 09:25 UTC · handoff
Handoff (Opus worker), Gate 2 round 3 (PR #123 round 2 CHANGES REQUIRED). Ready for re-review.

**Blocking finding (close second pause): option (a) tried and failed, (b) taken** (decision note). (a) fixed the four rows but alternating 6- and 9-callback bursts at 480 frames then never get a point again (and three other mixed/jittered burst rows of `zz_g2probe2.rs` slow to 0.34 to 0.83 s). `offer_catch_up` is therefore unchanged from 53141b9 (`clock.rs` changes only in the doc comment: the limit).
- `second_pause_keeps_the_device_line`: five passing two-pause controls asserted (128 at 300 µs, 50 ms after 200 and 225 / 400; 480 at 1000 µs, 70 ms after 50 and 53 / 60; 480 at 9000 µs, 70 ms after 100 and 170: point again 0.043 to 0.100 s, `|Ŷ − Y|` ≤ 0.044 ms); the four reviewer rows printed in the residual table: −1108, −1107, −1176, −400 ms at +1 s (reviewer: −1115, −1089, −1198, −399).
- SPEC §5.6.2 new *Limit (close second pause)* bullet (numbers, controls, why (a) was not taken), "three limits"; B.1 row: the limit; `offer_catch_up` doc: the limit.
- 7e8817 extended (close second pause rows, the (a) attempt and its failing burst rows, the 960-frame 3 ms-jitter burst note) and retitled.

**Non-blocking**: SPEC burst figures now say "uniform bursts" and add alternating 5 and 8 at 480 (0.31 s), in §5.6.2 and B.1; the three raw line breaks in `burst_callbacks_leave_the_catch_up` format strings are `\n`.

**Unchanged**: P1 to P7, controls, the earlier residual rows, every burst row, `pause_on_period_costs_at_most_a_window` and every other unit table print exactly as at 53141b9; `clock::tests` 75 pass. Sims not re-run: `clock.rs` code is byte-identical to 53141b9 (only a doc comment changed) and no sim file changed, so the round-2 logs (`branch2-*.log`) stand.

**Checks**: fmt, clippy `-D warnings`, `cargo doc` `-D warnings`, `cargo test --workspace` on A (see report). Not pushed. CI `deny` red is the serde_json advisory outside this PR (hotfix PR #124).

## [fable] 2026-12-07 09:26 UTC · review
Gate 2 round 3 (Fable), head b7cd5aa: APPROVE, no blocking findings, conditional on green CI after the dev merge (deny needs PR #124). Fallback (b) is accepted: option (a) traded a bounded, documented accuracy limit for a permanent loss of the point on mixed-size burst devices, the worse failure; the reviewer has no rule that fixes both without knowing the device's burst structure (7e8817's job). The close-second-pause limit is not a regression (dev fails the same rows). Verified: `offer_catch_up` unchanged from 53141b9 apart from the doc; SPEC "Limit (close second pause)", B.1 and the doc match the reviewer's run (−1107.6, −1107.4, −1175.9, −400.4 ms); "three limits" right; five controls pass (0.043-0.100 s, |Ŷ−Y| ≤ 0.044 ms); burst rows 0.053-0.300 s; fmt, clippy, doc, clock::tests 75, clock_sim default 23. Non-blocking, moved to 7e8817: two of the five controls (480 at 1000 µs, 70 ms after 50 and 53 or 60) also pass on dev, so they do not test the gain gate; an overlong SPEC line in §5.6.2 Pause.

## [agent] 2026-12-07 09:49 UTC
Item 10: CI run 47790340417 on 664cc8c (dev merged in, including the serde_json hotfix) green on all 10 checks; `full_render_stall_irregular ... ok` appears in both clock-sim logs.
