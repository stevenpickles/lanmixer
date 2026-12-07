---
title: "Clock: recover from render stalls before first lock"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["a00397"]
assignee: "claude"
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-07T03:39:22Z"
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

- [ ] Re-measurement on the fixed DLL (dev at or after f4e93d3): the "pre-lock render stall" run exists in `clock_sim` and a note gives, per case over seeds 1 to 20, the lock time (median, worst) and its difference from the run without a stall, the time at the acquisition clamp, Concealing entries, the end `target_ms` difference, and which of bounds (a) to (d) each case meets; the printed-only cases (frames lost, 2 s, the PR #74 pattern) are in the same note
- [ ] The note states the outcome by the rule of step 2: "gone" (every judged run of the asserted set meets (a) to (d)) or "still there" (with the failing cases and seeds)
- [ ] If gone: `prelock_render_stall_115ms` (default run, seed 1) and `full_prelock_render_stall` (`#[ignore]`, seeds 1 to 20, run by `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`) assert (a) to (d) and pass; SPEC §7 M1 item 5 and §5.6.3 are updated as in step 2; the story is closed with the note as evidence and no recovery rule
- [ ] If still there: the same two tests pass with the failing bound printed, not asserted, for the named failing cases only; SPEC §7 M1 item 5 describes the run and the failure; a design note, a `--kind question` note for the human and a new story for the recovery rule (blocked on the answer) exist; no rule is implemented
- [ ] The PR #74 pattern's numbers are copied into a note on dcf2fb
- [ ] No regression: the `--nocapture` tables of every existing `clock_sim` release scenario are identical before and after (diff recorded in the handoff note); `report_is_deterministic` passes; the `clock-sim` and `pipeline-sim` CI jobs pass
- [ ] `git diff dev --stat` shows only `crates/lanmixer-dsp/tests/`, `docs/SPEC.md` and `.skald/`: nothing under any `src`, nothing under `crates/lanmixer/tests`, no TH-* value changed
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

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
