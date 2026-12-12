---
title: "Hold before the first lock on an unseeded session: underrun and 2000 ppm excursion"
status: "done"
rank: 330
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: ["709261", "7fd335"]
assignee: "opus-worker"
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-09T00:59:17Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-08, `dev` at 3f338a4). The first text (filed from c11f29's Gate 1) is replaced. Verdict: **a server rule change for 0.2.1**, with a measurement before it and one investigation item that needs no code (R6). Decisions and the reasoning are in the Gate 1 decision note. **Blocked by 709261** (PR #146: it rewrites the re-buffer request in `SlotClock::pre_block`, which this story extends) **and 7fd335** (PR #148: its `pipeline_sim` harness for silence in 10 ms windows and per-block slot telemetry, and the tone test's gap kinds, which this story's rule changes the reading of). Start from a `dev` that has both.

### Defect

Before the first lock of a bound generation (SPEC §5.6.3 "First lock": a new session, and every output device (re)open) three rules meet:

* the target follows `observed_burst_ms` at once, every block (§5.6.4 "Before the first lock");
* the setpoint is the target in every block, so a rise of the target is a step of the PI error, and the acquisition loop answers it at its 2000 ppm clamp: the fill gains 2 ms per second (§5.6.3);
* there is never a re-buffer before the first lock (§5.5.2), so an underrun resumes at the old fill by the debt-covered rule (check 1).

So a network hold (or a starved sender) before the first lock underruns, raises the target by tens of ms, and leaves the fill that far below it for (rise / 2 ms) seconds. Every later hold of the same size underruns again, because the fill it needs is the target and the stream is not there yet. After the first lock the same case takes one re-buffer (c11f29 D4) and is back at the target at once. A burst seed (§5.6.4, §5.6.5) covers known names only.

Measured:

* `clock_sim` (9a7ea3 worker note below; 48 kHz +100 ppm, 480/480, unseeded, seeds 1 to 20): three 40 ms holds 0.9, 2.4 and 3.9 s after the first Primed block: first lock 20.73 to 21.39 s after the first Primed block (3.40 to 6.71 s without holds; TH-6 is 15 s), `δ` at the clamp 17.49 to 17.92 s, target 26.5 to 63.73 ms, 3 underruns, in 20 of 20 seeds.
* The real server path under load (be2d1b's batches on A, 32 busy loops; 7fd335's Gate 1 note): the test sender's 2 ms naps take about 17 ms, the server sees 17 ms bursts with pauses of 30 to 70 ms. Target 22 to 72 ms within 1 to 3 s, `delta_ppm` -2000 for 21 to 25 samples, 179 underruns in the first 14 s of batch run 213, gaps of 90 to 140 ms in the WAV. This is every tone gap failure under the specified load (batch runs 29 and 129) and 10 over-limit lines in all. The device-loss session test reaches the same state after a reopen (123304, a71b96).

### Change: a re-buffer from Concealing before the first lock (SPEC §5.5.2, *provisional*, Appendix B.1)

R1. **Measure first, before the rule.** Add to the printed output of `clock_sim` and `pipeline_sim`, per run: for every entry into Concealing before the first lock, the deficit `target_frames − fill` in ms, where `fill` is the fill of the last block in which the PI loop updated (R2); and the time `δ` spends at the acquisition clamp. Run the full `clock_sim` set and the `pipeline_sim` release set and keep the logs as the base. Record in a note, per scenario family: the count of pre-lock Concealing entries and the largest deficit. This says which existing runs the rule can touch. **If a loss-free matrix run (which asserts `rebuffers == 0`) has a pre-lock Concealing entry with a deficit of `PRELOCK_REFILL_MS` or more, stop** with a `--kind question` note and the numbers: the constant or the form of the rule is then a decision, not the worker's.

R2. **The rule** (`crates/lanmixer-dsp/src/clock.rs`, `SlotClock::pre_block` step 5, OR-ed with the two requests that exist after 709261). The clock also requests a re-buffer (`PreBlock::rebuffer`) when all of these hold:

* the loop has **not** locked in the bound generation;
* the stream is in **Concealing** at the start of the block (never in Streaming, Priming, Stalled or Idle: the break is already there, the rule adds none);
* the loop has updated at least once since the last Start of Streaming, and `target_frames − fill_last ≥ round(PRELOCK_REFILL_MS × fs_in / 1000)`, where `target_frames` is the applied target of this block (§5.6.4) and `fill_last` is the fill (input frames, at the position the block rendered from) of the last block in which the PI loop updated. New per-slot state: `fill_last` (one f64 and a flag, or an `Option<f64>`), cleared at every Start of Streaming, new generation and output device (re)open.

New constant `PRELOCK_REFILL_MS` = 5.0 (*provisional*). Why 5 ms: with a steady period a hold with an excess of `x` ms over the period raises the pre-lock target by `x` plus the head's growth (`max(2, 1.5·x) − 2`), and underruns when `x` exceeds about 3 ms (the pre-burst fill is `W_low` + 1 ms + the 2 ms head); `x` = 3 ms gives a rise of 5.5 ms. So every hold that underruns raises the target by more than 5 ms, and a deficit below 5 ms is made up by the loop in under 2.5 s. The worker may change the constant or the fill reference if R1 or a measured case needs it; each deviation is a decision note with the numbers.

R3. **Applied by the existing PLC path, unchanged** (`plc.rs`, §5.5.2): in Concealing the debt is dropped, `R` is kept, no frames are discarded, the stream enters Priming and leaves it through the aligned start of Streaming at the current applied target; not while a known final segment is pending. The Start of Streaming is the existing same-session re-prime before a lock (§5.6.3: acquisition, `δ = I` = the last trim, hold and error average from 0). Counted as `rebuffers` after the `underrun` that entered Concealing (§5.12). No change to `plc.rs` or `render.rs` is expected; if one is needed it is a decision note first. If the last trim at the clamp makes the fill overshoot the target by more than 2 ms after such a re-prime, say so with the numbers (starting from 0 or from `d̂` instead is then a proposal in the handoff, not a change here).

R4. **Nothing else changes**: the pre-lock target rule and the lock-hold restart (§5.6.4, §5.6.3), the PI gains, clamps and slew, both DLLs, the two requests after the first lock (c11f29 D4, 709261), every TH-* value. A target rise before the first lock in Streaming with no underrun is still followed at the acquisition clamp (2 ms/s), and a backlog before the first lock (a frames-lost render stall) is still worked off at the clamp: that is d0e2a9, which follows this story. Real-time rules (PLAN §6 item 11): O(1) state per slot, no allocation, lock or blocking.

R5. **Tests.**

* **Unit** (`crates/lanmixer-dsp/src/clock/tests.rs`): the names in Acceptance.
* **`clock_sim`** (new module `tests/clock_sim/prelock_hold.rs`, or in `prelock_stall.rs`; `main.rs`): network holds (`sim::Hold`) before the first lock on an unseeded session (`burst_seed_ns = 0`), placed from the first Primed block of the same seed's run without holds as `prelock_stall.rs` does; 48 kHz +100 ppm, 480/480 unless named; 60 s; seeds 1 to 20. Cases: (H1) one 40 ms hold at 1.0 s; (H2) 40 ms holds at 0.9, 2.4 and 3.9 s (the PR #74 pattern without its render stalls); (H3) holds of 20, 30 and 40 ms at 0.9, 2.4 and 3.9 s (each raises the target again); (H4) H2 at −100 ppm, at 44.1 kHz → 48 kHz and with render blocks 128 and 1024; (H5) one 15 ms hold at 1.0 s (the target rises, no re-buffer is expected: printed with its counts, asserted only for TH-9 and `rebuffers ≤ underrun`). Full set in `full_prelock_hold` (`#[ignore]`, run by the `clock-sim` job's `--ignored`); seed 1 of H2 in the default set as `prelock_hold_40ms_x3`. The printed-only PR #74 row of `full_prelock_render_stall` (holds plus 115 ms stalls) gets the same bounds as H2 and moves to the asserted set. Print a table per case with the before figures (rule off, from the base of R1) next to the after figures.
* **`pipeline_sim`** (the real ingest, PLC and `Mixer` path, with 7fd335's recorded-run harness; default set, new test `prelock_chain_is_bounded`): an unseeded session whose sender delivers like the loaded test sender: 2.7 ms datagrams sent in bursts every 17 ms, with a pause drawn uniformly from 30 to 45 ms (below the 50 ms inter-arrival timer, so no timeline ends) every 100 to 300 ms, from the first datagram, for 30 s, the backlog of a pause sent at once; seeds 1 to 3. Adapt the shape to the harness if needed and say so.
* **No-alloc**: the re-buffer path is already covered (`render_fill_bound_under_no_alloc` from 709261, the c11f29 re-buffer tests); add nothing unless the diff touches `render.rs` or `plc.rs`.

R6. **Investigation, no code: the fill jump with `rebuffers` and `restarts` unchanged.** In batch runs 29, 129 and 271 and regression run 184 the fill is at the target one 1 Hz sample after a chain (run 29: fill 29.8 ms under a target of 61.8 ms, `underrun` 14, then fill 66.7 ms at a target of 66.4 ms, `underrun` 24, `delta_ppm` +460, `rebuffers` 0, `restarts` 0, `timeline_reset` 0). Gate 1's reading, from the code (also Gate 2 of 7fd335): this is a re-prime that the counters do not show by design. `restarts` counts only a same-generation `Reset` that takes effect in Streaming (§5.5.3, §5.12; `plc.rs` `plan.restarted`); `timeline_reset` counts only a timeline forced by `seq`/`frame_index` (§5.4). A stream that is Concealing when its debt passes 50 ms (check 4: Stalled, restart request, `Reset`, Priming) or when the network thread's 50 ms inter-arrival timer ends the timeline (`Reset` handled in Concealing, check 3: Priming) primes to the current target with one `underrun` counted and nothing else. Confirm or refute it in `pipeline_sim`: a second, printed-only cadence of `prelock_chain_is_bounded` with pauses of 30 to 70 ms (rule off and on), listing every Priming entry with its cause (re-buffer, `Reset` in Concealing, Stalled restart) and the counters across it. Put the result in the handoff and as a note on d89766 (the 90 ms start gap with one underrun is the same path by 7fd335's R4). No counter is added here; if the worker finds a Priming entry that none of the three causes explains, that is a defect story with the reproduction.

R7. **SPEC and docs.** §5.5 step 5 and §5.5.2 "Re-buffer" (the third request; "so there is never a re-buffer before the first lock" goes; the "Why" paragraph gains the pre-lock case with its numbers); §5.6.3 ("Acquisition wobble", "First lock", "Target changes before the first lock": a rise that underruns re-buffers; a rise in Streaming is followed at the clamp; "Start of Streaming": the re-prime before a lock now has a caller in normal operation); §5.6.4 "Before the first lock" and "Behaviour"; §5.11 (TH-6 after a pre-lock re-buffer: R8); §5.12 (`rebuffers`: the third cause; before the first lock it follows an `underrun`); §7 M1 item 5 (the new cases and counts; the pre-lock render-stall run's bound (c) `rebuffers == 0` stays for its stall-only cases); Appendix B.1 ("Re-buffer request" row, a new *provisional* "Pre-lock refill" row with the measured numbers). `clock.rs` docs of `PreBlock::rebuffer` and `SlotClock`. `CONTRIBUTING.md` (the `STALLS` paragraph from 7fd335) and the doc comments of `tone_gap_limit` and of `raw_socket_session_writes_the_tone_to_the_wav` (`crates/lanmixer/tests/server_runtime.rs`): a chain before the first lock now ends in a counted re-buffer, which the gap limit's `n` already credits; drop "tens of seconds at its clamp (story dcf2fb)". No change to the test's limits, formula or constants.

R8. **TH-6 after a pre-lock re-buffer.** TH-6 stays "within 15 s of the start of Streaming" and is judged from the first Primed block of the session, as today. The simulations also print the lock time from the last Start of Streaming. No TH-* value changes.

R9. **Machine A.** No loaded batch and no hardware run is needed for the PR: the rule is checked in simulation, and the loaded effect is read from a71b96's batch, which should run on a `dev` with this story merged (orchestrator's ordering; nothing to do here). Optional, agent-run, idle A, nothing on the machine changed: if `manual_device_loss_with_a_bursty_sender` (123304) is on `dev`, one run of it before and after the rule, table in the handoff.

### Out of scope

* A backlog, or any error in Streaming, before the first lock (frames-lost render stall; the 709261 fill bound extended to acquisition): d0e2a9, which is to be blocked by this story.
* Counting the re-primes of R6 in telemetry, and the tone test's rule for them: d89766.
* The off-grid intervals and holds on A's path themselves (315a83, 36c322).
* The render DLL's catch-up limits (3c5627, serialized after this story: both need the simulation logs to match a base).

## Acceptance

- [x] R1 base measurement (before the rule) in a note: per scenario family of the full `clock_sim` set and the `pipeline_sim` release set, the count of pre-lock Concealing entries, the largest `target − fill_last` at one, and the time at the acquisition clamp; no loss-free matrix run has a pre-lock Concealing entry with a deficit of 5 ms or more (else a question note and stop)
- [x] The rule is in `SlotClock::pre_block` as R2 with `PRELOCK_REFILL_MS` = 5.0 (or the worker's measured deviation, as a decision note); `git diff origin/dev --stat` shows no change to `plc.rs` or `render.rs` (or a decision note says why)
- [x] Unit test `prelock_refill_requests_in_concealing_below_the_target`: not locked, Concealing, deficits of 5, 20 and 40 ms: a request in the first Concealing block that sees the deficit; after the Primed block the setpoint is the target, the mode is acquisition, `δ = I` = the last trim, and `fill_last` is cleared
- [x] Unit test `prelock_refill_leaves_small_deficits_and_other_states`: deficits of 0, 2 and 4.9 ms in Concealing: no request; a 40 ms deficit in Streaming, Priming, Stalled and Idle: no request; no request before the loop's first update after a Start of Streaming; a fill 40 ms above the target: no request
- [x] Unit test `prelock_refill_ends_at_the_first_lock`: after the first lock the same state requests only by the c11f29 D4 and 709261 rules (their tests unchanged), and an output device (re)open or a new generation arms the pre-lock rule again
- [x] `clock_sim` `full_prelock_hold`, H1 to H4, seeds 1 to 20, asserted: `rebuffers ≥ 1` and `rebuffers ≤ underrun`; no underrun later than 1 s after the last rise of the applied target; first lock at most 15 s after the first Primed block (TH-6); `δ` at the acquisition clamp for at most 2.0 s more than the same seed's run without holds (today 17.5 to 17.9 s for H2); `reacquires == 0`; TH-9; end target within 0.25 ms of the base run with the same holds. If a bound is missed, the measured worst case goes into a `--kind question` note and the worker stops; the bounds are not the worker's to relax. `prelock_hold_40ms_x3` (seed 1) passes in the default set; the PR #74 row of `full_prelock_render_stall` is asserted with H2's bounds
- [x] H5 (15 ms hold) and the before/after table of every case are printed and in the handoff, with the lock time from the last Start of Streaming and the fill's overshoot after each pre-lock re-prime (R3)
- [x] `pipeline_sim` `prelock_chain_is_bounded` (default set, seeds 1 to 3, pauses 30 to 45 ms): with the rule, no underrun later than 1 s after the last rise of the applied target, `rebuffers ≤ underrun`, the longest silence in 10 ms windows and the counts in the handoff next to the same run with the rule off (which must show the chain: underruns continuing while `δ` is at the clamp); TH-13, TH-14, `render_faults == 0`
- [x] R6: the printed 30 to 70 ms cadence lists every Priming entry with its cause and counters; the handoff says whether the fill jump of runs 29, 129, 184 and 271 is the uncounted Stalled or `Reset`-in-Concealing path, and a note on d89766 carries it
- [x] No regression: the `--nocapture` logs of the full `clock_sim` set, the default sets and the `pipeline_sim` release set are identical to the base of R1 apart from the new columns, the new cases, the PR #74 row and runs that R1 listed as having a pre-lock Concealing entry at or above the bound (each named, with its old and new counts, in the handoff); the loss-free matrix, the c11f29 hold runs (`holds_*`, including "reconnect": its unseeded session 2 still has an underrun) and the 709261 frames-lost cases keep their asserted bounds; `clock-sim` and `pipeline-sim` CI jobs pass
- [x] SPEC §5.5 step 5, §5.5.2, §5.6.3, §5.6.4, §5.11, §5.12, §7 M1 item 5 and Appendix B.1 updated as in R7; `CONTRIBUTING.md` and the two doc comments in `server_runtime.rs` updated; no limit, formula or constant of the tone test changed
- [x] No allocation, lock or blocking added on the render path (the diff of `clock.rs` shows O(1) state only)
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

## Changelog

A network hold in the first seconds of a session from a new client name no longer leaves the stream underrunning for many seconds with the pitch 3.5 cents off: the server now refills its buffer once, as it already did after the first lock.

## [opus-worker] 2026-12-07 03:57 UTC
From 9a7ea3 (opus-worker): the PR #74 pattern in `clock_sim` (`full_prelock_render_stall`, `clock_sim/prelock_stall.rs`, printed only), on dev at f4e93d3 with the a00397 render-gap rule. 48 kHz +100 ppm, capture and render blocks 480, unseeded session (`burst_seed_ns = 0`), 60 s, seeds 1 to 20. Three 40 ms network holds (`sim::Hold`) at 0.9, 2.4 and 3.9 s after the first Primed block, each followed 0.1 s later by a 115 ms render stall (catch-up, overdue blocks 100 µs apart). The run without holds or stalls locks 3.40 to 6.71 s after the first Primed block.

* With the stalls: first lock 20.80 to 21.49 s after the first Primed block (median 21.07 s; 14.78 to 17.79 s later than without), `δ` at the 2000 ppm acquisition clamp for 17.33 to 17.79 s, the target raised from about 26.5 ms to 63.73 ms in every seed (end target +37.08 to +37.58 ms against the run without), 3 Concealing entries and 3 underruns in every seed, 0 re-buffers and re-acquires, TH-9 met (`|δ|`/clamp = 1.000).
* **The same holds without the stalls:** first lock 20.73 to 21.39 s (14.68 to 17.73 s later), `δ` at the clamp 17.49 to 17.92 s, target 63.73 ms, 3 Concealing entries and 3 underruns in every seed.

So the PR #74 outcome is the arrival side: the render stalls add nothing measurable (lock within 0.1 s of the holds-only run). Render stalls alone before the first lock (20 ms to 0.5 s, catch-up) were measured harmless by 9a7ea3: first lock at most 7.05 s, at most 1.46 s later, target unchanged within 0.042 ms, no underrun. The 15 s TH-6 bound is missed by the holds alone in 20 of 20 seeds.

## [fable] 2026-12-08 13:12 UTC
From 7fd335's Gate 1 (Fable, 2026-12-08): evidence from the loaded tone test (be2d1b's batches on A, 32 busy loops, debug). Under that load the test sender's 2 ms naps take about 17 ms, so the server sees a sender in 17 ms bursts with pauses of 30 to 70 ms: the hold-before-the-first-lock case of this story, on the real server path. The session is unseeded (a new name each run).

What the 1 Hz telemetry of the failed attempts shows before the first lock:
* The target follows the bursts at once (22 ms to 42, 57, 62, 72 ms within 1 to 3 samples); `delta_ppm` sits at -2000 and the fill climbs 2 ms per second. Batch run 241: 25 samples at the clamp, fill 22.8 to 71.0 ms under a target of 71.7 ms. Run 213: 21 samples.
* Meanwhile every burst underruns: run 213 counted 179 underruns in its first 14 s (up to 27 a second, `concealing` in five samples in a row); run 271 64 in 3 s; run 29 24 in 6 s. No re-buffer (none before the first lock, SPEC §5.5.2) and no restart.
* The underruns chain into gaps of 90 to 140 ms in the WAV (10 ms windows): 10 over-limit lines (batch 29, 129, 213, 220, 261, 271; regression 26, 129, 184, 247), which is every tone gap failure under the specified load (29 and 129). The table is in 7fd335. Its limit is not raised for this kind.
* Not explained: in runs 29, 129, 184 and 271 the fill is at the target one sample after the chain (29.8 to 66.7 ms, 22.7 to 64.8, 26.1 to 73.5, 31.0 to 71.2) with `rebuffers` and `restarts` unchanged and `delta_ppm` off the -2000 clamp. 2 ms per second cannot do that, so either a path re-primes without a count or the fill estimate moved (an arrival re-phase). Worth settling in this story's simulation, because the tone test counts its breaks from these counters.

The device-loss session test hits the same regime after a reopen, which starts the slot not yet locked (123304, a71b96). The lines are in the session scratchpad (`be2d1b-batch/run-N.log`, `be2d1b-reg/run-N.log`) and may be cleared; the figures above are the record.

## [fable] 2026-12-08 14:07 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at 3f338a4): **ready, as a server rule change for 0.2.1**; one measurement step before the rule (R1) and one no-code investigation item (R6) stay in the same story. Not split: the rule is about 20 lines in `SlotClock::pre_block` plus state, and the rest is tests and SPEC, the size of 709261. Tagged `model:opus`.

Read for this: the notes here; 7fd335 (Gate 1 table, R4 finding), 123304 (branch 2), a71b96, d89766 and d0e2a9 on their branches (PRs #148, #147, #146); c11f29 D4 to D6; SPEC §5.5.2, §5.6.3, §5.6.4, §5.12; `clock.rs` `pre_block`/`post_block`/`start_streaming`, `plc.rs` counting; `be2d1b-batch/run-29.log`. The Gate 1 note of 7fd335 addressed to this story lives on PR #148's branch, not on `dev`; its figures are copied into the Requirements, so the story stands without it.

1. **Cause, from the code.** Before the first lock `pre_block` sets the setpoint to the applied target in every block and never requests a re-buffer (`rebuffer = self.locked_once && ...`). A hold underruns, the late burst raises `observed_burst_ms`, the target steps by the excess plus up to 10 ms of head, the PI error steps by the rise, and the acquisition loop makes it up at 2 ms/s while every hold of the same size underruns again. c11f29 D6 left this alone for scope ("pre-lock behaviour unchanged"), not for a reason against changing it.
2. **Rule chosen: a re-buffer from Concealing before the first lock when the applied target is at least 5 ms above the fill of the loop's last update** (R2). It is c11f29 D4 carried to the pre-lock state. After the lock D4 compares the target with the setpoint; before it the setpoint is the target, so the fill is the reference. Only in Concealing: the break exists already, so the rule adds no break, it makes one break end at the target instead of at the old fill.
3. **Options from the first text, rejected.** A larger pre-lock head: no head covers a 40 ms hold, and it costs every session latency. Holding the target rise before the lock: the stream then keeps a fill that the next hold overruns. A slower acquisition response: the fill stays below the target for longer and the chain gets longer. None removes the chain.
4. **Not a question for the human.** The trade (one longer gap, about the rise, against a chain of underruns and seconds at 3.5 cents) was decided twice already in this direction: c11f29 D4 (re-buffer from Concealing after the lock) and 709261 Q1 ("by size": a large error takes one short break and is back at once). The case that would be a new trade, a break added to a stream that is playing (a target rise or a backlog in Streaming before the lock), is left out here and stays with d0e2a9, whose acceptance already carries that question.
5. **Constant.** 5 ms, derived in R2: every steady-period hold that underruns raises the target by at least about 5.5 ms; below 5 ms the loop needs under 2.5 s. Provisional, and R1 checks it against the existing runs before the rule goes in. The loss-free matrix asserts `rebuffers == 0`; if a start-up underrun there has a deficit of 5 ms or more, the worker stops and asks.
6. **No new failure for readers of the counters.** A pre-lock re-buffer follows an `underrun` in the same break, so any gate that requires `underrun == 0` fails as before and none fails newly on `rebuffers` alone, except checks that assert `rebuffers == 0` while allowing underruns: the worker lists what R1 finds. The tone test's limit (7fd335) credits `restarts + rebuffers` across the gap's bracket, so a chain that now ends in a re-buffer gets the priming term without a change to the test.
7. **The "not explained" fill jump (7fd335's note; orchestrator's input from Gate 2 of 7fd335): it holds, as a reading of the code.** `plc.rs` counts `restarted` only for a same-generation `Reset` that takes effect in Streaming; the Concealing arms say "`underrun` already counted". `ingest.rs` counts `timeline_reset` only for a forced timeline. So a drained stream whose debt passes 50 ms (Stalled, restart request, `Reset`, Priming) or whose timeline the 50 ms inter-arrival timer ends while it is Concealing primes to the current target with one `underrun` and no other count. Run 29's log fits: fill 29.8 ms under 61.8 ms with `underrun` 14, then 66.7 ms at 66.4 ms with `underrun` 24, `delta_ppm` +460 (a fresh acquisition start, not the clamp), `rebuffers` 0, `restarts` 0, `timeline_reset` 0; the sender's worst pause in that attempt was 40.6 ms and the server's own threads were starved too. Not an arrival re-phase and not an uncounted path in the sense of a defect: SPEC §5.5.3 and §5.12 define it so. R6 has the worker confirm it in `pipeline_sim`; the telemetry question (whether such a re-prime should be countable, since the tone test reads its breaks from the counters) belongs to d89766, which found the same path for the 90 ms start gap.
8. **Order on `crates/lanmixer-dsp/src/clock.rs`:** 709261 (PR #146, merging) → **dcf2fb** → 3c5627 → d0e2a9. dcf2fb is blocked by 709261 (same lines of `pre_block`) and by 7fd335 (harness and test wording). 3c5627 changes `Dll::offer_catch_up`, another function, but both stories must show simulation logs identical to a base, so they run one after the other; dcf2fb goes first because its Gate 1 is done and it carries the loaded tone and reopen failures, and 3c5627 is set blocked by dcf2fb here. d0e2a9 builds on this story's pre-lock request and must be blocked by dcf2fb; its file is on PR #146's branch, so that `skald block d0e2a9 +dcf2fb` is the orchestrator's once #146 is on `dev`.
9. **a71b96** (the loaded device-loss batch) should run on a `dev` that has this story: its class (a) is this story's regime, and one batch then shows whether the rule ends it. Its file is on PR #147's branch; not changed here.
10. **Machine C, hardware.** None needed. No loaded batch. The human has no step.

## [opus-worker] 2026-12-08 20:08 UTC
R1 base measurement (before the rule), run on A 2026-12-08, release, `--test-threads=1`. The base tree is the final tree with the pre-lock refill forced off: `SlotClock::new` defaults it off, and `clock_sim`'s `with_prelock_refill` call is forced to false. So the instrumentation is identical and only the rule differs. Logs: scratchpad\hw-dcf2fb\sims\base-*.log (full `clock_sim` set, `clock_sim` default set, `pipeline_sim` release set and default set).

Pre-lock Concealing entries per family (entries / entries with a deficit of 5 ms or more / largest deficit / longest time at the acquisition clamp):
- Loss-free matrix, all 5 scenarios × 16 cells × 20 seeds (1600 runs): 0 entries. Longest at the clamp 0.88 s (48k +100 ppm). **The stop rule is not triggered.**
- Events (burst-step, both pause/resume variants, dropout, jump): 0 entries; at the clamp ≤ 0.11 s.
- c11f29 hold runs (A trace, then quiet, random, capped, capped below the floor): 0 entries; ≤ 0.28 s.
- Reconnect: 0 entries in the reported results, but its printed "without seed" columns for session 2 (unseeded) do have pre-lock underruns: 2 to 5 underruns and 0 re-buffers in 15 of 40 runs. With the rule those runs show 1 underrun and 1 re-buffer.
- Pre-lock render stalls (27 asserted cases, Priming cases, 2 s catch-up, frames-lost): 0 entries. At the clamp ≤ 0.98 s, except frames-lost 55.0 / 58.5 s (backlog, d0e2a9).
- PR #74 row (stalls + holds) and "none + 40ms holds": 60 entries in 20 runs, all ≥ 5 ms; largest 37.70 ms; at the clamp 17.79 / 17.92 s.
- Render stalls (catch-up, frames-lost, irregular): 0 entries; ≤ 0.21 s.
- `pipeline_sim` release set (control, random loss, burst loss, injection, tones, render stalls): 0 entries; ≤ 0.53 s.
- New dcf2fb cases (rule off), entries ≥ 5 ms / largest deficit / at the clamp: H1 20 / 37.71 ms / 17.92 s; H2 60 / 37.70 / 17.92; H3 55 / 31.60 / 17.91; H4 60 each / ≤ 37.82 / up to 19.61; H5 3 of 20 runs / 10.46 / 4.94; pipeline chain 30–45 ms 41 / 27.63 / 13.02; chain 30–70 ms 71 entries (13 ≥ 5 ms) / 31.98 / 7.19.

So the rule can touch only the hold cases and the PR #74 rows; no existing asserted run besides those has a pre-lock Concealing entry.

## [opus-worker] 2026-12-08 20:08 UTC · decision
Worker decision (opus-worker): a test seam `SlotClock::with_prelock_refill(bool)` (builder, default on). Only `clock_sim` calls it (`Config::prelock_refill`), so each pre-lock hold case and the PR #74 row run once without the rule in the same build. This is what lets the acceptance bound "end target within 0.25 ms of the run with the same holds and no rule" be asserted in the test, and what puts the before/after columns side by side. Cost: one bool per slot, read once per block; the server never calls the builder (orchestrator approved, 2026-12-08). `pipeline_sim` cannot reach it through the `Mixer`, so its rule-off figures come from the base build (`SlotClock::new` patched to default off, worktree dcf2fb-base, uncommitted).

## [opus-worker] 2026-12-08 20:08 UTC · question
QUESTION (opus-worker, stopped per the acceptance): H3 misses the bound "δ at the acquisition clamp for at most 2.0 s more than the same seed's run without holds" in 6 of 20 seeds. Every other bound of H1 to H4 passes, in every seed.

H3 = holds of 20, 30 and 40 ms at 0.9, 2.4 and 3.9 s (48k +100 ppm, 480/480, unseeded). Rule on (rule off in brackets):
- Seeds 10, 14, 17, 18, 19: at the clamp 5.95–5.96 s (17.5–17.7), against 0.00–0.01 s without holds. Lock 11.04–11.05 s (20.8–21.2), 8.6 s after the last Start of Streaming. 1 underrun, 1 re-buffer.
- Seed 13: at the clamp 9.50 s (17.91), against 0.23 s without holds. Lock 14.28 s (21.35), 13.34 s after the last Start of Streaming. 1 underrun, 1 re-buffer.
- The 14 passing seeds: at the clamp about 1.44 s, lock about 7.0 s, 2 underruns, 2 re-buffers.

Cause, from the numbers: in each failing seed the last target rise (3.94 s, the 40 ms hold) comes 1.52 s after the last underrun (3.03 s in seed 13). So the later hold or holds raised the target while the stream was in **Streaming**, with no underrun: the first re-buffer had already refilled to a target that covers 30 ms but not 40 ms of hold. That rise is followed at the acquisition clamp, 2 ms/s, which is R4's unchanged case: "a target rise before the first lock in Streaming with no underrun is still followed at the acquisition clamp". The story leaves a break added to a playing stream to d0e2a9. The other H3 bounds pass: TH-6 ≤ 14.28 s, no underrun after the last rise, end target equal to the rule-off run, TH-9, no re-acquire.

H5 (printed only) shows the same: a 15 ms hold that does not underrun (17 of 20 seeds) keeps δ at the clamp for 4.5–4.9 s with or without the rule.

The bounds are not mine to relax, so I stopped. Options as I see them:
(a) Keep the rule. Apply the clamp bound only where every rise underran (H1, H2, H4), or measure the clamp time only up to the last pre-lock re-prime, and print H3 with the bound named as R4/d0e2a9's case.
(b) Decide now the d0e2a9 question for this case: a pre-lock rise in Streaming of 5 ms or more also re-buffers, which adds a break to a playing stream.
(c) Raise H3's clamp allowance to about 10 s.

Nothing else blocks. The rest of the run is in the handoff draft: H1/H2/H4 pass in 20/20 seeds; the PR #74 row passes in 20/20 seeds; pipeline chain 30–45 ms passes in 3/3 seeds; the regression diff is clean.

## [orchestrator] 2026-12-08 20:09 UTC · decision
Orchestrator decision on the H3 question (relayed by opus-worker, quoted): "Orchestrator decision on the H3 question: option (a). Option (b) is d0e2a9's question for the human: re-buffering a playing stream adds a break, so it is not decided here. Option (c) would hide the residual." Instructions: keep the rule; assert the clamp bound (+2.0 s) for H1, H2, H4 and the PR #74 row, every seed; for H3 print the clamp time, keep every other H3 bound asserted, and assert that any seed over the +2.0 s allowance has its last target rise with no underrun after the last pre-lock re-prime (the d0e2a9 regime), printing the failing seeds as residual rows; state the residual in SPEC with the H3 numbers; note it on d0e2a9.

## [orchestrator] 2026-12-08 20:09 UTC · decision
Answers Q1 [opus-worker] 2026-12-08 20:08 UTC · QUESTION (opus-worker, stopped per the acceptance): H3 misses the bound "δ at the acquisition clamp for at most 2.0 s more than the same seed's run without holds" in 6 of 20 seeds. Every other bound of H1 to H4 passes, in every seed.
Option (a), see the orchestrator's decision note: keep the rule, assert the clamp bound on H1, H2, H4 and the PR #74 row; H3 prints the clamp time and asserts that any seed over the allowance has its last target rise in Streaming with no underrun after the last pre-lock re-prime (the d0e2a9 regime).

## [opus-worker] 2026-12-08 20:21 UTC · handoff
Handoff (opus-worker, Opus 5.5), 2026-12-08. All runs on A, release, `--test-threads=1`. Logs: scratchpad\hw-dcf2fb\sims.
- `base-*.log`: the final tree with the rule forced off (`SlotClock::new` default off, and `clock_sim`'s builder call forced to false).
- `final-*.log`: the committed tree.

**Files**
- `crates/lanmixer-dsp/src/clock.rs`:
  - `PRELOCK_REFILL_MS` = 5.0.
  - `SlotClock` gains `fill_last: Option<f64>` and `prelock_refill: bool`.
  - The third request is in `pre_block` step 5, OR-ed with the c11f29 D4 and 709261 requests.
  - `fill_last` is set at every loop update and cleared at every Start of Streaming, new generation, `fs_in` change and device reopen.
  - Docs updated: module rulings, `PreBlock::rebuffer`, `SlotClock`.
  - No change to `plc.rs` or `render.rs`. O(1) state only; no allocation, lock or blocking.
- **Test seam** (decision note): `SlotClock::with_prelock_refill(bool)`, a builder that defaults to on. Only `clock_sim` uses it (`Config::prelock_refill`), for the rule-off run of each pre-lock hold case and of the PR #74 row. The doc comment says it is a test seam.
- `crates/lanmixer-dsp/src/clock/tests.rs`:
  - New: `prelock_refill_requests_in_concealing_below_the_target`, `prelock_refill_leaves_small_deficits_and_other_states`, `prelock_refill_ends_at_the_first_lock`, `prelock_refill_can_be_turned_off`.
  - **Changed existing test (for Gate 2):** `concealing_requests_a_rebuffer_while_the_setpoint_lags_by_1_ms`. Its first block asserted "no re-buffer before the first lock". It now asserts that a 1 ms rise in Concealing before the lock gives no request and a 10.5 ms rise does (the pre-lock refill). Its after-lock parts (c11f29 D4) are unchanged, and so are the 709261 tests.
- `clock_sim`:
  - `scenarios.rs`: `Stats::prelock_deficits_ms` and `Stats::acq_clamp_s`.
  - `report.rs`: `prelock_entries`. It is printed after the largest-|e_f| table in every report; this is the R1 instrumentation, also shared with `pipeline_sim`.
  - `sim.rs`: `Config::prelock_refill`.
  - New `prelock_hold.rs`: H1–H5, rule on and off, plus the residual table.
  - `prelock_stall.rs`: the PR #74 row is asserted with H2's bounds (`hold_bounds`).
  - `main.rs`: `prelock_hold_40ms_x3` (default set) and `full_prelock_hold` (`#[ignore]`, run by the `clock-sim` job).
- **Second changed existing test (for Gate 2):** `render_continuity::th14_dc_across_scenarios`.
  - Its first scenario stalls the sender for 30 ms before the lock and requires a `Resumed` cause, so the resume fade-in is covered.
  - With the rule that stall now re-buffers (`[Reset, Primed, LowWatermark, Rebuffer, Primed, ...]`).
  - Fix: the test now holds the burst word across the stall (`burst_override`, already used by `render_scenarios`), so the target does not rise and the stream resumes by the debt-covered rule.
  - The TH-14 checks themselves are unchanged.
- `pipeline_sim`: new `prelock_chain.rs`, test `prelock_chain_is_bounded` in the default set.
  - The sender is 17 ms naps modelled as `Hold`s, so each nap's datagrams arrive as one burst.
  - The shape is adapted to the harness: capture blocks of 128 frames (2.7 ms datagrams), render 480, unseeded, 30 s.
- Docs: SPEC §5.5 step 5, §5.5.2 (third cause and "Why"), §5.6.3 (acquisition wobble, first lock, target changes before the lock, Start of Streaming), §5.6.4 (before the first lock, the residual, behaviour), §5.11 (TH-6 after a pre-lock re-buffer), §5.12, §7 M1 item 5 (PR #74 row, pre-lock hold run, pre-lock chain), and B.1 (re-buffer row, new "Pre-lock refill" row). Also `CONTRIBUTING.md` (the STALLS paragraph) and two doc comments in `server_runtime.rs`. No limit, formula or constant of the tone test changed.

**R1 (base):** no run outside the hold cases has a pre-lock Concealing entry, so the stop rule is not triggered. Figures in the R1 note:
- the 1600 loss-free matrix runs: 0;
- events, the c11f29 holds, every render stall, the whole `pipeline_sim` release set: 0;
- the holds-only and PR #74 rows: 60 entries, all 5 ms or more, largest 37.70 ms.

**Pre-lock hold run (20 seeds per case; rule off → on):**

| Case | Lock max (s) | At clamp max (s) | Underruns | Re-buffers | Max deficit (ms) |
|---|---|---|---|---|---|
| H1 | 21.46 → 6.81 | 17.92 → 0.23 | 1 → 1 | 0 → 1 | 37.71 |
| H2 | 21.39 → 6.81 | 17.92 → 0.23 | 3 → 1 | 0 → 1 | 37.70 |
| H3 | 21.35 → 14.28 | 17.91 → 9.50 | 3 → 2 | 0 → 1–2 | 31.60 → 24.66 |
| H4 −100 ppm | 23.09 → 5.80 | 19.61 → 0.02 | 3 → 1 | 0 → 1 | – |
| H4 44.1 kHz | 20.93 → 6.33 | 17.43 → 0.23 | 3 → 1 | 0 → 1 | – |
| H4 render 128 | 21.22 → 6.15 | 17.68 → 0.12 | 3 → 1 | 0 → 1 | – |
| H4 render 1024 | 21.48 → 6.57 | 17.90 → 0.13 | 3 → 1 | 0 → 1 | – |
| H5 | 8.46 → 8.33 | 4.94 → 4.72 | – | 0 → 1 in 3 of 20 seeds | – |

- Every H4 variant passes in 20/20 seeds.
- In every case the end target equals the rule-off run; TH-9 holds; reacquires 0.
- Lock from the last Start of Streaming: at most 5.85 s (H1, H2, H4) and 13.34 s (H3).
- Fill overshoot after a pre-lock re-prime (R3): at most 0.320 ms, well under 2 ms.
- H5: the other 17 seeds do not underrun; the target rise in Streaming is followed at the clamp for 4.5–4.7 s, as before.
- **H3 decision (orchestrator, option (a)):** 6 of 20 seeds go over the +2.0 s allowance against the run without holds:
  - seeds 10, 14, 17, 18, 19: 5.95–5.96 s at the clamp, lock 11.05 s;
  - seed 13: 9.50 s at the clamp, lock 14.28 s.
  In each, the last rise (the 40 ms hold, 3.94 s) comes in Streaming after the last pre-lock re-prime, with no underrun after it. That is R4's unchanged case, left to d0e2a9.
  - H3 now prints its clamp time and asserts "over the allowance only by a rise in Streaming after the last re-prime". The six seeds are printed as residual rows.
  - All other H3 bounds stay asserted and pass.
  - The bound is measured against the same seed's run without holds, as the acceptance says.
  - Noted on d0e2a9 with the seeds. SPEC §5.6.4 states the residual.
- PR #74 row with H2's bounds: 20/20 pass; lock median 5.12 s, max 6.81 s; at the clamp at most 0.23 s; 1 underrun and 1 re-buffer.

**pipeline_sim chain (pauses 30–45 ms, seeds 1–3), rule off (base) / on:**
- underruns 12, 13, 16 / 1, 1, 1; of those, while `δ` was at the clamp: 10, 12, 15 / 0. This is the chain the acceptance asks the rule-off run to show.
- rebuffers 0 / 1 per seed; restarts 0; timeline_reset 0.
- at the clamp 13.02, 12.97, 12.92 / 1.73, 1.81, 2.71 s.
- lock 16.24, 15.66, 15.64 / 14.61, 15.57, 11.90 s. Seed 2 is still 0.57 s over TH-6, which is not asserted here.
- last underrun minus last target rise: base 4.22 and 5.95 s in seeds 2 and 3 (they fail the bound); with the rule ≤ −0.14 s.
- longest silence (10 ms windows): 20, 20, 20 / 50, 50, 40 ms.
- TH-13 |out|/ceiling 0.518; TH-14 step 0.00521 (equal to its bound, by design); level step 1; render_faults 0. Passes with the rule.

**R6 (pauses 30–70 ms):** every Priming entry is a re-buffer, a `Reset` in Concealing (16–26 per seed), or a restart in Streaming (29–44). There is no Stalled restart and no other cause. A `Reset` in Concealing counts only `underrun`, and the fill is on the target 1 s later. So the fill jump of runs 29, 129, 184 and 271 is the uncounted `Reset`-in-Concealing path, not the Stalled one (the inter-arrival timer ends the timeline first). Noted on d89766.

**Regression:** final against base:
- `pipeline_sim` release set: identical.
- `clock_sim` full set and default sets: only the new sections and these changed:
  - the PR #74 and holds-only rows (now 1 underrun and 1 re-buffer per run instead of 3 underruns);
  - the reconnect run's printed "without seed" columns: session 2 underruns 2–5 → 1 and rebuffers 0 → 1, in 15 of 40 runs;
  - the summary and failure sections that list them.
- The loss-free matrix, the c11f29 holds (including reconnect: session 2 still has an underrun) and the 709261 frames-lost cases are unchanged and pass.

**Checks on A:** fmt clean; clippy `-D warnings` clean; doc `-D warnings` clean; `cargo test --workspace --locked` passes (every target, 0 failures; after the `render_continuity` fix above). The final sim sets all pass:

| Set | Time |
|---|---|
| `clock_sim` full | 19 s |
| `clock_sim` default | 6 s |
| `pipeline_sim` release | 41 s |
| `pipeline_sim` default | 5 s |

**Not done:** the CI ticks (items 10 and 13 wait for CI); the optional R9 device-loss run was skipped.

## [fable] 2026-12-08 20:27 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #151, head 647a14e: APPROVE, conditional on CI. No blocking findings.

**Tests the reviewer ran:** `cargo test -p lanmixer-dsp --release` passes 250 unit tests, the `clock_sim` default set (25), the `pipeline_sim` default set (10) and `render_continuity` (17).

**Checked and sound:**
- The rule matches R2 and is exclusive with the post-lock requests. It is RT-safe: one `Option<f64>` and one bool.
- `fill_last` is cleared at Start of Streaming, a new generation, a device open and an `fs_in` change.
- A stale value is harmless.
- Concealing is entered only by the low watermark, so `rebuffers ≤ underrun` holds by construction.
- The 709261 spacing is not consumed by a pre-lock re-buffer, and there is no re-buffer loop.
- **H3 allowance reference:** "same seed without holds" is correct.
- **The H3 residual assert:** it discriminates by cause.
- **SPEC §5.6.4:** states the residual honestly.
- **The two changed tests** (`concealing_requests_a_rebuffer_while_the_setpoint_lags_by_1_ms` and `th14_dc_across_scenarios`): neither is weakened.
- **The `with_prelock_refill` seam:** acceptable.
- **R6:** confirmed in the simulation.
- **Regression:** confirmed from the logs. The base run fails exactly `full_prelock_hold` and `full_prelock_render_stall`.

**Non-blocking findings:**
- Finding 5 was fixed by the orchestrator: SPEC §7 M1 item 5 now says seed 2's 15.57 s first lock is over TH-6, and why.
- Findings 1 to 4, 6 and 7 are filed as a triage story:
  1. The H3 residual check has no size bound.
  2. Make `with_prelock_refill` `#[doc(hidden)]` and name it in B.1.
  3. The handoff's "not the Stalled one" holds for the simulation only. For the loaded runs it is an inference; the d89766 note is correctly scoped.
  4. `CONTRIBUTING.md:218-223` and `server_runtime.rs:378-381` state a loaded-run outcome as fact. a71b96's batch should confirm it.
  6. The `fill_last` clear on an `fs_in` change has no unit assertion.
  7. Re-wrap the long added SPEC lines.

## [orchestrator] 2026-12-08 20:36 UTC · decision
CI green on Ubuntu and Windows for e11b918 (PR #151): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok. The log part of the no-regression item was verified by Gate 2.

## [opus-worker] 2026-12-09 00:51 UTC
a71b96's loaded batch on A (2026-12-08 22:04 to 2026-12-09 00:47 UTC; `dev` at f0efa7f, which contains PRs #147, #150, #151 and #153, no code difference; debug test binary `server_runtime-4384131be301c06f`, sha256 b8d97ff3b70992ce in every block; 32 busy loops, CPU 100 % with them; 300 whole-binary runs with every test on, 3 blocks of 100, 30.5 to 32.5 s per run, median service passes at the reopen 98 to 99).

**Q-A (the session test after an on-time reopen): the regime did not occur, so the batch says nothing about the pre-lock refill in the real path.** No (a1) and no (a2) line: not one of the 300 `REOPEN a_session_survives_device_loss_and_reopen` lines has a sample after the reopen that is not Streaming. The stimulus was missing: the test sender paused 10 ms or more in only 6 of the 300 loss windows (worst 35.6 ms, none of 50 ms), where be2d1b's sender was starved into about 17 ms naps; the monitor overshot 10 ms or more in 6 (worst 38.1 ms). Streaming again after the loss: median 1998.5 ms, at most 2009.2 ms.

| | runs | failed | 4 s or more | lines with one non-Streaming sample after the reopen | two or more | Streaming at ±2000 ppm with fill 5 ms or more below target |
|---|---|---|---|---|---|---|
| a71b96 block 1 | 100 | 0 | 0 | 0 | 0 | 1 (largest deficit 7.5 ms) |
| a71b96 block 2 | 100 | 0 | 0 | 0 | 0 | 3 (12.0 ms) |
| a71b96 block 3 | 100 | 0 | 0 | 0 | 0 | 4 (8.2 ms) |
| be2d1b batch | 300 | 1 | - | 6 other sequences than "Priming, Streaming, Streaming" | 3 | - |
| be2d1b regression | 250 | 4 (1 by the old sampling rule) | - | 18 other sequences | - | - |

0 in 300 at be2d1b's rate of 3 chains in 300 has a probability of about 5 %, but here the reason is plain: the load no longer starves the test sender (be2d1b's blocks ran 40 to 78 s per run, these 30 to 33 s on the same 32-loop recipe). The evidence the story asked for (an (a1) line: a counted re-buffer, then Streaming) does not exist.

**Q-B (the tone test, the sentences of `CONTRIBUTING.md` and `tone_gap_limit`): refuted by a71b96 R5's criterion, with a qualification.**
* Positive evidence: 51 attempts (19, 18, 14 per block) with `rebuffers` of 1 or more under a sender pause or monitor overshoot of 10 ms or more had a gap of kind `restart (n)` (41 × n 1, 8 × n 2, 2 × n 3) within its limit: gaps 10 to 100 ms against limits 117.4 to 618.7 ms (largest ratio 0.69).
* Against: 2 over-limit gaps of kind `chain` in block 1, with no starved sender: run 2 (`longest gap 110 ms ... (limit 80.0 ms)`, `underrun 267, rebuffers 2, restarts 0`, `gap kind chain (48 underruns), n 0`; sender worst 14.0 ms, monitor 13.9 ms) and run 21 (`longest gap 90 ms ... (limit 80.0 ms)`, `underrun 53, rebuffers 0`, `gap kind chain (18 underruns)`; sender and monitor worst 6.2 ms). Both followed a render-side fill jump after 7 to 15 s near the target; in run 2 the chain ran for about 10 s with `rebuffers` still after a first re-buffer. They are not the "chain before the first lock under a starved sender" the sentences name, but they show that over-limit chains still occur, so the sentence that lists the kinds of over-limit gap is not complete. Filed as 10ae96 with the records (also run 7, a gate miss "with no host stall" on the same fill jumps).

## [orchestrator] 2026-12-09 00:59 UTC
From a71b96's Gate 2: run 124 (block 2) is a disguised chain like run 2 (216 gaps, 2 re-buffers, passed under the `restart (1)` limit). The 51 "restart within limit" attempts are 50 plus that one; the chain after a re-buffer (over-limit or hidden) occurred in 2 of 300 runs (2, 124); with run 21's over-limit chain, 3 of 300. See 10ae96.
