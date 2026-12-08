---
title: "Clock: bound the fill error after the first lock (a backlog or deficit of tens of ms takes minutes at the trim clamp)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "hw:win-a", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["a00397"]
assignee: "opus-worker"
created_at: "2026-12-07T01:44:57Z"
updated_at: "2026-12-08T13:01:30Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-08, `dev` at 3af12e4). The first text (split from a00397 at its Gate 1) is replaced; the human's answer to Q1 ("by size") is the basis. Decisions and the numbers behind them are in the Gate 1 decision note.

### Defect

Since c11f29 the loop stays in tracking after the first lock (SPEC §5.6.3): 8 ppm/s slew, ±500 ppm clamp. A true fill error of D ms is answered by a slew-limited swing. Model of the tracking loop alone (10 ms blocks, drift +100 ppm, step of D in the fill at t = 0; Gate 1 note):

| D (ms) | first zero crossing (s) | overshoot (ms) | last `|e_f|` > 0.5 ms (s) | peak `|δ − d|` (ppm) | at the clamp (s) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 0.93 | 15.5 | 0.52 | 29.5 | 108 | 0 |
| 2 | 22.6 | 1.4 | 85 | 164 | 0 |
| 5 | 35.5 | 4.0 | 295 | 268 | 0 |
| 10 | 50.1 | 8.6 | 630 | 385 | 0 |
| 20 | 75 | 9.3 | 695 | 400 | 23 |
| 300 | 775 | 9.3 | 1395 | 400 | 723 |

The known source after a00397 is a render stall on a backend that does not catch up (WASAPI, `win_playback.rs`: after a late wake the loop writes the free space of the device buffer as one block, so the stalled frames less one device buffer are lost from `Y`). A stall shorter than the 1.2 s slot ring overruns nothing, no timeline restarts, and the frames that arrived during the stall stay in the ring as a backlog of about the stall length. Measured in `clock_sim` (a00397 worker note below): a 0.5 s frames-lost stall leaves +487 to +496 ms 30 s later, `δ` still slewing.

### Change: fill bound (SPEC §5.6.3, *provisional*, Appendix B.1)

Human decision (Q1): by size. A small error is worked off by the loop with no break; a large one takes one short break (a re-prime) and is back at the target at once.

1. **Constants** (`crates/lanmixer-dsp/src/clock.rs`): `FILL_BOUND_MS` = 10.0, `FILL_BOUND_HOLD_S` = 0.5, `FILL_REPRIME_SPACING_S` = 10.0.
2. **Hold** (`SlotClock::post_block`). After the first lock, in every block in which the PI loop updates, after the update: if `|e_f| > FILL_BOUND_MS` (the tracking loop's filtered error, `PiLoop::filtered_error`), add `T_block` to a per-slot time `over`; otherwise set `over = 0`. A frozen block leaves `over` unchanged. `over = 0` at every Start of Streaming, new generation and output device (re)open.
3. **Request** (`SlotClock::pre_block`, §5.5 step 5). The clock also requests a re-buffer (`PreBlock::rebuffer`) when all of these hold: the loop has locked in the bound generation; the stream is in Streaming or Concealing at the start of the block; `over ≥ FILL_BOUND_HOLD_S`; and at least `FILL_REPRIME_SPACING_S` of render time (every block counts, `T_block` each) has passed since the last block in which a request made by this rule was applied (`PostBlockInput::rebuffered` in a block whose request came from this rule; no limit before the first one in a generation). The request is repeated each block until it is applied or the conditions end. The existing Concealing request (c11f29 D4) is unchanged and is OR-ed with it.
4. **Applied by the existing PLC path, unchanged** (`plc.rs`, §5.5.2): in Streaming a 2 ms fade-out, then Priming with `R` kept; in Concealing the debt is dropped; not while a known final segment is pending and not in the block that entered Streaming. The ordinary Priming exit follows (available ≥ target, both DLLs have a point), with the aligned skip, the setpoint on the target, and the loop resumed in tracking with the last locked trim, `e_f` from 0 (§5.6.3 Start of Streaming). A backlog is skipped down to the target in the next block; a deficit waits in Priming until the ring holds the target. No change to `plc.rs` or `render.rs` is expected; if one is needed it is a decision note first.
5. **Counted** as `rebuffers` (§5.12; `plan.rebuffered` already counts it). No new counter: the skeleton gate, the pipeline simulation and the soak already read `rebuffers`. One silence, one count from Streaming; `underrun` then `rebuffers` when it fires in Concealing.
6. **Nothing else changes**: no change to the PI gains, slew, clamps, setpoint ramp, target, lock criterion, either DLL, or any TH-* value. Before the first lock the rule never requests (pre-lock is story d0e2a9). Real-time rules (PLAN §6 item 11): two f64 and one flag of state per slot, O(1), no allocation, lock or blocking.

The worker may change a constant or the form of items 2 and 3 if a measured case needs it; each deviation is a decision note with the numbers. The bounds in Acceptance are not the worker's to relax: if one cannot be met, report the measured worst case as a `--kind question` note and stop.

### Order of work

1. **Measure first, before the rule.** Add the largest `|e_f|` after the first lock (blocks with a PI update) to the printed margins of `clock_sim` and `pipeline_sim`, run the full `clock_sim` set and the `pipeline_sim` release set, and record the largest value per scenario family in a note. Every asserted run must stay at or below 5 ms (half the bound). If one does not, stop with a `--kind question` note. Keep these logs as the base.
2. Unit tests, then the rule, then the simulations, then SPEC, then the A run.

### Tests

* **Unit** (`crates/lanmixer-dsp/src/clock/tests.rs`, the `Rig` of the setpoint tests): the names in Acceptance.
* **`clock_sim`** (`tests/clock_sim/render_stall.rs`, `main.rs`): frames-lost cases 0.15, 0.3, 0.5 and 1 s (48 kHz +100 ppm, 480/480) and 0.3 s for 44.1 kHz and for render blocks 128 and 1024, stall at 30 s, 60 s, seeds 1 to 20, now asserted in `full_render_stall`; seed 1 of the 0.3 s case in the default set (new test `render_stall_300ms_frames_lost`). The 2 s frames-lost case (overruns the ring, timeline restart) keeps its bound (a) and must show `rebuffers == 0`.
* **`pipeline_sim`** (`tests/pipeline_sim/main.rs`, `checks.rs`): the 0.3 s frames-lost case on the real ingest and `Mixer` path, seeds 1 to 3, in the release set (new test function; the `pipeline-sim` CI grep count goes from 6 to 7).
* **No-alloc** (`crates/lanmixer-dsp/tests/mixer.rs`): `Mixer::process` under `assert_no_alloc` through a fill-bound re-prime.
* **Machine A** (agent run, no human step, no machine C): see Acceptance. The script suspends only the thread named `lanmixer-wasapi-render` of the server process (`SuspendThread` / `ResumeThread`, found by `GetThreadDescription`), not the process: suspending the process also stops `lanmixer-net`, and a hold above 50 ms then starts a new timeline (§5.4), which is not this case. It changes nothing on the machine. The mock client's tone plays on the output device for the run: keep it short and quiet (`client.mock` amplitude or the slot gain) and say so to the orchestrator before the run. Story 36c322 (one underrun and one re-buffer 44 to 112 s into most runs on A with a local mock client) is a known confound: a run in which `underrun` rises, or `burst_ms` steps, outside the 5 s after a suspension is repeated and reported, not counted.

### SPEC

§5.5 step 5 and §5.5.2 "Re-buffer" (the second request, in Streaming and Concealing; the "never in Streaming" wording goes); §5.6.3 (new bullet "Fill bound" with the rule, the table above and the limits below; the pre-lock render-stall bullet points to d0e2a9 instead of this story); §5.11 (a frames-lost render stall is judged like a loss, TH-15 from the first Streaming block after the re-prime; the post-refill recovery window applies as for any re-buffer); §5.12 (`rebuffers`: the second cause; a re-buffer with no `underrun` before it is a fill-bound re-prime); §7 M1 item 5 (the new cases and counts; the two places that name this story); Appendix B.1 (the "Re-buffer request" row and a new *provisional* "Fill bound" row with the measured numbers). `clock.rs` docs of `PreBlock::rebuffer` and `SlotClock`.

Limits to state in §5.6.3, with numbers: a step between 10 and 12 ms may or may not fire (the loop pulls `e_f` back while the hold runs); the rule trusts the DLL fill, so an estimator error above the bound that lasts longer than the hold costs a re-prime, and one that outlasts the spacing costs one more per 10 s (the residual render-gap limits of §5.6.2, story 3c5627).

### Out of scope

* Before the first lock (frames-lost backlog worked off at the 2000 ppm acquisition clamp, TH-6 missed): story d0e2a9, blocked by this one.
* The render DLL's residual catch-up limits: 3c5627 (now blocked by this story, see the decision note).
* Removing the PLC's Streaming re-buffer path (0ceaa0): this story makes the clock request it again, so it stays (note on 0ceaa0).
* A change to the tracking loop's large-signal response below the bound (630 s for 10 ms): not asked for by the human's answer.

## Acceptance

- [ ] Base measurement (before the rule) in a note: the largest `|e_f|` after the first lock per scenario family over the full `clock_sim` set and the `pipeline_sim` release set; every asserted run ≤ 5 ms; and for the frames-lost cases 0.15, 0.3, 0.5 and 1 s the fill error 5 s after the stall, the largest `|δ|` and the time at the clamp
- [ ] The rule is specified in SPEC §5.6.3 with `FILL_BOUND_MS` = 10, `FILL_BOUND_HOLD_S` = 0.5 s and `FILL_REPRIME_SPACING_S` = 10 s (or the worker's measured deviation, as a decision note); Q1 is closed with the human's answer
- [ ] Unit test `fill_bound_small_steps_are_left_to_the_loop`: fill steps of ±0.93, ±5 and ±9 ms after the first lock, 60 s each: no request, `rebuffers` stays 0
- [ ] Unit test `fill_bound_large_steps_request_a_reprime`: steps of ±12, ±20, ±150, ±300 and +1000 ms: the first request at most 3.0 s after the step (at most 1.0 s for 50 ms and more) and not before 0.5 s; after the Primed block the setpoint is the target, the mode is tracking, `δ = I` = the last locked trim, `e_f = 0` and `over = 0`
- [ ] Unit test `fill_bound_never_requests_before_the_first_lock` (a +300 ms error in acquisition for 30 s: no request) and `fill_bound_ramp_and_frozen_blocks_do_not_count` (a 30 ms target rise and fall after the lock, ramped at 0.05 ms/s: no request; frozen blocks neither add to nor clear `over`; a request is made in Streaming and Concealing only)
- [ ] Unit test `fill_bound_requests_are_spaced`: an error held at +50 ms across the Primed block (no skip applied): the second request comes no earlier than 10 s of render time after the block that applied the first, and comes within 11 s
- [ ] `clock_sim` `full_render_stall`, frames-lost 0.15, 0.3, 0.5 and 1 s (480/480, +100 ppm) and 0.3 s at 44.1 kHz and render 128 and 1024, seeds 1 to 20, asserted: bound (a) as before; exactly one `rebuffers`, applied at most 1.5 s after the catch-up ends; `e_f` within ±0.5 ms from 5 s after the stall's end to the end of the run; `δ` never at a clamp; `|δ − d|` ≤ 16 ppm from 15 s after the resume; `underrun == 0`, `reacquires == 0`; TH-9, TH-11. The 2 s frames-lost case: `rebuffers == 0`. `render_stall_300ms_frames_lost` (seed 1) passes in the default set
- [ ] `pipeline_sim` release set, 0.3 s frames-lost, seeds 1 to 3: the same bounds, `rebuffers == 1`, TH-13, TH-14, `render_faults == 0`, and the output is below full gain for at most 2 render blocks plus 2 F frames around the re-prime (the measured length is in the handoff)
- [ ] No regression: the `--nocapture` logs of the full `clock_sim` set, the default sets and the `pipeline_sim` release set are identical to the base of item 1 apart from the frames-lost rows after the first lock and the new cases (diff in the handoff); the c11f29 matrices and every loss-free run keep `rebuffers`, `reacquires` and `underrun`; the pre-lock frames-lost rows are unchanged; `clock-sim` and `pipeline-sim` CI jobs pass (`ci.yml` grep count 7)
- [ ] `render_fill_bound_under_no_alloc` in `crates/lanmixer-dsp/tests/mixer.rs` passes; no allocation, lock or blocking added on the render path
- [ ] Machine A (WASAPI output, one `capture_mode = "mock"` client on A, agent run): after the first lock, suspend the `lanmixer-wasapi-render` thread once for 300 ms and once for 1 s, 3 runs each, 60 s apart. From the 1 Hz telemetry, per suspension: `rebuffers` rises by exactly 1 within 3 s, `underrun`, `restarts`, `reacquires` and `render_faults` do not rise, from 5 s after it the fill minus `setpoint_ms` is back inside the band it held in the 30 s before the suspension, widened by 0.5 ms, `|δ|` stays below 500 ppm. The same on `dev` without the rule (1 run each) records the backlog and the trim for 60 s. Numbers, and what the run does not show, in a note. If the thread cannot be suspended this way, say so in a `--kind question` note; the code PR does not wait for it
- [ ] SPEC §5.5 step 5, §5.5.2, §5.6.3, §5.11, §5.12, §7 M1 item 5 and Appendix B.1 updated; no TH-* value and no PI, setpoint, target or DLL rule changed
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings` and `cargo test --workspace --locked` pass on A; CI green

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

## [fable] 2026-12-08 12:59 UTC · decision
Answers Q1 [fable] 2026-12-07 01:45 UTC · For the human (asked at a00397's Gate 1, Fable, 2026-12-07; needed before this story's design, not before a00397): when the fill is truly tens of ms or more away from the setpoint after the first lock (for example a 300 ms backlog after a WASAPI render stall), which is preferred? (a) One short break: the stream re-primes (about 50 to 150 ms of silence, 2 ms fades) and is back at its target latency at once; or (b) no break: the loop works it off at up to 500 ppm (0.5 ms/s, so 300 ms takes 10 minutes of raised latency and a pitch offset of under 1 cent). A bound could also choose by size, for example (b) below 10 ms and (a) above.
Human answer (2026-12-07, recorded by the orchestrator, PR #142): by size. A small offset after the first lock is worked off by the loop with no break; a large one (tens of ms or more) takes one short break, a re-prime, and is back at its target latency at once. Gate 1 fixed the threshold at 10 ms of filtered fill error held for 0.5 s (decision note of 2026-12-08).

## [fable] 2026-12-08 13:00 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at 3af12e4): APPROVE, with the body rewritten and one story split off. No code was run on A for this gate; the evidence is the code on `dev`, the measurements already in this story's notes, and a model of the tracking loop (below).

1. **Basis.** Q1 is answered "by size" and closed. Below the bound the loop works the error off; above it one re-prime.
2. **Bound: 10 ms of filtered fill error `e_f`, held for 0.5 s of loop updates.** Model of `PiLoop` in tracking (SPEC §5.6.3 gains, 349.0 ppm/ms and 21.15 ppm/(ms·s), τ = 1 s, 8 ppm/s, ±500 ppm, 10 ms blocks, one-block `δ` lag, drift +100 ppm, a step D in the fill; script in the gate's scratchpad, table in Requirements). It reproduces SPEC's own figure for the 0.93 ms step (about 28 s; model 29.5 s) and the 8e80f2 observation (more than 583 s for 20 to 40 ms; model 695 to 720 s). Why 10 ms: it is the human's example; it is ten times the largest step the design allows without a rule (0.93 ms post-re-phase) and twenty times TH-10, so no designed transient reaches it; and it is the largest step the loop takes without reaching the clamp (peak `|δ − d|` 385 ppm at 10 ms, so the clamp is free for `|d|` ≤ 115 ppm; at 15 ms the model sits at the clamp for 10.7 s). The cost that stays below the bound is long: 295 s for 5 ms and 630 s for 10 ms until `e_f` stays within ±0.5 ms. A lower bound (3 ms: 164 s) would trade a break for errors nobody hears; the human's answer does not ask for it.
3. **Hold 0.5 s on `e_f`, not on `e`.** `e_f` already has the 1 s low-pass, so one bad block of X ms moves it by X/100. With the hold the model fires 0.5 s after a 300 ms step, 0.71 s after 50 ms, 1.18 s after 20 ms, 2.29 s after 12 ms; 11 ms fires at 2.9 s and 10 ms or less never (the loop pulls `e_f` back). So 10 to 12 ms is a soft edge, stated in SPEC; the unit rows are ±9 ms (never) and ±12 ms (within 3 s).
4. **Mechanism: the existing re-buffer input, in Streaming and Concealing.** `PlcCore` already applies a request in Streaming (2 ms fade, Priming, `R` kept; `rebuffer_from_streaming_keeps_r_and_counts_once`), the Priming exit waits for the target and skips the excess (aligned exit), and `start_streaming` resumes in tracking with the last locked trim and `e_f = 0`. So the change is in `SlotClock` only (`pre_block`, `post_block`, three constants). A backlog costs about one render block plus two fades (the next block exits Priming); a deficit of D costs about D of silence. Both are well under the 50 to 150 ms the question offered.
5. **Counted as `rebuffers`, no new counter.** §5.12 already defines `rebuffers` as leaving Streaming or Concealing for Priming on the re-buffer input, and the skeleton gate, both simulations and the soak read it. A re-buffer with no `underrun` before it is a fill-bound re-prime (the c11f29 request needs Concealing). A fourth counter would touch the telemetry layout, the 1 Hz summary and every reader for no check that needs it.
6. **Spacing 10 s between fill-bound re-primes.** The rule trusts the DLL fill. If the estimate itself is wrong by more than the bound (the residual render-gap limits of §5.6.2: `Ŷ` up to hundreds of ms behind, decaying by 0.81 per second, about 17 s above 10 ms from 400 ms), the skip is limited by `W_low`, the error stays, and without a spacing the rule would fire every 0.5 s. With it: at most one re-prime per 10 s (about three for that case, the last a refill once the estimate is right). Today the same case costs no break but a trim swing. Stated as a limit in SPEC; closed by 3c5627.
7. **Split: before the first lock is story d0e2a9** (blocked by this one). The Gate 2 context note asked for the pre-lock case here or in a separate story. It is separate because before the lock the setpoint is the target in every block, so every pre-lock target rise above the bound would look like a fill error; that needs its own design and probably the human.
8. **Blocker a00397: done on `dev`** (merged 2026-12-07; its render-gap rule and the frames-lost generator are what this story builds on). The `blocked_by` entry is met and no longer holds the story; left in place as history.
9. **3c5627 must be serialized, and comes second.** Order: 2dab45 (PR #145) and 709261 in either order, then 3c5627. `skald block 3c5627 +709261` is set. Reasons: (a) both edit `crates/lanmixer-dsp/src/clock.rs`, `clock/tests.rs`, `tests/clock_sim/render_stall.rs` and `main.rs`, SPEC §5.6.2/§5.6.3 limits, §7 M1 item 5 case counts and the B.1 rows; the code regions differ (`Dll::offer_catch_up` against `SlotClock`), but the counts and the CI grep numbers are sums that a textual merge gets wrong; (b) both prove "logs identical to the base" on the full sim sets, and this story changes the frames-lost rows, so whichever goes second must take its base after the first; (c) 3c5627 still needs 2dab45 and its own Gate 1 and A's `lane:a-load` slot, while this story is ready now; (d) 3c5627's Gate 1 can then use this rule: its residual rows must not cost repeated fill-bound re-primes, and its new irregular sim case should assert `rebuffers == 0`. 709261 does not touch `offer_catch_up`, so it need not wait for PR #145; if #145 merges first, this branch merges `dev` as usual. Note for the merge: PR #145 also edits 3c5627's `blocked_by` line (adds 2dab45), so the two branches conflict on that line; the resolution is the union `["2dab45", "709261", "7e8817"]`.
10. **0ceaa0** (remove the PLC's Streaming re-buffer path) is superseded in part: this story makes the clock request that path again. Note added there.
11. **Machine A step.** The first text asked to suspend the server process. That also stops `lanmixer-net`, and a hold above 50 ms starts a new timeline (§5.4 step 4), so it would not show a backlog at all. The step now suspends only the thread named `lanmixer-wasapi-render`. Agent-run, nothing changed on the machine; the mock client's tone is audible on the output for the run (tell the orchestrator first). 36c322 is named as a confound. The code PR does not wait for a failure of this step to be resolved. No machine C step.
12. **Tags.** `lane:a-load` (the full `clock_sim` set and the `pipeline_sim` release set load every core of A, and the A step needs a quiet machine) and `hw:win-a`. `model:opus` kept. One worker, one PR.
13. **Measure first.** Nothing on `dev` prints the largest `|e_f|` after the first lock over the existing runs, so "no existing run comes near the bound" is an expectation from TH-10 and the windows, not a measurement. The worker measures it before adding the rule and stops if any asserted run exceeds 5 ms.

No question for the human.
