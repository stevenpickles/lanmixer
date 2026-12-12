---
title: "Clock: a short frames-lost render stall before the first lock delays the lock by about 20 s (TH-6)"
status: "backlog"
rank: 470
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-12T20:18:05Z"
updated_at: "2026-12-12T21:13:55Z"
---
## Requirements

*Gate 1 (Fable, 2026-12-12). Not a blocker for 0.2.1 (see the decision note); the `release:0.2.1` tag is removed. No hardware, no human step, any machine.*

**Finding** (d0e2a9, opus-worker, 2026-12-12). A frames-lost render stall shorter than `RENDER_GAP_NS` (100 ms) before the first lock delays the lock past TH-6's 15 s. `clock_sim` `full_prelock_render_stall`, printed rows (48 kHz +100 ppm, capture and render 480, 60 s, stall 1.0 s after the first Primed block, seeds 1 to 20), first lock after the first Primed block, median / worst:

| Stall | With d0e2a9's rule | Without it |
|---|---|---|
| 20 ms | 22.65 / 23.35 s | the same |
| 50 ms | 26.05 / 26.39 s | the same |
| 99 ms | 28.11 / 29.37 s | 50.13 / 50.70 s |

The run without a stall locks at 3.5 to 4.3 s, and stalls of 115 ms and more lock at 5 to 7 s. No run has an underrun or a Concealing entry.

**Mechanism** (Gate 1, measured with a per-block probe of seed 1; `crates/lanmixer-dsp/src/clock.rs`).

1. A frames-lost stall moves the device line (`Y` against time) by the lost frames: 480, 1920 and 4272 output frames (10, 40 and 89 ms) in the 20, 50 and 99 ms rows.
2. `RenderDll::on_block` calls `Dll::render_gap` only when two block timestamps are `RENDER_GAP_NS` or more apart. Below that the DLL stays in `DllPhase::Live`. Every point after the stall is late by the lost frames, so the best point of the next min-delay window is too, and `Dll::offer` passes it to `Dll::step` as an ordinary loop step.
3. The DLL is about 1 s old, so the step uses the least-squares gains. The first step, 0.16 to 0.21 s after the stall, takes about 30 % of the error and drives the render rate to `DLL_RATE_BOUND` (`d̂` reads +1125 ppm for about 2.5 s). `σ_e²` takes the squared error, and the lock statistic goes from 35 ppm to 2171, 9454 and 23246 ppm.
4. The phase error then decays with the 0.05 Hz loop (`DLL_F3DB_HZ`): `Ŷ − Y` is +336 frames after the first step, crosses zero at about 2.5 s, undershoots to about −40 frames at 5 s and is still −10 frames 20 s after the stall. So the fill reads low at first (the backlog appears in the reading only as the DLL takes the step), which is d0e2a9's Limits (3d).
5. What holds the lock is `sigma <= LOCK_SIGMA` (2.5 ppm) in `PiLoop::update`. The error average `ē` is within `LOCK_ERR_MS` from about 8 to 10 s after the stall (20 and 50 ms rows), but the statistic falls below 2.5 ppm only 21.3 s (20 ms), 24.6 s (50 ms) and 26.6 s (99 ms) after the stall, and the lock follows 0.5 s later (21.8, 25.1 and 28.4 s after the stall in seed 1). At the lock `d̂` is still 117 ppm against a true 100 ppm (50 ms row), and the fill sags by 0.12 ms after it.
6. Not a regression: `Dll::step`, the `Live` arm of `Dll::offer`, `PiLoop::update` and the constants involved are the same in v0.2.0, which had no render-gap rule, so every frames-lost stall took this path there.

**Candidate tried at Gate 1** (not committed; it shows the mechanism and sizes the work). In the `Live` arm of `Dll::offer`, for the render DLL only (`!self.merge`), a non-provisional window whose best point is late by more than 2 ms (`b.x − (p + r·(b.t − t_p)) < −0.002·nominal`) sets the phase to that point (`p = b.x`, `t_p = b.t`) and takes no loop step. Five lines. Result:

* Seed 1: `Ŷ − Y` is within 0.3 frames from the first window after the stall, the statistic and `d̂` are undisturbed, the fill reads the whole backlog at once (10.08, 40.09 and 89.09 ms), and the lock comes 7.86, 3.68 and 3.73 s after the stall.
* 20 seeds, first lock after the first Primed block, median / worst: 8.80 / 10.37 s (20 ms), 5.03 / 6.71 s (50 ms), 5.16 / 6.71 s (99 ms). At the clamp 4.96 / 5.10 s, 0.43 / 0.65 s and 0.43 / 0.63 s. The 99 ms re-prime's skip column goes from 68.758 to 88.278 against 87.963 wanted, so Limits (3d) goes away.
* `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --include-ignored`: 37 of 37 pass. Against `dev`, the only table rows that change are the three printed rows above and the two printed-only R2 G2 cases of `full_rebuffer_chain` (the 3c5627 limit, a catch-up that closes on a late point; still `REPRODUCED`, with different figures). `pipeline_sim`, `clock_sim_startup` and the unit tests were not run with it.

It is one-sided, and that is its known weakness: a catch-up below `RENDER_GAP_NS` that is slower than one window (all points of a window late, then less late) would have its phase set late and then come back only at the loop's rate, which is the "reading above the ring that decays with the DLL" of stories `21ec31` and `e4d313`. Today's loop step moves a mature DLL's phase by about 2 % of such an error, so the candidate could make that case worse. R2 covers it.

**To do.**

R1. **Rule** in `clock.rs` (`Dll::offer`, `Live` arm; render DLL only; a new `pub const` for the threshold, *provisional*). A closed, non-provisional window whose best point is off the tracked line by more than the threshold sets the phase to that point and takes no loop step; `r`, `n`, `T`, `σ_e²` and `S` are kept, as at the close of a render-gap catch-up. Start from 2 ms. Decide with R2's table whether the rule is one-sided (late only) or two-sided (an early best point re-phases too, so a slow catch-up walks back to the line window by window), and say why in a decision note. No allocation, lock or blocking (PLAN §6 item 11); the arrival DLL is unchanged.

R2. **Cases** in `clock_sim`, seeds 1 to 20 in the full set, each measured on `dev` and with the rule (before / after table in a decision note):

* (a) the three printed frames-lost rows (20, 50, 99 ms at 1.0 s), and the same three at 0.3 and 2.5 s;
* (b) catch-up stalls below `RENDER_GAP_NS` before the lock with slow catch-ups: 50 and 99 ms, render 480, overdue blocks 8000 and 9400 µs apart, and render 128 at 1500 µs (`StallPattern::CatchUp`, as `render_stall.rs` builds them);
* (c) the same frames-lost and slow catch-up stalls 30 s into a run (after the lock), with `render_stall.rs`'s columns;
* (d) the largest `|e|` of a closed render window in every run of the full `clock_sim` set outside the stall rows (the margin between the threshold and what a healthy run sees).

R3. **Bounds.** Rows (a) become asserted cases of `prelock_stall::frames_lost_cases` with d0e2a9's bounds (a) to (g), except that the 20 ms rows, whose backlog is under the pre-lock backlog bound, assert 0 re-buffers and `δ` at the clamp at most 6.0 s. Rows (b) and (c) are asserted where they meet the bounds of their existing siblings (9a7ea3's (a) to (d) before the lock; 709261's and a00397's after it) and printed where they do not; a printed row that is worse with the rule than on `dev` is not acceptable (change the rule), and a printed row that is bad on `dev` and no worse with the rule gets a follow-up story.

R4. **Nothing else moves.** Every other asserted case of `clock_sim`, `clock_sim_startup` and `pipeline_sim` passes, and their tables are identical to `dev` except for rows named in the decision note (the two printed-only R2 G2 rows of `full_rebuffer_chain` are expected to change; explain how).

R5. **SPEC and docs.** §5.6.2 (the rule under "Render gap", and the sentence "Without a render gap nothing changes"); §5.6.3 "Render stalls before the first lock" (the 20 ms sentence) and Limits (3d); §7 M1 item 5 "Frames lost before the lock" (the printed rows become asserted); Appendix B.1 (a row for the rule with the before / after numbers, and the "Pre-lock backlog bound" row's Limits); the module docs of `clock.rs`, `tests/clock_sim/main.rs` and `prelock_stall.rs`. Say in the handoff how the result bears on `21ec31` and `e4d313` (a late phase that decays with the DLL), without changing those stories' scope.

Out of scope: `RENDER_GAP_NS` itself, the lock criterion, the PI loop, d0e2a9's rule, and any hardware run.

## Acceptance

- [ ] Unit test in `clock.rs` (`RenderDll` alone, 10 ms blocks at 48 kHz, DLL 1 s and 30 s old): after a frames-lost step of 10, 40 and 89 ms the DLL has a point again within 0.25 s with `|Ŷ − Y|` ≤ 0.25 ms against the moved line, the rate within 5 ppm of its value before the step, and `sigma_r()` no more than twice its value before the step
- [ ] Unit test in `clock.rs`: jittered points without a stall (one-sided delays at the jitter budget, 0.1 ms p99, 60 s) never take the new path, and the arrival DLL never takes it
- [ ] `prelock_stall::frames_lost_cases`: 20, 50 and 99 ms at 0.3, 1.0 and 2.5 s are asserted (9 cases × 20 seeds, all judged) with the bounds of R3; the first lock is at most 15 s after the first Primed block in every run
- [ ] The slow catch-up cases of R2 (b) and the post-lock cases of R2 (c) are in `clock_sim` (asserted or printed per R3), and no printed row is worse with the rule than on `dev`
- [ ] A decision note holds the before / after table of R2 (a) to (d), the choice of one-sided or two-sided, and the threshold with its margin from (d)
- [ ] `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture` passes; every table outside the rows named in the decision note is identical to `dev`
- [ ] `cargo test --locked -p lanmixer-dsp` (default sets), the 400-seed `clock_sim_startup` set and `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored` pass with unchanged tables
- [ ] SPEC §5.6.2, §5.6.3 (the pre-lock render stall paragraph and Limits (3d)), §7 M1 item 5 and Appendix B.1 are updated with the measured numbers, and the constant is marked *provisional*
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and the no-alloc tests pass; the new path does not allocate, lock or block
- [ ] The handoff says how the result bears on `21ec31` and `e4d313`, and any follow-up from R3 is filed
- [ ] No hardware step: nothing in this story runs on a device or needs machine C or a human

## [opus-worker] 2026-12-12 20:49 UTC
From d0e2a9 Gate 2 (PR #158), so Gate 1 has it: with d0e2a9's rule, the 50 and 99 ms rows re-prime on a low reading.
- The stalls are under `RENDER_GAP_NS` (100 ms), so the render DLL is not corrected and the fill reads low.
- At 99 ms the skip is 76.5 to 76.8 ms of a backlog of about 89 ms. The true fill error 5 s after the stall is 10.6 to 11.2 ms, and `δ` stays at the clamp for 10.8 to 11.2 s to work off the rest.
- This is safe: a surplus remains, with 0 underruns and 0 Concealing entries in 20 seeds. It is still better than without the rule (46.3 to 46.5 s at the clamp).
- SPEC §5.6.3 Limits (3d).

Lock times (median / worst after the first Primed block):

| Stall | With the rule | Without the rule |
|---|---|---|
| 20 ms | 22.65 / 23.35 s | the same |
| 50 ms | 26.05 / 26.39 s | the same |
| 99 ms | 28.11 / 29.37 s | 50.13 / 50.70 s |

The reading error may be part of what delays the lock here.

## [fable] 2026-12-12 21:13 UTC · decision
**Gate 1 (Fable, 2026-12-12): does not hold release 0.2.1. `release:0.2.1` removed; requirements and acceptance written for a later release.**

Why it does not hold the release:

1. **Not a regression.** `Dll::step`, the `Live` arm of `Dll::offer`, `PiLoop::update` and the constants involved (`DLL_F3DB_HZ`, `SIGMA_E_TAU_S`, `LOCK_SIGMA`, `LOCK_ERR_MS`, `LOCK_HOLD_S`, `DLL_RATE_BOUND`) are the same in v0.2.0 (`git show v0.2.0:crates/lanmixer-dsp/src/clock.rs`). v0.2.0 had no render-gap rule, so there every frames-lost stall, of any length, stepped the render DLL this way. 0.2.1 is better at 100 ms and above (render gap, d0e2a9) and at 99 ms (28 s against 50 s), and the same at 20 and 50 ms.
2. **Outside TH-6's stated scope.** SPEC §5.11 judges TH-6 at the jitter budget (render-timestamp jitter ≤ 0.1 ms p99) over the §7 M1 matrix. A frames-lost stall of 20 to 99 ms is a fault injection outside that budget; the three rows are printed only, and no asserted case fails.
3. **The cost is a late lock, nothing else.** 0 underruns and 0 Concealing entries in 60 runs. The audible break is the stall itself. After it the stream plays in acquisition for about 20 s more: `δ` at the 2000 ppm clamp for 5 to 11 s (0.2 %, about 3.5 cents), then acquisition trim noise until the lock.
4. **Rare on the real path.** The WASAPI render loop writes `buffer − padding` each wake (`win_playback.rs`), so a stall shorter than the device buffer loses no frames: the next block is longer and the device line does not move. On A's Realtek endpoint the buffer is 1056 frames (22 ms) at a 480-frame period (d0e2a9 `hw\rule1-server.log`). The case therefore needs the MMCSS render thread to stall for more than about 22 ms and less than about 120 ms, inside the 3.5 to 4.3 s before the first lock (or before the lock after a device reopen). The `clock_sim` frames-lost pattern loses the whole stall, so its 20 ms row has no counterpart on that device. No hardware record shows the case: d0e2a9's machine A runs suspended the thread for 300 ms only.
5. **Already documented.** SPEC §5.6.3 Limits (3d) and Appendix B.1 "Pre-lock backlog bound" give the three rows and name this story.
6. **Precedent.** The human shipped 0.2.1 with SPEC §5.6.3 Limits (2) documented (10ae96, 2026-12-12: 4 to 9 underruns a second for 9 to 23 s), and `21ec31` (a pre-lock reading error with underruns) is off 0.2.1 by the orchestrator's decision. This case costs less than either.
7. **The fix is a new provisional rule in the render DLL's `Live` path**, which every render block of every stream runs through. It needs its own sweep (slow catch-ups below `RENDER_GAP_NS`, post-lock stalls, the margin against healthy jitter) and does not belong in a release that is otherwise closed.

Mechanism (measured, seed 1 of the 20, 50 and 99 ms rows; details in Requirements): below `RENDER_GAP_NS` the render DLL takes the moved device line as an ordinary loop step. The young DLL's least-squares step drives the rate to its bound and `σ_e²` to thousands of ppm in the lock statistic; the phase error then decays with the 0.05 Hz loop. The lock waits on `sigma <= LOCK_SIGMA`, which holds only 21.3, 24.6 and 26.6 s after the stall; `ē` is in bounds from about 8 to 10 s. The worker's guess was right in kind. The fill reads low while the DLL takes the step, which is also the cause of Limits (3d).

Decisions:

* **Fix direction:** a phase step in the render DLL's `Live` phase when a whole window's best point is off the line by more than a threshold (start at 2 ms), keeping `r`, `n`, `T`, `σ_e²` and `S`. Not a lower `RENDER_GAP_NS` (a render gap freezes the PI loop and withholds the fill for a window on every 20 ms hiccup) and not a looser lock criterion (the DLL really is off: `d̂` is 17 ppm wrong at the late lock).
* **Tried here, not committed:** the one-sided form, five lines. Locks at 8.80 / 10.37 s (20 ms), 5.03 / 6.71 s (50 ms) and 5.16 / 6.71 s (99 ms), median / worst over 20 seeds; removes Limits (3d); all 37 `clock_sim` tests pass, with only the three rows and two printed-only R2 G2 rows changed. `pipeline_sim`, `clock_sim_startup` and unit tests not run.
* **One-sided or two-sided is left to the worker with R2's table**, because the one-sided form may set the phase late in a slow catch-up below `RENDER_GAP_NS`, the symptom of `21ec31` and `e4d313`.
* **Scope:** post-lock short frames-lost stalls and slow short catch-ups are measured in this story (same rule, same harness) and asserted only where healthy.
* **Status:** left in backlog, tagged `model:opus`, no release tag. It is ready to claim as written whenever the orchestrator ranks it; it touches the same code as `21ec31` and `e4d313`, so it should not run alongside them.

No question for the human. For the orchestrator: if the 0.2.1 release notes list known limits, this one fits in one line next to Limits (2) ("a 20 to 99 ms frames-lost render stall before the first lock delays the lock to 22 to 29 s; no underrun").

## [orchestrator] 2026-12-12 21:13 UTC · decision
Orchestrator: Gate 1's decision accepted. 259949 leaves 0.2.1. The 0.2.1 release notes' known limits get the line: "a 20 to 99 ms frames-lost render stall before the first lock delays the lock to 22 to 29 s; no underrun". Do not run this story alongside 21ec31 or e4d313 (same code).
