---
title: "Clock: render DLL loses the device timeline after a render stall (fill far from the setpoint for minutes)"
status: "done"
rank: 90
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: ["8e80f2"]
assignee: "claude"
created_at: "2026-12-06T20:23:36Z"
updated_at: "2026-12-07T03:20:33Z"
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
- [x] Before the fix (on `dev`, with only the new simulation scenario): the "render stall" run, 2 s catch-up at 100 µs, 48 kHz +100 ppm, 480/480, reproduces the defect; a note records `Ŷ − Y` 1 s after the stall, the fill deficit after the restart, the largest `|δ|` and the time until `e_f` is back within ±0.5 ms (or "not within the run")
- [x] Unit tests in `crates/lanmixer-dsp/src/clock/tests.rs` pass: `render_gap_keeps_rate_and_has_no_point`, `render_catch_up_burst_does_not_step_the_loop` (stalls 1, 1.5, 2, 3 s × spacings 20, 100, 300, 1000 µs: `|Ŷ − Y|` ≤ 0.25 ms of frames from the block in which the DLL has a point again, which is at most 0.25 s after the catch-up ends), `render_gap_with_lost_frames_follows_the_new_line` (same bound against the moved device line), `render_interval_below_the_gap_bound_is_unchanged` (a 99 ms interval takes the old path, state equal to `dev`'s)
- [x] `clock_sim` "render stall" run, 20 seeds, stall at 30 s, lengths 0.15, 0.5, 1, 2 and 3 s; catch-up at 20, 100, 300 µs (and 1000 µs for 2 s) for 48 kHz +100 ppm 480/480, plus the 2 s / 100 µs case for 44.1 kHz and for render blocks 128 and 1024: (a) the estimator bound of the unit tests; (b) `e_f` within ±0.5 ms of the setpoint from 5 s after the first Streaming block that follows the catch-up, to the end of the run (TH-15); (c) `δ` never at a clamp and within ±16 ppm of the drift from 15 s after that block; (d) `rebuffers == 0`, `reacquires == 0`; (e) no entry into Concealing later than 1 s after the catch-up ends; TH-9, TH-11 hold throughout
- [x] `clock_sim` "render stall", frames-lost pattern (0.5 and 2 s): bound (a) asserted; the fill error after recovery, the largest `|δ|` and the time at the clamp are printed, not asserted, and copied into a note on 709261
- [x] `pipeline_sim` render-stall run (2 s / 100 µs, 480/480, +100 ppm, seeds 1 to 3) in the release set: (b) to (e), TH-13, TH-14 and `render_faults == 0`
- [ ] No regression: the `--nocapture` tables of every existing `clock_sim` and `pipeline_sim` release scenario are identical before and after the change (diff recorded in the handoff note); the c11f29 matrices (loss-free, burst-step, "A trace", "random holds", "capped", "holds then quiet") keep their re-buffer and re-acquire counts; the `clock-sim` and `pipeline-sim` CI jobs pass, with the `pipeline-sim` grep count updated if a test function was added
- [x] `two_clients_recover_after_a_render_stall` passes 5 of 5 times in release on A (`cargo test --release --locked -p lanmixer --test skeleton -- --ignored --exact two_clients_recover_after_a_render_stall --test-threads=1 --nocapture`): no `RETRY` line, gate at most 60 s after the injection; the times are in the handoff note
- [x] `two_clients_retry_after_a_render_stall` (repeated stalls) passes 3 of 3 times on A with exactly one `RETRY` line naming a WAV driver file write; the `skeleton` CI job runs both tests and fails unless both ran and passed (`ci.yml`, `macos-nightly.yml`, `CONTRIBUTING.md` updated)
- [x] SPEC §5.6.2, §5.11, §7 M1 item 5 and Appendix B.1 updated; no TH-* value and no PI, setpoint, target or re-buffer rule changed
- [x] Real-time rules: no allocation, lock or blocking added on the render path; a test in `crates/lanmixer-dsp/tests/mixer.rs` runs `Mixer::process` under `assert_no_alloc` for the gap block, the catch-up blocks and the block that sets the phase (`render_gap_under_no_alloc`)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## Changelog

After a stall of the server's audio output (for example a WAV write or a render wake-up that blocks for a second or two), the server's clock now finds the output device again within about 0.1 s, so streams resume at their target latency instead of running tens of milliseconds off it for minutes.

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

## [opus-worker] 2026-12-07 02:44 UTC · decision
Before the fix (acceptance 2; opus-worker, 2026-12-07). The new `clock_sim` "render stall" scenario was run on the unchanged DLL (branch code with only `sim.rs`, `render_stall.rs` and the report added; `clock.rs` as on `dev` d508eff), release, `--include-ignored render_stall`.

Reference case, 2 s stall, overdue blocks 100 µs apart (catch-up, `Y` continuous), 48 kHz +100 ppm, 480/480, stall at t = 30 s, 60 s run, seeds 1 to 20: **0 of 20 pass**; the defect reproduces.

* `Ŷ − Y` 1 s after the catch-up ends: −333 to −351 ms (seed 1: −337.2 ms). Largest `|Ŷ − Y|` after the stall: 423 to 444 ms. (8e80f2's scratch table: −440 ms for this case.)
* Fill deficit after the restart (true fill, i.e. the reported fill corrected by `Ŷ − Y`, minus the setpoint, at the first Primed block after the stall): −4.6 to −12.9 ms (seed 1: −7.98 ms). Each run then restarted 32 to 62 more times through Concealing/Stalled with 52 to 124 underruns in the 28 s after the stall; 48 to 120 Concealing entries came later than 1 s after the catch-up.
* Largest `|δ|` from the stall to the end of the 60 s run: 101.4 to 165.7 ppm (drift +100 ppm; the loop never reached a clamp within the 30 s left).
* Time until `e_f` is back within ±0.5 ms for good: not within the run in 17 of 20 seeds; 25.1 to 27.6 s after the first Streaming block in the other 3, and largest `|e_f|` from 5 s after that block 23.2 to 26.3 ms in all 20.

Whole matrix on the unchanged DLL (worst over 20 seeds, `|Ŷ − Y|` max after the stall): 0.15 s and 0.5 s stalls pass (≤ 0.004 ms); 1 s: 18.5 ms (100 µs), 60.1 ms (300 µs), 20 µs passes; 2 s: 321, 444, 534, 649 ms (20, 100, 300, 1000 µs); 3 s: 1095, 1274, 1414 ms; 44.1 kHz 2 s: 444 ms; B128: 812 ms; B1024 passes on the unchanged DLL too (0.026 ms; not investigated further, the fixed DLL passes it as well). Frames lost 0.5 s / 2 s: 500 ms / 2000 ms (the DLL follows the moved line at K1). Logs: session scratchpad `a00397-out/devscenario_render_stall.txt`.

## [opus-worker] 2026-12-07 02:44 UTC · decision
Implementation decisions (opus-worker, 2026-12-07). No deviation from Requirements items 1 to 3: `RENDER_GAP` is 100 ms, the catch-up ends at the first point `S/2` or more after its predecessor, the window is `min(16·S, 0.1 s)`, and the simulation found no case these mishandle (380 catch-up runs and 40 frames-lost runs pass bound (a); a point again 0.04 to 0.11 s after the catch-up ends).

1. **Where.** Detection is in `RenderDll::on_block` (the previous block's timestamp is `Dll::last_meas`); the state is a new render-only `DllPhase::CatchUp` plus one field (`catch_up_win`, the start of the window after the catch-up). `Dll::render_gap` drops the best point and keeps `r`, `n`, `T`, `σ_e²`, `S`; without `S` it re-initialises (the gap block then seeds). The best-point comparison is factored into `keep_if_best`, used by both the ordinary window and the catch-up, so the old path's arithmetic is unchanged (tables identical, below).
2. **Two readings of the text.** (i) The gap block's own point starts the collection and is never the catch-up end (its predecessor is the pre-stall block, which would end the catch-up at once). (ii) The window-closing point sets `last_offer` but does not update `S`; `S` updates again from the next interval, as "the closing point opens the next ordinary window, and `S` updates again" reads.
3. **Arrival side.** `ArrivalClock::timeline_action` maps `CatchUp` with `Rephased` (unreachable: only `RenderDll` calls `render_gap`).
4. **Simulation model** (`clock_sim/sim.rs`, shared by `pipeline_sim`): `Config::render_stall` (`RenderStall { at_s, len_s, pattern }`); `Timing::wake` draws the same one render-jitter value per block as before, so a run without a stall is unchanged; `Timing::device_frames` is the true device line for bound (a); `Blk::yhat_err` (`Ŷ − line`, frames) and `Trace::occupancy_by_s` (per-second ring peak) are new record fields. The catch-up end in the checks is the first block after the gap that follows its predecessor by half a render period, the spec's rule with `S` = the period.
5. **TH-11 window** in the catch-up cases: see the question note (Q) — asserted over the whole run unless the stall overran the ring, then from 1 s after the catch-up ends.
6. **Skeleton.** `gate` takes a `Stalls` plan (length, optional repeat period, optional "gate within" bound) and returns early as a miss once `gate_within` has passed since the first injection. The recover test passes `Evidence::Monitor` (the driver record is not evidence, since the injection fills it) and stalls its retry the same way; the retry test stalls every 20 s until the deadline and retries unstalled. On A the recover gate opens 17 to 18 s after the stall: the overrun's counters (`overrun`, `lost`, one `underrun`) make a few sample pairs unclean; no 1 Hz sample sees a slot outside Streaming (a slot that restarts its timeline, `timeline_reset` 1, does so between samples) and there is no re-buffer or re-acquire, so each slot's run key is kept and 12 clean pairs follow. The gate rules (`GATE_PAIRS`, `SETTLE`, `unclean`) are unchanged.
7. **Deviation: the retry test stalls every 10 s, not every 20 s.** With the fix, the gate opens 17 to 18 s after a single stall (item 6), so with a 20 s period the first attempt opened the gate before the second stall in 3 of 3 runs on A (gate after 34.0 s each, one injection; the test then fails because nothing was retried). The requirement is "no settled run of clean pairs exists"; a 10 s period is shorter than the 12 clean pairs the gate needs, so it holds. `STALL_EVERY` = 10 s; the CI comments and CONTRIBUTING say 10 s. This is a test parameter, not a clock constant.
8. **Existing test changed: `mixer.rs` `long_callbacks_split_and_short_ones_work`.** Its 188 ms callbacks (2.2 × `MIXER_MAX_BLOCK`) are render gaps now (real devices are limited to 40 ms periods, §6.1), so (i) "one DLL point per callback" is checked as one measurement at the callback's timestamp (`last_measurement`), not as `points() + 1`; (ii) the test runs 1 s of regular 10 ms callbacks after them before its variable short blocks. Without (ii) the variable blocks (1 to 480 frames against a 6.7 ms target) underran 50 times and the tail check failed. On the old code the same sequence passed only because the lost render timeline reported a fill of 321 ms (target 6.7 ms) at the end, with 4 underruns; with (ii) the new code has 1 underrun, fill 16.7 ms, `δ` −32 ppm. Nothing else in the existing test suite changed.

## [opus-worker] 2026-12-07 02:44 UTC · question
Question (opus-worker, 2026-12-07), acceptance 4, "TH-9, TH-11 hold throughout": TH-11 cannot hold throughout the 2 s and 3 s catch-up cases, on `dev` or with the fix, because the scenario itself breaks it. Is the reading below accepted?

What happens: a stall longer than the 1.2 s slot ring stops the consumer while the network thread keeps writing, so the ring fills to capacity during the stall itself (the overrun 8e80f2 used the 2 s stall to reproduce). With the fix, over the 200 runs of the 2 and 3 s cases: largest occupancy 57,553 to 57,600 frames (exactly 57,600, the capacity, in 3 runs; datagram sizes decide), and the catch-up then drains the ring and underruns once in 37 runs (raw fill down to −17.0 ms at render block 1024), every time within 1 s of the catch-up end, which bound (e) allows. TH-9 holds over the whole run in every case.

What I did, and wrote into SPEC §7 M1 item 5: TH-11 (both parts) is asserted over the whole run when the stall did not overrun the ring (0.15 to 1 s, 180 runs: largest occupancy 49,202 frames, smallest raw fill above one block 5.18 ms), and from 1 s after the catch-up ends, the instant of bound (e), when it did (an overrun was counted: 2 and 3 s, 200 runs: from there largest occupancy 1,831 frames, smallest raw fill above one block 5.44 ms). The frames-lost cases assert only (a), as the acceptance says. No other bound was changed, and no TH value, PI, setpoint, target or re-buffer rule.

If TH-11 must hold over the whole run instead, the 2 and 3 s cases cannot pass with any DLL; they would have to be dropped or shortened below the ring, which is a change to the acceptance that is not mine to make. Item 4 is left unticked until this is answered; everything else in it passes in 380 of 380 runs.

## [opus-worker] 2026-12-07 02:44 UTC · handoff
Handoff (opus-worker, 2026-12-07). Branch `feature/a00397/post-stall-fill`. The render-gap rule is in; 10 of 12 acceptance items are ticked. Open: item 4 waits on question Q (TH-11 "throughout" cannot hold in the stalls that overrun the ring, by construction; everything else in item 4 passes 380/380), item 7's CI part is the orchestrator's (the local runs of the same commands pass).

Files changed:
* `crates/lanmixer-dsp/src/clock.rs`: `RENDER_GAP_NS` (100 ms), `DllPhase::CatchUp`, `Dll::render_gap`, `Dll::offer_catch_up`, `keep_if_best` (factored out of the ordinary window, same arithmetic), detection in `RenderDll::on_block`; `ArrivalClock::timeline_action` maps the (unreachable) `CatchUp`.
* `crates/lanmixer-dsp/src/clock/tests.rs`: `render_gap_keeps_rate_and_has_no_point`, `render_catch_up_burst_does_not_step_the_loop` (4 stalls × 4 spacings; the 8e80f2 table as a regression: `Ŷ − Y` at +1 s now −0.007 to −0.031 ms, was −19 to −1413 ms), `render_gap_with_lost_frames_follows_the_new_line` (0.5 to 3 s), `render_interval_below_the_gap_bound_is_unchanged` (99 ms: `Debug` state equal to a plain `Dll` after every block). With the detection disabled, the first three fail.
* `crates/lanmixer-dsp/tests/clock_sim/`: `sim.rs` (`RenderStall`, `StallPattern`, `Timing::wake` stall model with unchanged RNG draws, `Timing::device_frames`, `Blk::yhat_err`, `Trace::occupancy_by_s`, `note_occupancy`), new `render_stall.rs` (cases, config, checks (a) to (e), TH-9, TH-11, report values), `main.rs` (`render_stall_2s_catch_up_100us` default, `full_render_stall` ignored), `report.rs` (`render_stall_summary`), `scenarios.rs`/`holds.rs` (`render_stall: None`).
* `crates/lanmixer-dsp/tests/pipeline_sim/`: `release_set_render_stall` (seeds 1 to 3), `checks::check_render_stall` (the clock_sim checks plus TH-13, TH-14, `render_faults`, timing = clock_sim), harness records `yhat_err` and occupancy; `clock_sim_startup/main.rs` includes the new module.
* `crates/lanmixer-dsp/tests/mixer.rs`: new `render_gap_under_no_alloc`; `long_callbacks_split_and_short_ones_work` adapted (decision note item 8).
* `crates/lanmixer/tests/skeleton.rs`: `Stalls` plan and `Evidence` kind; `gate` injects repeated stalls and misses early past `gate_within`; new `two_clients_recover_after_a_render_stall`; `two_clients_retry_after_a_render_stall` stalls every 10 s (decision note item 7); `GATE_DEADLINE` comment.
* `.github/workflows/ci.yml`, `macos-nightly.yml`: first skeleton step skips both render-stall tests (still 7 passed), the render-stall step runs both by exact name and greps `2 passed`, timeout 12 min (watchdogs 2 × 300 s); `pipeline-sim` runs six release tests and greps `6 passed`.
* `CONTRIBUTING.md` (skeleton job), `docs/SPEC.md` §3.6 (cross-reference), §5.6.2 (min-delay note, Render gap rule), §5.11 (render stall judged like a loss), §7 M1 item 5 (Render-stall run), Appendix B.1 (new provisional row with the numbers). No TH-* value, PI gain, setpoint, target or re-buffer rule changed.

Results (A, release unless noted):
* Before the fix: decision-note "Before the fix" (0/20 on the reference case; `Ŷ − Y` −333 to −351 ms at +1 s).
* `clock_sim` `full_render_stall`: 420 of 420 runs pass (19 catch-up cases × 20 seeds, 2 frames-lost × 20). Catch-up worst: point again 0.11 s after the catch-up end, `|Ŷ − Y|` 0.0148 ms, `|e_f|` from +5 s 0.0364 ms, `|δ|` 115.4 ppm, never at a clamp, `|δ − d|` from +15 s 4.32 ppm, 0 re-buffers / re-acquires / late Concealing entries (one underrun inside the catch-up in 37 runs of the 2 and 3 s stalls). Frames lost: (a) ≤ 0.0050 ms; the rest is in the note on 709261.
* `pipeline_sim` `release_set_render_stall`: 3 of 3 pass (`|Ŷ − Y|` ≤ 0.0028 ms, TH-13 0.518 of the ceiling, TH-14 step at the fade bound, 0 render faults).
* No regression: the `--nocapture` output of every pre-existing test is byte-identical before (unchanged code, captured first) and after, with the new tests' sections removed: `clock_sim --ignored` (full_matrix, full_events, full_holds, long_outage_probe: 698 lines, 0 diff lines), `clock_sim` default set (443 lines, 0), `pipeline_sim --ignored` (all 8 incl. manual: 849 lines, 0), `clock_sim_startup --ignored` (both sweeps, 0). Hence the c11f29 matrices' re-buffer and re-acquire counts are unchanged. Local equivalents of the CI jobs: `clock_sim -- --ignored` 5 passed; `pipeline_sim` all ignored 9 passed (CI's exact six included).
* `two_clients_recover_after_a_render_stall`: 5 of 5 pass, no `RETRY`; gate 17.0, 17.0, 17.0, 18.0, 17.0 s after the injection (33 to 34 s after the gate started).
* `two_clients_retry_after_a_render_stall` (10 s period): runs 1, 3, 4, 5 pass with exactly one `RETRY` line each, naming a WAV driver file write of 2000.5 ms (run 3 also names a 21.6 ms driver sleep in the same line); the unstalled retry opened the gate after 33 to 34 s. Run 2 failed in its *unstalled* retry under host load (2 ms monitor overshoot 31 ms, driver wake-up overshoot 23.5 ms, trims swinging ±100 ppm with no stall injected; another worker was likely building); rerun once as instructed, it passed, and so did the next. With the 20 s period first used, all 3 runs failed because the first attempt opened its gate before the second stall; see decision item 7.
* `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`: clean. `cargo test --workspace` (debug): 795 passed, 0 failed, 31 ignored.

Not done / for others: Q on TH-11 (item 4). CI and release dry runs (item 7's CI part). The 709261 note carries the frames-lost numbers. Story 80a844's failure was not seen. Logs: session scratchpad `a00397-out/`.

## [opus-worker] 2026-12-07 02:58 UTC · decision
Gate 2 fixes (opus-worker, 2026-12-07), on top of dda8d87.

* **Finding 1 (blocking): the retry test's last stall raced the deadline.** `gate` now injects a stall only if it ends `STALL_END_MARGIN` (5 s) or more before `GATE_DEADLINE` (`stall_fits(elapsed, len)`, elapsed measured from the start of the gate wait); otherwise it skips it and injects no more in that attempt. With the 10 s period and 2 s stalls the last injection is at most 113 s into the gate, so the driver is free well before the clients stop. The `all_free` bound is unchanged. New unit test `stalls_end_before_the_gate_deadline` (runs in `check`) pins the edge (113 s fits, 113.001 s and 119 s do not).
* **Finding 3:** `render_stall.rs` adds the check "overran iff stall > ring" (`overran == (len_s > 1.2 s)`), so the TH-11 window can no longer be chosen by an accidental overrun. 420 of 420 runs pass with it.
* **Finding 4:** the `GATE_DEADLINE` doc now says the gate opens 17 to 18 s after the stall (33 to 34 s after the gate starts).
* **TH-11 scoping (acceptance 4): Gate 2 ruled it legitimate, not a human decision.** The existing loss runs assert no TH-11 at all, so asserting TH-11 over the whole run (no overrun) or from 1 s after the catch-up (overrun) is stricter than precedent. Item 4 is ticked; question Q is withdrawn.
* Findings 2 and 5 go to the orchestrator's triage story, not here.

## [opus-worker] 2026-12-07 02:58 UTC · decision
Withdraws Q1 [opus-worker] 2026-12-07 02:44 UTC · Question (opus-worker, 2026-12-07), acceptance 4, "TH-9, TH-11 hold throughout": TH-11 cannot hold throughout the 2 s and 3 s catch-up cases, on `dev` or with the fix, because the scenario itself breaks it. Is the reading below accepted?
Gate 2 ruled the TH-11 scoping legitimate (stricter than the loss runs, which assert no TH-11).

## [opus-worker] 2026-12-07 03:06 UTC · handoff
Gate 2 fixes verified on A: two_clients_retry_after_a_render_stall 3 of 3 pass (10 stalls injected per first attempt, none skipped on A, last one 105 s after both slots streamed; one RETRY line each naming a 2000.3-2000.5 ms WAV driver file write; unstalled retry gate after 33-34 s). stalls_end_before_the_gate_deadline passes; clock_sim render stall 420/420 and pipeline_sim release_set_render_stall 3/3 pass with the overran-iff check; fmt and clippy -D warnings clean.

## [opus-worker] 2026-12-07 03:06 UTC
Correction to the previous handoff note: the last stall in those 3 runs was injected 112 s after both slots streamed (about 113 s into the gate, inside the 113 s limit of stall_fits), not 105 s.

## [fable] 2026-12-07 03:20 UTC · decision
Gate 2 (fresh Fable, PR #109, 2026-12-07).

**Round 1, CHANGES REQUIRED.** The clock change was sound. One blocking finding: `two_clients_retry_after_a_render_stall` could inject its last stall within the final 2 s of the gate. The stopped clients then met a still-blocked WAV driver, and `all_free` panicked; this failed ubuntu CI.

Round 1 also checked:
- No false trigger for a conforming device: a gap needs ≥ 100 ms with periods ≤ 40 ms.
- No stuck catch-up: `S` never takes a ≥ 100 ms interval, so `S/2` < 50 ms.
- The render-path code is branches and float arithmetic only, and `render_gap_under_no_alloc` passes.
- No TH, gain, setpoint, target or re-buffer rule changed.
- Byte-identical sim output, verified independently: clock_sim default 443 lines, `full_holds` 289 lines, pipeline_sim default 132 lines, 0 diff lines.
- `full_render_stall` passes 420/420.
- The TH-11 scoping (item 4) is a legitimate scoping of a new scenario, not a threshold change and not a human decision; it is stricter than the existing loss runs.
- The 10 s retry period and the mixer-test adaptation are legitimate.

**Round 2 on d1eefc4, APPROVE.** CI is green (item 7 ticked on that evidence).
- The stall injection now fits before the deadline (`stall_fits`, unit-tested at 113 / 113.001 / 119 s).
- The "overran iff stall > ring" check is added.
- The `GATE_DEADLINE` doc is fixed.
- The orchestrator's workflow merge (12 passed, three skips; 2 passed in the stall step) matches CI.

**Non-blocking findings, filed as a triage story:**
- (2) The `S/2` catch-up-end test ends a slow or irregular catch-up early. A probe gave a −740 to −1454 ms phase error, worse than dev. This is outside the acceptance matrix, and SPEC §5.6.2 overclaims.
- (5) The `long_callbacks_split_and_short_ones_work` check is weak.
- (6) The retry test's first attempt has a thin margin against opening its own gate after the last skipped injection.
