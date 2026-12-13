---
title: "USB DAC render line slips one 48-frame packet every 12 to 15 min; tracking loop answers with a 1 ms fill transient"
status: "done"
rank: 640
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-13T16:17:30Z"
updated_at: "2026-12-13T17:37:45Z"
---
## Found by

3e2d19 (Repeat the c59652 wake-log run on A's USB DAC), 2026-12-13: the wake-log run on "Speakers (Mesh Card)" (A's USB DAC, `IAudioClient3` at 336 frames, release build `af80256`) reproduced the 2026-12-05 common-mode event and found a render-side cause (H1). Evidence: the 3e2d19 notes (hardware report, analysis, decision, and the Gate 2 correction note) and SPEC §6.1, the Mesh Card bullet of 3e2d19. Corrected after 3e2d19's Gate 2 (2026-12-13): every step lasts; none is taken back.

## What was measured

- In 75 min of R1 plus the 5 min pilot, the endpoint's render line (cumulative frames written against wake time) stepped by **+1 ms (48 frames, the size of one USB packet at 48 kHz)** 7 times: six times in R1 (15:02:10Z, 15:14:47Z, 15:27:10Z, 15:39:30Z, 15:53:01Z, 16:08:31Z) and once in the pilot (14:56:54Z). Spacing 12.3 to 15.5 min, in all three segments (quiet, second stream, 100 % CPU); no step was joined to an S2 open or close, a wake of 10.5 ms or more, or load.
- In both S1 processes the first step came about 100 s after the open (104 s in the pilot, 95 s in R1).
- What a step looks like in the wake log: one wake 1.00 ms early (an interval of 5.96 to 6.01 ms instead of 7.00 ms) with the padding unchanged at 402 frames and 336 frames written.
- **Every step lasts.** Against a 48,000.588 frames/s line the R1 phase is a staircase 7.11 → 8.10 → 9.11 → 10.13 → 11.09 → 12.10 → 13.09 ms. Two steps (15:02 and 15:14) **toggled** before they settled: at 15:02:10 the line went +1 ms for 2.8 s, back for about 2.8 s, then toggled for about 17 s (115 intervals off 7 ms, 58 of about 6 ms and 57 of about 8 ms) and stayed +1 ms from 15:02:33; at 15:14:47 back after 3.6 s, +1 ms again from about +7.6 s, toggling until 15:15:09.9 (91 such intervals). A detector must cope with this: tens of toggles over about 20 s before the step holds.
- Between steps the render line ran at 48,000.58 to 48,000.59 frames/s on QPC (+12.2 ppm) in the quiet and second-stream segments; after the 16:08 step (last 7 min, full load) 48,000.54. The six steps add 6 ms in 75 min (about 1.3 ppm). That looks like one packet slipped between two clocks that differ by that much (the driver's packet pacing and the engine's clock); not proven.
- Every step gave a common-mode event on both slots (7 of 7; no other event). For the five clean steps: `fill_ms − setpoint_ms` about −0.8 ms 6 to 8 s after the step, then an overshoot to +0.90 to +0.94 ms about 30 s after it; trim about −120 ppm at the 8 ppm/s slew, then swings of about +106, −75 and +45 ppm, within ±8 ppm 86 to 96 s after the step. At the two toggling steps the response was smaller (−0.48 / −0.56 ms, about −105 ppm, about 37 s), because the step arriving twice partly cancelled the ringing. The 2026-12-05 event (both slots about −0.5 ms, trim −100 / +60 ppm) is of the same kind; whether it was a toggling step is not known. No counter moved (no underrun, rebuffer, reacquire or render fault).
- The measured response is **not** the §5.6.3 model's: the model gives, for a 0.9 ms fill step, a raw fill trough of −0.49 ms, +106 / −74 ppm and 55 s to ±8 ppm; measured for about 1 ms at the render side: overshoot +0.94 ms, trim swings 124 / 103 / 73 / 39 ppm, about 90 s to settle. Part of the difference may be where the step enters (render side, all slots at once, against the fill measured from the render timeline) rather than at the arrival side; not examined. The peak |fill − setpoint| (0.94 ms) exceeds TH-10 (0.5 ms), and the trim breaks TH-7 (±8 ppm), for about 1.5 min every 12 to 15 min on this DAC.

## Requirements

Scope (human decision 2026-12-13, Gate 1 2026-12-13): **a decision for 0.2.1, no fix.** No product code changes: `git diff --stat origin/dev...HEAD` shows only `crates/lanmixer-dsp/tests/`, `docs/SPEC.md` and `.skald/`. No hardware run. The fix (detect and re-phase, or a clock model change) is 677d6e (USB DAC render line step: detect it and re-phase (or change the clock model) instead of slewing the trim), with no release tag.

The work has two parts in one PR, with a human approval between them: Part A (simulation) can start at once; Part B (the soak rule in SPEC) is committed only after the human has answered Q1 of this story.

### A1. Harness: a render line step (test-only)

The `clock_sim` harness cannot inject this today: `StallPattern::FramesLost` moves the device line only later, by the length of a stall of 100 ms or more, and it goes through the render-gap rule. Add, in `crates/lanmixer-dsp/tests/clock_sim/sim.rs` only:

- `pub struct RenderStep { pub at_s: f64, pub shift_s: f64 }` and `Config::render_steps: Vec<RenderStep>` (time order; empty everywhere else). From the first render block whose device time is at or after `at_s`, `Timing::wake` adds `shift_s` to its `shift_s` and records it in `shifts`, so `device_frames` moves too. `shift_s = −0.001` is the Mesh Card step: one wake 1 ms early, `Y` carrying on with the same frames per block (what the wake log shows: an interval of about 6 ms, 336 frames, padding unchanged). `+0.001` takes it back.
- `|shift_s|` must be below one render period, and the step must not make a wake earlier than the one before (assert both in the harness; the `.max(self.last_wake)` clamp must not hide a step).
- It draws nothing from an RNG. Every existing config gets `render_steps: Vec::new()` (the `clock_sim`, `clock_sim_startup` and `pipeline_sim` targets build `Config`), and `report_is_deterministic` and every existing test pass unchanged.
- A `Blk` field for the render DLL's rate deviation (`render.rate() / FS_OUT − 1`, ppm) so that the report can show how the render DLL takes the step.

No change under any `src/`. If the step cannot be modelled without a product change, stop and say why in a `--kind blocker` note.

### A2. Cases (new module `crates/lanmixer-dsp/tests/clock_sim/render_step.rs`)

All at 48 kHz in, capture 480, jitter at the §5.11 budget, the step at 200 s (first early wake), duration 420 s. One slot is enough: the slots share the render DLL and each has its own loop, and on hardware the two slots agreed within 0.05 ms.

| Case | Render | Drift | Step input |
| :--- | :--- | :--- | :--- |
| S1 (reference) | 336 | +100 ppm | one step of −1.0 ms (early) |
| S2 | 336 | −100 ppm | the same |
| S3 | 336 | +100 ppm | one step of +1.0 ms (late; sign check) |
| S4 | 480 | +100 ppm | one step of −1.0 ms (the DAC's default period) |
| T1 | 336 | +100 ppm | replay of the 15:02:10Z step: the 115 off-period wakes of the Gate 1 data note (early = −1 ms, late = +1 ms, at the listed offsets) |
| T2 | 336 | +100 ppm | replay of the 15:14:47Z step (91 off-period wakes) |
| P(a, g) | 336 | +100 ppm | pulse sweep: −1 ms at 0, +1 ms at `a`, −1 ms at `a + g`, for `a` ∈ {1, 3, 6, 12, 24} s and `g` ∈ {3, 6, 12, 24} s (20 cases) |

Seeds 1 to 20 of every case. A replayed wake lands on the first render block at or after its offset; the harness check is that the line ends 1 ms early and never leaves {0, −1 ms}.

### A3. What each run reports and asserts

Measured from the trace with the same quantities as the hardware analysis: `fill_err_ms` (the DLL fill minus the setpoint, the telemetry's `fill_ms − setpoint_ms`) as 1 s means, and the trim deviation `δ` minus its median over the 60 s before the step. Times are from the first early wake.

Printed per case (min / median / max over the seeds), as a fixed-width table under `--nocapture`:

- the first four extrema of the fill error with their times, and of the trim deviation with theirs;
- the last time `|trim deviation|` is above 8 ppm, the last time `|fill_err_ms|` (1 s mean) is above 0.5 ms, the last time the filtered error `e_f` is above 0.5 ms;
- the peak `|Ŷ − Y|` and when it is back below 0.1 ms; the peak render DLL rate deviation;
- the true (ring) fill error extrema (`true_fill_err_ms` as in `render_stall.rs`) and the smallest `raw_above_wlow`;
- the largest `|dδ/dt|`.

Asserted in every run (these are not excused by any window): no underrun, no re-buffer, `reacquires == 0`, no overrun, output finite, TH-8 (`|dδ/dt|` ≤ 10 ppm/s), TH-9, TH-11; before the step and from the end of the rule's window (Part B; until Q1 is answered use `W = 100 s` after the last off-period wake) the steady TH-7 and TH-10 limits, with the existing §5.11 windows applied as in the matrix runs (`th7_windows.rs`); inside the window `|fill_err_ms|` at most the rule's in-window bound (until Q1: 1.2 ms).

Tests: `render_step_1ms` (S1, seed 1, default debug run) and `full_render_step` (`#[ignore]`, all cases, seeds 1 to 20, run by the `clock-sim` CI job; say in the handoff how long it adds to that job, which has a 20 min timeout). Add the bullet for these runs to the module comment of `clock_sim/main.rs`.

### A4. Comparison with the measurement

Reference values (3e2d19, the five clean steps on the Mesh Card; 1 Hz telemetry):

| Quantity | Measured |
| :--- | :--- |
| First fill trough | −0.76 to −0.83 ms at 6.8 to 7.6 s |
| Fill overshoot | +0.89 to +0.94 ms at 30 to 32 s |
| Later fill extrema (pilot) | −0.51 / −0.53 ms at 56 s, +0.22 / +0.25 ms at 77 s |
| Trim deviation extrema | −120 to −124, +103 to +108, −72 to −78, +40 to +51 ppm |
| Within ±8 ppm from | 86 to 96 s |
| Toggling steps (15:02, 15:14) | first trough −0.48 / −0.56 ms about 3 to 4 s after the first early wake, overshoot +0.33 / +0.29 ms, about −105 ppm, event over after about 37 s |
| §5.6.2 model, 0.9 ms fill step (for contrast) | raw trough −0.49 ms, +106 / −74 ppm, 55 s |

**S1 reproduces the measurement** if the median over seeds has the first trough in −0.95 to −0.65 ms, the overshoot in +0.75 to +1.05 ms, each of the first four trim extrema within 15 ppm of −122, +106, −75, +45, and the last time above 8 ppm in 76 to 106 s. **T1 and T2 reproduce** if the first trough is in −0.70 to −0.35 ms and the overshoot in +0.15 to +0.50 ms. The toggling steps are the harder test: from about 8 s on, the measured line was at the new phase for 85 % or more of the time, yet the response was about half that of a clean step.

One `--kind decision` note with the table (simulated against measured, per case) and one of:

- **Reproduced.** Say what makes the response differ from the §5.6.2 model (expected: the step enters through the render DLL, 0.05 Hz, so the DLL fill moves over seconds and the DLL's rate estimate swings with it; show it with the `Ŷ − Y` and render-rate columns), and give the worst case over all cases and seeds of the peak `|fill_err_ms|`, the peak trim deviation and the settle times. These are the numbers Part B uses.
- **Not reproduced** (S1, or T1 / T2, outside the bands). Report the differences and what was tried, and stop: add a `--kind question` note. Do not tune the model to fit, and do not widen the bands. Part B then waits for the human.

### B. The soak rule (after the human answers Q1)

Q1 (the question note of Gate 1) proposes how the hardware soaks (§7 M2 and M4, "the fill within TH-10") treat an identified render line step. The worker's decision note of A4 confirms or corrects the proposal's numbers (window length `W`, in-window bound); the orchestrator then asks the human. When Q1 is answered, apply exactly the approved rule:

- **SPEC §5.11**: a new paragraph after "Post-lock settle window", "Render-line-step window (hardware soaks; TH-10, and the trim report; known limit, story `66ca91`, human decision 2026-12-13)": how a step is identified from the wake log, the window's start and end, what holds inside it, what is never excused, the limit on the number and size of steps, and what the hardware report lists. State that it does not apply to any simulation run of §7 M1 and that TH-7 is not judged on hardware (the true drift is not known there); the report gives the trim deviation instead.
- **SPEC §7 M2 and M4** "Verification": "the fill within TH-10" gets "outside render-line-step windows (§5.11)"; M2 also says the server runs with `LANMIXER_WAKE_LOG` in the soak if the rule needs it.
- **SPEC §5.6.2**, after the model table: two or three sentences on the render-side step (the simulated figures for 1.0 ms and why they differ from the table), pointing to §6.1.
- **SPEC §6.1**, the Mesh Card bullet (story `3e2d19`): replace "story `66ca91` decides what to do about them" by the decision (known limit in 0.2.1, the §5.11 window, fix in `677d6e`).
- **SPEC Appendix B.1**: one row for the window (provisional, with the measured and simulated figures and the stories).
- **7793e1** (Hardware verification: C → A 1 h soak): add an acceptance item for the approved rule (wake log on, every window listed with step time, size, peak and settle; the excluded total), and a note there with the identification script if one was written, so that it survives a cleaned scratchpad.
- **`## Changelog`** section in this story (for the 0.2.1 notes, known limits), unless the human changes the wording: "Known limit: on some USB sound devices the device's playback timing steps by 1 ms now and then (on the test DAC every 12 to 15 minutes, at its 7 ms period). The server follows each step over about 90 seconds: every client's buffer moves by up to about 1 ms and the pitch shifts by up to about 0.012 % (0.2 cent), without a dropout. A fix is planned for a later version."

If the human rejects the rule or asks for another form, write the form they chose; if they have not answered when Part A is ready, hand off Part A (PR with the harness, the tests and the decision note; SPEC §5.6.2 sentences only) and leave Part B's items unticked for a second PR on this story.

### Check of the identification rule on the recorded data

If `scratchpad\3e2d19\r1\wake.log`, `scratchpad\3e2d19\pilot\wake.log` and `scratchpad\c59652\` still exist: a short offline script (Python, in `scratchpad\66ca91\`, read-only on those files) applies the rule of Q1 and must find exactly the six R1 steps (first early wakes 15:02:10.337, 15:14:47.202, 15:27:10.5, 15:39:29.9, 15:53:01.3, 16:08:31.1 UTC; the two toggling ones ending at 15:02:33.157 and 15:15:09.853), the pilot's one (14:56:54.878), and none in the Realtek run of c59652. If the files are gone, say so in the note; the item is then checked in 7793e1.

### Running

Debug `cargo test -p lanmixer-dsp --test clock_sim` and the worker protocol's checks as usual. The release run is only the new test (`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_render_step`); it loads every core for its length, so ask the orchestrator that no timing run is active on A first.

## Changelog

Known limit: on some USB sound devices the device's playback timing steps by 1 ms now and then (on the test DAC every 12 to 15 minutes, at its 7 ms period). The server follows each step over about 90 seconds: every client's buffer moves by up to about 1 ms and the pitch shifts by up to about 0.012 % (0.2 cent), without a dropout. A fix is planned for a later version.

## Acceptance

- [x] Harness: `RenderStep` and `Config::render_steps` exist in `tests/clock_sim/sim.rs` with the two asserts of A1; `git diff --stat origin/dev...HEAD` has no path under any `src/`; `report_is_deterministic` and all existing `clock_sim`, `clock_sim_startup` and `pipeline_sim` tests pass unchanged.
- [x] `render_step_1ms` (S1, seed 1) passes in the default debug run and `full_render_step` (S1 to S4, T1, T2, the 20 pulse cases, seeds 1 to 20) passes in release; both assert the never-excused items of A3 (no underrun, re-buffer, re-acquire or overrun; TH-8, TH-9, TH-11), the in-window bound, and the steady TH-7 / TH-10 limits before the step and after the window.
- [x] Decision note with the simulated-against-measured table of A4 for every case, the verdict "reproduced" or "not reproduced" by the bands of A4 for S1 and for T1 / T2, the explanation of the difference from the §5.6.2 model, and the worst-case peak fill error, peak trim deviation and settle times over all cases and seeds.
- [x] Identification rule checked offline on the 3e2d19 R1 and pilot wake logs (seven steps, the listed times) and the c59652 Realtek run (none), or a note that the files are gone.
- [x] Q1 answered by the human (through the orchestrator) after the decision note; the answer is recorded with `skald answer 66ca91 --question 1`.
- [x] SPEC carries the approved rule: §5.11 paragraph, §7 M2 and M4, §5.6.2 sentences, §6.1 Mesh Card bullet, Appendix B.1 row; the numbers in them equal the approved ones and the decision note's.
- [x] 7793e1 has the acceptance item for the rule (and the script note if a script exists); this story has the `## Changelog` section with the known-limit line.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; CI green, with the added time of the `clock-sim` job stated in the handoff.

## [orchestrator] 2026-12-13 16:37 UTC · decision
Human decision 2026-12-13 (in the orchestrator session): "Known limit, decide". 66ca91 is on 0.2.1 as a decision only, with no code fix in 0.2.1. Steps: the `clock_sim` or model run of a 1.0 ms render-side step (precondition of option 1), then a Gate 1 that proposes how the M2 soak (7793e1, "fill within TH-10") treats an identified render line step: an exclusion window or a criterion naming the limit. The human approves that proposal before 7793e1 runs. The release notes list the behaviour as a known limit. Reviewer's context (Gate 2, PR #175): no counter moved in 80 min and seven events; fill moves under 1 ms against a 24.6 ms target; not a regression (present in 0.2.0); a 1 h soak on the Mesh Card would see about five excursions of 0.8 to 0.94 ms against TH-10's 0.5 ms and TH-7 broken for about 90 s each.

## [fable] 2026-12-13 16:59 UTC
Gate 1 data for the worker (Fable, 2026-12-13): the two toggling steps of R1, taken from `scratchpad\3e2d19\r1\wake.log` so that cases T1 and T2 do not depend on the scratchpad. Every wake interval more than 0.5 ms off the 7.00 ms period between the first early wake and the hold; all are 5.95 to 6.01 ms (E) or 7.99 to 8.11 ms (L). `E<n>` = an early wake `n` ms after the first one (the line goes to the new phase, 1 ms early: `shift_s = −0.001`); `L<n>` = a late wake (back to the old phase: `shift_s = +0.001`). They alternate strictly, so the line is always at the old phase or 1 ms early.

T1, first early wake 15:02:10.337Z, 115 wakes (58 E, 57 L), holds from 22.820 s:

```
E0 L2836 E5586 L5594 E5712 L5762 E6223 L6238 E6993 L7064 E7147 L7281 E7301 L7554 E7630 L7764 E7784 L8751 E8820 L8961 E8981 L15121 E15141 L15597 E15631 L15681 E15708 L16003 E16023 L16157 E16191 L16234 E16268 L16325 E16345 L16717 E16751 L16801 E16821 L16885 E16905 L17200 E17227 L17284 E17304 L17361 E17381 L17445 E17465 L17837 E17871 L17921 E17948 L18320 E18340 L18404 E18431 L18642 E18662 L18880 E18900 L19041 E19061 L19125 E19145 L19363 E19383 L19517 E19551 L19594 E19628 L19685 E19712 L19762 E19782 L20077 E20111 L20154 E20188 L20245 E20272 L20322 E20342 L20560 E20580 L20644 E20664 L20721 E20741 L20805 E20825 L21120 E21147 L21204 E21224 L21281 E21301 L21365 E21385 L21603 E21623 L21680 E21700 L21841 E21861 L22240 E22260 L22324 E22344 L22485 E22512 L22562 E22582 L22800 E22820
```

T2, first early wake 15:14:47.202Z, 91 wakes (46 E, 45 L), holds from 22.652 s:

```
E0 L3620 E7539 L7589 E7616 L15275 E15302 L15590 E15617 L15674 E15694 L15835 E15855 L16150 E16170 L16234 E16254 L16311 E16331 L16395 E16415 L16871 E16898 L16955 E16975 L17270 E17290 L17354 E17381 L17431 E17451 L17515 E17535 L17907 E17941 L17984 E18018 L18075 E18102 L18152 E18172 L18390 E18410 L18474 E18494 L18635 E18662 L18712 E18732 L18950 E18970 L19034 E19054 L19111 E19131 L19587 E19621 L19671 E19698 L19755 E19775 L19993 E20013 L20154 E20181 L21190 E21210 L21274 E21301 L21351 E21371 L21435 E21455 L21673 E21693 L21827 E21861 L21904 E21938 L21995 E22022 L22072 E22092 L22310 E22330 L22394 E22414 L22555 E22582 L22632 E22652
```

Share of the time at the new phase, per 2 s from the first early wake. T1: 1.00, 0.42, 0.03, 0.41, 0.96, 1.00, 1.00, 0.96, 0.84, 0.87, 0.83, 0.95, then 1.00. T2: 1.00, 0.81, 0.00, 0.22, 1.00, 1.00, 1.00, 0.95, 0.87, 0.85, 0.89, 0.94, then 1.00. So each is a pulse of about 3 s, about 4 s back, a second or two of short pulses to the new phase, and then the new phase with short returns to the old one (20 to 85 ms each) until about 22.7 s. The clean steps' first early wakes: 14:56:54.878 (pilot), 15:27:10.522, 15:39:29.928, 15:53:01.302, 16:08:31.078.

## [fable] 2026-12-13 16:59 UTC · decision
Gate 1 (Fable), 2026-12-13. Verdict: **APPROVED WITH CHANGES**; Requirements and Acceptance rewritten. Scope by the human decision of 2026-12-13: a decision for 0.2.1, no product code change.

1. **Split.** The fix (options 2 and 3 of the old body: detect and re-phase, or a clock model change) is the new story 677d6e, `epic:m2-windows`, `model:opus`, `hw:win-a`, backlog, no release tag, blocked by this story (it needs the render-step cases and their figures). 00a8b9 (Absorb re-phase correction outside the PI loop) is its arrival-side analogue and is named there. This story keeps option 1: the simulation and the soak rule.
2. **Harness.** `clock_sim` cannot inject the step today. `StallPattern::FramesLost` only moves the device line later, by a stall of 100 ms or more, through the render-gap rule (`RENDER_GAP_NS`). The minimal change is test-only, in `tests/clock_sim/sim.rs`: a list of signed shifts of the device line (`RenderStep { at_s, shift_s }`), applied in `Timing::wake` and recorded in `shifts` so that `device_frames` follows. A step of −1 ms makes one wake 1 ms early with `Y` continuing, which is what the wake log recorded. No RNG draw changes, so the existing runs and the determinism digest are unchanged. The sim uses the production `RenderDll`, `SlotClock` and ingest, so no product change is needed to model it.
3. **What the sim has to show.** The measured response is not that of the §5.6.2 model (a fill step applied at once). The likely reason is in the code: the render DLL has a 0.05 Hz bandwidth (`DLL_F3DB_HZ`), so a 1 ms step in the wake times enters the DLL fill over seconds (the measured trough is at about 7 s, not at once) and moves the DLL's rate estimate too. The worker confirms or refutes this with the `Ŷ − Y` and render-rate columns. Bands for "reproduces" are fixed in A4 so that the verdict is not chosen after the fact.
4. **The toggling steps are a second, harder check.** From the wake log (data note): each is a pulse of about 3 s, about 4 s back at the old phase, then the new phase for 85 % or more of the time until it holds at about 22.7 s. Measured response: about half that of a clean step (−0.48 / −0.56 ms, overshoot +0.3 ms). A model that only steps the wake times may or may not give that; if it does not, the verdict is "not reproduced" for T1 / T2, the worker stops, and the soak rule waits. Both sequences are in the data note, so the cases do not depend on the scratchpad.
5. **The pulse sweep** (20 cases) looks for the worst response to a step that goes back and returns; the window length and the in-window bound of the rule come from the worst case over all cases, not from the seven measured events alone.
6. **The soak rule is Q1** (question note), with three forms and Gate 1's recommendation (A: an exclusion window around a step identified from the wake log alone, with an in-window bound, counters never excused, and a limit on the number and size of steps). It can be decided in form now; its two numbers (W = 100 s, bound 1.2 ms) are provisional until the worker's decision note. SPEC text for the rule is committed only after the answer. TH-7 is not a hardware criterion (the true drift is not known on hardware); the trim deviation is reported.
7. **7793e1 is now blocked by this story**, because the human approves the rule before the soak runs. 7793e1 has not had its own Gate 1; this story only adds one acceptance item to it (Part B).
8. **Tags.** `hw:win-a` removed (no hardware in this story); `model:opus` and `release:0.2.1` kept. Not tagged `lane:a-load`: the only release run is the new test by name, and the worker asks the orchestrator before it.
9. **One PR, with a pause.** Part A (harness, tests, decision note) needs no answer. If Q1 is still open when Part A is ready, Part A is handed off alone and Part B follows in a second PR on this story.
10. Expected work: about half a day for Part A (harness and 26 cases, release run of a few minutes), an hour for Part B once Q1 is answered.

## [fable] 2026-12-13 16:59 UTC · question
Q1 for the human (through the orchestrator). **To be answered after the worker's Part A decision note** (the simulation confirms or corrects the two provisional numbers marked below); the form (A, B or C) can be chosen now. 7793e1 (C → A 1 h soak) is blocked on this story so that it does not run before the answer.

How should the hardware soaks (SPEC §7 M2 and M4: "zero underruns or overruns after warm-up and the fill within TH-10") treat a render line step such as the Mesh Card's? Without a rule, a 1 h soak on the Mesh Card fails TH-10 about five times (peaks of 0.8 to 0.94 ms against 0.5 ms).

**A. Exclusion window around each identified step (Gate 1 recommends this).**

- *The soak runs with the wake log* (`LANMIXER_WAKE_LOG`, SPEC §6.1) on the server, so that a step is identified from the render timing alone and not from the fill it is meant to excuse.
- *Identified render line step*: the render line phase (cumulative frames written against wake time, as in 3e2d19) moves by 0.5 ms or more between the 5 s median before and the 5 s median after a group of off-period wakes, where an off-period wake is a wake interval 0.5 ms or more off the period. The group is every off-period wake up to the last one before the phase holds for 10 s (one wake for a clean step, about 23 s of them for a toggling one). Not a step, and judged as before: anything with a late wake of 1.5 periods or more, a wait timeout, a wake that wrote other than one period, or padding 0 within 10 s of it.
- *Window*: from 2 s before the group's first off-period wake to **W = 100 s** after its last one (provisional: measured back within ±8 ppm 86 to 96 s after a clean step; the worker's simulation gives the worst case, and W becomes that worst case rounded up to the next 10 s if it is larger).
- *Inside the window*: TH-10 does not apply; instead `|fill_ms − setpoint_ms|` ≤ **1.2 ms** (provisional: measured 0.94 ms; the step is 1.0 ms) and the trim stays within 150 ppm of its median over the 60 s before the window (measured 124 ppm).
- *Never excused*: underruns, overruns, re-buffers, re-acquires, render faults and restarts stay at zero over the whole soak, windows included.
- *Limits*: at most 8 identified steps per hour (measured 4 to 5), each of at most 1.5 ms. More or larger: the soak reports and stops for a human decision; it does not pass.
- *Report*: every window with the step time, size, peak fill error, peak trim deviation and settle time, and the excluded total. Expect about 5 windows and 8 to 10 min excluded in a 1 h soak on the Mesh Card (about 15 % of it).
- TH-7 is not judged on hardware (the true drift is not known there); the trim deviation is reported, in and outside the windows.
- The rule is for hardware soaks only; no simulation run of §7 M1 uses it. It is provisional (Appendix B.1) and goes when 677d6e fixes the response.

**B. No window; a criterion that names the limit.** "The fill within ±0.5 ms of the setpoint for at least 80 % of the 1 Hz telemetry lines after warm-up and never beyond 1.2 ms; no counter moves." Needs no wake log. Weaker: it would also pass excursions that have another cause.

**C. Judge TH-10 on an endpoint without steps.** The M2 soak's pass criteria are judged on "Speakers (Realtek(R) Audio)" on A (no step in 75 min, c59652), and the Mesh Card soak is report-only for the fill. Simple, but the DAC that is used for listening then has no fill criterion.

Also to confirm: the known-limit line for the 0.2.1 notes (Requirements B, `## Changelog`): "Known limit: on some USB sound devices the device's playback timing steps by 1 ms now and then (on the test DAC every 12 to 15 minutes, at its 7 ms period). The server follows each step over about 90 seconds: every client's buffer moves by up to about 1 ms and the pitch shifts by up to about 0.012 % (0.2 cent), without a dropout. A fix is planned for a later version."

## [opus-worker] 2026-12-13 17:11 UTC · decision
Part A decision (opus-worker, 2026-12-13): **Reproduced.** S1, T1 and T2 are all inside the A4 bands. The closed loop with the production `RenderDll`, `SlotClock` and ingest, given only the wake-time step that the wake log recorded, reproduces the Mesh Card response to within a few percent. Q1's two provisional numbers do not cover the pulse sweep: **W = 150 s** (not 100 s) and an **in-window bound of 2.5 ms** (not 1.2 ms), with a trim bound of 180 ppm (not 150 ppm). Figures and reasons follow.

Runs: `full_render_step` in release, 26 cases × seeds 1 to 20 (520 runs of 420 s), on A. It passes in 6.0 s of test time (about 7.6 s wall time with the build cached). `render_step_1ms` (S1, seed 1) passes in debug in 3.6 s. Output is in the scratchpad (`66ca91\full_render_step.txt`). Extrema are taken over 1 s means of `fill_err_ms` and of the trim deviation (δ minus its median over the 60 s before the step), with a hysteresis of 0.1 ms or 5 ppm. Times are seconds after the first early wake, at the middle of each 1 s bin.

**Simulated against measured** (median over 20 seeds; S rows min to max over seeds where shown)

| Quantity | Measured (3e2d19) | S1 | S2 (−100 ppm) | S3 (+1 ms) | S4 (480) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| First fill trough | −0.76 to −0.83 ms at 6.8 to 7.6 s | −0.800 at 7.5 | −0.801 at 7.5 | +0.804 at 7.5 | −0.803 at 7.5 |
| Fill overshoot | +0.89 to +0.94 ms at 30 to 32 s | +0.917 at 32.5 | +0.916 at 32.5 | −0.917 at 32.5 | +0.916 at 32.5 |
| Later fill extrema | −0.51 / −0.53 at 56 s, +0.22 / +0.25 at 77 s | −0.535 at 58.5, +0.230 at 78.5 | −0.535, +0.230 | +0.534, −0.229 | −0.535, +0.229 |
| Trim extrema (ppm) | −120 to −124, +103 to +108, −72 to −78, +40 to +51 | −122.4, +105.9, −75.6, +43.8 | −122.4, +105.9, −75.5, +43.9 | +122.1, −105.4, +75.7, −43.8 | −122.3, +105.9, −75.7, +43.9 |
| Within ±8 ppm from | 86 to 96 s | 93.3 (91.7 to 94.4) | 93.1 | 93.2 | 93.2 |
| Peak \|fill err\| per block | 0.94 ms | 0.919 (0.911 to 0.925) | 0.918 | 0.919 | 0.918 |
| Peak \|trim dev\| per block | 124 ppm | 124.6 | 124.5 | 124.5 | 124.5 |
| Peak \|Ŷ − Y\|, back below 0.1 ms | (not measured) | 1.001 ms, 24.0 s | 1.001, 24.0 | 0.999, 24.2 | 1.002, 23.9 |
| Peak render DLL rate deviation | (not measured) | +70.5 ppm | +70.5 | −70.6 | +70.5 |
| True (ring) fill err min / max | (not measured) | −1.002 / +0.938 ms | −1.002 / +0.936 | −0.939 / +0.999 | −1.002 / +0.936 |
| Smallest raw above W_low | (not measured) | 2.53 ms (2.27 min) | 2.51 | 2.45 (1.84) | 2.83 (1.93) |
| Largest \|dδ/dt\| | 8 ppm/s slew | 8.00 ppm/s | 8.00 | 8.00 | 8.00 |

| Quantity | Measured 15:02 / 15:14 | T1 (15:02 replay) | T2 (15:14 replay) |
| :--- | :--- | :--- | :--- |
| First fill trough | −0.48 / −0.56 ms at about 3 to 4 s | −0.452 at 3.5 | −0.560 at 3.5 |
| Overshoot | +0.33 / +0.29 ms | +0.464 at 29.5 | +0.271 at 27.5 |
| Trim, first extremum | about −105 ppm | −108.1 | −100.7 |
| Event over after | about 37 s | last \|trim dev\| > 8 ppm at 57.5 s (52.9 to 65.0) | 39.2 s (38.5 to 43.3) |
| Peak \|Ŷ − Y\| | | 1.171 ms | 1.161 ms |

Verdict by the fixed A4 bands (medians over seeds):
- S1: trough −0.800 (band −0.95 to −0.65), overshoot +0.917 (+0.75 to +1.05), trim −122.4 / +105.9 / −75.6 / +43.8 (each within 15 ppm of −122 / +106 / −75 / +45), last above 8 ppm 93.3 s (76 to 106). **Reproduced.**
- T1: trough −0.452 (band −0.70 to −0.35), overshoot +0.464 (+0.15 to +0.50). **Reproduced**, although the overshoot is near the top of its band, and the event lasts longer than measured (57.5 s against about 37 s; no band).
- T2: −0.560, +0.271. **Reproduced.**
- Drift sign (S2), step sign (S3: an exact mirror) and period (S4, 480) do not change the response.

**Why the response differs from the §5.6.2 model.** The step enters through the render DLL and not as a fill step. At the step the true (ring) fill error goes to −1.00 ms at once, and `Ŷ − Y` goes to +1.00 ms: the DLL still predicts the old line. The DLL (0.05 Hz) pulls `Ŷ` onto the new line over about 24 s (`|Ŷ − Y|` below 0.1 ms from 24 s), so the DLL fill that the PI loop sees moves over seconds (trough at 7.5 s, not at once). To close a 1 ms phase error the second-order DLL has to swing its rate estimate, by +70 ppm of `fs_out`, and then take the swing back. That rate swing goes through `ρ` into the read side, so the slot sees the step and then a phase overshoot of its own: the +0.92 ms overshoot at 32 s is the DLL's ringing passed through the PI loop. The model of the table applies a 0.9 ms fill step directly to the PI loop and gives a −0.49 ms trough, +106 / −74 ppm and 55 s. The render-side step gives −0.80 / +0.92 ms, four trim swings (−122 / +106 / −76 / +44 ppm) and about 93 s. A toggling step (T1, T2) feeds the DLL a pulse first and then the step, which partly cancels its ringing. That is why its response is about half as large, as measured.

**Worst case over all 26 cases and 20 seeds** (the numbers Part B uses):

| Quantity | Worst | Where |
| :--- | :--- | :--- |
| Peak \|fill_err_ms\| (per block) | 2.164 ms | P(24, 24), seed 10 |
| Peak \|trim deviation\| | 163.8 ppm | P(24, 24), seed 10 |
| Last \|trim dev\| > 8 ppm after the last off-period wake | 147.5 s | P(24, 24), seed 1 |
| Last \|fill err\| (1 s mean) > 0.5 ms after the last off-period wake | 104.5 s | P(24, 24) |
| Last \|e_f\| > 0.5 ms after the last off-period wake | 105.8 s | P(24, 24) |
| Peak \|Ŷ − Y\| | 1.200 ms | P(24, 12) |
| \|True fill err\| | 2.002 ms | P(24, 24) |
| \|dδ/dt\| | 8.00 ppm/s (TH-8 10) | all |

Only S1 to S4, T1 and T2 (what was measured): peak fill error 0.925 ms, peak trim 125 ppm, last above 8 ppm 94.4 s after a clean step and 42 s after T1's last off-period wake. The pulse sweep is worse because a return 12 to 24 s after the step lands on the first trough or on the overshoot and adds to it: P(24, 24) gives fill extrema −0.80 / +2.05 / −2.14 / +1.34 ms. Every case and seed keeps no underrun, re-buffer, re-acquire or overrun, TH-8, TH-9 and TH-11, and the raw fill stays at least 1.84 ms above `W_low`.

**Correction to Q1's numbers** (Gate 1 rule: W is the worst case rounded up to the next 10 s if it is larger):
- **W = 150 s** after the group's last off-period wake (worst 147.5 s); the window still starts 2 s before the first.
- **In-window bound 2.5 ms** on `|fill_ms − setpoint_ms|` (worst 2.16 ms; 1.2 ms holds only for the measured kinds of step, 0.93 ms) and **180 ppm** on the trim deviation (worst 164 ppm). Both have about 10 to 15 % of margin over the simulated worst case, which matched the measurement within 3 % for the clean step.
- The limits stay as proposed: at most 8 identified steps per hour, each at most 1.5 ms.
- Expected exclusion on the Mesh Card: R1 has 6 windows totalling 16.1 min in 75 min, about 13 min per hour, or 21 % (with W = 100 s it would be about 11 min per hour).
- The `full_render_step` test asserts with these numbers: W = 150 s, 2.5 ms and 180 ppm in the window, and the steady TH-7 / TH-10 limits outside it. Every one of the 520 runs passes. With W = 100 s, 1.2 ms and 150 ppm, nine pulse cases fail the in-window bound, and P(3, 24) and P(24, 24) also fail steady TH-7 or TH-10 after the window.

**Identification rule, checked offline** (`66ca91\identify_steps.py`, read-only on the logs; output `66ca91\identify.txt`). An off-period wake is an interval 0.5 ms or more off the period. A group is off-period wakes each within 10 s of the previous one. A step is a phase move of 0.5 ms or more between the 5 s median before the group and the 5 s median after it, with no late wake of 1.5 periods or more, no timeout, no wake writing other than one period and no padding 0 within 10 s.
- 3e2d19 R1 (Mesh Card, 75.1 min): exactly 6 steps. First wakes 15:02:10.337 (last 15:02:33.157, 115 off-period wakes), 15:14:47.202 (last 15:15:09.853, 91), 15:27:10.522, 15:39:29.928, 15:53:01.302 and 16:08:31.078 (this group also holds two jitter wakes up to 16:08:38.022 under full load, so its window is 7 s longer). Sizes +0.966 to +0.995 ms. The 31 other groups of off-period wakes move the phase by 0.072 ms at most.
- 3e2d19 pilot: exactly 1 step, 14:56:54.878, +0.977 ms; 4 other groups, at most 0.024 ms.
- c59652 R1 (Realtek, 75.1 min): no step; 12 groups, at most 0.026 ms.
- No log has a disqualifying wake. The rule separates steps (≥ 0.97 ms) from everything else (≤ 0.072 ms) by a factor of more than 10.

## [orchestrator] 2026-12-13 17:13 UTC · decision
Answers Q1 [fable] 2026-12-13 16:59 UTC · Q1 for the human (through the orchestrator). **To be answered after the worker's Part A decision note** (the simulation confirms or corrects the two provisional numbers marked below); the form (A, B or C) can be chosen now. 7793e1 (C → A 1 h soak) is blocked on this story so that it does not run before the answer.
Human answer 2026-12-13 (orchestrator session, relayed to the worker): Q1 = "A: exclusion window (Recommended)": soak with the wake log on; each identified step excuses a window (W provisional ~100 s) with fill within a looser bound (provisional 1.2 ms), counters never excused, at most 8 steps per hour. The final W and bound come from the Part A sim note. Known-limit line for the 0.2.1 notes: "Yes, use it", numbers updated if the sim changes them. Applied with the Part A decision note numbers: W = 150 s, in-window fill bound 2.5 ms, trim 180 ppm.

## [opus-worker] 2026-12-13 17:13 UTC · handoff
Handoff (opus-worker, 2026-12-13). Parts A and B are on `feature/66ca91/render-step-decision`, not pushed.

Files: `crates/lanmixer-dsp/tests/clock_sim/sim.rs` adds `RenderStep`, `Config::render_steps`, `Timing::applied_steps`, `Trace::render_steps` and `Blk::ren_rate_ppm`. There are two asserts: `|shift_s|` below one period, and a step never makes a wake earlier than the previous one. No RNG draw is added. The new module `clock_sim/render_step.rs` holds the cases, the measures, the tables and the A4 band checks. `clock_sim/main.rs` gains `render_step_1ms`, `full_render_step` and the module-comment bullet. `render_steps: Vec::new()` is added in `scenarios.rs` and `holds.rs`, and `ren_rate_ppm` in `th7_windows.rs` and `pipeline_sim/harness.rs`. Docs: `docs/SPEC.md` gets the §5.6.2 sentences, the §5.11 "Render-line-step window", §6.1 Mesh Card, §7 M2 and M4, and an Appendix B.1 row. 7793e1 gets an acceptance item and a note holding the identification script. This story gets its `## Changelog`. Nothing changed under any `src/`.

Results: the release run of `full_render_step` (520 runs) passes in 6.0 s on A, so it adds well under a minute to the clock-sim CI job. `render_step_1ms` passes in debug in 3.6 s. `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` (debug, all pass) and `cargo doc` with `-D warnings` are all green. Verdict: reproduced. S1 gives −0.80 / +0.92 ms and −122 / +106 / −76 / +44 ppm, settling in 93 s. T1 gives −0.45 / +0.46 ms and T2 −0.56 / +0.27 ms. Over all cases the worst is 2.16 ms, 164 ppm and 147.5 s, all in P(24, 24). The rule's numbers therefore became W = 150 s, 2.5 ms and 180 ppm (Q1 proposed 100 s, 1.2 ms and 150 ppm). The offline identification found exactly 7 steps on the 3e2d19 logs and none on the c59652 log.

Unmet: CI green (acceptance 8) waits for the push and PR. Watch: the in-window bound more than doubles Q1's provisional 1.2 ms, and only because of the constructed pulse sweep. The measured kinds of step stay at or below 0.93 ms. The human approved "numbers from the sim note", but may want to see this.

## [orchestrator] 2026-12-13 17:28 UTC · decision
Human decision 2026-12-13 (orchestrator session, after Gate 2 of PR #176), relayed to the worker: option "(b) Tighter (Recommended)": "window 100 s after the last off-period wake, in-window fill within 1.2 ms, trim within 150 ppm; steps closer together than the window are reported with figures, not excused, and the soak stops for a human decision (like the 8-per-hour and 1.5 ms limits)." This replaces the 150 s / 2.5 ms / 180 ppm of the Part A decision note. Applied in SPEC §5.11, §5.6.2 and Appendix B.1, in the 7793e1 item and script, and in `render_step.rs`. The window bounds are asserted on the one-group cases (S1 to S4, T1, T2 and the pulses with both gaps under 10 s). The multi-group pulses assert only the never-excused items and print their figures for 677d6e.

## [opus-worker] 2026-12-13 17:28 UTC
Correction to the Part A decision note (Gate 2 finding 2). The note says the raw fill stays at least 1.84 ms above `W_low` in every case and seed. That is false. 1.84 ms is the minimum over S1 to S4 (S3, seed 3), and it is also the minimum over the one-group cases. Over all cases the minimum is 0.63 ms, in P(24, 24) (median 1.32 ms). P(1, 12) reaches 1.34 ms, P(3, 24) 1.69 ms and P(6, 24) 1.80 ms (`full_render_step` output, rows "min raw above W_low"). No run underran: TH-11 and zero underruns hold in all 520 runs. The second correction is in the decision note above: the window and bounds are now 100 s, 1.2 ms and 150 ppm, not 150 s, 2.5 ms and 180 ppm.

## [opus-worker] 2026-12-13 17:29 UTC · handoff
Gate 2 fixes (opus-worker, 2026-12-13), all ten items.
- `render_step.rs` uses W = 100 s, 1.2 ms and 150 ppm. The window, in-window and outside-window TH-7/TH-10 checks are asserted only for one-group cases (`Case::one_group`: S1 to S4, T1, T2, and P(1|3|6, 3|6)). Multi-group pulses assert the never-excused items and print the rest.
- The trim baseline is now the median over the 60 s before the window (as in SPEC).
- The report prints the worst case over the one-group cases and over all cases, including the least raw fill above `W_low`.
- `full_render_step` asserts `s1_reproduces` and `toggle_reproduces`.
- Results:
  - `full_render_step`: release, 5.98 s, passes.
  - Worst over the one-group cases: 0.927 ms, 125.0 ppm, last above 8 ppm 94.4 s after the last off-period wake, raw fill at least 1.84 ms above `W_low`.
  - Thinnest margin: in-window trim at 16.7 %.
  - S1, T1 and T2 are within the A4 bands.
  - `clock_sim` debug: 29 passed.
  - fmt, clippy `-D warnings` and doc `-D warnings` are clean.
- SPEC §5.11 is reworded, covering the window, the bounds, the limits (steps closer than the window, 8 in any 60 min, 1.5 ms), the disqualifier span, the 60 s group cap, the 100-wake medians, the 1000-wake streams, the rate bias, the Basis and the Scope. The §5.6.2 sentences and the Appendix B.1 row now cite the `clock_sim` render-step runs.
- 7793e1: the item is reworded (the script does the windows and the limits; peaks and settle are read by hand from telemetry), and the revised script is in a new note.
- The identification script was re-run: R1 6 steps (11.1 min excluded in 75.1 min), pilot 1, Realtek 0, no limit hit, no group longer than 60 s.
- Correction note added (`W_low`), and the T1 duration and pulse figures are noted on 677d6e.

## [orchestrator] 2026-12-13 17:37 UTC · review
Gate 2 (Fable, PR #176): round 1 CHANGES REQUIRED (the 150 s / 2.5 ms / 180 ppm bounds rested on the corner of a constructed pulse sweep, put to the human, who chose (b): 100 s / 1.2 ms / 150 ppm with steps closer than the window reported and stopping the soak; and a false 1.84 ms margin claim, corrected by note), plus eight non-blocking findings. All fixed in 2d05288; round 2 APPROVE. The reviewer reran `full_render_step` (release, identical output) and `identify_steps.py` (6 steps in R1, 1 in the pilot, 0 on Realtek). Expected exclusion on the Mesh Card about 9 min per hour. CI green on 2d05288 (run 49140764337, 10 checks; clock-sim jobs 191 s ubuntu, 165 s windows). Nit left: 7793e1 holds two script blocks, the first marked superseded.
