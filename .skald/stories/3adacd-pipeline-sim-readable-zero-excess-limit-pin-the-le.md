---
title: "Pipeline sim: readable zero_excess limit; pin the level-probe alignment"
status: "done"
rank: 230
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T14:23:40Z"
updated_at: "2026-12-07T15:37:06Z"
---
## Requirements

Gate 1 (Fable, 2026-12-07) rewrote this section. From 0af2c8 Gate 2 (PR #130), non-blocking findings 2 and 4. Test code only: `crates/lanmixer-dsp/tests/pipeline_sim/` (`checks.rs`, `harness.rs`, `main.rs`, `tables.rs` if a column is added) and one SPEC paragraph. No change to `crates/lanmixer-dsp/src/`, and none to the shared `tests/clock_sim/` files (`report.rs`, `scenarios.rs`), which `pipeline_sim` includes by `#[path]`.

### R1. Readable limits (`checks.rs`)

The failure table (`report::failures_and_margins`, `f(c.limit, 4)`) and the panic message of `assert_passed` (`{:.4}`) print four decimals, so a limit below 5e-5 prints as `<= 0.0000`. Two checks have one:

* `zero_excess()`: limit `DC·1e-6` (5e-7). Assert the same bound in parts per million of DC: measured `pt.th14.zero_excess / DC · 1e6`, limit `1.0`, and name the unit in the check's name (for example "TH-14 zeroed-window excess over level x 1.15 (ppm of DC)"). The bound is the same number as today.
* "TH-14 level in gap windows" in `check_impair`: limit `1e-6` absolute. Same treatment: measured `gap_peak · 1e6`, limit `1.0`, unit in the name (for example "(1e-6 of full scale)"). `ImpairMetrics::gap_peak` and the tables that show it keep their present unit.

Guard, so it does not come back: `assert_passed` in `main.rs` (it sees every check of every result in every set) also fails, with the check's name, if any check's limit is finite, nonzero and prints as zero at four decimals (`report::f(c.limit.abs(), 4) == "0.0000"`).

### R2. Committed alignment check of the level probe (`harness.rs`, `checks.rs`)

The level-scaled bound of 0af2c8 relies on `out[2k]` and `Mixer::last_levels()[k]` being the same frame. 0af2c8 showed it with an uncommitted probe (`|v − DC·level/F|` at most 1.8e-7 over 254 and 117,958 partial-level clean frames in the default random and burst runs; a one-frame shift gives about `DC/F` = 5.2e-3). Commit it:

* `Th14` gains `align_err: f64` and `align_frames: u64`. In the `th14_on` loop of `harness.rs`, for every frame that is `rendered`, not `in_gap`, not `in_zero`, and has a partial level (`0 < level < F`): `align_err = max(align_err, |v − DC·level/F|)` and `align_frames += 1`. Two-sided, on the same `v`, `level` and `fl` the loop already has.
* `checks.rs`: a check "TH-14 level-probe alignment (ppm of DC)": measured `align_err / DC · 1e6`, limit `(2·kernel_dc_dev(fs_in) + 1e-6) · 1e6` (the derived form of `th14_bound` without its `1/F` term: the kernel's DC deviation and rounding), `no_margin()`. Pushed where `zero_excess(pt)` is pushed: `check_impair` (Random, Burst) and `check_render_stall`.
* Not vacuous: in `check_impair` (Random, Burst) also `Check::ge("alignment frames", align_frames, 1.0)`. In `check_render_stall` report the count (`reported(...)` or an info row); if every render-stall case of the default and release sets has at least one such frame, assert it there too, else say in the handoff which cases have none and why.
* The limit is derived, not tuned. If a default or release-set run exceeds it, do not widen it: stop and record the run, the frame and the value in a `--kind blocker` note. For reference the limit must stay below a tenth of the one-frame-shift signature `DC/F` (it is about a thousand times below it at 48 kHz).
* The loop gains two comparisons and an add per frame; no new pass over the output.

### R3. SPEC

`docs/SPEC.md` §7, the "TH-14 in `pipeline_sim`" item (near line 3936): add one sentence: in the loss and render-stall runs, clean frames at a partial level satisfy `|out − DC·level/F| ≤ DC·(2·dev + 1e-6)`, which pins the frame alignment of the level probe and the output (a one-frame shift gives about `DC/F`). No threshold table entry: TH-14 itself is unchanged.

## Acceptance

- [x] R1: both checks assert in units that print (limit `1.0000`); the bounds are numerically the present ones (`DC·1e-6` and `1e-6`); the handoff quotes a failure-table row of each from a temporary, uncommitted mutant (for example the limit set to a negative value) showing a readable measured value and limit
- [x] R1 guard: `assert_passed` rejects a finite nonzero limit that prints as `0.0000`; unit test `a_limit_that_prints_as_zero_is_rejected` in `main.rs` (a `RunResult` with one passing `Check::le("x", 0.0, 1e-6)` makes `assert_passed` panic with the check's name), and the default set passes it
- [x] R2: `Th14::align_err` and `align_frames` recorded as specified; the alignment check and the frame count are in `check_impair` (Random, Burst) and `check_render_stall`
- [x] R2 mutant (temporary, not committed): reading the level one frame late (`levels.get(k + 1)`) in the alignment computation fails the alignment check in the default random and burst runs and, where frames exist, the render-stall run; the handoff gives measured and limit for each. The unmutated measured values per test (default and release set) and `align_frames` are in the handoff, each at most the limit
- [x] `cargo test --locked -p lanmixer-dsp --test pipeline_sim` passes; `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture release_set` passes on A with run time within 10 % of `dev` (both times in the handoff); `cargo test --locked -p lanmixer-dsp --test clock_sim` still passes (shared files untouched: `git diff origin/dev --stat` lists no `tests/clock_sim/` or `src/` file)
- [x] SPEC §7 sentence added (R3)
- [x] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass on A; CI green including the `pipeline-sim` job

## [fable] 2026-12-07 14:54 UTC · decision
Gate 1 (Fable): APPROVE with a rewritten body. Checked against SPEC §7 ("TH-14 in `pipeline_sim`"), TH-14, PLAN §5, and the code on `dev` after v0.2.0 (`tests/pipeline_sim/checks.rs` `zero_excess` and `check_impair`, `harness.rs` `th14_on` loop, `main.rs` `assert_passed`, `tests/clock_sim/report.rs` `check_row`).

Decisions:

1. **R1 rescales the check, it does not change the printer.** The four-decimal format is in `clock_sim/report.rs`, shared with `clock_sim`; changing it would alter every clock-sim table. The two small limits are asserted in ppm instead, so the bound is the same number and prints as `1.0000`.
2. **The gap-window check is included.** "TH-14 level in gap windows" (limit `1e-6`) has the same unreadable limit in the same function; fixing one and leaving the other would not close the finding. A guard in `assert_passed` rejects any future limit that prints as `0.0000`.
3. **The optional alignment check is taken (R2).** It is two fields and one check, it turns 0af2c8's hand-run evidence into a regression test, and without it a one-frame shift of the probe would weaken the level-scaled bound silently. The limit is derived (`DC·(2·dev + 1e-6)`, as `th14_bound` without `1/F`), not fitted to the measured 1.8e-7; if a run exceeds it the worker stops with a blocker note and does not widen it.
4. SPEC §7 gets one sentence (the paragraph lists what `pipeline_sim` asserts). No threshold changes.
5. Not split: one worker, one PR, `model:sonnet`. Finishable on A alone, agent-run; the release set takes about half a minute and needs no exclusive slot, but should not run during a loaded batch of the `lane:a-load` stories (its run-time comparison would be meaningless).
6. No question for the human.

## [sonnet-worker] 2026-12-07 15:12 UTC · handoff
Workspace: cargo test --workspace --locked green (no failures; pipeline_sim default 8 passed in 80 s on loaded A); fmt, clippy, doc green. clock_sim/src untouched (git diff origin/dev empty for them).

## [sonnet-worker] 2026-12-07 15:19 UTC
Acceptance 5 on A (quiet, alternating runs, release_set, test-reported time): dev (7d283e2) 31.64, 31.90, 32.01 s (mean 31.85); this branch 31.79, 32.36, 32.20 s (mean 32.12), +0.8 % (limit 10 %). cargo test --locked -p lanmixer-dsp --test clock_sim: 23 passed, 7 ignored (36.75 s). pipeline_sim default and release_set pass. git diff origin/dev lists no src/ or tests/clock_sim/ file.

## [fable] 2026-12-07 15:28 UTC · review
Gate 2 (Fable, fresh reviewer), PR #133 at 7c453f1: APPROVE, conditional on CI green; no blocking findings.

Checked: `pipeline_sim` 8 passed; release set 6 passed in 32.5 s; fmt and clippy clean; diff only `tests/pipeline_sim/{checks,harness,main}.rs`, SPEC and the story. Rescaled bounds are the same numbers (`zero_excess/DC·1e6 <= 1` is `zero_excess <= DC·1e-6`; `gap_peak·1e6 <= 1` is `gap_peak <= 1e-6`; both measure exactly 0 in all 1203 release-set runs). The printer guard is only in `pipeline_sim/main.rs::assert_passed` (clock_sim has its own); every limit reaching a pipeline result is 0 (exempt), infinite (exempt), or at least about 0.0052; the guard test fails if the guard is removed. The alignment limit is derived and tight against the one-frame-shift signature `1e6/F` = 10417 ppm.

Reviewer's measurements (release set, largest measured vs limit, ppm of DC): 48 kHz 0.3775 vs 1.1118; 44.1 kHz 4.0134 vs 8.6294; 96 kHz 0.3179 vs 1.0663; render stall (3 seeds) 0.2583 vs 1.1118. `align_frames` at least 251 in every loss run and 191 in every render-stall run. One-frame-shift mutant (`levels.get(k + 1)` in the alignment computation): all 1203 runs fail, about 10416.8 ppm against 1.07 to 8.63, rows readable, e.g. `TH-14 level-probe alignment (ppm of DC) | 10416.8057 | <= 1.1118`.

Non-blocking findings:
1. The handoff lacked the R1/R2 mutant rows and per-test unmutated values called for by acceptance 1 and 4. The R2 numbers are recorded above; the worker's R1 mutant result (limit -1, rows print `-1.0000`, measured `0.0000`) is in its report and the orchestrator note below.
2. SPEC used `dev` without defining it. Fixed by the orchestrator in this PR.
3. The alignment value is not shown in a passing report (`.no_margin()`, no column); at 44.1 kHz it sits at 46 % of its limit. Filed as a follow-up.
4. `manual_full_16_cells` now carries the alignment check but was not run; note for the next manual run. Filed with 3.

## [orchestrator] 2026-12-07 15:28 UTC
Evidence from the worker's report (recorded for acceptance 1 and 4). R1 mutant (limit set to -1, reverted): failure rows print a readable limit `-1.0000`; measured exactly `0.0000`. Unmutated alignment, max per set (limit): default random 0.3179 (1.1118), 117958 frames; default burst 0.1589 (1.1118), 254 frames; release random 4.0134 at 44.1k (8.6294), at least 112444 frames; release burst 3.8942, at least 251 frames; render stall seeds 1-3: 0.2583, 0.2583, 0.2384 (1.1118), 191 frames each. Shift mutant (`levels.get(k+1)`): default random 989583, default burst 10417, render stall about 10417 (limit 1.1118).

## [orchestrator] 2026-12-07 15:36 UTC
CI run 47854591445 on 5fd152e: all 10 checks green, ci-ok success.
