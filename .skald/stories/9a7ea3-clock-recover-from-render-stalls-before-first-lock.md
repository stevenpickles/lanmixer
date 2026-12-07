---
title: "Clock: recover from render stalls before first lock"
status: "done"
rank: 100
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["a00397"]
assignee: "claude"
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-07T04:15:01Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-06), on dev at f4e93d3 (a00397's
render-gap rule is merged). The original text asked for a designed
recovery rule. That is deferred: the premise is measured first, and this
story changes no clock code.

### Premise, and why it has to be measured again

Found during PR #74 Gate 2 round 2 (story 0a9415): in one 20 s run of the
`server_runtime` tone test under host load, with three sender stalls and
the normal-priority wall-clock mock driver waking 20 to 115 ms late, the
pre-lock target ratcheted up to 56 ms, `δ` stayed at the 2000 ppm
acquisition clamp and the loop never locked.

Two mechanisms were mixed in that observation:

* **Arrival side.** The target rises only through `observed_burst_ms`,
  which is measured between accepted datagrams (SPEC §5.6.4). So the
  ratchet to 56 ms came from the sender stalls, not from the late driver.
  Before the first lock the setpoint is the target, there is no
  re-buffer, and the acquisition loop makes up a fill step at 2 ms per
  second at its clamp (§5.6.3). That is story dcf2fb (a hold before the
  first lock), not this one.
* **Render side** (this story). A late render block before the first
  lock: the render DLL is young, the lock criterion's hold can be
  interrupted, and since a00397 a block 100 ms or more late is a render
  gap (the DLL keeps its rate, has no point, the PI loop is frozen; with
  fewer than two points it re-initialises, §5.6.2). After the first lock
  a00397 measured stalls of 0.15 and 0.5 s as harmless even on the old
  DLL (`|Ŷ − Y|` ≤ 0.004 ms). Nothing has measured them before the lock.

### Step 1: measure (test code only)

A new `clock_sim` run, "pre-lock render stall", in
`crates/lanmixer-dsp/tests/clock_sim/` (a new module beside
`render_stall.rs`, using `sim::RenderStall`, which can be placed at any
time). Stall times are given from the first Primed block of the same
seed's run without a stall (the stall changes no RNG draw); a case in
which that run has locked before the stall starts is not a pre-lock case
and is reported, not judged. `sim::Config::render_stall` may become a
list for the repeated-stall case, provided every existing table stays
identical.

Asserted set, 60 s, seeds 1 to 20, catch-up pattern with overdue blocks
100 µs apart, 48 kHz at +100 ppm, capture and render blocks 480:

* one stall of 20, 50, 99, 115, 150 or 500 ms, starting 0.3, 1.0 or
  2.5 s after the first Primed block (18 cases);
* three stalls of 115 ms starting 1.0, 2.5 and 4.0 s after it;
* the 115 ms stall at 1.0 s also at −100 ppm, at 44.1 kHz +100 ppm, and
  with render blocks 128 and 1024.

Bounds of the asserted set:

* (a) the first lock at most 15 s after the first Primed block (TH-6,
  as `Stats::lock_s` measures it);
* (b) TH-9 over the whole run (`δ` never beyond the acquisition clamp
  before the lock or the tracking clamp after it);
* (c) `rebuffers == 0` and `reacquires == 0`;
* (d) `target_ms` at the end of the run within 0.25 ms of the same
  seed's run without a stall (a render stall does not move the target).

Printed for every case, not asserted: the lock time and its difference
from the run without a stall (median and worst), the time `δ` spent at
the acquisition clamp, entries into Concealing and underruns, the largest
`|Ŷ − Y|` after the stall, and the loss-free post-lock figures (TH-7
settle and steady peaks, the largest `|e_f|` from 5 s after the lock).

Printed only (no bound): the frames-lost pattern for 115 and 500 ms at
1.0 s; a 2 s catch-up stall at 1.0 s (it overruns the 1.2 s ring before
the lock); and the **PR #74 pattern**: the three 115 ms render stalls
together with three network holds of 40 ms (`sim::Hold`) just before
each, on an unseeded session.

### Step 2: decide by the result

* **The problem is gone** when every judged run of the asserted set
  meets (a) to (d). Then: the asserted set stays in `clock_sim` as a
  regression (seed 1 of the 115 ms stall at 1.0 s in the default run, the
  whole set under `#[ignore]` in the full set that the `clock-sim` CI job
  runs); SPEC §7 M1 item 5 gets a "pre-lock render stall" paragraph with
  the cases, the bounds and the measured worst cases, and §5.6.3 one
  sentence that a render stall before the first lock needs no rule of its
  own (with the reference). The story is closed with that evidence: no
  clock change, no recovery rule. If the PR #74 pattern alone misses
  15 s, its numbers go into a note on dcf2fb, which owns the arrival
  side.
* **The problem is still there** when a judged run misses (a) to (d).
  Then this story's PR still contains only the run: the failing bound is
  printed instead of asserted for the failing cases (named in the test
  with this story's id), the passing cases stay asserted, and SPEC §7
  describes the run and the measured failure. The worker writes a design
  note (the mechanism seen in the traces, and the options with their
  cost: a re-prime before the first lock, letting the target fall before
  the lock, holding the hold timer across a gap, others), asks the human
  with a `--kind question` note, and files the recovery rule as a new
  story blocked on that answer. The worker does not implement a rule.

### Not in this story

* No change under `crates/lanmixer-dsp/src` or any other `src`. No TH-*
  value, PI gain, clamp, setpoint, target, hysteresis or re-buffer rule
  changes (PLAN: only the human decides those).
* No file under `crates/lanmixer/tests` (story e00bda is changing them in
  parallel). The doc comment of
  `raw_socket_session_writes_the_tone_to_the_wav` cites this story; if
  the result makes that sentence wrong, say so in the handoff note and
  leave the edit to a triage item.
* The arrival side before the first lock (dcf2fb) and the fill error
  after the first lock (709261).
* No hardware run: everything is simulation on virtual time, on A or CI.

## Acceptance

- [x] Re-measurement on the fixed DLL (dev at or after f4e93d3): the "pre-lock render stall" run exists in `clock_sim` and a note gives, per case over seeds 1 to 20, the lock time (median, worst) and its difference from the run without a stall, the time at the acquisition clamp, Concealing entries, the end `target_ms` difference, and which of bounds (a) to (d) each case meets; the printed-only cases (frames lost, 2 s, the PR #74 pattern) are in the same note
- [x] The note states the outcome by the rule of step 2: "gone" (every judged run of the asserted set meets (a) to (d)) or "still there" (with the failing cases and seeds)
- [x] If gone: `prelock_render_stall_115ms` (default run, seed 1) and `full_prelock_render_stall` (`#[ignore]`, seeds 1 to 20, run by `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`) assert (a) to (d) and pass; SPEC §7 M1 item 5 and §5.6.3 are updated as in step 2; the story is closed with the note as evidence and no recovery rule
- [ ] If still there: the same two tests pass with the failing bound printed, not asserted, for the named failing cases only; SPEC §7 M1 item 5 describes the run and the failure; a design note, a `--kind question` note for the human and a new story for the recovery rule (blocked on the answer) exist; no rule is implemented
- [x] The PR #74 pattern's numbers are copied into a note on dcf2fb
- [x] No regression: the `--nocapture` tables of every existing `clock_sim` release scenario are identical before and after (diff recorded in the handoff note); `report_is_deterministic` passes; the `clock-sim` and `pipeline-sim` CI jobs pass
- [x] `git diff dev --stat` shows only `crates/lanmixer-dsp/tests/`, `docs/SPEC.md` and `.skald/`: nothing under any `src`, nothing under `crates/lanmixer/tests`, no TH-* value changed
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [fable] 2026-12-07 01:45 UTC · context
From a00397's Gate 1 (Fable, 2026-12-07): blocked by a00397, which adds a render-gap rule to the render DLL (gaps of 100 ms or more). The 20 to 115 ms late wakes described here are below that bound and the mechanism here (pre-lock target ratchet, acquisition at the clamp) is separate, but re-measure the premise on the fixed DLL before designing; a00397's clock_sim render-stall generator can place the stall before the first lock. 709261 covers the same question after the first lock.

## [fable] 2026-12-07 03:38 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVE with the body rewritten. Checked against dev at f4e93d3 and SPEC §5.6.2 to §5.6.4.

1. **The first acceptance item is the re-measurement** on the fixed DLL (a00397's Gate 1 note). It is a new `clock_sim` run with render stalls of 20 to 500 ms placed before the first lock, judged by TH-6 as it stands (15 s), TH-9, zero re-buffers and re-acquires, and an unchanged target.
2. **If the problem is gone the story closes with the evidence**: the run stays as a regression, SPEC §7 M1 item 5 records it, and no recovery rule is written.
3. **If it is still there the worker does not design a fix into the code.** Any fix changes a target, setpoint, PI or re-prime rule, which only the human decides (PLAN). The PR then carries the run with the failing bound printed; the design note, the question for the human and a new story for the rule follow. Either way this story is one PR with no change under `src`.
4. **The premise mixed two mechanisms.** The target ratchet to 56 ms in the PR #74 run cannot come from the render side: `observed_burst_ms` is measured between accepted datagrams (§5.6.4), so it came from the sender stalls. That part is dcf2fb (a hold before the first lock). This story is limited to the render side; the mixed PR #74 pattern is run for information and its numbers go to dcf2fb.
5. **What a00397 already showed:** after the first lock, 0.15 and 0.5 s stalls did not disturb the old DLL (≤ 0.004 ms). Before the lock the DLL is young, the hold can be interrupted and a gap with fewer than two points re-initialises, so the measurement is still needed, also around the 100 ms gap bound (99, 115 and 150 ms are in the set).
6. **Stale text removed from the body:** the design request ("allow a re-prime before first lock ... or let the target fall") is now the conditional follow-up; "TH-6-style bounds" is TH-6 itself.
7. **Files and sequencing with e00bda.** This story owns `crates/lanmixer-dsp/tests/clock_sim*` and SPEC §5.6.3 / §7 M1 item 5; e00bda owns `crates/lanmixer/tests/{common/mod.rs,server_runtime.rs,skeleton.rs}`. No shared file, so they can run in parallel. The sentence in `server_runtime.rs` that cites this story is not edited by either. The runs are on virtual time, so e00bda's load runs on A only slow them.
8. **Machines.** A or CI only; no human step, no need for C.

No question for the human now. One arises only in the "still there" branch (which recovery rule), raised by the worker with the measured numbers.

## [opus-worker] 2026-12-07 03:57 UTC
Measurement (acceptance 1 and 2), opus-worker, on dev at f4e93d3 plus this branch (no `src` change; the a00397 render-gap rule in place). Run: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture --exact full_prelock_render_stall` (`clock_sim/prelock_stall.rs`). 60 s, seeds 1 to 20, catch-up pattern with overdue blocks 100 µs apart unless named, capture blocks 480. Stall offsets are from the first Primed block of the same seed's run without a stall (the loss-free matrix cell, same RNG name; 0.060 to 0.069 s in the 48 kHz +100 ppm 480/480 cell). "lock" is `Stats::lock_s` (from the first Primed block). Judged = the run without a stall had not locked when the first stall (or hold) began; every run of every case was judged (the earliest no-stall lock in the 48 kHz +100 ppm 480/480 cell is 3.40 s after the first Primed block, seed 7, after the latest first stall at 2.5 s). TH-9 (bound (b)) and rebuffers/reacquires (bound (c)) were met by every run of every case, including the printed-only ones.

**Outcome: GONE.** Every judged run of the asserted set (23 cases x 20 seeds = 460 runs, all judged) meets (a) to (d). Worst cases: first lock 7.05 s (bound 15 s; three 115 ms stalls), lock delay against the run without a stall 1.46 s (500 ms at 2.5 s; 1.37 s for three 115 ms stalls; at most 0.31 s for every single stall of 150 ms or less), time at the acquisition clamp 0.98 s (500 ms at 0.3 s; 0.23 s in the cell without a stall), end target 0.042 ms from the run without a stall (bound 0.25 ms), no Concealing entry and no underrun in any run, `|Ŷ − Y|` ≤ 0.088 ms from the stall on. Loss-free post-lock figures (printed): TH-7 settle peak ≤ 6.56 ppm, steady peak ≤ 2.75 ppm, largest `|e_f|` from 5 s after the lock ≤ 0.017 ms. The cases around the 100 ms render-gap bound (99, 115, 150 ms) behave alike: lock delay ≤ 0.13 s at 48 kHz +100 ppm 480/480.

Per case, over the 20 seeds (the asserted set first, then the printed-only cases):

| case | judged | lock med / worst (s) | lock minus no-stall med / worst (s) | at acq clamp med / worst (s) | Concealing entries max | underruns max | max abs(target end minus no-stall) (ms) | max abs(Yhat - Y) after (ms) | (a)/(b)/(c)/(d) met (judged runs) |
|---|---|---|---|---|---|---|---|---|---|
| 20ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.00 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0611 | 20/20/20/20 |
| 20ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.00 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0117 | 20/20/20/20 |
| 20ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.00 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0058 | 20/20/20/20 |
| 50ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.02 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0681 | 20/20/20/20 |
| 50ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.00 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0117 | 20/20/20/20 |
| 50ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.00 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0062 | 20/20/20/20 |
| 99ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.02 | 0.00 / 0.16 | 0 | 0 | 0.000 | 0.0774 | 20/20/20/20 |
| 99ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.09 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0200 | 20/20/20/20 |
| 99ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.01 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0060 | 20/20/20/20 |
| 115ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.13 | 0.00 / 0.39 | 0 | 0 | 0.000 | 0.0858 | 20/20/20/20 |
| 115ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.11 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0106 | 20/20/20/20 |
| 115ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.11 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0053 | 20/20/20/20 |
| 150ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.13 | 0.00 / 0.41 | 0 | 0 | 0.000 | 0.0872 | 20/20/20/20 |
| 150ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.04 / 6.71 | 0.00 / 0.11 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0106 | 20/20/20/20 |
| 150ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.02 / 6.71 | 0.00 / 0.11 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0075 | 20/20/20/20 |
| 500ms@0.3s catch-up 100us 48k +100ppm B480 | 20/20 | 5.11 / 6.71 | 0.00 / 0.30 | 0.00 / 0.98 | 0 | 0 | 0.000 | 0.0803 | 20/20/20/20 |
| 500ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.23 / 6.71 | 0.00 / 0.65 | 0.00 / 0.23 | 0 | 0 | 0.000 | 0.0106 | 20/20/20/20 |
| 500ms@2.5s catch-up 100us 48k +100ppm B480 | 20/20 | 5.29 / 6.71 | 0.05 / 1.46 | 0.00 / 0.23 | 0 | 0 | 0.042 | 0.0050 | 20/20/20/20 |
| 115ms@1.0s,115ms@2.5s,115ms@4.0s catch-up 100us 48k +100ppm B480 | 20/20 | 5.22 / 7.05 | 0.08 / 1.37 | 0.00 / 0.23 | 0 | 0 | 0.021 | 0.0106 | 20/20/20/20 |
| 115ms@1.0s catch-up 100us 48k -100ppm B480 | 20/20 | 5.09 / 6.17 | 0.00 / 0.31 | 0.00 / 0.29 | 0 | 0 | 0.000 | 0.0081 | 20/20/20/20 |
| 115ms@1.0s catch-up 100us 44.1k +100ppm B480 | 20/20 | 5.02 / 6.32 | 0.00 / 0.11 | 0.00 / 0.25 | 0 | 0 | 0.000 | 0.0087 | 20/20/20/20 |
| 115ms@1.0s catch-up 100us 48k +100ppm B128 | 20/20 | 4.73 / 7.01 | 0.00 / 0.01 | 0.00 / 0.12 | 0 | 0 | 0.000 | 0.0065 | 20/20/20/20 |
| 115ms@1.0s catch-up 100us 48k +100ppm B1024 | 20/20 | 5.00 / 6.57 | 0.00 / 0.23 | 0.00 / 0.66 | 0 | 0 | 0.000 | 0.0235 | 20/20/20/20 |
| 115ms@1.0s frames lost 48k +100ppm B480 | 20/20 | 58.60 / inf | 53.62 / inf | 54.73 / 54.98 | 0 | 0 | 1.542 | 0.0106 | 0/20/20/3 |
| 500ms@1.0s frames lost 48k +100ppm B480 | 20/20 | inf / inf | inf / inf | 58.23 / 58.47 | 0 | 0 | 1.542 | 0.0106 | 0/20/20/3 |
| 2000ms@1.0s catch-up 100us 48k +100ppm B480 | 20/20 | 6.08 / 14.87 | 0.91 / 8.88 | 0.00 / 0.23 | 0 | 0 | 0.417 | 0.0106 | 20/20/20/19 |
| 115ms@1.0s,115ms@2.5s,115ms@4.0s catch-up 100us + 40ms holds@0.9s,2.4s,3.9s 48k +100ppm B480 | 20/20 | 21.07 / 21.49 | 15.97 / 17.79 | 17.45 / 17.79 | 3 | 3 | 37.583 | 0.0145 | 0/20/20/0 |
| none + 40ms holds@0.9s,2.4s,3.9s 48k +100ppm B480 | 20/20 | 21.02 / 21.39 | 15.94 / 17.73 | 17.62 / 17.92 | 3 | 3 | 37.583 | 0.0145 | 0/20/20/0 |

Printed-only cases:

* **Frames lost, 115 and 500 ms at 1.0 s.** The device line moves by the stalled frames, so the frames that arrived during the stall stay in the ring as a backlog of the stall length. Before the lock the setpoint is the target, so the acquisition loop works it off at its 2000 ppm clamp (2 ms/s): `δ` at the clamp 54.2 to 55.0 s (115 ms) and 58.2 to 58.5 s (500 ms) of the 60 s run; first lock 57.95 to 58.91 s after the first Primed block for 115 ms in 19 seeds (none within 60 s in seed 2), none within 60 s for 500 ms in any seed. Bound (d) met in 3 of 20 seeds (end target 1.54 ms from the run without a stall at worst); no Concealing entry, underrun, re-buffer or re-acquire; `|Ŷ − Y|` ≤ 0.011 ms against the moved line. This is the backlog mechanism of story 709261 (there after the first lock); a note with these numbers is on 709261. It is not a catch-up (render-gap) problem and is outside this story's asserted set.
* **2 s catch-up at 1.0 s** (overruns the 1.2 s ring): first lock 6.08 s median, 14.87 s worst (8.88 s later than without the stall), no Concealing entry or underrun, (d) missed in 1 seed (0.417 ms); TH-7 settle peak ≤ 14.19 ppm.
* **PR #74 pattern** (three 115 ms stalls at 1.0, 2.5 and 4.0 s, each 0.1 s after a 40 ms network hold, unseeded session, 48 kHz +100 ppm 480/480): first lock 20.80 to 21.49 s (median 21.07 s; 14.78 to 17.79 s later than without), `δ` at the acquisition clamp 17.33 to 17.79 s, target raised from about 26.5 ms to 63.73 ms in every seed (end target +37.08 to +37.58 ms), 3 Concealing entries and 3 underruns in every seed, no re-buffer or re-acquire. **The same three holds without the stalls** give the same numbers (lock 20.73 to 21.39 s, clamp 17.49 to 17.92 s, target 63.73 ms, 3 underruns): the PR #74 failure is the arrival side (dcf2fb), not the render stall. Numbers copied to dcf2fb.

Consequence for step 2: no recovery rule, no design note, no question for the human, no new story. The set stays as a regression (`prelock_render_stall_115ms` in the default run, `full_prelock_render_stall` under `#[ignore]` in the clock-sim job); SPEC §7 M1 item 5 has the "pre-lock render-stall run" paragraph, §5.6.3 the sentence that a render stall before the first lock needs no rule of its own.

## [opus-worker] 2026-12-07 04:02 UTC · handoff
Handoff (opus-worker). Outcome by the step 2 rule: **gone** (measurement note above). No `src` change, no rule, no TH-* value.

Files: `crates/lanmixer-dsp/tests/clock_sim/prelock_stall.rs` (new: cases, configs placed from the no-stall run's first Primed block, bounds (a) to (d), summary table); `main.rs` (`prelock_render_stall_115ms` default, `full_prelock_render_stall` `#[ignore]`, picked up by the clock-sim job's `--ignored`); `sim.rs` (`Config::render_stall: Option` -> `render_stalls: Vec`, per-stall state in `Timing`; `holds.rs`, `scenarios.rs`, `render_stall.rs` follow); `docs/SPEC.md` §5.6.3 (one bullet) and §7 M1 item 5 ("Pre-lock render-stall run" paragraph). Notes added on dcf2fb (PR #74 numbers, item 5) and 709261 (frames-lost backlog before the lock: lock about 58 s after first Primed for 115 ms, none in 60 s for 500 ms).

Test design notes: the stall runs use the matrix cell's name so the RNG equals the no-stall run (checked: the "stall seen" harness check requires the first block at or after each stall's end to follow its predecessor by at least len - 1 ms; asserted on every run of the asserted set). Judging: all 460 asserted runs were pre-lock (judged).

Results:
* `full_prelock_render_stall` (release): ok, 0 failures; 23 asserted cases x 20 seeds all meet (a)-(d); worst lock 7.05 s, worst lock delay 1.46 s, worst end-target diff 0.042 ms, 0 Concealing/underruns.
* Item 6 (no regression): before (dev at f4e93d3 + nothing) and after, `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture --test-threads=1`, the same without `--ignored`, and `pipeline_sim release_set_render_stall`: `diff` of the outputs (minus cargo's Finished/Running/"finished in" lines) shows only `running 5 tests` -> `running 6 tests` / `26` -> `28`, the new ignored-list line and the inserted blocks of the two new tests; 0 changed or removed table lines; pipeline_sim render-stall output identical. `report_is_deterministic` passes. Local pipeline-sim CI equivalent (all six `release_set_*`): 6 passed. CI jobs themselves not yet run (no push): item 6 left unticked until CI is green.
* fmt --check, clippy --workspace --all-targets -D warnings, rustdoc -D warnings: clean. `cargo test --workspace --exclude lanmixer` plus `-p lanmixer --lib --bins --test config_cli --test config_examples`: 35 test binaries ok, 0 failures. Not run on purpose (instruction: e00bda's load runs; they are untouched by this diff): lanmixer `skeleton`, `server_runtime`, `render_host`.

Not applicable: item 4 (the "still there" branch). Story moved to review, not done (worker rule).

For triage: the doc comment of `raw_socket_session_writes_the_tone_to_the_wav` (`crates/lanmixer/tests/server_runtime.rs`, around line 472) says "a late WAV driver or sender moves the buffer target, and the clock loop then spends tens of seconds at its clamp (story 9a7ea3)". By this measurement a late WAV driver (catch-up render stall) before the lock does not move the target and costs at most about 1 s at the clamp; the sender side does (dcf2fb, holds alone reproduce PR #74). The sentence should cite dcf2fb and drop "WAV driver"; not edited here (e00bda owns the file).

## [fable] 2026-12-07 04:14 UTC · decision
Gate 2 (fresh Fable, PR #112, 2026-12-07): APPROVE, no blocking findings. "Gone" is justified for the Gate 1 matrix (catch-up render stalls before the first lock).

Checked:
- Scope is tests, SPEC and `.skald` only.
- `judged` is true in all 23×20 asserted runs; the stalls are render-side catch-up stalls, and "stall seen" is asserted.
- Bounds a–d are asserted as Gate 1 defined them.
- The numbers reproduce (worst lock 7.05 s, Δtarget 0.042 ms).
- The `render_stalls` rename is mechanical: default and `full_render_stall` outputs are unchanged.
- Extra probes outside the matrix all pass a–d: 70–250 ms lengths (360 runs) and offsets of 0.0–0.1 s.
- clock-sim and pipeline-sim CI pass on both OSes (item 6 ticked on that evidence).

Non-blocking:
1. Frames-lost stalls before the first lock are a real TH-6 miss (115 ms: lock about 58 s; 500 ms: none in 60 s). A pre-lock note was added to 709261 so its acceptance covers it.
2. `full_prelock_render_stall` can pass vacuously if the no-stall lock moves earlier than the stall offsets.
3. A stall during Priming is unmeasured (the probe placed it before the first render block, so it was inconclusive).
4. SPEC §7 omits that the printed-only 2 s catch-up case missed bound (d) in 1 of 20 seeds (0.417 ms).
5. The ubuntu skeleton render-stall failure is pre-existing on dev (fixed by hotfix PR #113).
6. The `server_runtime.rs` doc comment citing 9a7ea3 is being fixed in e00bda.

Items 2–4 are filed as a triage story.

## [claude] 2026-12-07 04:14 UTC · context
Item 4 is the "still there" branch and does not apply: the result was "gone" (item 3 met). It stays unticked on purpose.
