---
title: "Clock: render DLL loses the device timeline after a render stall (fill far from the setpoint for minutes)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: ["8e80f2"]
assignee: "claude"
created_at: "2026-12-06T20:23:36Z"
updated_at: "2026-12-07T01:48:32Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-07). The original text (filed from
the failed skeleton run 47682586662) is replaced; its mechanism was
corrected by the 8e80f2 analysis (decision note below, and 8e80f2's note
"Analysis (opus-worker, 2026-12-06)", which has the tables).

### Defect

After a stall of the render thread, the render DLL (SPEC §5.6.2,
`crates/lanmixer-dsp/src/clock.rs`, `Dll::offer` / `Dll::step`,
`RenderDll::on_block`) loses the device timeline:

* The wall-clock WAV sink (SPEC §3.6) fires the overdue blocks back to
  back, each stamped with its wake time. The mean point spacing `S`
  (EMA, 0.05 per point) collapses, the min-delay window
  `min(16·S, 0.1 s)` closes on almost every point, and late points step
  the loop (the first with `Δt` of about the stall). `Ŷ` ends 300 to
  530 ms behind the output count after a 2 s stall and returns at `K1`
  (×0.81 per second).
* The fill (§5.6.2) is too high by that error. The aligned Priming exit
  (§5.6.3) skips real frames down to `W_low`; the stream restarts 20 to
  40 ms under the setpoint and the slew-limited tracking loop swings to
  the ±500 ppm clamp for minutes (no gate within 583 s in 10 of 10 runs).
* A WASAPI render loop does not catch up: after a stall it writes at most
  one buffer, so `Y` loses the stalled frames against the wall clock and
  the DLL sees a phase step that it follows at `K1` (about 12 s to cross
  zero). That is the same defect with the other sign: for those seconds
  the fill is wrong by up to the stall.

The render DLL has no rule for a break of its own timeline; the arrival
DLL has three (shift, re-phase, re-initialise). This story adds one.

### Change (SPEC §5.6.2, render DLL; *provisional*, Appendix B.1)

1. **Render gap.** A render block whose timestamp is `RENDER_GAP` =
   100 ms or more after the previous block's is a render gap. (100 ms is
   the largest min-delay window, so a whole window had no point; §6.1
   rejects periods above 40 ms and the bounded wait is 2 × period; S1's
   longest wake interval was 11.3 ms.) Detection is in the render DLL
   (`RenderDll::on_block`), so `Mixer::process` and both simulations get
   it without a new call.
2. **Re-phase without a provisional phase.** At a render gap the DLL
   keeps `r`, `n`, `T`, `σ_e²` and `S`, drops the window's best point,
   and **has no point** (so by the existing rules the PI loop is frozen,
   no Priming exit is taken, and the telemetry fill is absent, §5.6.3,
   §5.3.4, §5.12). If it has fewer than two points (`S` undefined) it
   re-initialises instead.
3. **Catch-up.** From the gap block on, points are collected without a
   loop step and without updating `S`. The catch-up is over at the first
   point that follows its predecessor by `S/2` or more (the driver is
   back on its period). That point opens a window of `min(16·S, 0.1 s)`.
   When the window closes, the best point of all points collected since
   the gap (largest `X − r·t`, the existing criterion) sets the phase:
   `p = X`, `t_p = t`, no loop step, `n` and `T` unchanged. The DLL has
   a point again from that block, the closing point opens the next
   ordinary window, and `S` updates again. A new gap during the catch-up
   or the window starts over.
4. **Nothing else changes.** No change to the PI loop, the setpoint, the
   target, the re-buffer rule, the aligned exit, the arrival DLL, the
   mock's timestamps (§3.6 keeps "stamped with its actual wake time") or
   any TH-* value. Without a render gap the code path is the old one:
   the existing `clock_sim` and `pipeline_sim` tables must not change by
   one digit.

The worker may change the catch-up-end test or a constant in items 1 to
3 if the simulation shows a case they mishandle. Each deviation is a
decision note with the numbers. The bounds in Acceptance are not the
worker's to relax: if one cannot be met, report the measured worst case
as a `--kind question` note and stop (the rule of SPEC §5.11,
"report and stop").

### Proof

* **Unit tests** (`crates/lanmixer-dsp/src/clock/tests.rs`): the 8e80f2
  scratch table as a regression (`RenderDll` alone, 10 ms blocks, one
  stall, overdue blocks 20, 100, 300 and 1000 µs apart; and the "frames
  lost" pattern, where the block after the stall carries on from the
  same `Y`).
* **`clock_sim`**: a render stall in the timing generator
  (`crates/lanmixer-dsp/tests/clock_sim/sim.rs`): the render side stops
  at `at_s` for `len_s`, then either *catch-up* (overdue blocks
  `spacing` apart, wake-time stamps, `Y` continuous) or *frames lost*
  (one block, then the period; the device line moves by the lost
  frames). New run "render stall", 60 s, stall at 30 s (after the first
  lock), 20 seeds, in the release (`--ignored`) set; seed 1 of the 2 s /
  100 µs case in the default set.
* **`pipeline_sim`**: the 2 s / 100 µs catch-up case on the real ingest
  and `Mixer` path, seeds 1 to 3, in the release set.
* **Skeleton** (`crates/lanmixer/tests/skeleton.rs`): the injected 2 s
  stall no longer costs the gate, so `two_clients_retry_after_a_render_stall`
  changes (context note of 2026-12-06):
  * new `two_clients_recover_after_a_render_stall`: one 2 s stall
    `STALL_AFTER` after both slots stream; the stalled attempt itself
    must open the gate, within 60 s of the injection, and pass every
    check. It is retried only if the 2 ms monitor (not the driver
    record, which the injection fills) shows a host stall of
    `common::STALL`, and the retry is a stalled attempt too.
  * `two_clients_retry_after_a_render_stall` keeps covering the retry
    path end to end: its first attempt gets a 2 s stall every 20 s until
    the gate deadline, so no settled run of clean pairs exists; it must
    miss, be retried with the `render-side stall: a WAV driver file
    write took` reason, and pass on the unstalled retry.
  * The `GATE_DEADLINE` comment, `ci.yml` and `macos-nightly.yml` (the
    render-stall step runs both tests and greps `2 passed`; step timeout
    checked against the watchdogs) and `CONTRIBUTING.md` follow.
* **SPEC**: §5.6.2 (render gap rule, under "Render DLL"; the min-delay
  prefilter bullet points to it), §5.11 (the render-stall run is judged
  like a loss: TH-15 from the first Streaming block after the catch-up),
  §7 M1 item 5 (the new run), Appendix B.1 (a *provisional* row with the
  measured numbers). §3.6 only if the wording needs the cross-reference.

### Out of scope (filed or left)

* A fill that is truly far from the setpoint after the first lock (for
  example the backlog a WASAPI render stall shorter than the ring leaves
  behind, which this story makes visible within 0.25 s instead of after
  12 s) still takes minutes at the trim clamp. That is the large-signal
  behaviour of the tracking loop and is story 709261 (blocked by this one).
* 9a7ea3 (render stalls before the first lock) is blocked by this story
  and re-measured after it. 2161ad (uncounted restarts through Stalled)
  and dcf2fb (network hold before the first lock) do not overlap.
* No hardware step: A's WASAPI path gets the rule through the same
  `RenderDll`; a hardware check of a real render stall belongs to
  709261.

## Acceptance

- [x] 8e80f2's analysis note confirms or corrects the mechanism (done: corrected, it is a defect; decision note of 2026-12-06 21:33)
- [ ] Before the fix (on `dev`, with only the new simulation scenario): the "render stall" run, 2 s catch-up at 100 µs, 48 kHz +100 ppm, 480/480, reproduces the defect; a note records `Ŷ − Y` 1 s after the stall, the fill deficit after the restart, the largest `|δ|` and the time until `e_f` is back within ±0.5 ms (or "not within the run")
- [ ] Unit tests in `crates/lanmixer-dsp/src/clock/tests.rs` pass: `render_gap_keeps_rate_and_has_no_point`, `render_catch_up_burst_does_not_step_the_loop` (stalls 1, 1.5, 2, 3 s × spacings 20, 100, 300, 1000 µs: `|Ŷ − Y|` ≤ 0.25 ms of frames from the block in which the DLL has a point again, which is at most 0.25 s after the catch-up ends), `render_gap_with_lost_frames_follows_the_new_line` (same bound against the moved device line), `render_interval_below_the_gap_bound_is_unchanged` (a 99 ms interval takes the old path, state equal to `dev`'s)
- [ ] `clock_sim` "render stall" run, 20 seeds, stall at 30 s, lengths 0.15, 0.5, 1, 2 and 3 s; catch-up at 20, 100, 300 µs (and 1000 µs for 2 s) for 48 kHz +100 ppm 480/480, plus the 2 s / 100 µs case for 44.1 kHz and for render blocks 128 and 1024: (a) the estimator bound of the unit tests; (b) `e_f` within ±0.5 ms of the setpoint from 5 s after the first Streaming block that follows the catch-up, to the end of the run (TH-15); (c) `δ` never at a clamp and within ±16 ppm of the drift from 15 s after that block; (d) `rebuffers == 0`, `reacquires == 0`; (e) no entry into Concealing later than 1 s after the catch-up ends; TH-9, TH-11 hold throughout
- [ ] `clock_sim` "render stall", frames-lost pattern (0.5 and 2 s): bound (a) asserted; the fill error after recovery, the largest `|δ|` and the time at the clamp are printed, not asserted, and copied into a note on 709261
- [ ] `pipeline_sim` render-stall run (2 s / 100 µs, 480/480, +100 ppm, seeds 1 to 3) in the release set: (b) to (e), TH-13, TH-14 and `render_faults == 0`
- [ ] No regression: the `--nocapture` tables of every existing `clock_sim` and `pipeline_sim` release scenario are identical before and after the change (diff recorded in the handoff note); the c11f29 matrices (loss-free, burst-step, "A trace", "random holds", "capped", "holds then quiet") keep their re-buffer and re-acquire counts; the `clock-sim` and `pipeline-sim` CI jobs pass, with the `pipeline-sim` grep count updated if a test function was added
- [ ] `two_clients_recover_after_a_render_stall` passes 5 of 5 times in release on A (`cargo test --release --locked -p lanmixer --test skeleton -- --ignored --exact two_clients_recover_after_a_render_stall --test-threads=1 --nocapture`): no `RETRY` line, gate at most 60 s after the injection; the times are in the handoff note
- [ ] `two_clients_retry_after_a_render_stall` (repeated stalls) passes 3 of 3 times on A with exactly one `RETRY` line naming a WAV driver file write; the `skeleton` CI job runs both tests and fails unless both ran and passed (`ci.yml`, `macos-nightly.yml`, `CONTRIBUTING.md` updated)
- [ ] SPEC §5.6.2, §5.11, §7 M1 item 5 and Appendix B.1 updated; no TH-* value and no PI, setpoint, target or re-buffer rule changed
- [ ] Real-time rules: no allocation, lock or blocking added on the render path; a test in `crates/lanmixer-dsp/tests/mixer.rs` runs `Mixer::process` under `assert_no_alloc` for the gap block, the catch-up blocks and the block that sets the phase (`render_gap_under_no_alloc`)
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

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

## [fable] 2026-12-07 01:45 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVED with the body rewritten. Checked against SPEC §5.6.2, §5.6.3, §5.11, §3.6, §6.1, PLAN §3, §5, §6 item 11 and the code on `dev` (d390e75).

Decisions:

1. **The fix belongs in the render DLL, not in the restart logic.** The aligned Priming exit and the tracking loop did what §5.6.3 says with the fill they were given; the fill was wrong by 300 to 530 ms because `Ŷ` was. Making the exit distrust the fill would leave the telemetry fill and the PI error wrong for the same seconds (the analysis shows the PI driven the wrong way), and would not help a stream that never leaves Streaming. The arrival DLL has rules for a break of its timeline; the render DLL had only the device (re)open. So: a render-gap rule in §5.6.2 (gap of 100 ms or more: keep the rate, no point during the catch-up, phase from the best point of one window after it; no provisional phase, because a single post-stall point is late by the whole stall).
2. **Not a mock-only change.** Stamping overdue WAV blocks with their due times would hide the defect in the skeleton, but §3.6 specifies wake-time stamps, the DLL's min-delay filter exists to reject late points, and WASAPI shows the same weakness with the other sign (frames lost, a phase step followed at K1 for about 12 s). The mock stays as it is.
3. **No threshold or loop change.** TH-* values, PI gains, setpoint, target and re-buffer rules are untouched, so PLAN's "report and stop" rule for threshold failures is not triggered by design. The constraint that keeps it so: without a render gap the old code path runs, and the existing `clock_sim` / `pipeline_sim` tables must be identical before and after. The new rule and its constant are *provisional* (Appendix B.1). The render-stall run is judged like a loss (TH-15 from the resume), which needs one sentence in §5.11, not a new threshold. If a bound in Acceptance cannot be met the worker stops with a question.
4. **Proof**: unit tests on `RenderDll` (the 8e80f2 scratch table as a regression, both stall patterns), a render-stall event in the `clock_sim` timing generator (20 seeds, five stall lengths, catch-up at four spacings, frames-lost pattern for the estimator bound only), one `pipeline_sim` run on the real `Mixer` path, and the skeleton. Before/after numbers on `dev` are required, so the scenario is shown to reproduce the defect first.
5. **Skeleton test** (context note of 2026-12-06): `two_clients_retry_after_a_render_stall` passes only while recovery is slow. It is split: `two_clients_recover_after_a_render_stall` (one 2 s stall, the stalled attempt itself must open the gate within 60 s; this is the end-to-end proof of the fix) and the retry test with a 2 s stall every 20 s on its first attempt, which keeps 8e80f2's end-to-end cover of the retry path. The CI step must fail unless both ran.
6. **Split.** The large-signal behaviour of the tracking loop (any true fill error of tens of ms after the first lock takes minutes at the clamp; on WASAPI a render stall shorter than the ring leaves such a backlog) is a control-law change with an audible trade-off and its own matrices: new story 709261, blocked by this one, with a question for the human. It is not needed for this story's acceptance: with a correct `Ŷ` the catch-up backend ends at the target, and after a ring overrun the aligned exit is exact.
7. **Related stories.** 9a7ea3 (render stalls before the first lock): now blocked by a00397; its 20 to 115 ms stalls are below the gap bound and its mechanism (pre-lock target ratchet, acquisition clamp) is different, but its premise must be re-measured on the fixed DLL. 2161ad (uncounted restarts through Stalled): seen in the 8e80f2 runs, independent, no link. dcf2fb (network hold before the first lock): arrival side, independent, no link.
8. **Machines.** Everything runs on A and CI; no step needs C or a human. The rule reaches A's WASAPI path through the shared `RenderDll`; a hardware run of a real render stall is step 1 of 709261.

Stale text removed from the body: "since c11f29", "a consumer stall long enough to overrun the ring" at about 1 s (the ring is 1.2 s), and the proposal to add a re-prime or re-buffer rule here (moved to 709261).
