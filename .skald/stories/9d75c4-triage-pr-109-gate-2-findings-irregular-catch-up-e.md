---
title: "Clock: the render-gap catch-up end test ends a slow or irregular catch-up early (PR #109 triage)"
status: "done"
rank: 150
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T03:20:23Z"
updated_at: "2026-12-07T07:44:52Z"
---
## Requirements

Finding 1 of the PR #109 Gate 2, 2026-12-07 (a00397, render-gap rule in the render DLL). Rewritten at Gate 1 against `dev` ddaf13b. Findings 2 and 3 (the 192 kHz long-callback test and the retry gate's early miss) moved to story 3bb75e; the notes below about item 3 are kept for its history.

**The defect.** `crates/lanmixer-dsp/src/clock.rs`, `Dll::offer_catch_up`, the `None` arm: the catch-up counts as over at the first point that follows its predecessor by `S/2` or more, and that point opens the window of `min(16·S, 0.1 s)`. A pause of `S/2` or more while the backlog is still draining, or a catch-up whose blocks are `S/2` or more apart, therefore opens the window early. If more than 0.1 s of catch-up is left, the window closes on late points only and the phase is set from one of them: `Ŷ` is then hundreds of ms behind the device line and decays at the DLL bandwidth, which is the failure a00397 removed for regular catch-ups.

Gate 2 probe (`RenderDll` alone, 10 ms blocks; `Ŷ − Y` 1 s after the catch-up, a00397 branch against `dev` before it):

| Stall | Catch-up spacing | With the rule | Before the rule |
| :--- | :--- | :--- | :--- |
| 2 s | 1000 µs + one 6 ms pause | −740 ms | −533 ms |
| 2 s | 2000 µs + pause | −1114 ms | −629 ms |
| 3 s | 1000 µs + pause | −1454 ms | −1241 ms |
| 2 s | uniform 5000 µs | −1253 ms | −730 ms |

Uniform 4900 µs and 300 µs + pause are fine. It is reachable only on a catch-up backend (the wall-clock WAV sink, SPEC §3.6) whose overdue blocks are slow or get preempted, which is what a loaded CI runner does to the skeleton tests after a host stall.

**What to change.**

1. **The end test** (`clock.rs`, `Dll::offer_catch_up`, the fields beside `catch_up_win`, `render_gap`, `rephase`, and the doc comments).
   - Recommended rule, which the worker confirms or replaces on sim evidence (decision note either way):
     - The `None` arm stays as it is: the window opens at the first point `S/2` or more after its predecessor.
     - When the window opens, keep a reference: the best point collected so far, the opening point included.
     - While the window is open, a point that beats the reference by `r·S/2` frames or more (`X − X_ref − r·(t − t_ref) ≥ r·S/2`: it is at least half a period less late) shows that the backlog is still draining. It restarts the window at that point and becomes the reference.
     - The window closes as today, `min(16·S, 0.1 s)` after its (last) start, and sets the phase from the best point collected since the gap.
   - Why this shape:
     - A draining backlog makes every point less late than the one before; a device back on its period does not. The test is on lateness, so it also sees a uniform catch-up at or above `S/2` spacing, which no spacing test can.
     - The comparison is against a reference frozen at the window's start, so a slow catch-up adds up (a 9 ms spacing at a 10 ms period gains 1 ms per block and restarts the window every fifth block).
     - A device that delivers callbacks in pairs, a frames-lost gap (one block, then the period) and ordinary wake jitter give no gain of half a period, so they end as today. A rate error at the bound (`DLL_RATE_BOUND`, 1000 ppm) gains 0.1 ms per window.
     - It ends: each restart needs half a period less lateness, and lateness is bounded by the stall.
   - Properties any rule must keep (these are the acceptance, not the recommendation):
     - regular catch-ups, frames-lost gaps and gap-free runs behave exactly as on ddaf13b (acceptance 1);
     - a device delivering callbacks in pairs leaves the catch-up within one window of the gap;
     - a new gap during the catch-up or the window starts over, and `rephase`, `reinit` and the device (re)open clear the new state;
     - O(1) per block, no allocation, no lock, no blocking (PLAN §6 item 11, CONTRIBUTING "Real-time rules");
     - no change to a TH-*, a gain, the setpoint, the target rule or the re-buffer rule, and no change to `RENDER_GAP_NS`, `WINDOW_SPACINGS` or `WINDOW_MAX_S`. A new threshold is a named `pub const` in `clock.rs`.
   - The rule has a limit (a catch-up so close to real time that it gains less than the threshold in one window; about 9.5 ms spacing at a 10 ms period with the recommended numbers, where a 2 s backlog takes over 40 s to drain). SPEC states it.
2. **`clock_sim`: irregular catch-ups** (`crates/lanmixer-dsp/tests/clock_sim/sim.rs`, `render_stall.rs`, `main.rs`, `report.rs` as needed).
   - `sim.rs`: a catch-up pattern with one pause, as a new `StallPattern` variant (for example `CatchUpPause { spacing_ns, pause_ns, after_blocks }`: after `after_blocks` overdue blocks the next one comes `pause_ns` after its predecessor). `StallPattern::CatchUp` and its handling stay untouched, and the new variant draws from the RNG exactly as `CatchUp` does.
   - The sim records the true end of each catch-up: the first block that fires at its own wake time instead of being held back by the backlog (where `wake` clears `stall_begun`). For the irregular cases the checks measure "the catch-up ends" from that block, not from the first `S/2` interval (`render_stall::marks`). For the existing cases the mark printed in the tables does not change.
   - Cases, all 48 kHz +100 ppm, capture and render blocks 480, the pause after half of the blocks that were overdue at the end of the stall:

     | Stall | Spacing | Pause | Why |
     | :--- | :--- | :--- | :--- |
     | 2 s | 1000 µs | 6 ms | probe row 1 |
     | 2 s | 2000 µs | 6 ms | probe row 2 |
     | 3 s | 1000 µs | 6 ms | probe row 3 |
     | 2 s | 5000 µs | none | probe row 4: uniform, at `S/2` |
     | 2 s | 4900 µs | none | control just below `S/2` |
     | 2 s | 300 µs | 6 ms | control: less than a window of catch-up left |
     | 2 s | 1000 µs | 30 ms | a pause longer than the period, shorter than the gap |
     | 2 s | 8000 µs | none | a slow uniform catch-up |

   - Checks: bound (a) from the true end in every case (a point again at most 0.25 s after it, `|Ŷ − Y|` ≤ 0.25 ms from then on). Bounds (b) to (e), TH-9 and TH-11 as for the existing catch-up cases, with "the catch-up ends" read as the true end. If one of (b) to (e), TH-9 or TH-11 fails in a case for a reason that is not the end test (the 8000 µs case holds the render side behind for about 8 s), do not loosen it: assert (a) only for that case, print the rest as the frames-lost cases do, file a story with the table and say so in a decision note.
   - Tests in `main.rs`, every new test name containing `irregular`: `render_stall_2s_irregular_catch_up` (default set: seed 1 of the first case) and `full_render_stall_irregular` (`#[ignore]`, seeds 1 to 20 of all eight cases, with the event tables and a summary). `full_render_stall` and its cases are not touched, so its output stays the same; the `clock-sim` CI job picks the new test up through `--ignored` with no workflow change. The module docs of `main.rs` and `render_stall.rs` list the new runs.
3. **Unit tests** in `crates/lanmixer-dsp/src/clock/tests.rs` (`RenderDll` alone, 10 ms blocks at 48 kHz, an exact device line):
   - `irregular_catch_up_keeps_the_device_line`: the four probe rows and the two controls; `|Ŷ − Y|` ≤ 0.25 ms (12 frames) from the block with a point again, which comes at most 0.25 s after the true end, and still 1 s later.
   - `paired_callbacks_leave_the_catch_up`: after a frames-lost gap on a device that delivers its callbacks in pairs (intervals alternating near 0 and two periods), a point again within 0.25 s of the gap block.
   - `gap_during_a_restarted_window_starts_over` and the clearing of the new state by `rephase`, `reinit` and `on_device_open`.
4. **Real path under no-alloc**: `crates/lanmixer-dsp/tests/mixer.rs`, `render_gap_with_a_pause_under_no_alloc`, modelled on `render_gap_under_no_alloc`: a 2 s stall, overdue blocks 1000 µs apart with one 6 ms pause half-way, every block through `Mixer::process` under `assert_no_alloc`; no point before the true end, a point again within 0.25 s after it, 0 render faults.
5. **SPEC** (`docs/SPEC.md`), in the same PR:
   - §5.6.2, "Render gap": the *Catch-up* bullet and the bullet after it state the new end rule; the "cost is at most one window after the catch-up" sentence and the claim that `Ŷ` stays on the device line are made true for irregular catch-ups, with the limit of the rule stated.
   - §7 M1 item 5, "Render-stall run": the irregular cases, what they assert and where they run.
   - Appendix B.1, the "Render gap" row: the rule text, and the measured numbers of the irregular cases (cases × seeds, the range of "point again after the true end", the largest `|Ŷ − Y|`), with the figures before the fix for the probe rows. The row stays **PROVISIONAL**.
   - §3.6 (the WAV sink's catch-up sentence) only if it is no longer accurate.

The full clock-sim and pipeline-sim sets are CPU-heavy. They are deterministic, so other load does not change their result, but no timing run on A may overlap with them: tell the orchestrator before starting one. No human step; machine C is not needed.

## Acceptance

- [x] Unchanged behaviour, shown by logs: each of these gives the same output on ddaf13b and on the branch, compared with `diff` after dropping the lines that contain `finished in` (the logs are kept in the scratch directory and the three diffs are empty):
  `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture --test-threads=1 --skip irregular`;
  `cargo test --locked -p lanmixer-dsp --test clock_sim -- --nocapture --test-threads=1 --skip irregular`;
  `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture --test-threads=1 --exact release_set_control release_set_random_loss release_set_burst_loss release_set_injection release_set_tones release_set_render_stall`.
  `full_render_stall` still passes all 420 runs (21 cases × 20 seeds).
- [x] The cases reproduce the finding: with the end test of ddaf13b and the new sim cases and unit tests in place, `irregular_catch_up_keeps_the_device_line` fails on the four probe rows and `full_render_stall_irregular` fails bound (a) in those four cases; the handoff note gives `Ŷ − Y` 1 s after the true end for each (recorded, not committed).
- [x] `irregular_catch_up_keeps_the_device_line`, `paired_callbacks_leave_the_catch_up` and `gap_during_a_restarted_window_starts_over` pass (`cargo test -p lanmixer-dsp --lib clock`).
- [x] `render_stall_2s_irregular_catch_up` passes in the default set, and `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture --exact full_render_stall_irregular` passes: 8 cases × 20 seeds, bound (a) from the true end in all 160 runs (a point again within 0.25 s, `|Ŷ − Y|` ≤ 0.25 ms from then on), and (b) to (e), TH-9 and TH-11 in every case, except a case moved to "(a) only" by a decision note that names the filed story.
- [x] `render_gap_with_a_pause_under_no_alloc` passes (`cargo test -p lanmixer-dsp --test mixer`).
- [x] The rule's threshold is a named `pub const` in `clock.rs`; the new state is cleared by a new gap, `rephase`, `reinit` and the device (re)open; `offer_catch_up` has no allocation, lock or loop over history.
- [x] SPEC §5.6.2 (render gap), §7 M1 item 5 (render-stall run) and the Appendix B.1 "Render gap" row describe the new rule, its limit and the measured numbers of the irregular cases; a decision note records the rule chosen and why, if it differs from the recommended one.
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` pass. The diff touches only `crates/lanmixer-dsp/src/clock.rs`, `crates/lanmixer-dsp/src/clock/tests.rs`, `crates/lanmixer-dsp/tests/clock_sim/`, `crates/lanmixer-dsp/tests/mixer.rs` (3bb75e adds another test to this file), `docs/SPEC.md` and `.skald/`, plus `crates/lanmixer-dsp/tests/pipeline_sim/` only as far as it must change to compile against the shared `clock_sim` modules.
- [ ] CI is green on the PR, with `clock-sim` and `pipeline-sim` green on both systems and `full_render_stall_irregular` in the `clock-sim` logs (for the orchestrator, after the PR is open).

## [claude] 2026-12-07 04:13 UTC · context
Item 3 done early as a hotfix (orchestrator, 2026-12-07): dev CI 47742685721 (f4e93d3, after a00397 merged) failed `two_clients_retry_after_a_render_stall` on ubuntu: "gate 101.0 s after the injected stall", "the stalled attempt missed the gate and was retried" panicked, because after the last stall no longer fit, the first attempt ran stall-free and opened its own gate. In `gate()`, when a repeated stall (`every` set) no longer fits before the deadline, the attempt now ends at once as a miss (`return Some(false)`). Verified by CI on the hotfix PR; the 3/3 runs on A are still owed (A was under the e00bda load runs). Items 1, 2 and 4 of this story remain.

## [claude] 2026-12-07 04:22 UTC · context
Correction to the previous note (from the PR #113 Gate 2): "Verified by CI on the hotfix PR" overstated it. CI on d654ca0 is green, but in both skeleton jobs the last stall still fit (injected 109–110 s after both slots streamed) and the attempt ended as a plain deadline miss, so the new early-miss branch was not exercised. Its correctness rests on review. Item 3 stays unticked until a run shows "repeated stalls no longer fit … ends as a miss" followed by RETRY and a pass, or a deterministic unit test of the rule exists (Gate 2 finding 2: a pure helper beside `stalls_end_before_the_gate_deadline`). The doc comments of `gate()`, `Stalls::every` and the retry test now mention the early miss.

## [opus-worker] 2026-12-07 06:42 UTC
From 326842 (acceptance 11, release, idle A, commit 911a76e): `two_clients_retry_after_a_render_stall` passed 3 of 3, each with one RETRY naming the 2000.5 ms WAV driver file write. "repeated stalls no longer fit" was printed in none of the 3 runs: the last stall was injected 110 to 111 s after both slots streamed and the 120 s gate deadline came before the next was due, so each miss came from the deadline (gate missed after 120.00 s). The early-miss path of `gate()` was therefore not shown on A by these runs; item 3's unit test (or a run that reaches it) is still owed.

## [fable] 2026-12-07 07:10 UTC · decision
Gate 1 (Fable, 2026-12-07, against dev ddaf13b): APPROVE to start, as rewritten and split. Opus, one PR, `crates/lanmixer-dsp` and SPEC only, all checks are simulations and unit tests (no hardware, no human step, no timing run, A alone). No question for the human.

Decisions:

1. **Split.** This story keeps finding 1 (the catch-up end test: clock math, sim, SPEC). Findings 2 and 3 are test-only work in other files, one of them with timing runs on A, and went to 3bb75e (Sonnet, ready, blocked by eb7b19 because both add a test to `skeleton.rs` and change the same workflow count). The title now names what is left. The three earlier notes about item 3 stay here as history; 3bb75e's body repeats what a worker needs from them.
2. **Fix it; do not just document it.** The old acceptance allowed "or SPEC states the limitation". The case is not exotic for this project: the skeleton tests run the WAV sink on shared CI runners, and a preemption of 5 ms or a per-block cost of 1 ms during a 2 s catch-up is what a loaded runner does. Leaving it would keep a path on which one host stall costs minutes of wrong fill. SPEC still states the limit that remains (a catch-up within about 5 % of real time).
3. **A recommended rule, with the properties as the contract.** Gate 2 suggested counting the stall's worth of frames or several normal-spacing points. Neither holds up:
   - a frame count fits the catch-up backend only; after a frames-lost gap (a WASAPI loop) the device line has moved and the count is never reached;
   - a spacing test cannot see a uniform catch-up at or above `S/2` (the 5000 µs row), and "restart on any short interval" never ends on a device that delivers callbacks in pairs.
   The recommended rule tests lateness: while the window is open, a point that is half a period less late than the window's reference restarts it. It needs one more stored point and no history. The worker may choose another rule if the sims show a better one; the acceptance is written on behaviour, and a decision note records the choice.
4. **Unchanged behaviour is checked on output, not on argument.** With the recommended rule a regular catch-up should never restart the window (after it opens, points differ by wake jitter only), so every existing table should come out the same. Acceptance 1 compares the full logs of ddaf13b and the branch. If a table differs, that is a finding for a decision note, not something to accept quietly.
5. **The new cases get their own tests** (`*irregular*`), so `full_render_stall` keeps its 420 runs and its output, and the comparison in acceptance 1 can skip them by name.
6. **"The catch-up ends" needs a true mark for these cases.** `render_stall::marks` uses the same `S/2` interval as the defect, so for an irregular catch-up it marks the pause. The sim knows the true end (the first block not held back) and records it.
7. **Acceptance 2 (the cases fail before the fix)** is there so that the new cases are shown to reproduce the Gate 2 probe, not just to pass.
8. **A slow case may end as "(a) only".** At 8000 µs the render side is behind for about 8 s; whether (b) to (e) hold then is about the ring and the PLC, not about the end test. The body says how to handle that without loosening a bound.
9. **Stale text.** Old acceptance 4 ("3/3 on A") is partly met: 326842 ran the retry test 3 of 3 on A at 911a76e with the hotfix in. What is still owed is a test of the early-miss branch, now 3bb75e requirement 2.

## [opus-worker] 2026-12-07 07:33 UTC · decision
Rule chosen: the recommended one, unchanged. `Dll::offer_catch_up` keeps the `None` arm (the window opens at the first point `S/2` or more after its predecessor); when it opens, the best point collected so far (the opening point included) becomes `catch_up_ref`; while the window is open a point with `X − X_ref − r·(t − t_ref) ≥ r·CATCH_UP_RESTART_SPACINGS·S` (new `pub const` = 0.5) restarts the window at that point and becomes the reference (the restart test runs before the close test, so a point that is still draining never closes the window); the close is as before and clears the reference. `render_gap`, `rephase` and `reinit` (so `on_device_open`) clear it. One stored point, no loop, no allocation. No change to `RENDER_GAP_NS`, `WINDOW_SPACINGS`, `WINDOW_MAX_S`, a gain, the setpoint or the target and re-buffer rules.

Why no other rule: the sims show no case the recommended rule misses inside its stated limit. All 160 irregular runs pass, the paired-callback and frames-lost unit tests end within one window, and the existing tables are byte-identical (acceptance 1), so there was nothing for an alternative to improve.

Two test-side choices, recorded so Gate 2 can judge them:

1. TH-11 ring occupancy in the irregular cases is taken from `th11_from` (1 s after the true end) exactly, not from the start of the whole second that holds it. The sim now records the arrival time of the last write that left the ring at capacity (`Trace::last_full_ns`); an irregular case fails if that is at or after `th11_from`, and otherwise reports the per-second peak of the seconds wholly after it. Reason: in the slow uniform cases (4900, 5000 and 8000 µs) the ring stays full until the catch-up ends (overruns last until 0.10 s after the true end, e.g. 4900 µs seed 1: true end 33.917 s, last overrun 34.020 s), and the per-second bins put that inside the bin of `th11_from` = 34.917 s. With the bin rule all 20 seeds of 4900 µs failed TH-11 occupancy (57600 = capacity) on ddaf13b's end test too, where that case's `Ŷ` is right (0.007 ms), so the failure is the measurement's granularity, not the end test. The bound and its instant are unchanged; the regular cases keep the bin rule, so their output does not change.
2. The uniform 5000 µs row of the unit test uses `S/2` at the gap, rounded up to whole ns (5000 µs ± a few µs; the test asserts within 10 µs), at exactly 48 kHz. With the jittered blocks `S` ends up just above 10 ms, so a literal 5000 µs is below `S/2` and the old end test does not open the window early; in `clock_sim` the same knife edge shows as 7 of 20 seeds passing on ddaf13b. The row is meant as "uniform at `S/2`", the case no spacing test can see.

No case moved to "(a) only": the 8000 µs case passes (b) to (e), TH-9 and TH-11 in 20 of 20 seeds (largest `|e_f|` from 5 s 0.163 ms, `|δ − d|` from 15 s ≤ 10.13 ppm, one underrun inside the catch-up in one seed), so no story was filed for it.

## [opus-worker] 2026-12-07 07:34 UTC · handoff
Handoff (Opus worker). Ready for Gate 2.

**Files changed**
- `crates/lanmixer-dsp/src/clock.rs`: `CATCH_UP_RESTART_SPACINGS` (`pub const`, 0.5); `Dll::catch_up_ref`; `offer_catch_up` restart test (O(1), no allocation, no lock, no loop); `render_gap`, `rephase`, `reinit` (and so `RenderDll::on_device_open`) clear the reference; doc comments.
- `crates/lanmixer-dsp/src/clock/tests.rs`: `Comeback::CatchUpPause`, `GapBlock::held`, `gap_blocks_at(fs, ..)`; tests `irregular_catch_up_keeps_the_device_line`, `paired_callbacks_leave_the_catch_up`, `gap_during_a_restarted_window_starts_over`.
- `crates/lanmixer-dsp/tests/clock_sim/`: `sim.rs` (`StallPattern::CatchUpPause`, which draws from the RNG as `CatchUp` does; `Timing`/`Trace::catch_up_ends` (the true end, block index); `Trace::last_full_ns`), `render_stall.rs` (`Case::irregular`, `irregular_cases`, `irregular_reference`, marks from the true end, TH-11 occupancy from the exact instant for irregular cases), `report.rs` (`render_stall_irregular_summary`), `main.rs` (`render_stall_2s_irregular_catch_up`, `full_render_stall_irregular`, module docs), `prelock_stall.rs` (one match arm).
- `crates/lanmixer-dsp/tests/pipeline_sim/harness.rs`: the two new `Trace` fields only (to compile).
- `crates/lanmixer-dsp/tests/mixer.rs`: `render_gap_with_a_pause_under_no_alloc`.
- `docs/SPEC.md`: §5.6.2 render gap (restart bullet, close, cost, limit), §7 M1 item 5 (irregular cases), Appendix B.1 "Render gap" row (rule, limit, numbers; still PROVISIONAL). §3.6 unchanged (still accurate).

**Acceptance 1 (unchanged behaviour).** Logs of ddaf13b (`../9d75c4-base` worktree) and the branch, in the scratch directory `wt/9d75c4-logs/` (`base-*.log`, `branch-*.log`), compared with `diff` after dropping lines containing `finished in`: all three diffs are empty once the cargo build preamble (`Compiling`/`Finished`/`Running` lines, which name the worktree path and dependency builds) is also dropped, i.e. compared from the `running N tests` line on (`b2.*.txt` / `r2.*.txt`; 2015, 493 and 338 lines). `full_render_stall` passes 420 of 420 (21 cases × 20/20).

**Acceptance 2 (the cases reproduce the finding)**, with the restart switched off (`CATCH_UP_RESTART_SPACINGS = f64::INFINITY`, which is exactly the ddaf13b end test; logs `before-unit.log`, `before-irregular.log`):
- Unit test `irregular_catch_up_keeps_the_device_line` fails on the four probe rows; `Ŷ − Y` 1 s after the true end: 2 s/1000 µs + 6 ms pause −175.9 ms; 2 s/2000 µs + 6 ms −637.5 ms; 3 s/1000 µs + 6 ms −597.1 ms; 2 s uniform at `S/2` −1262.6 ms (point again −0.025, −0.206, −0.085, −1.905 s from the true end). Controls pass (4900 µs −0.009 ms, 300 µs + 6 ms −0.009 ms).
- `full_render_stall_irregular` fails bound (a) in the four probe cases (and in the 30 ms pause and 8000 µs cases); `Ŷ − Y` 1 s after the true end over 20 seeds: 2 s/1000 µs + 6 ms −165.2 to −176.1 ms (0/20 pass); 2 s/2000 µs + 6 ms −629.1 to −641.3 ms (0/20); 3 s/1000 µs + 6 ms −590.5 to −606.4 ms (0/20); 2 s uniform 5000 µs down to −1268.3 ms (13 of 20 seeds fail; in the other 7 `S` was just above 10 ms so the first interval is below `S/2`); 30 ms pause −182 to −195 ms (0/20); 8000 µs −756 to −768 ms (0/20). Controls 4900 µs and 300 µs + 6 ms 20/20.
- `render_gap_with_a_pause_under_no_alloc` also fails without the restart (a point during the catch-up).

**Acceptance 3.** `cargo test -p lanmixer-dsp --lib clock`: 72 passed. After the fix the six rows give a point again 0.100 to 0.110 s after the true end, `|Ŷ − Y|` ≤ 0.055 ms, `Ŷ − Y` at +1 s −0.007 to −0.048 ms.

**Acceptance 4.** `render_stall_2s_irregular_catch_up` passes (default set). `full_render_stall_irregular` (release): 160 of 160 pass, all of (a) to (e), TH-9 and TH-11 in every case; point again 0.08 to 0.11 s after the true end; `|Ŷ − Y|` ≤ 0.0159 ms; largest `|e_f|` from 5 s 0.163 ms (8000 µs), `|δ − d|` from 15 s ≤ 10.13 ppm, `δ` never at a clamp; 0 re-buffers, re-acquires, late Concealing; one underrun in one 8000 µs seed (inside the catch-up). No case moved to "(a) only", so no story filed. See the decision note for the TH-11 occupancy instant.

**Acceptance 5.** `cargo test -p lanmixer-dsp --test mixer`: passes (both render-gap tests).

**Acceptance 6.** Met (see decision note).

**Acceptance 7.** SPEC done; decision note records the rule (the recommended one) and two test-side choices.

**Acceptance 8.** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (all ok) and `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` pass. The diff touches only the listed files (`pipeline_sim/harness.rs`: two `Trace` fields, to compile).

**Acceptance 9** is for the orchestrator after the PR is open (not ticked).

Run time note: the irregular full set takes under 1 s in release; the default debug clock_sim set takes about 4 minutes on A with another worker's sims running.

## [fable] 2026-12-07 07:44 UTC · review
Gate 2 (Fable, fresh reviewer), PR #118 head 37c6dcc: APPROVE, no blocking findings. CI run 47773043312 all green, with `full_render_stall_irregular` and its 8-case summary in both clock-sim logs (acceptance 9). The reviewer checked the rule against Gate 1, state clearing on rephase, render_gap, reinit/device open and window close, and RT safety (O(1), one Option<Point>). Locally: clock unit tests 72 pass, mixer render_gap 2 pass, `full_render_stall_irregular` 160/160, and the branch's ignored clock_sim set diffs empty against the worker's ddaf13b log. Both test-side choices are fair: the exact-instant TH-11 check is exact ("never full"), and the 5000 µs unit row at ceil(S/2) is the harder case.

Findings, all non-blocking:
1. A pause of one window or more but under RENDER_GAP while the window is open closes it on a late point (probe: Ŷ 362 to 527 ms behind). Not a regression, but SPEC over-claimed. The orchestrator stated it as a second limit in SPEC §5.6.2 and B.1; fix filed as 87c19f.
2. SPEC cost wording assumed wake jitter under S/2. Fixed by the orchestrator in §5.6.2 (plus one window per half period of jitter; paired-callback lone block).
3. `paired_callbacks_leave_the_catch_up` could pass with a weaker rule; 4. irregular TH-11 printed number covers whole seconds only; 5. nits (CatchUp arm records ends; Dll::shift does not move catch_up_ref; long B.1 row). 3-5 are in 87c19f.
