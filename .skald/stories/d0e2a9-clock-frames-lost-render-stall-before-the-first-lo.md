---
title: "Clock: frames-lost render stall before the first lock (backlog at the acquisition clamp, TH-6 missed)"
status: "done"
rank: 400
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["709261", "dcf2fb"]
assignee: "opus-worker"
created_at: "2026-12-08T12:59:36Z"
updated_at: "2026-12-12T20:57:33Z"
---
## Requirements

*Gate 1 (Fable, 2026-12-08, `dev` at 01b7bb9). Split from 709261 at its Gate 1; the first text is replaced. Blockers 709261 (the fill bound after the first lock) and dcf2fb (the pre-lock refill) are merged. The decisions and their reasons are in the Gate 1 decision note; Q1 (below, in the notes) does not block this story.*

### The defect (unchanged on `dev`)

A frames-lost render stall (a WASAPI-style loop: the stalled frames stay in the slot ring as a backlog) before the first lock is worked off by the acquisition loop at its 2000 ppm clamp (2 ms of fill per second), and the lock waits for it. `clock_sim` `full_prelock_render_stall`, printed only (48 kHz +100 ppm, 480/480, 60 s, seeds 1 to 20, stall 1.0 s after the first Primed block; log of dcf2fb's final run):

* 115 ms: `δ` at the clamp 54.73 s (median) to 54.98 s; first lock 58.60 s (median) after the first Primed block, none within 60 s in at least one seed (TH-6: 15 s); no re-buffer.
* 500 ms: `δ` at the clamp 58.23 to 58.47 s; no seed locks within 60 s.

SPEC §5.6.3 states it twice: "Render stalls before the first lock" (last sentence) and "Fill bound", Limits (3).

### R1. The rule: a pre-lock backlog bound in `SlotClock`

Add to `crates/lanmixer-dsp/src/clock.rs` (`pre_block`, `post_block`, `Scratch`, the module doc) a fourth cause of the clock's re-buffer request. It is one-sided: it acts on a surplus only, and only when the ring itself holds the surplus.

* **Input.** `PreBlockInput` gains `w: u64`, the block's step 1 `W` snapshot (`crates/lanmixer-dsp/src/render.rs` has it as `w` where it builds `PreBlockInput`; the `clock_sim` and `pipeline_sim` rigs and the unit rigs pass theirs). `pre_block` keeps it in `Scratch`.
* **Ring excess.** In `post_block`, at the position the block rendered from: `ring_excess = w − (out.r + out.phi) − target_frames`, input frames (f64, may be negative), and `ring_excess_ms` in ms of `fs_in`.
* **Hold.** In every block in which the loop updates before the first lock (Streaming, not frozen), after the update, with `e` that update's PI error (acquisition has no low-pass, so this is the unfiltered `e`): if `e > FILL_BOUND_MS` **and** `ring_excess_ms > PRELOCK_RING_EXCESS_MS`, the slot's hold time `over` (the existing `over_s`) grows by `T_block`; otherwise `over = 0`. A frozen block leaves it unchanged. `over = 0` at every Start of Streaming, on a new generation and on an output device (re)open, as now, and also in the block in which the loop locks (the post-lock rule then starts its own hold on `e_f`, which starts from 0).
* **Request.** Before the first lock the clock requests a re-buffer when all of these hold: the stream is in **Streaming** at the start of the block (not Concealing); `over ≥ FILL_BOUND_HOLD_S`; and the spacing of the fill bound allows it (`!reprimed || since_reprime_s ≥ FILL_REPRIME_SPACING_S`, the same per-generation state as the post-lock rule: a re-prime by either rule starts the spacing for both). It is OR-ed with the pre-lock refill. The request sets `Scratch::fill_bound`, so `post_block` starts the spacing when the PLC applies it.
* **Constants.** `FILL_BOUND_MS` (10 ms), `FILL_BOUND_HOLD_S` (0.5 s) and `FILL_REPRIME_SPACING_S` (10 s) are reused. New: `pub const PRELOCK_RING_EXCESS_MS: f64 = 5.0` (*provisional*).
* **Re-prime.** Nothing new: the PLC applies the request as any re-buffer (fade-out over `F`, Priming with `R` kept); the ordinary Priming exit skips the backlog down to the target (`plc::prime_skip`, unchanged); `SlotClock::start_streaming` (unchanged) resumes in acquisition with `δ = I` = the last trim (here the +2000 ppm clamp; the dcf2fb rule), the setpoint on the target. It counts `rebuffers`, not `underrun`.
* **Not changed:** the post-lock fill bound, the c11f29 refill, the pre-lock refill, `prime_skip`, `start_streaming`, the lock criterion, the target rules, `PlcCore`. A deficit (`e < 0`: a pre-lock target rise in Streaming, dcf2fb's residual) never counts, so no existing hold or burst-step run can re-prime through this rule.
* **Real-time rules.** Arithmetic on existing per-slot state only: no allocation, lock or blocking on the render path (PLAN §6 item 11).

### R2. Base measurement first (before the rule is switched on)

On the branch with the rule's code present but its request forced off (or on `dev`), over the full `clock_sim` set, `clock_sim_startup`'s default set and the `pipeline_sim` release set, report in a note:

* the largest pre-lock `e` (ms) that stays above `FILL_BOUND_MS` for 0.5 s of loop updates, per test, outside the frames-lost rows, and the `ring_excess_ms` in those blocks;
* the largest pre-lock fall of the applied target in one block (a fall is a real surplus and would count).

Expected: nothing outside the frames-lost rows meets the hold. If a run does (a pre-lock target fall above the bound, a start-up transient, a catch-up stall), stop and record it in a `--kind decision` note with the run and the numbers before changing any bound; do not tune the constants to make a table pass.

### R3. Tests

* **Unit** (`crates/lanmixer-dsp/src/clock/tests.rs`, the closed-loop rig the 709261 tests use, loop not yet locked):
  * `prelock_backlog_requests_after_the_hold`: a +50 ms step of both the fill and the ring: the first request comes 0.5 s (± 2 blocks) of loop updates after the step, in Streaming.
  * `prelock_backlog_needs_the_ring`: a reading +50 ms above the target with the ring on the target (`w − r − target` within ±1 ms): no request in 10 s. This is the reading error of 21ec31 and of 10ae96's records.
  * `prelock_backlog_ignores_a_deficit`: a −50 ms step (or a +50 ms target rise): no request from this rule in 10 s.
  * `prelock_backlog_below_the_bound`: +9 ms in fill and ring: no request in 10 s.
  * `prelock_backlog_not_in_concealing`, `prelock_backlog_shares_the_spacing` (a second request only 10 s of render time after the block that applied the first, also when the loop locks in between), `prelock_backlog_hold_resets_at_the_lock`.
* **`clock_sim`** (`crates/lanmixer-dsp/tests/clock_sim/prelock_stall.rs`, `main.rs`): the frames-lost cases move from `printed_cases` to an asserted frames-lost set with their own bounds (below). `sim::Blk` gains the ring excess and which rule requested a re-buffer; if 10ae96 has merged first, reuse the fields it added (`rebuffer_chain.rs` reads the DLL fill minus the ring fill) instead of adding a second set.
  * Asserted cases, seeds 1 to 20, 60 s, capture 480: 115 ms and 500 ms at 1.0 s (the story's two); 115 ms at 0.3 s and at 2.5 s; 300 ms at 1.0 s at −100 ppm, at 44.1 kHz → 48 kHz, and with render blocks 128 and 1024 (8 cases, 160 runs). Seed 1 of 115 ms at 1.0 s joins the default set as `prelock_frames_lost_115ms`.
  * Bounds on judged runs (every run of an asserted case must be judged): (a) the first lock at most 15 s after the first Primed block (TH-6, judged as dcf2fb fixed it: from the session's first Primed block, a re-prime does not restart the count); (b) TH-9 over the whole run; (c) exactly one re-buffer, requested by this rule, applied at most 0.75 s after the stall ends, and `reacquires == 0`; (d) the re-prime does not change the target: `target_ms` in the block after the Primed block equals `target_ms` in the requesting block, exactly (orchestrator ruling 2026-12-12, decision note; it replaces "`target_ms` at the end within 0.25 ms of the run without a stall", which is now printed only); (e) `δ` at the acquisition clamp for at most `prelock_hold::CLAMP_EXTRA_S` (2.0 s) more than the same seed's run without a stall; (f) no underrun and no Concealing entry in the whole run; (g) at the Primed block after the re-prime the skip is not limited by `W_low` (it equals `fill − target_frames − m`), and the true fill error (ring fill against the target, the sawtooth removed as 709261's check does) is within ±1.0 ms 5 s after the stall ends.
  * Printed only, with the same columns (the report says per case how many of 20 seeds meet (a) to (g)): frames-lost stalls of 20, 50 and 99 ms at 1.0 s. Below `RENDER_GAP_NS` there is no render-gap rule, and between 10 ms and about 15 ms plus the arrival sawtooth the rule may or may not fire (Limits, R4). If all 20 seeds of a printed case meet the bounds, assert it.
  * The 2 s catch-up stall, the PR #74 row and its holds-only row stay as they are.
* **`pipeline_sim`** (`crates/lanmixer-dsp/tests/pipeline_sim/`): one release-set case next to `release_set_render_stall_frames_lost`, the same stall (0.3 s frames lost) placed 1.0 s after the first Primed block, seeds 1 to 3: one re-buffer, no underrun, the output below full gain for at most 600 frames at 48 kHz around it (709261 measured 574), TH-13, TH-14, `render_faults == 0`, first lock within TH-6.

### R4. Text

* SPEC §5.5 step 5 and §5.5.2: the request has four causes; before the first lock the backlog bound in Streaming besides the pre-lock refill in Concealing; "the clock loop resumes ... before it" covers both.
* SPEC §5.6.3: "Render stalls before the first lock" (the frames-lost pattern is now re-primed; measured numbers); "Fill bound": a paragraph "Before the first lock" with the rule of R1, why it is one-sided and why the ring must confirm, and Limits (3) rewritten: (3a) a backlog between 10 ms and about 15 ms plus the arrival sawtooth may not fire and is worked off at the clamp (2 ms/s); (3b) a reading above the ring while the ring also holds more than 5 ms above the target can still be skipped past the target (the skip is `prime_skip`'s, limited only by `W_low`): the reading error itself is story 21ec31, the skip after a wrong reading 10ae96; (3c) a deficit before the lock is not bounded (Q1). "First lock" and "Start of Streaming": the pre-lock re-buffer is no longer only the pre-lock refill.
* SPEC §5.6.4 "Before the first lock", Residual: the open reference to this story becomes the decision (a rise in a playing stream is not re-buffered; Q1 records the alternative).
* SPEC §5.11 "TH-6 after a pre-lock re-buffer": names both pre-lock causes. §5.12 `rebuffers`: the fourth cause. §7 M1 item 5 "Pre-lock render-stall run" and the `pipeline_sim` list: the new asserted set, bounds and measured numbers; the line citing this story as the residual regime of the pre-lock chain stays (it is the deficit side).
* Appendix B.1: rows "Re-buffer request" and "Fill bound" (or a new row "Pre-lock backlog bound", *provisional*), with R2's base numbers and the measured table.
* `clock.rs` module doc and constants, `clock_sim/main.rs` and `prelock_stall.rs` docs.
* A `## Changelog` section in this story (users hear it: a render stall in the first seconds of a stream costs one short break instead of up to minutes of raised latency and pitch).

### Scope against 10ae96 and 21ec31

* **10ae96** (in progress: the underrun chain after a *post-lock* fill-bound re-prime on a wrong fill reading). This story does not change the post-lock rule, `prime_skip` or the resume rules, so it neither fixes nor moves that chain. Its own rule cannot start one from a reading error alone, because the ring must hold the surplus (R1). If 10ae96 lands a fix in `clock.rs` or SPEC §5.6.3 Limits (2) first, rebase and keep both texts.
* **21ec31** (ready, blocked by 10ae96, not on 0.2.1: a *pre-lock* fill reading above the ring that the acquisition clamp follows). Out of scope here. The ring condition keeps this rule from firing on it (unit test `prelock_backlog_needs_the_ring`); the clamp still follows the wrong reading exactly as on `dev`. For 21ec31's item 3: two rules, not one; this story leaves it the ring-excess value in `SlotClock` and in `sim::Blk`.
* **CPU.** While a 10ae96 worker runs sim sets on machine A, agree the timing of the full `clock_sim` sets with the orchestrator; timing-sensitive hardware steps wait until no cargo, rustc or sim process has run for 30 s.

### Machine A step (agent run; the code PR does not wait for it)

As 709261's step, moved before the lock: server on A with the WASAPI output, one `capture_mode = "mock"` client on A (quiet tone, audible on the output for the run: tell the orchestrator first; nothing on the machine is changed). Suspend only the thread named `lanmixer-wasapi-render` (`SuspendThread` / `ResumeThread`, found by `GetThreadDescription`) for 300 ms, started within 1.5 s of the first telemetry sample that shows the slot Streaming in a new session. No human step, no machine C.

## Acceptance

- [x] Gate 1 decision (rule, bound, the pre-lock target-rise case) recorded; the one human choice is Q1 and does not block the work
- [x] R2's base numbers are in a note before the rule is on: no run outside the frames-lost rows meets the hold (or a decision note names the run and stops)
- [x] `clock.rs`: the pre-lock backlog bound of R1 (`PreBlockInput::w`, ring excess, hold, request in Streaming only, shared spacing, `PRELOCK_RING_EXCESS_MS`); no change to `prime_skip`, `start_streaming`, `PlcCore` or the post-lock rules
- [x] Unit tests of R3 pass by name: `prelock_backlog_requests_after_the_hold`, `prelock_backlog_needs_the_ring`, `prelock_backlog_ignores_a_deficit`, `prelock_backlog_below_the_bound`, `prelock_backlog_not_in_concealing`, `prelock_backlog_shares_the_spacing`, `prelock_backlog_hold_resets_at_the_lock`
- [x] `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_prelock_render_stall`: the 8 asserted frames-lost cases × seeds 1 to 20 are all judged and meet (a) to (g): first lock ≤ 15 s after the first Primed block, exactly one re-buffer ≤ 0.75 s after the stall ends, the target unchanged across the re-prime (exact), `δ` at the clamp ≤ base + 2.0 s, no underrun, skip not limited by `W_low`, true fill error within ±1.0 ms 5 s after the stall; the 20, 50 and 99 ms rows are printed with the count of seeds that meet the bounds
- [x] Default set: `cargo test --locked -p lanmixer-dsp --test clock_sim prelock_frames_lost_115ms` passes
- [x] Unchanged: every other table of the full `clock_sim` set (loss-free matrix, events, `full_holds`, `full_render_stall`, `full_render_stall_irregular`, the pre-lock catch-up and Priming cases, the PR #74 row, `full_prelock_hold` H1 to H5), `clock_sim_startup`'s default set and the `pipeline_sim` release set are identical to the base (diff of the logs in the handoff note); in them no re-buffer is requested by the new rule
- [x] `pipeline_sim` release set: the pre-lock frames-lost case of R3 passes for seeds 1 to 3 (one re-buffer, ≤ 600 frames below full gain, TH-13, TH-14, `render_faults == 0`, lock within TH-6)
- [x] SPEC §5.5 step 5, §5.5.2, §5.6.3, §5.6.4, §5.11, §5.12, §7 M1 item 5 and Appendix B.1 updated as R4 says, with the measured before/after numbers; module docs updated; `## Changelog` section added
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` pass, including the `no_alloc_*` tests; nothing on the render path allocates, locks or blocks
- [x] Machine A (agent run, after the code is reviewable; the PR does not wait for it): 3 runs with the rule, per run `rebuffers` rises by exactly 1 within 3 s of the resume, `underrun`, `restarts`, `reacquires` and `render_faults` do not rise, and from 5 s after the resume `|δ|` is below 500 ppm with the fill within 1 ms of the target; 1 run on `dev` without the rule records how long `δ` stays at +2000 ppm (expected about 150 s for 300 ms). Numbers, and what the run does not show, in a note; a run in which the suspension came after the lock is repeated, not counted

## Changelog

A render stall on the server in the first seconds of a stream (for example a Windows audio thread held up for a few hundred milliseconds) now costs one short break of about 12 ms instead of up to a minute or more of raised latency with the pitch 3.5 cents sharp, and the stream settles within the usual 15 s.

## [opus-worker] 2026-12-08 20:11 UTC
Evidence from dcf2fb (opus-worker, 2026-12-08) for this story's question: should a playing stream be re-buffered before the first lock? dcf2fb's pre-lock refill re-buffers only from Concealing. After one re-buffer the target covers the hold that caused it. A later, longer hold that raises the target again without draining the ring is still followed at the acquisition clamp (2 ms/s).

`clock_sim` `full_prelock_hold`, case H3: holds of 20, 30 and 40 ms at 0.9, 2.4 and 3.9 s after the first Primed block; 48k +100 ppm, 480/480, unseeded; 20 seeds. In 6 seeds the last rise (3.94 s, the 40 ms hold) comes in Streaming after the last pre-lock re-prime, with no underrun after it:
- seeds 10, 14, 17, 18, 19: one re-buffer (re-prime 2.45 s); `δ` at the clamp 5.95–5.96 s (0.00–0.01 s without holds; 17.5–17.7 s without the rule); first lock 11.04–11.05 s (8.6 s after the re-prime).
- seed 13: one re-buffer (re-prime 0.94 s; the 30 and 40 ms holds both rose in Streaming); 9.50 s at the clamp (0.23 s without holds); first lock 14.28 s, 0.72 s inside TH-6.

The other 14 seeds re-buffer twice: about 1.44 s at the clamp, lock about 7.0 s. H5 (one 15 ms hold, printed only) is the pure form of this regime: 17 of 20 seeds do not underrun and keep `δ` at the clamp for 4.5–4.7 s, with or without the rule.

dcf2fb asserts that any H3 seed over the +2.0 s clamp allowance is exactly this regime (orchestrator decision on dcf2fb's question). A rule here would turn those seeds' clamp time into a break of about the rise. Logs: scratchpad\hw-dcf2fb\sims\final2-prelock.log ("Pre-lock hold residual").

## [fable] 2026-12-09 01:37 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at 01b7bb9): APPROVE for kickoff, body rewritten. One PR, model:opus. No split: the rule, its tests and the SPEC text are one result. No sims were run at this gate (a 10ae96 worker has the CPU); the numbers below are from dcf2fb's final log, the SPEC and the code.

**D1. The rule is extended to acquisition, one-sided.** Before the first lock a surplus `e > FILL_BOUND_MS` held for `FILL_BOUND_HOLD_S` of loop updates requests a re-buffer in Streaming. A deficit never counts. Reasons:
* A frames-lost backlog is a surplus; every pre-lock target rise (c11f29 burst-step and hold runs, dcf2fb H1 to H5) is a deficit, because the setpoint is the target in every block. The sign separates the two cases the story feared mixing, so the rule cannot turn a target rise into a re-prime.
* The trade for a surplus is already decided. The human's answer to a00397 Q1 is "by size": a large fill error takes one short break. SPEC §5.6.2 (output device reopen) uses the same reasoning for the stale backlog ("about 25 s per 50 ms, with an audible pitch offset all that time, no lock within TH-6"). Here it is one break of about 12 ms below full gain (709261 measured 574 frames) against 54.7 to 55.0 s at +2000 ppm for 115 ms, and over 58 s (250 s by the rate) for 500 ms, with no lock within TH-6. I did not ask again.
* The error is the unfiltered `e` (acquisition has no low-pass). One block at or below the bound restarts the hold, which is the wanted behaviour for a one-block spike.

**D2. The ring must confirm the surplus** (`ring_excess_ms > PRELOCK_RING_EXCESS_MS` = 5 ms, with `ring_excess = W − (R + φ) − target_frames`). The post-lock rule trusts the DLL fill, and 10ae96's records show what that costs when the reading is above the ring (a re-prime whose skip leaves the ring at `W_low`, then about 25 underruns a second). The same reading error occurs before the lock (a71b96 runs 7 and 21, story 21ec31): run 21's reading stayed 10 ms or more above the target for about 3 s, run 7 had three such excursions with no audible break. Without the ring condition this rule would re-prime in each of them and make them worse. A real backlog is in the ring; a reading error is not. 5 ms is half the bound: the raw ring sits below the smoothed fill by the arrival sawtooth (0 to one packet, plus jitter), so a threshold equal to the bound would miss real backlogs, and 0 would leave no margin against an early packet. Cost: a real backlog between 10 ms and about 15 ms plus the sawtooth may not fire and is worked off at 2 ms/s (under 10 s; printed rows 20 and 50 ms show it). Provisional; the worker may propose another value with the printed rows as evidence, in a decision note.

**D3. Bound, hold, spacing: the 709261 constants.** 10 ms: below it the acquisition loop clears the surplus in at most 5 s at the clamp, inside TH-6 next to a median lock of 4.2 s. 0.5 s hold: the same as the lock hold, so a surplus that would fire has also kept the loop from locking. The 10 s spacing is shared with the post-lock rule (one per-generation timer), so at most one fill-bound re-prime of either kind per 10 s.

**D4. Streaming only, not Concealing.** A stream with a real surplus does not underrun. A surplus reading in Concealing is a reading error (run 21, samples 12 and 13), which is 21ec31's case.

**D5. The re-prime and the resume are unchanged.** `prime_skip` and `start_streaming` stay as they are: the resume is in acquisition with `δ = I` = the last trim (dcf2fb's rule), here +2000 ppm. By the loop's model (ω = 2.88 rad/s, ζ = 0.8) that start gives a dip of about 0.3 ms 0.4 s later and no time at the clamp to speak of; dcf2fb measured 0.32 ms for the mirrored case. If the measured runs show more than acceptance bound (e) allows, report it; do not change the start rule in this story.

**D6. TH-6 is judged as dcf2fb fixed it**: from the session's first Primed block; a pre-lock re-prime does not restart the count (SPEC §5.11). Expected from dcf2fb's once-re-buffered runs: lock about 5 to 9 s after the first Primed block for a stall at 1.0 s. The acceptance bound is the 15 s of TH-6.

**D7. The pre-lock target-rise case stays as it is** (dcf2fb's residual, SPEC §5.6.4: a rise in a playing stream with no underrun is followed at the clamp). That closes "whether to re-buffer a playing stream is story d0e2a9" with: not in this story. The alternative is a real trade of a break against a pitch excursion and is put to the human as Q1; the story does not wait for the answer. If the human picks a symmetric rule, it is a follow-up story with its own Gate 1 (the deficit side needs the c11f29 and dcf2fb tables re-measured).

**D8. §5.5.2 "never a re-buffer before the first lock"** is already gone since dcf2fb (the pre-lock refill). This story adds a second pre-lock cause; R4 lists the passages.

**D9. Scope against 10ae96 and 21ec31.** Neither blocks this story and it blocks neither. 10ae96 is the post-lock chain after a re-prime on a wrong reading: untouched here. 21ec31 is the pre-lock wrong reading that the clamp follows: untouched here, and D2 keeps this rule out of it. Stated limit (R4, Limits 3b): a wrong reading together with a real ring surplus above 5 ms can still skip past the target, because the skip is limited only by `W_low`; closing that belongs to whoever takes 10ae96's fix candidate (1) (limit the skip so the ring keeps the target), not here. Run 21 of a71b96 is therefore not expected to change with this story.

**D10. Hardware.** One agent-run step on A (the render thread suspended for 300 ms just after the stream starts), no human step and no machine C. The code PR does not wait for it. It needs a quiet machine, so it is run when no sim worker is active.

Rubric (PLAN §5): testable acceptance (named tests, bounds, commands); one worker, one PR; RT rules respected (arithmetic on per-slot state); no security surface; SPEC sections named.

## [fable] 2026-12-09 01:37 UTC · question
For the human (Gate 1, Fable, 2026-12-08). Does not block this story: the worker builds option 1.

Before the first lock (the first seconds of a stream), when a longer network hold raises the buffer target while the stream is playing and the ring does not run dry, the stream is 10 to 20 ms short of its new target. Which is preferred?

Numbers from the simulation (dcf2fb, case H3: holds of 20, 30 and 40 ms in the first 4 s, 20 seeds; 6 seeds end in this state) and case H5 (one 15 ms hold, 17 of 20 seeds):

1. **No break (recommended; today's behaviour).** The loop makes up the deficit at its limit of 2 ms per second: the pitch is about 3.5 cents flat for 4.5 to 4.7 s (H5), 5.95 s (five H3 seeds) or 9.5 s (one H3 seed), and the lock comes 11.0 to 14.3 s after the start instead of about 7 s (the worst is 0.72 s inside the 15 s limit TH-6). No gap in the audio.
2. **One break when the deficit is over 10 ms.** The stream fades out, waits for the missing audio and fades in: a silence of about the deficit, 11 to 19 ms in those H3 seeds (derived from the clamp times at 2 ms/s, not measured), plus about 12 ms of fades, about 25 to 30 ms in all. The 5.5 to 9 s of flat pitch go away and the lock is expected about 7 s after the start (as in the seeds that re-buffer twice). H5's 9 ms deficit is under the bound and stays as in option 1.
3. **One break only when the deficit is over 20 ms** (10 s or more at the limit, so the 15 s lock limit would be missed): none of the simulated seeds would break; it only guards the lock time against larger rises.

Why 1: 3.5 cents for a few seconds in the first seconds of a stream is hard to hear, and a 25 ms dropout in a playing stream is not; the stream has just started and has already had one re-buffer in these runs. This story's rule handles only the opposite case (too much audio in the ring after a render stall: one 12 ms break instead of 55 s or more sharp and late), which follows your earlier answer "by size" (a00397 Q1). Option 2 or 3 would be a follow-up story.

## [human] 2026-12-09 01:55 UTC · decision
Answers Q1 [fable] 2026-12-09 01:37 UTC · For the human (Gate 1, Fable, 2026-12-08). Does not block this story: the worker builds option 1.
No break (Recommended): keep today's behaviour; a pre-lock deficit is followed at the acquisition clamp.

## [orchestrator] 2026-12-09 01:55 UTC · decision
Human answer (via the orchestrator's AskUserQuestion, 2026-12-09): acceptance item 11's audible mock-tone run on A is approved: "Yes, run it (Recommended)". The agent runs it when ready; no device or setting changes.

## [opus-worker] 2026-12-12 20:15 UTC
R2 base measurement (acceptance 2). Tree: branch HEAD a04381a (4252847 + origin/dev) with only the pre-lock backlog bound's request forced off (`let backlog = false && ...`; the hold, the ring excess and every measure kept), scratchpad\wt\d0e2a9-base. Run on A 2026-12-12, release: `clock_sim` full set (`--ignored`) and default set, `clock_sim_startup` `manual_startup_400_seeds` (32,000 runs), `pipeline_sim` release set (8 tests) and default set. Logs: scratchpad\d0e2a9\sims\base-*.log, table "Pre-lock backlog bound (d0e2a9)" at the end of every margins report; summary by scratchpad\d0e2a9\r2.py.

Outside the frames-lost rows (155 scenario labels, 37,411 runs over the five logs: loss-free matrix, events, c11f29 holds, long-outage probe, catch-up and irregular render stalls, post-lock frames-lost stalls, the pre-lock catch-up, Priming and PR #74 cases, `full_prelock_hold` H1-H5, the 400-seed start-up set, the whole pipeline release and default sets):
- No run has a pre-lock stretch of loop updates with e > 10 ms lasting 0.5 s (ring not checked): 0 runs, so no e or ring excess to report in such blocks.
- The rule's own hold (e > 10 ms and ring > 5 ms) never got above 0.00 s.
- The largest pre-lock fall of the applied target in one block is 0.000 ms (before the lock the target never fell in one block in any run).
So nothing outside the frames-lost rows meets the hold; the stop rule does not apply and no bound was changed.

Frames-lost rows (base, rule off; every seed holds): largest e in held blocks / ring excess there: 115 ms 104.4 / 103.1 ms, 300 ms 289-297 / 289-296 ms, 500 ms 489.4 / 488.0 ms, 50 ms 36.6 / 38.0 ms, 99 ms 84.6 / 88.0 ms; the hold reaches 16 to 58.6 s (the backlog is worked off at the clamp). 20 ms: no stretch held (the backlog is under the bound once the render DLL error is counted; see the handoff).

## [opus-worker] 2026-12-12 20:15 UTC · decision
Bound (d) of R3 fails in 4 of 160 asserted runs; I have not changed (d) or any constant. A ruling is needed.

Final run (branch a04381a, `full_prelock_render_stall`, seeds 1 to 20): 156/160 asserted runs meet (a) to (g). The 4 that fail meet every bound except (d) (`target_ms` at the end within 0.25 ms of the no-stall run):
- 500 ms @1.0 s +100 ppm, seed 14: dtarget +0.500 ms
- 115 ms @2.5 s +100 ppm, seed 14: dtarget +0.500 ms
- 300 ms @1.0 s -100 ppm, seed 10: +0.292 ms; seed 12: +0.375 ms

Cause (traced with a probe run of the applied target per block, then removed): the network trace of the seed has a fresh-head rise at a fixed time (seed 14: 4.91 s; seeds 10 and 12 at -100 ppm: 4.31 s), the same in both runs. `Target::update` treats it differently by lock state (§5.6.4): before the first lock `held = max(held, fresh)` and the target is `required + held`, so the rise is taken; after the lock the target only rises when `required > frames`. The no-stall run has locked before the event (seed 14: 3.56 s; seed 10: 4.297 s; seed 12: 4.199 s), the stall run has not (it locks at 6.70, 7.27, 5.96 and 6.01 s), so only the stall run takes the rise, and it is never given back (the fall needs `frames - required > 2·fresh` for FALL_HOLD_S after the lock). Seed 14 no stall: 26.146 ms at the end; with the stall: 26.646 ms (one step, +0.5 ms at 4.91 s).

So (d) measures the delay of the first lock (the stall delays it by 1.6 to 3.7 s in these seeds, still within (a)), not anything the re-prime does to the target: the target is not touched by the re-buffer or `prime_skip`. The base (rule off) fails (d) in 3 to 10 seeds per case for the same reason and for the later lock. The difference is within one fresh-head step.

Options (for Gate 2 / the coordinator, not done):
1. Keep (d) at 0.25 ms but judge it against the target the stall run has at the moment the no-stall run locks plus any rise both runs take after it, i.e. compare only rises the stall run took after its own lock. More code in the check, same meaning as intended.
2. Replace (d) by "the re-prime does not change the target": `target_ms` in the block after the Primed block equals the one in the block before the request (exact). This is what (d) is meant to show and it holds in all 160 runs if the target rule is untouched (to be confirmed by a rerun if chosen).
3. Widen (d) to one fresh-head step (0.5 ms) - this is tuning a bound to pass the table, so I do not propose it.
I recommend 2. Acceptance item 4 does not name (d) in its list but says "meet (a) to (g)", so the item is not met until this is ruled.

## [opus-worker] 2026-12-12 20:16 UTC
Option 2 checked with a temporary probe (not committed): in all 160 asserted frames-lost runs the applied target in the block after the Primed block of the re-prime equals the target in the block that requested the re-buffer (0 runs with a change). Final-set results otherwise, for the record: 156/160 meet (a) to (g); rebuffer 0.549 to 0.640 s after the stall end (B128 0.549, B1024 0.640); lock median 4.98 to 6.24 s, worst 7.26 s after the first Primed block; at the clamp at most 0.56 s more than the no-stall run; skip equals fill - target in every run; true fill error 5 s after the stall at most 0.039 ms; no underrun, no Concealing entry, TH-9 1.000. Printed rows: 20 ms 0/20 (no request: the backlog is under the bound, worked off in about 5.3 s at the clamp), 50 ms and 99 ms 0/20 (the rule re-primes 0.60 to 0.62 s after the stall, but (a) fails: first lock 26.05 / 28.11 s median; the 20 ms row also locks at 22.65 s and the base locks the 20 and 50 ms rows at the same times, so the late lock after a short pre-lock stall is not from this rule).

## [opus-worker] 2026-12-12 20:18 UTC · decision
Ruling on bound (d) (orchestrator, 2026-12-12), quoted: "Ruling on d0e2a9 bound (d), as orchestrator: take option 2. Replace (d) with "the re-prime does not change the target", checked exactly in every run (the target after the Primed block equals the target in the requesting block). Keep printing the end-target difference from the no-stall run as an informational column. Edit the acceptance item text so it matches the new check, and record the ruling with its reason in a decision note, quoting this. Don't widen any bound."

Reason (from my earlier decision note): the old (d) compared the end target with the run without a stall. Before the first lock, `Target::update` takes a rise in the needed head straight away; after the lock it does not. The stall run locks later, so it takes a head rise the no-stall run, already locked, does not (+0.29 to +0.5 ms in 4 of 160 runs). So the old (d) measured the later lock, not the re-prime. What (d) is meant to show is that the re-buffer and `prime_skip` leave the target alone, and the new check tests that directly.

Done: R3 (d) and acceptance item 4 reworded. `prelock_stall.rs` now checks (d) as `target_ms` in the block after the Primed block minus the requesting block's `target_ms`, which must be exactly 0. It prints that step per run, and keeps the end-target difference as "max |dtarget end| ms (info)". No bound was widened. Rerun of `full_prelock_render_stall` (release, seeds 1 to 20): 160 of 160 asserted runs meet (a) to (g), and the target step across the re-prime is 0.000 ms in every run. The end-target difference, now informational, is at most 0.500 ms. The short-stall lock delay seen in the printed rows is filed as 259949.

## [opus-worker] 2026-12-12 20:33 UTC
Machine A, acceptance 11 (opus-worker, 2026-12-12, approved audible tone run).

Setup:
- Server: WASAPI shared mode on the Realtek endpoint, named in the config (`output_device = "Realtek"`; the log shows "Speakers (Realtek(R) Audio)", 48 kHz, 480-frame period).
- Client: one local mock (997 Hz at -45 dBFS, 1 ms packets) on 192.168.1.31, ports 55311/55310.
- Both use a scratch `state_dir` under the worker scratchpad, emptied before each run; the `burst memory` log line points there.
- `%LOCALAPPDATA%\lanmixer` did not exist before or after.
- No device, default or machine setting was changed, and only the processes I started were stopped (Ctrl-Break, clean exit).
- Stall: only the server's `lanmixer-wasapi-render` thread was suspended (SuspendThread) for 300 ms, about 2.0 s after the session was admitted, i.e. at once after the first Streaming telemetry row. That is before the first lock: in the rule runs `δ` was 1012 to 2000 ppm right after the re-buffer (acquisition resume with `δ = I`; a post-lock re-prime resumes in tracking, `|δ|` ≤ 60 ppm in 709261's runs), and rule2's row 0.4 s after the resume shows the backlog (fill 303.9 ms, target 26.33 ms, `δ` +2000 ppm).
- Binaries: release builds of the branch (code as in 4252847) and of the base tree. The base tree is a04381a, i.e. dev plus this branch with only the request forced off. It is not plain `dev`, but it behaves the same, since that one line is the rule.

With the rule (3 runs, about 58 s each; suspensions 303, 303 and 307 ms):
- `rebuffers` +1 in every run, first seen in the 1 Hz telemetry 0.75, 1.39 and 0.75 s after the resume (within 3 s).
- `underrun`, `restarts`, `reacquires` and `render_faults` stayed at 0.
- From 5 s after the resume: max `|δ|` 23.2, 13.5 and 17.9 ppm; max `|fill - target|` 0.04, 0.02 and 0.02 ms.
- At most one 1 Hz row at or above 1000 ppm after the resume, the last 0.8 s after it.
- At the end: `δ` -6.8 to -9.5 ppm, fill on the target.

Without the rule (dev-like, 1 run, 198 s, 306 ms):
- The backlog stayed in the ring: fill 304.5 ms against a 26.85 ms target.
- `δ` at +2000 ppm in 138 one-second rows, until 137.4 s after the resume. The fill fell 2.0 ms/s (230 ms at 37 s, 150 ms at 77 s, 69 ms at 117 s) to the target at about 138 s.
- No re-buffer, underrun, restart, re-acquire or render fault.
- The target rose 26.85 to 27.67 ms meanwhile. The story expected about 150 s for 300 ms; measured 138 s, because the backlog was 277 ms.

What these runs do not show:
- The rule's cause is not in the telemetry, so the pre-lock claim rests on the timing and on `δ` after the re-buffer.
- The 1 Hz rows cannot give the re-buffer time closer than 1 s.
- No listening judgement was recorded: the tone was audible, but nobody checked by ear for the about 12 ms break.
- One device, one stall length, one client.
- The short-stall lock delay (story 259949) was not tried here.

Logs and scripts: worker scratchpad `d0e2a9\hw\` (`rule1`-`rule3`, `dev1` server and client logs, `*-susp.txt`, `ana2.py`).

## [opus-worker] 2026-12-12 20:33 UTC · handoff
Handoff (opus-worker, 2026-12-12). Branch `feature/d0e2a9/prelock-frames-lost-stall`, not pushed. Acceptance 11/11.

What changed:
- `crates/lanmixer-dsp/src/clock.rs`: the pre-lock backlog bound of R1.
  - `PreBlockInput::w`, the ring excess at the rendered position, the hold on `e > 10 ms` and ring excess > `PRELOCK_RING_EXCESS_MS` (5 ms, provisional).
  - The request only in Streaming, sharing the fill bound's spacing; the hold is reset at the lock block.
  - `RebufferRule` and the `rebuffer_rule()` / `ring_excess_ms()` accessors for the sims.
  - No change to `prime_skip`, `start_streaming`, `PlcCore` or the post-lock rules. `render.rs` and `tests/clock_ingest.rs` only pass `w`.
- Unit tests: the 7 R3 tests in `clock/tests.rs`. `fill_bound_never_requests_before_the_first_lock` now puts the ring on the target, so its 300 ms surplus is a reading, not a backlog.
- `clock_sim`:
  - The `Blk` fields and a "Pre-lock backlog bound (d0e2a9)" table in every margins report (also in `clock_sim_startup`).
  - In `prelock_stall.rs`: 8 asserted frames-lost cases with bounds (a) to (g), the 20/50/99 ms rows printed only, a frames-lost summary table, and the default test `prelock_frames_lost_115ms`.
  - Bound (d) is "the re-prime keeps the target", exactly, per the orchestrator ruling (decision note). The end-target difference is printed as information.
- `pipeline_sim`: `release_set_prelock_render_stall_frames_lost` (300 ms at 1.0 s, seeds 1 to 3).
- `.github/workflows/ci.yml`: that test is added to the pipeline-sim release list, and the grep becomes "8 passed". The story asks for the case in the release set, and CI runs the release set by name. The orchestrator approved keeping it.
- SPEC: §5.5 step 5, §5.5.2, §5.6.3 ("Render stalls before the first lock", "Before the first lock", Limits 3a-3c, "First lock", "Start of Streaming"), §5.6.4, §5.11, §5.12, §7 M1 item 5 (new "Frames lost before the lock" set) and Appendix B.1 (the "Re-buffer request" row gets a fourth cause; new row "Pre-lock backlog bound"). The story has a `## Changelog` section.

Results:
- R2 base, rule forced off: no run outside the frames-lost rows meets the hold (155 scenarios, 37,411 runs). The stop rule did not apply and no constant was tuned.
- `full_prelock_render_stall`: 160 of 160 asserted runs pass.
  - Re-buffer 0.549 to 0.640 s after the stall.
  - First lock median 4.98 to 6.24 s, worst 7.26 s (before: 57.8 s or later, or none within 60 s).
  - At the clamp at most 0.56 s longer than the no-stall run (before: 54.7 to 58.7 s at the clamp).
  - True fill error 5 s after the stall at most 0.039 ms (before: 96 to 481 ms).
- Base against final, by log section: only the frames-lost rows and their summaries differ, and no backlog re-buffer appears anywhere else.
- `pipeline_sim`: 1 re-buffer, 574 frames below full gain, 0 underruns, TH-13, TH-14, `render_faults == 0`.
- Checks: fmt, clippy (`-D warnings`), doc (`-D warnings`) clean; `cargo test --workspace --locked` 939 passed.
- Machine A: see the hardware note. 3 of 3 rule runs pass; the dev-like run stays at +2000 ppm for 137 s.

Open:
- Story 259949 (filed, backlog): a 20 to 99 ms pre-lock frames-lost stall locks at about 22 to 28 s with or without this rule, a TH-6 question.
- 10ae96 (PR #157) also touches `clock_sim/sim.rs` (it adds `run_with_readings`). This branch adds `Blk` fields and does not use that function. Whichever merges second rebases; expect a small conflict in `sim.rs` and possibly `report.rs`.
- Limits 3b (a wrong reading plus a real ring surplus can skip past the target) is left to 10ae96/21ec31, as Gate 1 said.
- `PRELOCK_RING_EXCESS_MS` stays provisional. The 20 ms row is the evidence for its cost: about 5.3 s at the clamp, no re-prime.

## [opus-worker] 2026-12-12 20:49 UTC
Correction to the machine A note (Gate 2 finding 3; no rerun).

The note said each suspension came "at once after the first Streaming telemetry row". That is not accurate. The script polls the server log only after the client launcher returns, which takes about 2 s, and its pattern also matched one Priming row. Measured from the server log and `*-susp.txt` (one clock):
- rule1: the first Streaming row is at 20:26:20.983, the suspension began at 22.923, so 1.94 s after it (about 2.03 s after admission).
- rule2: the first Streaming row is at 20:27:34.456, the suspension began at 35.758, so 1.30 s after it.
- rule3: the row logged as `seen_streaming_row` (20:28:35.924) is a **Priming** row. The first Streaming row is at 36.928, and the suspension began at 36.866, 0.06 s before that row and 1.97 s after admission.
- dev1: the suspension began 1.30 s after the first Streaming row.

Pre-lock evidence, per run:
- rule1 and rule3: `δ` = +1012 and +1033 ppm in the first row after the re-buffer. That is the acquisition resume with `δ = I` (clamp trim); a post-lock re-prime resumes in tracking.
- rule2: the row 0.4 s after the resume shows `δ` +2000 ppm with fill 303.9 ms against a 26.33 ms target, i.e. the backlog at the acquisition clamp before the request.
- dev1: `δ` at +2000 ppm from the first row after the resume for 137 s.

The other numbers of the note are unchanged.

## [orchestrator] 2026-12-12 20:57 UTC · review
Gate 2 (Fable, PR #158): APPROVE, no blocking findings. RT safety, base comparison, the 10ae96 merge and the bound (d) ruling were checked. The non-blocking findings were fixed in eccfe5d (SPEC short-stall lock times, Limits (3d), hardware-note correction, render.rs comment); the remaining nits are in triage story b0e910. CI green on eccfe5d (all 10 checks).
