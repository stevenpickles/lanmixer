---
title: "Triage: the underrun chain after a fill-bound re-prime on a wrong fill reading, reproduced in clock_sim or not (a71b96 runs 2, 124)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-09T00:50:21Z"
updated_at: "2026-12-09T01:21:56Z"
---
## Requirements

*Gate 1 (Fable, 2026-12-08). Scope per the orchestrator's decision note below: a bounded triage of part (a) only, the underrun chain after a re-buffer in a71b96 runs 2 and 124. Parts (b) and (c) are split off (see the Gate 1 decision note for the ids). No hardware is needed: every step runs in `clock_sim` on any machine, and nothing here waits for machine C or a human.*

### What the records and the code say (traced at Gate 1, not yet measured)

1. **The chain is the cost of a fill-bound re-prime on a wrong fill reading.** SPEC §5.6.3 "Fill bound", Limits (2), already names the path: "The rule trusts the DLL fill. An estimator error above the bound that lasts longer than the hold ... costs a re-prime that the skip cannot complete (it is limited by `W_low`), and one more per 10 s while it lasts". The records fit it:
   * Run 124, 0.6 s after the gap: Streaming, `rebuffers` 1, fill 64.3 ms against a setpoint of 38.2 ms. A Primed block skips `min(fill − target, avail − W_low)` (`plc::prime_skip`), so a fill 26 ms above the target right after a re-prime means the ring held at most `W_low + (fill − target − 26 ms)`: the DLL fill (`SlotClock::fill_ms`, `Ŵ(t) − (R + φ + ρ·(Ŷ(t) − Y))`) was at least 26 ms above what the ring held, and the skip left the ring at `W_low` (about 12 to 13 ms at B = 480).
   * Run 2, Streaming samples after the first re-buffer: 36.70, 23.12 and 16.37 ms at 3 s steps. With the ring at about 8 ms the excess falls by 0.53 and 0.56 per 3 s; the DLL's steady gain gives 0.81 per second, 0.53 per 3 s (SPEC Limits (2)). Extrapolated back to the re-prime the excess is about 48 ms, the length of the longest render callback (49.1 ms). The Concealing samples read higher because `pre_block` uses `R` without the debt. These are 1 Hz samples, so this is a fit, not a measurement.
   * A ring at `W_low` underruns in every arrival gap, and nothing ends it: a resume (`Cause::Resumed`) does not re-prime; the c11f29 refill needs `target − setpoint ≥ 1 ms`, and the re-prime put the setpoint on the target (`SlotClock::start_streaming`); the fill bound may not ask again for `FILL_REPRIME_SPACING_S` (`clock.rs`, `fill_bound` in `pre_block`). By then the reading has decayed onto the ring, `e_f` is below −10 ms, and the second re-prime waits in Priming for the target. That is the 10 s and the exact end.
2. **Where the wrong reading comes from is not known.** A phase set late by about a whole stall, with the decay of the steady gain (so `n` kept), is what the close of a render-gap catch-up does (`Dll::offer_catch_up`: "sets the phase from the best point collected since the gap (no loop step, `n` and `T` unchanged)"), and the 3c5627 limits G1 to G3 (SPEC §5.6.2) are closes on a late point. That path needs two block timestamps `RENDER_GAP_NS` (100 ms) or more apart. The driver records of runs 2 and 124 show no single delay that long (run 2: file write 44.1 ms, then 82 ms later a render callback of 49.1 ms; run 124: wake 37.3 ms, 0.74 s later a callback of 57.3 ms with a 26.6 ms write straight after), but the driver has an unrecorded window (`mock/engine.rs`, `wall_thread`). In the Live phase a window's best point is late only if every point in the window is late, and a loop step moves the phase by about 2 % of the error, so by this reading a stall below 100 ms that is caught up back to back cannot shift `Ŷ` by tens of ms. The triage tests exactly this.
3. **Runs 7 and 21 show the same reading error before the lock** (run 21: +52 ms in one sample, then −20 ms/s while the ±2000 ppm clamp can remove 2 ms/s). That is part (b)'s story; it depends on this one's result.

### R1. The reproduction: `clock_sim`, new module `rebuffer_chain.rs`

Add `crates/lanmixer-dsp/tests/clock_sim/rebuffer_chain.rs` (and its `mod` line and doc paragraph in `clock_sim/main.rs`), built from the existing parts: `scenarios::matrix_config(Drift::Plus100, 48, 480, seed)` (48 kHz, +100 ppm, capture 48 frames as the tone sender's 1 ms datagrams, render 480 as the WAV sink), `Config::holds` (`sim::Hold`) for the sender burst, `Config::render_stalls` (`sim::RenderStall` with `StallPattern::CatchUp { spacing_ns: 100_000 }` or `CatchUpPause`) for the driver. 60 s per run, the first disturbance at 30 s (`render_stall::STALL_AT_S`); every run asserts `locked_once` at 30 s. No production code changes for R1 and R2; the sim may gain fields in `sim::Blk`.

Cases (name each; seeds 1 to 20 in the full set):

* **Base** (the orchestrator's case): one 50 ms stall caught up back to back, one 16 ms hold. Hold start relative to the stall start: none, −0.2 s, 0 s, +0.3 s (4 cells).
* **Length sweep** across `RENDER_GAP_NS`: stalls of 30, 60, 99, 100 and 115 ms with the hold at 0 s (5 cells).
* **Run 2 pattern**: a 44 ms stall, a 49 ms stall starting 82 ms after the first ends, a 16 ms hold at the first stall (1 cell).
* **Run 124 pattern**: a 37 ms stall; 0.74 s later a 57 ms stall with a 27 ms pause after 1 overdue block (`CatchUpPause`); holds of 12, 16, 12 and 12 ms 0.2 s apart from the first stall (1 cell).
* **Unrecorded gap**: stalls of 100 and 115 ms at 100 µs spacing with one pause of 27, 45 or 49 ms after 1, 2 or 5 overdue blocks (18 cells), each with a 16 ms hold at 0 s. These are short pauses (below `pause_len`, 50 ms at 480) in a fast catch-up after a render gap, which the 3c5627 cases (slow catch-ups at 8000 and 1500 µs) do not cover.

Counted per run, printed as one fixed-width table row (the `report.rs` style), with `t_rb` the time of the first block with `Blk::rebuffered` at or after 30 s (or the end of the last catch-up if there is none):

| Column | Meaning |
| :-- | :-- |
| `u_pre` | blocks with `Blk::underrun` from 30 s to `t_rb` |
| `u_chain` | blocks with `Blk::underrun` in `(t_rb, t_rb + 10 s]` |
| `rb`, cause, `rb_gap` | re-buffers from 30 s; for each, fill bound (`SlotClock::fill_bound_hold_s() ≥ FILL_BOUND_HOLD_S` in the block that requested it) or refill; time from the first to the second, s |
| `yhat` | largest `|Blk::yhat_err|` later than `render_stall::POINT_AGAIN_S` after the last catch-up ends, ms; and how long it stays above `FILL_BOUND_MS` |
| `read_err` | the DLL fill minus the ring fill `W − (R + φ)`, ms, as the minimum over each 0.1 s of Streaming blocks (the minimum removes the arrival sawtooth): its largest value after the last catch-up ends, and its value at the first Primed block after `t_rb` |
| `clip` | at each Primed block after a re-buffer: `fill − target`, `avail − W_low`, and whether `prime_skip` returned the second |
| `ring` | `Blk::raw_above_wlow` at the first Streaming block after that Primed block, ms |

### R2. The consequence alone, from a known estimator error

One more case, so that the chain's mechanism is measured even if R1 finds no origin: the 3c5627 limit G2 as SPEC §5.6.2 gives it (a 0.4 s stall, render 480 at 9400 µs, a 45 ms pause after 26 overdue blocks; 20 of 20 seeds close the window late), with the R1 columns. It is printed, not asserted (a known limit). It answers: is the skip clipped at `W_low`, is the ring at `W_low` after the Primed block, how many underruns per second follow, and do they end at the next fill-bound re-prime.

### R3. The decision rule

* **Healthy** (asserted where it holds): `u_chain ≤ 2`; `yhat ≤ render_stall::YHAT_BOUND_MS` (0.25 ms); no fill-bound re-prime in a catch-up case (the existing rule of `render_stall.rs`: a catch-up moves no device line); `read_err` within ±1 ms after the last catch-up ends.
* **Reproduced**: any R1 cell and seed with `u_chain ≥ 20` after a fill-bound re-prime whose skip was clipped (`clip`) with `read_err ≥ FILL_BOUND_MS` at the Primed block. The records had 260 and 208 underruns in the 10 s.
* A cell with `u_chain` from 3 to 19, or one that fails a healthy bound some other way, is a finding of its own: report it, and file it if it is not the same mechanism.

Then:

* **Reproduced in R1.** Name the origin (which rule set the late phase, in which block, from which points) in a decision note with the table. Part (a) is then a release blocker for 0.2.1. Fix it in this PR only if the fix is small: at most about 40 changed lines in `clock.rs`, `plc.rs` or `render.rs`, no new stream state, every asserted case of `clock_sim` and `pipeline_sim` unchanged, and the SPEC text below updated. A change to what an ordinary Primed block skips (`prime_skip` for every start of Streaming) is not small. Otherwise file the fix as a story tagged `release:0.2.1` with the failing cells named, and stop.
* **Not reproduced in R1, R2 confirms the chain.** Record both tables. The origin is then outside what the sim models (the driver's unrecorded window, or the runtime around the DSP). Part (a) leaves 0.2.1: remove this story's `release:0.2.1` tag, and file one follow-up (not tagged for 0.2.1) that carries R2's measurement and the two candidates below to a Gate 1 of its own. Say in the handoff that SPEC Limits (2) costs about 25 underruns a second for the spacing when it is hit, so the orchestrator can put the release question to the human with a number.
* **Not reproduced, and R2 shows no chain.** The reading of the records above is wrong. Record the tables and what the sim lacks; (a) leaves 0.2.1 and the records stay here for the next loaded batch.

Fix candidates for the consequence, named for whoever takes it, not decided here: (1) on a re-prime requested by the fill bound, limit the skip so that the ring keeps `target_frames` (`avail − target_frames` in place of `avail − W_low`): an honest backlog is skipped as now, a reading above the ring is not; (2) treat a skip clipped by more than `FILL_BOUND_MS` as proof that the reading is wrong, and in Concealing after it allow a refill without waiting for the spacing. Either needs the frames-lost cases of `render_stall.rs` (one re-prime, fill on the target 5 s later) to hold.

### R4. Text to update

* `clock_sim/main.rs` module doc: the new runs and which are in the default run.
* SPEC §5.6.3 "Fill bound", Limits (2): the measured cost (underruns per second while the ring sits at `W_low`, and for how long), from R2; with a fix, the new behaviour and the "Measured" figures.
* SPEC §5.6.2 only if R1 finds a new late close (a limit paragraph in the style of G1 to G3) or a fix changes a rule; Appendix B.1 rows "Fill bound" and "Render gap" the same way; the list of `clock_sim` runs near SPEC line 4477.
* With a fix that users can hear: a `## Changelog` section in this story.

## Acceptance

- [ ] `crates/lanmixer-dsp/tests/clock_sim/rebuffer_chain.rs` exists with the R1 cases (29 cells) and the R2 case, each named; no file outside `crates/lanmixer-dsp/tests/clock_sim/` changes unless a fix is made
- [ ] Default run: `cargo test --locked -p lanmixer-dsp --test clock_sim rebuffer_chain` runs seed 1 of the base case with the hold at 0 s (test `rebuffer_chain_50ms_stall_16ms_hold`) and prints its row; it asserts `locked_once` at 30 s and the healthy bounds of R3, or, if that cell reproduces and is not fixed here, it is printed only and the follow-up's id is in its doc comment
- [ ] Full set: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_rebuffer_chain` runs seeds 1 to 20 of all 29 cells and of R2 and prints the table with the columns of R1 (`u_pre`, `u_chain`, `rb` with cause and `rb_gap`, `yhat`, `read_err`, `clip`, `ring`); the `clock-sim` CI job picks it up (it runs every ignored test of the target)
- [ ] Every cell that meets the healthy bounds in all 20 seeds asserts them: `u_chain ≤ 2`, `yhat ≤ 0.25 ms`, no fill-bound re-prime, `read_err` within ±1 ms
- [ ] A decision note (`--kind decision`) gives the outcome as one of the three branches of R3, with the full table pasted, the worst cell and seed, and for R2 the four answers (skip clipped, ring at `W_low`, underruns per second, end at the next fill-bound re-prime)
- [ ] If reproduced in R1: the origin is named down to the rule and block, and either the fix is in this PR (within R3's size limit, the reproducing cells then assert the healthy bounds, a before/after table is in the note, and `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored` and the `pipeline-sim` job pass with no asserted case changed) or a fix story tagged `release:0.2.1` is filed with the failing cells and this story is noted as blocking the release
- [ ] If not reproduced in R1: this story's `release:0.2.1` tag is removed, the follow-up of R3 is filed (not tagged `release:0.2.1`) and its id is in the closing note
- [ ] SPEC and the `clock_sim/main.rs` doc are updated as R4 says for the branch taken; SPEC Limits (2) carries the measured cost in every branch where R2 shows the chain
- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` pass; no production code change in the two "not reproduced" branches
- [ ] No hardware step: nothing in this story runs on a device or needs machine C or a human

## Records (a71b96 loaded batch; the story as filed)

Found in a71b96's loaded batch on A (2026-12-08, `dev` at f0efa7f, debug test binary, 32 busy loops, block 1 valid: 32.5 s per run, median service passes 99). 3 of 300 runs failed `raw_socket_session_writes_the_tone_to_the_wav` (runs 2, 7 and 21 of `a71b96-batch`), none of them with a starved sender (sender worst pause 14.0, 15.3 and 6.2 ms; monitor worst 13.9, 7.1 and 6.2 ms). In all three the stream had been Streaming near its target for 7 to 15 s when the fill jumped (render side late), and the test failed on what followed. No open story covers it: d0e2a9 is the pre-lock frames-lost backlog at the acquisition clamp (it may be part of runs 7 and 21), d89766 the 90 ms gap at the start of the tone.

**Run 2: an underrun chain of about 260 underruns over 10 s after a re-buffer, with `rebuffers` still** (gap 110 ms, limit 80 ms, gap kind `chain (48 underruns)`, n 0). 1 Hz samples from the test's telemetry log (state, fill, target, burst, trim, underrun, rebuffers):

```
16 streaming  fill 24.01 T 24.00 U  5.07 d   -3.50 u   0 rb 0
17 streaming  fill 28.17 T 24.00 U  5.26 d    0.80 u   0 rb 0
18 concealing fill 51.35 T 39.77 U 16.02 d   -4.39 u   6 rb 1
19 concealing fill 43.94 T 39.77 U 16.02 d   -4.95 u  26 rb 1
20 streaming  fill 36.70 T 39.77 U 16.02 d    0.09 u  54 rb 1
21 concealing fill 31.14 T 39.77 U 16.02 d   -4.71 u  82 rb 1
22 concealing fill 44.51 T 39.77 U 16.02 d   -9.83 u 108 rb 1
23 streaming  fill 23.12 T 39.77 U 16.02 d  -15.27 u 132 rb 1
24 concealing fill 20.19 T 39.77 U 16.02 d  -20.31 u 161 rb 1
25 concealing fill 18.07 T 39.77 U 16.02 d  -25.67 u 184 rb 1
26 streaming  fill 16.37 T 39.77 U 16.02 d  -30.07 u 214 rb 1
27 concealing fill 14.96 T 39.77 U 16.02 d  -34.55 u 243 rb 1
28 streaming  fill 39.62 T 39.77 U 16.02 d   -6.32 u 266 rb 2
```

The trim moves by about 5 ppm per sample (the tracking slew), so the slot looks locked; the second re-buffer comes about 10 s after the first, which matches `FILL_REPRIME_SPACING_S` (10 s) of the fill bound (709261). About 25 underruns per second while the fill reads at or above the target (samples 18 to 22) is not explained by the records.

`STALLS tone: monitor 1 >= 10ms, 0 >= 20ms, worst 13.9 ms; sender 1 >= 10ms, 0 >= 20ms, worst 14.0 ms; WAV driver worst wake 10.5 ms, worst write 44.1 ms; 0 stall events, 268 gaps, 268 breaks; longest gap 110 ms at 18790 ms (limit 80.0 ms); target 23.0..39.8 ms, burst 16.0 ms; underrun 267, rebuffers 2, restarts 0; before the gap [-0.8 s, Concealing, target 39.8 ms, burst 16.0 ms, fill 51.4 ms, delta -4.4 ppm, setpoint 39.8 ms, underrun 6, rebuffers 1, restarts 0], after it [+1.1 s, Streaming, target 39.8 ms, burst 16.0 ms, fill 36.7 ms, delta +0.1 ppm, setpoint 39.8 ms, underrun 54, rebuffers 1, restarts 0] (mapping error 113.8 ms); gap kind chain (48 underruns), n 0, T 39.8 ms, U 16.0 ms`

**Run 21: a +52 ms fill jump with no re-buffer, then 52 underruns** (gap 90 ms, limit 80 ms, `chain (18 underruns)`, n 0):

```
 7 streaming  fill 23.26 T 23.25 d    13.31 u  0 rb 0
 8 streaming  fill 75.37 T 25.25 d  2000.00 u  0 rb 0
 9 streaming  fill 77.54 T 25.25 d  2000.00 u  0 rb 0
10 streaming  fill 55.94 T 25.25 d  2000.00 u  0 rb 0
11 streaming  fill 40.69 T 25.50 d  2000.00 u  0 rb 0
12 concealing fill 30.92 T 25.50 d  2000.00 u 16 rb 0
13 streaming  fill 25.81 T 25.50 d  2000.00 u 34 rb 0
14 streaming  fill 23.04 T 25.50 d -2000.00 u 51 rb 0
```

The trim steps to the clamp in one sample, so this looks like the pre-lock frames-lost case of d0e2a9 (no fill bound before the lock); the underrun chain while the fill reads above the target is the part d0e2a9 does not describe. WAV driver worst wake 15.8 ms, worst write 17.8 ms.

**Run 7: gate not steady after 90 s, "with no host stall".** The fill jumped by +25 to +35 ms about every 30 s (samples 11, 42 and 72), each worked off over about 4 s at ±2000 ppm with no re-buffer, so the 5 steady sample pairs never came. The WAV driver's longest render callback was 53.3 ms (10.8 s in), but the evidence rule counts only a monitor overshoot of 20 ms, a sender pause of 50 ms or a WAV driver sleep overrun or file write of 100 ms. Message: `gate: not steady after 90.0048001s, with no host stall (...): WAV driver: worst wake-up overshoot 13.1 ms ending 10.4 s in, longest render callback 53.3 ms ending 10.8 s in, longest file write 31.8 ms ending 41.3 s in; worst monitor overshoot 7.1413ms; worst sender pause 15.3323ms`.

The full logs were `scratchpad/a71b96-batch/run-2.log`, `run-7.log`, `run-21.log` (session scratchpad; the quotes above are the record).

To decide at Gate 1: whether the render-side fill jumps are a host effect that the evidence rule should name (the WAV driver's render callback), a server defect (an underrun chain with the fill at or above the target; a 10 s chain allowed by the fill bound's spacing), or both; and what a reproduction needs (A under 32 busy loops gave 3 in 100 runs in block 1, then 0 in 200).

## [orchestrator] 2026-12-09 00:59 UTC · decision
From a71b96's Gate 2 (Fable), findings 1 to 3; corrections to the body above.

**Run 124 (block 2) is the same chain as run 2**, and passed only because its longest gap sat next to the first re-buffer and got the `restart (1)` limit:

`STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 6.7 ms; sender 4 >= 10ms, 0 >= 20ms, worst 15.7 ms; WAV driver worst wake 37.3 ms, worst write 26.6 ms; 0 stall events, 216 gaps, 217 breaks; longest gap 100 ms at 29260 ms (limit 145.9 ms); target 22.8..38.2 ms, burst 17.7 ms; underrun 216, rebuffers 2, restarts 0; before the gap [-0.3 s, Streaming, target 38.2 ms, burst 17.7 ms, fill 54.7 ms, delta +2.1 ppm, setpoint 25.3 ms, underrun 0, rebuffers 0, restarts 0], after it [+0.6 s, Streaming, target 38.2 ms, burst 17.7 ms, fill 64.3 ms, delta +1.8 ppm, setpoint 38.2 ms, underrun 8, rebuffers 1, restarts 0] (mapping error 131.2 ms); gap kind restart (1), n 1, T 38.2 ms, U 17.7 ms`

So the chain after a re-buffer occurred in 2 of 300 runs (2 and 124), in blocks 1 and 2; block 2 had no build-process sighting. The body's "3 in 100 runs in block 1, then 0 in 200" holds only for test failures. The tone test passes with 216 WAV gaps in about 10 s because it checks only the longest gap: a test-strength gap to cover here.

**Implied render callbacks.** The `STALLS` mapping error is worst wake + longest callback + longest write + 10 ms, giving a longest render callback of about 49.2 ms (run 2), 58.9 ms (run 21) and 57.3 ms (run 124), next to run 7's printed 53.3 ms. Of 67 attempts with a mapping error, only 7 imply 40 ms or more (runs 2, 7, 21, 27, 97, 124 and one more). All four bad runs have a roughly 50 ms render callback that the evidence rule does not count.

**Scope.** Only run 2 is clearly post-lock; runs 7 and 21 go straight to the ±2000 ppm acquisition clamp (d0e2a9's regime). Title changed accordingly. Gate 1 should split: (a) the chain after a re-buffer (runs 2, 124): a likely server state (about 25 Concealing entries a second for about 10 s, ending exactly at the second re-buffer, `FILL_REPRIME_SPACING_S`, with no stall event), possibly a 0.2.1 regression through 709261's fill bound or the re-buffer rules; (b) run 21 against d0e2a9; (c) run 7's evidence-rule gap (render callback duration).

**Release decision (orchestrator):** 10ae96 keeps `release:0.2.1` for a bounded triage of (a) only, not a fix: a clock_sim or pipeline_sim case (locked stream, ~16 ms burst, ~50 ms render stall, re-buffer, count underruns over the next 10 s). If it reproduces, (a) is a release blocker; if not and the cause traces to the WAV test driver, (a) joins the evidence-gap work and leaves 0.2.1. (b) and (c) do not hold 0.2.1.

## [fable] 2026-12-09 01:21 UTC · decision
**Gate 1 (Fable, 2026-12-08): APPROVE as rewritten.** A bounded triage of part (a) in `clock_sim`; no hardware, no human step, A alone or any machine.

Decisions:

1. **Split.** (b) run 21 and run 7's excursions before the lock: 21ec31, blocked by this story, not tagged for 0.2.1. (c) the evidence rule and the tone test's strength: 06ffc0, not tagged for 0.2.1, independent. d89766 stays separate (pointer note there): it is before the lock, one underrun and no re-buffer, a counting question; only the late-render ingredient is shared.
2. **The chain's mechanism is already a documented limit.** SPEC §5.6.3 "Fill bound", Limits (2): the rule trusts the DLL fill, and a re-prime on an estimator error is one "that the skip cannot complete (it is limited by `W_low`)". The records fit: run 124 reads 64.3 ms against a setpoint of 38.2 ms in Streaming right after the re-prime, which `prime_skip` allows only if the ring held about `W_low`; run 2's Streaming readings fall onto the ring at the DLL's 0.81 per second, from about 48 ms at the re-prime (the 49.1 ms render callback). The ring at `W_low` underruns in every arrival gap, the c11f29 refill is off (setpoint on the target), a resume does not re-prime, and the fill bound waits out `FILL_REPRIME_SPACING_S`. So the question for the triage is not whether the chain can exist but where the wrong reading comes from, and what the limit costs. This is read from 1 Hz samples and the code, not measured; R2 measures it.
3. **The origin is open, and the plain case may well not reproduce.** A 50 ms stall caught up back to back stays in the Live phase, where one window's best point is late only if all its points are, and a step moves the phase by about 2 % of the error. A phase late by a whole stall with `n` kept is what a render-gap catch-up's close does, which needs block timestamps 100 ms apart; the driver records show no single delay that long but have an unrecorded window. So the case list goes beyond the orchestrator's base case: the two runs' delay patterns, a sweep across `RENDER_GAP_NS`, and short pauses in a fast catch-up after a gap (not covered by the 3c5627 cases, which are slow catch-ups).
4. **Counted quantities and bounds** are fixed in R1 and R3: healthy is `u_chain ≤ 2`, `yhat ≤ 0.25 ms`, no fill-bound re-prime in a catch-up case, reading error within ±1 ms; reproduced is `u_chain ≥ 20` after a fill-bound re-prime with a clipped skip and a reading error of 10 ms or more (records: 260 and 208 in the 10 s).
5. **R2 added** (one printed case from the known limit G2): it measures the consequence without the origin, so the story ends with a number for Limits (2) in every branch.
6. **Fix only if small**, as the orchestrator set; "small" is defined in R3, and a change to what every Primed block skips is excluded. Two candidates are named for a follow-up, not chosen.
7. **Model.** `model:opus` stays (clock and DLL reasoning). 06ffc0 is tagged `model:opus` as well: its bounds need judgement from batch records, as e00bda's did.

For the orchestrator (not a question for the human yet): if R1 does not reproduce and R2 confirms the chain, the story's own rule takes (a) out of 0.2.1, but the limit was hit twice in 300 loaded runs and cost 10 s of about 25 underruns a second each time. Whether 0.2.1 ships with that documented limit is then a release decision with a measured cost.
