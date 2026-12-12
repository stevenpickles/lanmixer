---
title: "Triage: the underrun chain after a fill-bound re-prime on a wrong fill reading, reproduced in clock_sim or not (a71b96 runs 2, 124)"
status: "done"
rank: 390
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-09T00:50:21Z"
updated_at: "2026-12-12T20:07:28Z"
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

- [x] `crates/lanmixer-dsp/tests/clock_sim/rebuffer_chain.rs` exists with the R1 cases (29 cells) and the R2 case, each named; no file outside `crates/lanmixer-dsp/tests/clock_sim/` changes unless a fix is made
- [x] Default run: `cargo test --locked -p lanmixer-dsp --test clock_sim rebuffer_chain` runs seed 1 of the base case with the hold at 0 s (test `rebuffer_chain_50ms_stall_16ms_hold`) and prints its row; it asserts `locked_once` at 30 s and the healthy bounds of R3, or, if that cell reproduces and is not fixed here, it is printed only and the follow-up's id is in its doc comment
- [x] Full set: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_rebuffer_chain` runs seeds 1 to 20 of all 29 cells and of R2 and prints the table with the columns of R1 (`u_pre`, `u_chain`, `rb` with cause and `rb_gap`, `yhat`, `read_err`, `clip`, `ring`); the `clock-sim` CI job picks it up (it runs every ignored test of the target)
- [x] Every cell that meets the healthy bounds in all 20 seeds asserts them: `u_chain ≤ 2`, `yhat ≤ 0.25 ms`, no fill-bound re-prime, `read_err` within ±1 ms
- [x] A decision note (`--kind decision`) gives the outcome as one of the three branches of R3, with the full table pasted, the worst cell and seed, and for R2 the four answers (skip clipped, ring at `W_low`, underruns per second, end at the next fill-bound re-prime)
- [ ] If reproduced in R1: the origin is named down to the rule and block, and either the fix is in this PR (within R3's size limit, the reproducing cells then assert the healthy bounds, a before/after table is in the note, and `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored` and the `pipeline-sim` job pass with no asserted case changed) or a fix story tagged `release:0.2.1` is filed with the failing cells and this story is noted as blocking the release
- [x] If not reproduced in R1: this story's `release:0.2.1` tag is removed, the follow-up of R3 is filed (not tagged `release:0.2.1`) and its id is in the closing note
- [x] SPEC and the `clock_sim/main.rs` doc are updated as R4 says for the branch taken; SPEC Limits (2) carries the measured cost in every branch where R2 shows the chain
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` pass; no production code change in the two "not reproduced" branches
- [x] No hardware step: nothing in this story runs on a device or needs machine C or a human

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

## [opus-worker] 2026-12-09 01:37 UTC · decision
**Outcome (R3): not reproduced in R1; R2 confirms the chain.** Part (a) leaves 0.2.1: the `release:0.2.1` tag is removed, and the follow-up is e4d313 (not tagged for 0.2.1, for a Gate 1 of its own). There is no production code change.

**R1.** All 29 cells × 20 seeds (580 runs) are healthy and asserted:
* 0 fill-bound re-primes.
* `u_chain` 0 in every run (`u_pre` at most 1).
* `yhat` ≤ 0.0119 ms (worst: gap 115 ms, 49 ms pause after 2).
* `|dev|` ≤ 0.676 ms (worst: gap 100 ms, 45 ms pause after 1).

The only re-buffers are one refill per run, never clipped (ring 22 to 27 ms above `W_low`). They occur in "base, 16 ms hold +0.3 s" and in the run 124 pattern. No cell finds a late close. So the plain 50 ms stall, the sweep across `RENDER_GAP_NS`, both records' delay patterns, and short pauses in a fast catch-up after a gap all keep `Ŷ` on the device line. The origin of the wrong reading lies outside what the sim models: the WAV driver's unrecorded window, or the runtime around the DSP.

**read_err (accepted deviation, for Gate 2).** As defined, read_err is the minimum over each 0.1 s of the DLL fill minus `W − (R + φ)`. It is not centred on 0: at 1 ms datagrams the minimum of 10 samples of the arrival sawtooth is +0.44 to +0.50 ms on average over 10 to 30 s and reaches about +1.0 ms in undisturbed runs. An absolute ±1 ms bound would fail an undisturbed run (seed 1 of the base cell: 1.009 ms against a pre-disturbance max of 0.989 ms). So the bound judges `dev`, the read_err after the last catch-up minus the run's own 10 to 30 s mean. Both raw and dev are printed (columns `read_err ms`, `base ms`, `dev ms`). The orchestrator accepted this.

**R2, the four answers** (G2: 0.4 s stall, 9400 µs, 45 ms pause after 26; capture 48, render 480):
1. *Skip clipped:* the first fill-bound re-prime comes 6.0 s before the catch-up ends. It skips an honest backlog of about 390 ms and is not clipped. The re-prime after the end, 3.6 to 8.7 s after it, reads 29 to 98 ms above the ring (read_err at the Primed block). Its skip is clipped to `W_low` in 20 of 20 seeds (`f−T` 32 to 102 ms against `av−Wl` 7.9 to 8.9 ms).
2. *Ring at `W_low`:* yes. The ring at the next Streaming block is −1.02 to +0.99 ms from `W_low`.
3. *Underruns per second:* 74 to 143 after the catch-up, at 4.3 to 7.4 a second, the last one 14.2 to 22.6 s after it. There are 22 to 81 in the 10 s after the clipped re-prime.
4. *End at the next fill-bound re-prime:* no. In plain G2 no third re-prime comes, because the deficit left at the end is below 10 ms. The chain ends when one of the debt-limit restarts' Primed blocks sees a reading error below its room.

The cycle differs from the story's reading of the records. Each underrun at `W_low` is a Concealing whose debt is never covered (arrivals equal consumption), so it runs into the debt limit (50 ms, Stalled), restarts the timeline, and the restart's ordinary Primed block clips its skip on the same reading again. There are 77 to 103 such restarts per run, and `restarts` does not count them, which is consistent with the records' "restarts 0". A resume does not re-prime, but a debt-limit restart does.

A printed variant, "R2 G2 after a 16 ms hold at 20 s", raises the target to about 40 ms as in the records:
* The clipped second re-prime appears in 18 of 20 seeds.
* 50 to 104 underruns after the catch-up at 4.7 to 8.8 a second, the last 9.1 to 14.1 s after it.
* The third fill-bound re-prime (13.6 to 22.5 s after) is never clipped, has 0 underruns after it, and comes after the chain has already ended.

The records' about 25 a second ending exactly at the second re-prime are not reproduced. The sim's arrivals are steadier, so a break at `W_low` never resumes; in the real runs it probably does.

For the release decision (the orchestrator's to take to the human): SPEC Limits (2), when hit, costs about 4 to 9 underruns a second for 9 to 23 s in the sim, and about 25 a second for 10 s in the two loaded records (2 hits in 300 loaded runs). The origin of the wrong reading is unknown.

**Summary table (20 seeds per cell):**
|                                                case | seeds | healthy | finding | repro | u_pre max | u_chain max | F rb | R rb | yhat max ms | |read_err| max ms | base range ms | |dev| max ms |
|-----------------------------------------------------|-------|---------|---------|-------|-----------|-------------|------|------|-------------|-------------------|---------------|--------------|
|                            base 50ms stall, no hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0030 |             1.034 |  0.454..0.489 |        0.614 |
|                    base 50ms stall, 16ms hold -0.2s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0035 |             1.018 |  0.457..0.478 |        0.577 |
|                    base 50ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0030 |             1.029 |  0.451..0.488 |        0.627 |
|                    base 50ms stall, 16ms hold +0.3s |    20 |      20 |       0 |     0 |         1 |           0 |    0 |   20 |      0.0031 |             1.023 |  0.464..0.490 |        0.589 |
|                   sweep 30ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0029 |             1.023 |  0.452..0.484 |        0.589 |
|                   sweep 60ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0037 |             1.013 |  0.455..0.486 |        0.576 |
|                   sweep 99ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0031 |             1.019 |  0.456..0.489 |        0.582 |
|                  sweep 100ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0088 |             1.018 |  0.452..0.489 |        0.640 |
|                  sweep 115ms stall, 16ms hold +0.0s |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0053 |             1.029 |  0.455..0.478 |        0.595 |
|             run 2: 44ms, 49ms 82ms later, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0032 |             1.032 |  0.453..0.482 |        0.589 |
| run 124: 37ms, 57ms+27ms pause 0.74s later, 4 holds |    20 |      20 |       0 |     0 |         1 |           0 |    0 |   20 |      0.0029 |             1.021 |  0.459..0.489 |        0.624 |
|            gap 100ms, 27ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0043 |             1.056 |  0.454..0.485 |        0.589 |
|            gap 100ms, 27ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0069 |             1.024 |  0.453..0.488 |        0.628 |
|            gap 100ms, 27ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0057 |             1.042 |  0.448..0.480 |        0.574 |
|            gap 100ms, 45ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0085 |             1.007 |  0.454..0.492 |        0.676 |
|            gap 100ms, 45ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0093 |             1.013 |  0.454..0.487 |        0.590 |
|            gap 100ms, 45ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0086 |             1.024 |  0.445..0.492 |        0.580 |
|            gap 100ms, 49ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0099 |             1.021 |  0.457..0.487 |        0.590 |
|            gap 100ms, 49ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0030 |             1.020 |  0.456..0.478 |        0.600 |
|            gap 100ms, 49ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0033 |             1.012 |  0.458..0.485 |        0.582 |
|            gap 115ms, 27ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0069 |             1.024 |  0.455..0.484 |        0.625 |
|            gap 115ms, 27ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0059 |             1.035 |  0.451..0.490 |        0.603 |
|            gap 115ms, 27ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0059 |             1.032 |  0.449..0.480 |        0.567 |
|            gap 115ms, 45ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0094 |             1.019 |  0.459..0.484 |        0.591 |
|            gap 115ms, 45ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0039 |             1.011 |  0.458..0.484 |        0.617 |
|            gap 115ms, 45ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0071 |             1.032 |  0.448..0.496 |        0.582 |
|            gap 115ms, 49ms pause after 1, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0090 |             1.029 |  0.455..0.485 |        0.607 |
|            gap 115ms, 49ms pause after 2, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0119 |             1.025 |  0.456..0.479 |        0.569 |
|            gap 115ms, 49ms pause after 5, 16ms hold |    20 |      20 |       0 |     0 |         0 |           0 |    0 |    0 |      0.0065 |             1.009 |  0.449..0.486 |        0.578 |
|     R2 G2: 400ms stall, 9400us, 45ms pause after 26 |    20 |       0 |       0 |    20 |         0 |         122 |   40 |    0 |    206.1677 |           212.851 |  0.462..0.484 |      212.382 |
|                      R2 G2 after a 16ms hold at 20s |    20 |       0 |       7 |    13 |         0 |         110 |   58 |    0 |    206.0027 |           213.534 |  0.455..0.488 |      213.070 |

**R2 answers (`full_rebuffer_chain`):**

R2 G2: 400ms stall, 9400us, 45ms pause after 26: the consequence of a known estimator error
| seed | rb |      cause | t - end s | primed f-T/av-Wl/clip ms | read_err@P ms | ring ms | u 10 s after | u after end | last UR - end s | UR/s after end | debt-limit restarts |
|------|----|------------|-----------|--------------------------|---------------|---------|--------------|-------------|-----------------|----------------|---------------------|
|    1 |  1 | fill bound |     -5.96 |            386.2/392.9/n |         -1.12 |    5.70 |           71 |         111 |           21.49 |            5.2 |                  79 |
|    1 |  2 | fill bound |      3.67 |               96.6/8.7/y |         93.48 |   -0.02 |           73 |             |                 |                |                     |
|    2 |  1 | fill bound |     -6.02 |            389.9/395.3/n |         -0.49 |    4.39 |           81 |          89 |           16.67 |            5.3 |                  95 |
|    2 |  2 | fill bound |      8.55 |               33.5/8.9/y |         29.52 |   -1.02 |           31 |             |                 |                |                     |
|    3 |  1 | fill bound |     -6.03 |            391.3/397.5/n |         -1.23 |    5.23 |          102 |         111 |           17.51 |            6.3 |                  90 |
|    3 |  2 | fill bound |      3.59 |               99.1/8.6/y |         95.49 |   -0.00 |           72 |             |                 |                |                     |
|    4 |  1 | fill bound |     -5.99 |            388.2/394.0/n |         -0.20 |    5.81 |           81 |          79 |           16.69 |            4.7 |                  94 |
|    4 |  2 | fill bound |      8.65 |               32.3/8.9/y |         29.08 |   -0.01 |           22 |             |                 |                |                     |
|    5 |  1 | fill bound |     -6.00 |            388.6/394.0/n |         -0.31 |    5.39 |           96 |         118 |           17.75 |            6.6 |                  79 |
|    5 |  2 | fill bound |      3.63 |               98.9/8.9/y |         95.08 |   -0.00 |           49 |             |                 |                |                     |
|    6 |  1 | fill bound |     -6.08 |            394.3/399.5/n |         -0.11 |    5.23 |           80 |          87 |           16.36 |            5.3 |                  92 |
|    6 |  2 | fill bound |      8.55 |               33.4/7.9/y |         30.71 |    0.98 |           32 |             |                 |                |                     |
|    7 |  1 | fill bound |     -6.02 |            389.6/395.1/n |         -0.43 |    5.53 |           87 |         135 |           19.65 |            6.9 |                  83 |
|    7 |  2 | fill bound |      4.88 |               75.1/8.9/y |         71.27 |   -0.01 |           63 |             |                 |                |                     |
|    8 |  1 | fill bound |     -6.03 |            390.6/397.1/n |         -1.26 |    5.49 |           91 |         107 |           17.73 |            6.0 |                  83 |
|    8 |  2 | fill bound |      3.79 |               94.5/8.9/y |         90.83 |   -1.00 |           51 |             |                 |                |                     |
|    9 |  1 | fill bound |     -6.09 |            394.4/400.4/n |         -1.14 |    5.03 |           88 |         105 |           16.69 |            6.3 |                 103 |
|    9 |  2 | fill bound |      5.57 |               64.9/8.9/y |         60.88 |   -0.01 |           78 |             |                 |                |                     |
|   10 |  1 | fill bound |     -5.97 |            387.0/392.7/n |         -0.69 |    5.65 |          122 |         143 |           19.40 |            7.4 |                  97 |
|   10 |  2 | fill bound |      3.66 |               97.3/8.7/y |         93.57 |   -0.01 |           74 |             |                 |                |                     |
|   11 |  1 | fill bound |     -6.06 |            392.9/398.4/n |         -0.54 |    5.47 |           82 |          92 |           16.48 |            5.6 |                  97 |
|   11 |  2 | fill bound |      3.56 |              100.9/8.9/y |         96.96 |   -0.02 |           76 |             |                 |                |                     |
|   12 |  1 | fill bound |     -6.07 |            393.4/399.0/n |         -0.39 |    5.57 |          112 |         117 |           21.04 |            5.6 |                  77 |
|   12 |  2 | fill bound |      3.55 |              102.1/8.8/y |         98.47 |   -0.01 |           52 |             |                 |                |                     |
|   13 |  1 | fill bound |     -6.03 |            391.3/397.2/n |         -0.64 |    4.93 |           89 |         129 |           18.35 |            7.0 |                  83 |
|   13 |  2 | fill bound |      4.32 |               85.4/7.9/y |         82.78 |   -0.01 |           67 |             |                 |                |                     |
|   14 |  1 | fill bound |     -5.97 |            386.9/392.5/n |         -0.60 |    4.68 |           87 |          94 |           17.20 |            5.5 |                  89 |
|   14 |  2 | fill bound |      3.66 |               97.8/8.7/y |         94.16 |   -0.01 |           71 |             |                 |                |                     |
|   15 |  1 | fill bound |     -6.08 |            394.0/401.9/n |         -1.06 |    6.91 |           77 |          74 |           14.17 |            5.2 |                  82 |
|   15 |  2 | fill bound |      5.38 |               66.1/7.9/y |         65.05 |    0.98 |           39 |             |                 |                |                     |
|   16 |  1 | fill bound |     -6.03 |            391.2/396.8/n |         -0.03 |    5.61 |           72 |          97 |           22.64 |            4.3 |                  79 |
|   16 |  2 | fill bound |      3.59 |               99.1/8.7/y |         95.97 |   -0.01 |           63 |             |                 |                |                     |
|   17 |  1 | fill bound |     -6.00 |            388.8/395.1/n |         -1.20 |    5.26 |           81 |         138 |           20.03 |            6.9 |                  83 |
|   17 |  2 | fill bound |      4.98 |               73.8/7.9/y |         71.00 |    0.99 |           57 |             |                 |                |                     |
|   18 |  1 | fill bound |     -6.05 |            392.2/398.4/n |         -1.05 |    5.24 |           79 |          94 |           20.68 |            4.5 |                  89 |
|   18 |  2 | fill bound |      6.98 |               47.0/7.9/y |         44.30 |    0.99 |           33 |             |                 |                |                     |
|   19 |  1 | fill bound |     -6.03 |            390.4/396.5/n |         -1.17 |    5.07 |          102 |         120 |           17.64 |            6.8 |                  87 |
|   19 |  2 | fill bound |      3.60 |               98.5/8.6/y |         94.81 |   -0.01 |           81 |             |                 |                |                     |
|   20 |  1 | fill bound |     -6.03 |            390.8/397.2/n |         -1.18 |    5.40 |           88 |         118 |           20.82 |            5.7 |                  82 |
|   20 |  2 | fill bound |      4.26 |               85.7/7.9/y |         82.98 |   -0.02 |           58 |             |                 |                |                     |
R2 G2 after a 16ms hold at 20s: the consequence of a known estimator error
| seed | rb |      cause | t - end s | primed f-T/av-Wl/clip ms | read_err@P ms | ring ms | u 10 s after | u after end | last UR - end s | UR/s after end | debt-limit restarts |
|------|----|------------|-----------|--------------------------|---------------|---------|--------------|-------------|-----------------|----------------|---------------------|
|    1 |  1 | fill bound |     -6.03 |            391.2/419.2/n |         -1.00 |   27.00 |           61 |          74 |           13.85 |            5.3 |                  71 |
|    1 |  2 | fill bound |      7.21 |              42.9/28.9/y |         41.05 |   -0.00 |           20 |             |                 |                |                     |
|    1 |  3 | fill bound |     17.22 |               2.8/29.2/n |          0.63 |   26.37 |            0 |             |                 |                |                     |
|    2 |  1 | fill bound |     -6.00 |            388.5/416.3/n |         -0.83 |   26.83 |           61 |          81 |           11.17 |            7.3 |                  70 |
|    2 |  2 | fill bound |     12.45 |              11.9/28.5/n |         10.43 |   16.57 |            0 |             |                 |                |                     |
|    2 |  3 | fill bound |     22.46 |               5.8/35.0/n |         -2.17 |   28.17 |            0 |             |                 |                |                     |
|    3 |  1 | fill bound |     -5.97 |            387.0/414.9/n |         -0.88 |   26.88 |           67 |          50 |            9.20 |            5.4 |                  84 |
|    3 |  2 | fill bound |      4.49 |              79.0/28.9/y |         77.11 |   -0.01 |           22 |             |                 |                |                     |
|    3 |  3 | fill bound |     14.50 |               8.3/29.6/n |          5.78 |   21.22 |            0 |             |                 |                |                     |
|    4 |  1 | fill bound |     -6.02 |            389.6/417.1/n |         -0.49 |   27.49 |           60 |          52 |           11.06 |            4.7 |                  72 |
|    4 |  2 | fill bound |     12.47 |              11.8/28.3/n |         10.46 |   16.53 |            0 |             |                 |                |                     |
|    4 |  3 | fill bound |     22.48 |               5.9/34.9/n |         -2.00 |   29.00 |            0 |             |                 |                |                     |
|    5 |  1 | fill bound |     -5.96 |            386.2/413.6/n |         -0.44 |   27.44 |          102 |          71 |            9.08 |            7.8 |                  67 |
|    5 |  2 | fill bound |      3.67 |              94.6/28.6/y |         93.04 |   -0.00 |           19 |             |                 |                |                     |
|    5 |  3 | fill bound |     13.68 |               9.5/29.8/n |          6.79 |   20.21 |            0 |             |                 |                |                     |
|    6 |  1 | fill bound |     -6.03 |            391.1/418.8/n |         -0.67 |   26.67 |           93 |          67 |            9.13 |            7.3 |                  77 |
|    6 |  2 | fill bound |      3.59 |              95.7/28.8/y |         93.87 |   -0.02 |           24 |             |                 |                |                     |
|    6 |  3 | fill bound |     13.60 |               9.9/29.2/n |          7.77 |   20.23 |            0 |             |                 |                |                     |
|    7 |  1 | fill bound |     -5.97 |            386.9/415.0/n |         -1.14 |   27.14 |           63 |          70 |           14.07 |            5.0 |                  63 |
|    7 |  2 | fill bound |      5.25 |              66.6/28.9/y |         64.75 |   -0.02 |           28 |             |                 |                |                     |
|    8 |  1 | fill bound |     -5.98 |            387.4/414.6/n |         -0.19 |   27.19 |           85 |          54 |            9.17 |            5.9 |                  67 |
|    8 |  2 | fill bound |      3.65 |              96.2/28.6/y |         94.62 |   -0.01 |           19 |             |                 |                |                     |
|    8 |  3 | fill bound |     13.66 |               9.9/30.0/n |          6.90 |   20.10 |            0 |             |                 |                |                     |
|    9 |  1 | fill bound |     -6.04 |            391.8/419.6/n |         -0.84 |   26.84 |          110 |          81 |            9.25 |            8.8 |                  69 |
|    9 |  2 | fill bound |      3.58 |              97.4/28.6/y |         95.81 |   -0.02 |           21 |             |                 |                |                     |
|    9 |  3 | fill bound |     13.59 |              10.8/30.7/n |          7.11 |   19.89 |            0 |             |                 |                |                     |
|   10 |  1 | fill bound |     -5.95 |            385.6/413.2/n |         -0.58 |   26.57 |           61 |          67 |           10.15 |            6.6 |                  75 |
|   10 |  2 | fill bound |      7.92 |              35.9/28.8/y |         34.07 |   -0.01 |           11 |             |                 |                |                     |
|   10 |  3 | fill bound |     17.93 |               8.9/36.0/n |         -0.08 |   27.08 |            0 |             |                 |                |                     |
|   11 |  1 | fill bound |     -5.97 |            386.8/415.0/n |         -1.16 |   27.16 |           68 |          66 |           12.90 |            5.1 |                  59 |
|   11 |  2 | fill bound |      4.62 |              76.4/27.9/y |         75.48 |   -0.01 |           32 |             |                 |                |                     |
|   11 |  3 | fill bound |     21.71 |               7.3/36.1/n |         -1.78 |   28.78 |            0 |             |                 |                |                     |
|   12 |  1 | fill bound |     -6.00 |            388.5/416.1/n |         -0.64 |   26.64 |           61 |          68 |           12.27 |            5.5 |                  68 |
|   12 |  2 | fill bound |      6.46 |              50.4/28.9/y |         48.47 |   -0.01 |           29 |             |                 |                |                     |
|   12 |  3 | fill bound |     16.47 |               3.5/28.0/n |          2.55 |   25.45 |            0 |             |                 |                |                     |
|   13 |  1 | fill bound |     -5.95 |            385.5/412.8/n |         -0.34 |   26.34 |          103 |          75 |            9.16 |            8.2 |                  74 |
|   13 |  2 | fill bound |      3.68 |              95.2/28.8/y |         93.43 |   -0.02 |           22 |             |                 |                |                     |
|   13 |  3 | fill bound |     13.69 |               9.9/30.3/n |          6.59 |   20.41 |            0 |             |                 |                |                     |
|   14 |  1 | fill bound |     -6.09 |            394.9/422.2/n |         -0.38 |   26.38 |           61 |          70 |            9.21 |            7.6 |                  80 |
|   14 |  2 | fill bound |      7.34 |              41.9/28.9/y |         40.09 |   -0.01 |           12 |             |                 |                |                     |
|   14 |  3 | fill bound |     17.35 |               4.4/30.9/n |          0.51 |   26.49 |            0 |             |                 |                |                     |
|   15 |  1 | fill bound |     -6.07 |            393.7/421.5/n |         -0.83 |   26.83 |           70 |         104 |           13.44 |            7.7 |                  66 |
|   15 |  2 | fill bound |      3.55 |              98.8/28.6/y |         97.19 |   -0.01 |           83 |             |                 |                |                     |
|   15 |  3 | fill bound |     13.56 |               8.9/28.6/n |          7.31 |   19.69 |            0 |             |                 |                |                     |
|   16 |  1 | fill bound |     -6.00 |            388.6/415.8/n |         -0.23 |   27.23 |           92 |          58 |           11.48 |            5.1 |                  55 |
|   16 |  2 | fill bound |      3.63 |              95.5/27.9/y |         94.69 |    0.98 |           17 |             |                 |                |                     |
|   16 |  3 | fill bound |     17.15 |               5.8/31.8/n |          1.08 |   25.92 |            0 |             |                 |                |                     |
|   17 |  1 | fill bound |     -6.03 |            390.2/417.8/n |         -0.58 |   27.58 |           89 |          64 |           13.51 |            4.7 |                  61 |
|   17 |  2 | fill bound |      3.60 |              95.3/28.9/y |         93.44 |   -0.02 |           26 |             |                 |                |                     |
|   17 |  3 | fill bound |     13.61 |               8.7/28.9/n |          6.77 |   19.23 |            0 |             |                 |                |                     |
|   18 |  1 | fill bound |     -6.05 |            392.1/419.6/n |         -0.51 |   27.51 |           95 |          66 |            9.15 |            7.2 |                  67 |
|   18 |  2 | fill bound |      3.57 |              98.0/28.6/y |         96.41 |   -0.02 |           20 |             |                 |                |                     |
|   18 |  3 | fill bound |     13.58 |              10.0/29.8/n |          7.15 |   19.85 |            0 |             |                 |                |                     |
|   19 |  1 | fill bound |     -6.03 |            390.2/417.5/n |         -0.21 |   27.21 |           58 |          88 |           11.95 |            7.4 |                  70 |
|   19 |  2 | fill bound |      3.60 |              95.8/28.8/y |         94.03 |   -0.02 |           80 |             |                 |                |                     |
|   19 |  3 | fill bound |     13.61 |               8.6/28.5/n |          7.17 |   19.83 |            0 |             |                 |                |                     |
|   20 |  1 | fill bound |     -6.04 |            391.9/419.0/n |         -0.18 |   27.18 |           61 |          67 |           13.78 |            4.9 |                  63 |
|   20 |  2 | fill bound |      5.30 |              66.8/27.9/y |         65.95 |    0.98 |           33 |             |                 |                |                     |

The per-run table (620 rows, all R1 rows `healthy`) is printed by `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_rebuffer_chain` (about 1.3 s on 32 threads).

## [opus-worker] 2026-12-09 01:37 UTC · handoff
**Handoff (opus-worker).** Outcome: **not reproduced in R1; R2 confirms the chain.** The tables are in the decision note. There is no production code change.

Files changed (all under `crates/lanmixer-dsp/tests/clock_sim/` except SPEC):
* `rebuffer_chain.rs` (new):
  * the 29 R1 cells and the R2 cases;
  * R2 is G2 itself plus one printed variant, "R2 G2 after a 16ms hold at 20s", which raises the target to about 40 ms as in the records so that a fill-bound re-prime can end the chain;
  * the R1 columns, the healthy / finding / REPRODUCED verdicts, a summary table and the R2 answers table.
* `sim.rs`:
  * a new `run_with_readings` returns a per-block `Reading` (DLL fill, ring fill `W − (R + φ)`, the fill-bound hold as `pre_block` read it, the Primed skip's inputs and result) next to the `Trace`;
  * `run` is unchanged in behaviour;
  * I did not add `Blk` fields: `pipeline_sim/harness.rs` builds its own `Blk`s, and adding fields would have meant changing a file outside `clock_sim/`.
* `main.rs`: the default test `rebuffer_chain_50ms_stall_16ms_hold`, the ignored `full_rebuffer_chain` (picked up by the `clock-sim` job), and the module doc.
* `docs/SPEC.md`: §5.6.3 "Fill bound", Limits (2), now carries the measured cost and the debt-limit restart cycle. The run list (§7 M1 item 5) has a new "Re-buffer chain run" entry. §5.6.2 and Appendix B.1 are unchanged (no new late close, no fix).

Tests:
* Default `cargo test --locked -p lanmixer-dsp --test clock_sim rebuffer_chain` passes: seed 1 healthy, `dev` 0.535 ms.
* `full_rebuffer_chain` (release): 620 runs in 1.2 s on 32 threads. All 29 R1 cells are asserted and pass in 20 of 20 seeds. The R2 cases are printed only. The report is byte-identical across two runs.
* `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` (all suites ok, 0 failed) and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`: all green.

Deviation (accepted by the orchestrator): the read_err healthy bound judges the change from the run's own 10 to 30 s mean, because the arrival sawtooth's minimum gives a +0.44 to +0.50 ms mean offset that reaches about 1 ms in undisturbed runs.

Story bookkeeping:
* The `release:0.2.1` tag is removed.
* Follow-up e4d313 is filed (not tagged for 0.2.1): R2's numbers, both fix candidates, and a note that candidate (1) does not touch the debt-limit restarts' Primed skips, which feed most of the chain in the sim.
* 21ec31 stays blocked by this story; it can be unblocked once this is done.

For the orchestrator's release question: when SPEC Limits (2) is hit it costs about 4 to 9 underruns a second for 9 to 23 s in the sim, and about 25 a second for 10 s in the two loaded records (2 hits in 300 loaded runs). The origin of the wrong reading is still unknown.

What the sim lacks:
* a way for a break at `W_low` to resume (the sim's arrivals are steadier than the tone sender's), which is why the rate is 4 to 9 a second and not 25;
* any delay pattern that produced the wrong reading: none of the 29 did.

Acceptance 6 is not applicable (the reproduced branch was not taken) and is left unticked.

## [opus-worker] 2026-12-09 02:06 UTC · decision
**Correction to the decision note of 2026-12-09 (Gate 2 of PR #157, finding 1).** The outcome branch stands: not reproduced in R1, R2 confirms the chain. What changes is the description of the R2 mechanism. The old note said each underrun runs into the debt limit and that the chain ends when the reading decays below the room. That overstated the measurement. `Chain::debt_limits` was counted from 30 s, so it was dominated by the slow catch-up's own restarts. The full set now prints R2 by phase (UR underruns / DL debt-limit restarts / res resumes / clip Primed blocks with a clipped skip; FB is the first fill-bound re-prime after the catch-up).

**Plain G2 (20 seeds):**
* Catch-up: 63 to 67 UR, all DL (0 res), 62 to 66 of them clipped. The ring reaches `W_low` here, before the fill bound re-primes, and the chain is already running.
* End of the catch-up to FB: 5 to 58 UR (DL 2 to 29, res 0 to 50).
* From FB on: 22 to 106 UR, mostly res (20 to 95, DL 1 to 28).
* The last clipped Primed block comes 7.0 to 14.3 s after the catch-up, and the last underrun 14.2 to 22.6 s after it. So 0.2 to 13.7 s (4.9 s or more in 19 seeds) of resumed breaks follow the last clipped skip.
* At the last underrun the reading is within −1.4 to +6.5 ms of the ring and `e_f` is −0.03 to −6.7 ms. The last break ended in a resume in 9 seeds and in an unclipped Primed block in 11.
* **What ends the chain is not determined.**

**Held variant (20 seeds):**
* Catch-up: 47 or 48 UR, all DL.
* End to FB: 8 to 81 UR (DL 0 to 25, res 1 to 60).
* From FB on, bimodal:
  * In 8 seeds (3, 5, 6, 8, 9, 13, 14, 18) every break is DL (one resume in seed 18). The chain ends 0.21 to 0.25 s after the last clipped skip, at a restart whose skip is no longer clipped: reading error 25 to 27 ms against about 28 ms of room. In these seeds the end is measured.
  * In seeds 2 and 4 there is no break after FB.
  * In the other 10, the breaks mostly resume and continue 1.4 to 8.8 s after the last clipped skip, and what ends them is not determined.

**Records comparison:** the sim's breaks do resume. The difference from the records is the rate (4 to 9 against about 25 a second) and the end (the records end at the second fill-bound re-prime), not resume against restart.

The origin of the wrong reading is open. The R1 result is unchanged: all 29 cells healthy in 20 of 20 seeds. R1 now also asserts that every stall was caught up and every hold applied, so it cannot pass vacuously.

Per-run phase tables (`full_rebuffer_chain`, "breaks by phase"):
R2 G2: 400ms stall, 9400us, 45ms pause after 26: breaks by phase (UR underruns, DL debt-limit restarts, res resumes, clip clipped Primed blocks; FB the first fill-bound re-buffer after the catch-up)
| seed | catch-up UR/DL/res/clip | end..FB UR/DL/res/clip | after FB UR/DL/res/clip | last clip - end s | last UR - end s | last break ended by | e_f there ms | read_err there ms | ring +1..3 s ms |
|------|-------------------------|------------------------|-------------------------|-------------------|-----------------|---------------------|--------------|-------------------|-----------------|
|    1 |              64/64/0/63 |                5/4/1/5 |            106/11/95/11 |             14.27 |           21.49 |             resumed |        -6.33 |             -0.97 |            0.68 |
|    2 |              65/64/0/64 |            58/28/31/28 |               31/3/28/3 |              8.75 |           16.67 |              primed |        -1.14 |              2.09 |            3.45 |
|    3 |              66/65/0/65 |              35/3/33/3 |             76/22/54/22 |              9.36 |           17.51 |              primed |        -2.55 |              1.06 |            4.24 |
|    4 |              64/63/0/63 |            57/29/29/29 |               22/2/20/2 |              8.76 |           16.69 |              primed |        -1.87 |              2.09 |            4.13 |
|    5 |              65/64/0/64 |            30/10/21/10 |               88/5/83/6 |             12.60 |           17.75 |             resumed |        -2.88 |              1.46 |            0.24 |
|    6 |              65/64/0/64 |            55/27/29/27 |               32/1/31/1 |              8.56 |           16.36 |              primed |        -0.78 |              2.53 |            3.14 |
|    7 |              65/64/0/64 |            39/15/25/15 |               96/4/92/5 |             13.39 |           19.65 |             resumed |        -4.87 |              0.01 |            0.24 |
|    8 |              65/65/0/64 |            24/10/14/11 |               83/8/75/9 |             12.83 |           17.73 |             resumed |        -2.97 |              1.49 |            0.28 |
|    9 |              66/66/0/65 |             26/26/0/27 |             79/11/68/11 |              8.55 |           16.69 |              primed |        -1.27 |              1.98 |            3.08 |
|   10 |              66/65/0/65 |              53/4/50/4 |             90/28/62/28 |             10.75 |           19.40 |              primed |        -4.64 |             -0.58 |            5.84 |
|   11 |              66/66/0/65 |             14/12/2/13 |             78/19/59/19 |              8.39 |           16.48 |              primed |        -0.92 |              2.28 |            2.82 |
|   12 |              67/66/0/66 |              44/7/38/7 |               73/4/69/4 |             11.68 |           21.04 |              primed |        -5.97 |             -1.35 |            6.93 |
|   13 |              65/65/0/65 |            31/14/17/14 |               99/4/95/5 |             13.06 |           18.35 |             resumed |        -3.78 |              0.93 |            0.27 |
|   14 |              65/64/0/64 |              20/5/16/5 |             74/20/54/20 |              9.17 |           17.20 |              primed |        -2.16 |              1.43 |            4.15 |
|   15 |              63/62/0/62 |            35/16/20/16 |               39/4/35/4 |             13.94 |           14.17 |              primed |        -0.03 |              6.51 |            1.18 |
|   16 |              65/65/0/64 |                6/3/3/4 |             91/11/80/11 |             14.30 |           22.64 |             resumed |        -6.73 |             -1.11 |               - |
|   17 |              65/64/0/64 |            42/14/29/14 |               96/5/91/6 |             14.00 |           20.03 |             resumed |        -5.06 |             -0.20 |            0.30 |
|   18 |              66/65/0/65 |            44/23/22/23 |               50/1/49/1 |              6.99 |           20.68 |             resumed |        -5.38 |             -0.62 |            0.74 |
|   19 |              65/64/0/64 |              36/2/35/2 |             84/21/63/21 |              9.37 |           17.64 |              primed |        -2.71 |              0.86 |            4.20 |
|   20 |              65/65/0/65 |            27/12/15/12 |               92/5/87/6 |             13.11 |           20.82 |             resumed |        -5.82 |             -0.41 |            0.16 |
| seed | rb |      cause | t - end s | primed f-T/av-Wl/clip ms | read_err@P ms | ring ms | u 10 s after | u after end | last UR - end s | UR/s after end | debt-limit restarts |
|------|----|------------|-----------|--------------------------|---------------|---------|--------------|-------------|-----------------|----------------|---------------------|
|    1 |  1 | fill bound |     -6.03 |            391.2/419.2/n |         -1.00 |   27.00 |           61 |          74 |           13.85 |            5.3 |                  71 |
|    1 |  2 | fill bound |      7.21 |              42.9/28.9/y |         41.05 |   -0.00 |           20 |             |                 |                |                     |
|    1 |  3 | fill bound |     17.22 |               2.8/29.2/n |          0.63 |   26.37 |            0 |             |                 |                |                     |
|    2 |  1 | fill bound |     -6.00 |            388.5/416.3/n |         -0.83 |   26.83 |           61 |          81 |           11.17 |            7.3 |                  70 |
|    2 |  2 | fill bound |     12.45 |              11.9/28.5/n |         10.43 |   16.57 |            0 |             |                 |                |                     |
|    2 |  3 | fill bound |     22.46 |               5.8/35.0/n |         -2.17 |   28.17 |            0 |             |                 |                |                     |
|    3 |  1 | fill bound |     -5.97 |            387.0/414.9/n |         -0.88 |   26.88 |           67 |          50 |            9.20 |            5.4 |                  84 |
|    3 |  2 | fill bound |      4.49 |              79.0/28.9/y |         77.11 |   -0.01 |           22 |             |                 |                |                     |
|    3 |  3 | fill bound |     14.50 |               8.3/29.6/n |          5.78 |   21.22 |            0 |             |                 |                |                     |
|    4 |  1 | fill bound |     -6.02 |            389.6/417.1/n |         -0.49 |   27.49 |           60 |          52 |           11.06 |            4.7 |                  72 |
|    4 |  2 | fill bound |     12.47 |              11.8/28.3/n |         10.46 |   16.53 |            0 |             |                 |                |                     |
|    4 |  3 | fill bound |     22.48 |               5.9/34.9/n |         -2.00 |   29.00 |            0 |             |                 |                |                     |
|    5 |  1 | fill bound |     -5.96 |            386.2/413.6/n |         -0.44 |   27.44 |          102 |          71 |            9.08 |            7.8 |                  67 |
|    5 |  2 | fill bound |      3.67 |              94.6/28.6/y |         93.04 |   -0.00 |           19 |             |                 |                |                     |
|    5 |  3 | fill bound |     13.68 |               9.5/29.8/n |          6.79 |   20.21 |            0 |             |                 |                |                     |
|    6 |  1 | fill bound |     -6.03 |            391.1/418.8/n |         -0.67 |   26.67 |           93 |          67 |            9.13 |            7.3 |                  77 |
|    6 |  2 | fill bound |      3.59 |              95.7/28.8/y |         93.87 |   -0.02 |           24 |             |                 |                |                     |
|    6 |  3 | fill bound |     13.60 |               9.9/29.2/n |          7.77 |   20.23 |            0 |             |                 |                |                     |
|    7 |  1 | fill bound |     -5.97 |            386.9/415.0/n |         -1.14 |   27.14 |           63 |          70 |           14.07 |            5.0 |                  63 |
|    7 |  2 | fill bound |      5.25 |              66.6/28.9/y |         64.75 |   -0.02 |           28 |             |                 |                |                     |
|    8 |  1 | fill bound |     -5.98 |            387.4/414.6/n |         -0.19 |   27.19 |           85 |          54 |            9.17 |            5.9 |                  67 |
|    8 |  2 | fill bound |      3.65 |              96.2/28.6/y |         94.62 |   -0.01 |           19 |             |                 |                |                     |
|    8 |  3 | fill bound |     13.66 |               9.9/30.0/n |          6.90 |   20.10 |            0 |             |                 |                |                     |
|    9 |  1 | fill bound |     -6.04 |            391.8/419.6/n |         -0.84 |   26.84 |          110 |          81 |            9.25 |            8.8 |                  69 |
|    9 |  2 | fill bound |      3.58 |              97.4/28.6/y |         95.81 |   -0.02 |           21 |             |                 |                |                     |
|    9 |  3 | fill bound |     13.59 |              10.8/30.7/n |          7.11 |   19.89 |            0 |             |                 |                |                     |
|   10 |  1 | fill bound |     -5.95 |            385.6/413.2/n |         -0.58 |   26.57 |           61 |          67 |           10.15 |            6.6 |                  75 |
|   10 |  2 | fill bound |      7.92 |              35.9/28.8/y |         34.07 |   -0.01 |           11 |             |                 |                |                     |
|   10 |  3 | fill bound |     17.93 |               8.9/36.0/n |         -0.08 |   27.08 |            0 |             |                 |                |                     |
|   11 |  1 | fill bound |     -5.97 |            386.8/415.0/n |         -1.16 |   27.16 |           68 |          66 |           12.90 |            5.1 |                  59 |
|   11 |  2 | fill bound |      4.62 |              76.4/27.9/y |         75.48 |   -0.01 |           32 |             |                 |                |                     |
|   11 |  3 | fill bound |     21.71 |               7.3/36.1/n |         -1.78 |   28.78 |            0 |             |                 |                |                     |
|   12 |  1 | fill bound |     -6.00 |            388.5/416.1/n |         -0.64 |   26.64 |           61 |          68 |           12.27 |            5.5 |                  68 |
|   12 |  2 | fill bound |      6.46 |              50.4/28.9/y |         48.47 |   -0.01 |           29 |             |                 |                |                     |
|   12 |  3 | fill bound |     16.47 |               3.5/28.0/n |          2.55 |   25.45 |            0 |             |                 |                |                     |
|   13 |  1 | fill bound |     -5.95 |            385.5/412.8/n |         -0.34 |   26.34 |          103 |          75 |            9.16 |            8.2 |                  74 |
|   13 |  2 | fill bound |      3.68 |              95.2/28.8/y |         93.43 |   -0.02 |           22 |             |                 |                |                     |
|   13 |  3 | fill bound |     13.69 |               9.9/30.3/n |          6.59 |   20.41 |            0 |             |                 |                |                     |
|   14 |  1 | fill bound |     -6.09 |            394.9/422.2/n |         -0.38 |   26.38 |           61 |          70 |            9.21 |            7.6 |                  80 |
|   14 |  2 | fill bound |      7.34 |              41.9/28.9/y |         40.09 |   -0.01 |           12 |             |                 |                |                     |
|   14 |  3 | fill bound |     17.35 |               4.4/30.9/n |          0.51 |   26.49 |            0 |             |                 |                |                     |
|   15 |  1 | fill bound |     -6.07 |            393.7/421.5/n |         -0.83 |   26.83 |           70 |         104 |           13.44 |            7.7 |                  66 |
|   15 |  2 | fill bound |      3.55 |              98.8/28.6/y |         97.19 |   -0.01 |           83 |             |                 |                |                     |
|   15 |  3 | fill bound |     13.56 |               8.9/28.6/n |          7.31 |   19.69 |            0 |             |                 |                |                     |
|   16 |  1 | fill bound |     -6.00 |            388.6/415.8/n |         -0.23 |   27.23 |           92 |          58 |           11.48 |            5.1 |                  55 |
|   16 |  2 | fill bound |      3.63 |              95.5/27.9/y |         94.69 |    0.98 |           17 |             |                 |                |                     |
|   16 |  3 | fill bound |     17.15 |               5.8/31.8/n |          1.08 |   25.92 |            0 |             |                 |                |                     |
|   17 |  1 | fill bound |     -6.03 |            390.2/417.8/n |         -0.58 |   27.58 |           89 |          64 |           13.51 |            4.7 |                  61 |
|   17 |  2 | fill bound |      3.60 |              95.3/28.9/y |         93.44 |   -0.02 |           26 |             |                 |                |                     |
|   17 |  3 | fill bound |     13.61 |               8.7/28.9/n |          6.77 |   19.23 |            0 |             |                 |                |                     |
|   18 |  1 | fill bound |     -6.05 |            392.1/419.6/n |         -0.51 |   27.51 |           95 |          66 |            9.15 |            7.2 |                  67 |
|   18 |  2 | fill bound |      3.57 |              98.0/28.6/y |         96.41 |   -0.02 |           20 |             |                 |                |                     |
|   18 |  3 | fill bound |     13.58 |              10.0/29.8/n |          7.15 |   19.85 |            0 |             |                 |                |                     |
|   19 |  1 | fill bound |     -6.03 |            390.2/417.5/n |         -0.21 |   27.21 |           58 |          88 |           11.95 |            7.4 |                  70 |
|   19 |  2 | fill bound |      3.60 |              95.8/28.8/y |         94.03 |   -0.02 |           80 |             |                 |                |                     |
|   19 |  3 | fill bound |     13.61 |               8.6/28.5/n |          7.17 |   19.83 |            0 |             |                 |                |                     |
|   20 |  1 | fill bound |     -6.04 |            391.9/419.0/n |         -0.18 |   27.18 |           61 |          67 |           13.78 |            4.9 |                  63 |
|   20 |  2 | fill bound |      5.30 |              66.8/27.9/y |         65.95 |    0.98 |           33 |             |                 |                |                     |
R2 G2 after a 16ms hold at 20s: breaks by phase (UR underruns, DL debt-limit restarts, res resumes, clip clipped Primed blocks; FB the first fill-bound re-buffer after the catch-up)
| seed | catch-up UR/DL/res/clip | end..FB UR/DL/res/clip | after FB UR/DL/res/clip | last clip - end s | last UR - end s | last break ended by | e_f there ms | read_err there ms | ring +1..3 s ms |
|------|-------------------------|------------------------|-------------------------|-------------------|-----------------|---------------------|--------------|-------------------|-----------------|
|    1 |              48/48/0/47 |            54/19/35/20 |               20/4/16/5 |              7.82 |           13.85 |             resumed |       -16.70 |              7.88 |            0.58 |
|    2 |              48/48/0/47 |            81/22/59/23 |                 0/0/0/0 |              7.38 |           11.17 |             resumed |        -6.38 |             15.92 |           14.21 |
|    3 |              48/47/0/47 |            28/15/14/15 |              22/22/0/22 |              8.99 |            9.20 |              primed |        -0.12 |             25.72 |            1.79 |
|    4 |              48/47/0/47 |            52/25/28/25 |                 0/0/0/0 |              6.56 |           11.06 |             resumed |        -5.67 |             16.79 |           13.11 |
|    5 |              48/47/0/47 |              52/1/52/1 |              19/19/0/19 |              8.87 |            9.08 |              primed |         0.06 |             26.57 |            1.66 |
|    6 |              48/47/0/47 |              43/6/38/6 |              24/24/0/24 |              8.92 |            9.13 |              primed |        -0.03 |             26.10 |            1.43 |
|    7 |              48/47/0/47 |            42/14/29/14 |               28/2/26/2 |              5.43 |           14.07 |              primed |       -17.49 |              6.63 |           21.25 |
|    8 |              48/47/0/47 |              35/1/35/1 |              19/19/0/19 |              8.96 |            9.17 |              primed |        -0.04 |             26.24 |            2.06 |
|    9 |              48/48/0/47 |              60/0/60/1 |              21/21/0/21 |              9.04 |            9.25 |              primed |        -0.12 |             25.77 |            2.50 |
|   10 |              47/47/0/46 |            56/22/34/23 |                11/6/5/5 |              8.72 |           10.15 |              primed |        -3.08 |             19.95 |            7.38 |
|   11 |              47/47/0/47 |            34/11/23/11 |               32/1/31/1 |              4.65 |           12.90 |              primed |       -13.76 |              9.64 |           18.17 |
|   12 |              48/47/0/47 |            39/20/20/20 |               29/1/28/2 |              6.65 |           12.27 |             resumed |       -11.18 |             12.32 |            0.23 |
|   13 |              48/47/0/47 |              53/5/49/5 |              22/22/0/22 |              8.95 |            9.16 |              primed |        -0.10 |             26.02 |            1.60 |
|   14 |              48/48/0/47 |            58/20/38/21 |              12/12/0/12 |              8.99 |            9.21 |              primed |        -0.15 |             25.24 |            2.25 |
|   15 |              48/48/0/47 |              21/0/21/1 |             83/18/65/19 |              8.79 |           13.44 |             resumed |       -15.22 |              8.80 |           19.52 |
|   16 |              48/47/0/47 |              41/7/35/7 |               17/1/16/1 |              3.66 |           11.48 |              primed |        -7.64 |             14.23 |           13.70 |
|   17 |              48/47/0/47 |              38/8/31/8 |               26/6/20/7 |              4.75 |           13.51 |             resumed |       -15.25 |              8.04 |           20.01 |
|   18 |              48/48/0/47 |              46/0/46/1 |              20/19/1/19 |              8.90 |            9.15 |              primed |         0.06 |             26.54 |            1.70 |
|   19 |              48/48/0/47 |                8/7/1/8 |             80/15/65/16 |              7.93 |           11.95 |             resumed |        -9.86 |             13.00 |           13.27 |
|   20 |              48/48/0/47 |            34/14/20/15 |               33/1/32/1 |              5.33 |           13.78 |              primed |       -16.65 |              7.28 |           20.57 |

## [opus-worker] 2026-12-09 02:06 UTC · handoff
**Handoff after Gate 2 of PR #157 (opus-worker).** This replaces the mechanism wording of the first handoff; the correction note has the details.

Changes:
* `rebuffer_chain.rs`:
  * R2 now prints a "breaks by phase" table (catch-up / end to the first fill-bound re-prime after it / from that re-prime on: underruns, debt-limit restarts, resumes, clipped Primed blocks), the last clipped Primed time beside the last underrun, and how the last break ended, with `e_f`, the reading error and the ring 1 to 3 s after it.
  * `failures()` now also requires one catch-up end per stall and every hold applied.
  * The sweep comment says a stall of `len` gives a block gap of `len` to `len` + 10 ms, so 99 and 100 ms are not a boundary pair.
  * A comment at the fill-bound classifier says it ignores the spacing and errs toward failing.
  * `HEALTHY_READ_ERR_MS` and the `rebuffer_chain_50ms_stall_16ms_hold` doc now describe the dev-based bound.
* `docs/SPEC.md` §5.6.3 Limits (2) is rewritten from the phase columns, with plain and held ranges kept separate. It says what ends the chain is not determined, except in the 8 held seeds where the end is measured.
* e4d313 is rewritten and retitled:
  * "fed mostly by the debt-limit restarts" and the arrival-jitter steer are dropped;
  * it now says R2 is not a clean before/after case for candidate 1, because G2's ring is at `W_low` before the fill-bound re-prime;
  * it says "its origin is open".

Results:
* The full set passes: all 29 R1 cells in 20 of 20 seeds, including the new non-vacuous checks.
* The earlier tables are byte-identical; only the phase tables are new.
* `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` all pass.

For the release question, the cost stands: about 4 to 9 underruns a second for 9 to 23 s in the sim, and about 25 a second for 10 s in the records. The origin of the wrong reading is open, and in most seeds what ends the chain is not determined.

## [orchestrator] 2026-12-12 20:06 UTC · decision
Orchestrator decisions and Gate 2 close:
- `read_err` bound: the orchestrator approved judging the reading error from the run's own 10-30 s mean (the `dev` column), since the raw statistic sits at about +0.47 ms and reaches about 1.03 ms in undisturbed runs. Gate 2 confirmed it loses no detection power against the 10 ms threshold of interest.
- Release (human, 2026-12-12, via AskUserQuestion): "Ship, document it (Recommended)". 0.2.1 ships with SPEC Â§5.6.3 Limits (2) as a documented limit; 10ae96 stays off 0.2.1; e4d313 is ranked first for the next release. The 0.2.1 release notes must name this limit and that it may be new with the fill bound (709261).
- Gate 2 (Fable): round 1 CHANGES REQUIRED (R2 mechanism), round 2 APPROVE at 2ec8b13; CI green on all jobs. Remaining nit: a SPEC Limits (2) line is not re-wrapped (cosmetic).
