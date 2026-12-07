---
title: "Clock sim: TH-6 lock-time tail (worst 11.68 s at 400 seeds, bound 15 s): cause and margin"
status: "done"
rank: 140
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-07T07:34:58Z"
---
## Requirements

### What changed since this was filed (Gate 1, 2026-12-07)

The filed claim (14.48 s) no longer holds. It was measured on 2026-12-02,
before story `139eac` (DLL rate bound, merged 2026-12-03), which measured
TH-6 worst 11.68 s (14.33 s before the bound; SPEC Appendix B.1, "DLL
rate bound"). The clock changed again after that (`c11f29`, render-gap
rule `a00397`, pre-lock stall study `9a7ea3`). Gate 1 re-ran the
simulation on `dev` at `8277d17` (machine A, release, 32 threads):

| run | command (after `cargo test --release --locked -p lanmixer-dsp`) | runs | TH-6 worst | worst run |
| :--- | :--- | :--- | :--- | :--- |
| loss-free matrix, seeds 1-400 | `--test clock_sim_startup -- --ignored --nocapture manual_startup_400_seeds` | 32,000 | 11.680 s | 48k −30ppm+0.3ppm/s C1024 B480 seed 352 |
| render start sweep, seeds 1-100 | `--test clock_sim_startup -- --ignored --nocapture manual_render_start_sweep` | 56,000 | 9.963 s | 44.1k +100ppm C1024 B1024 seed 13, offset 0.00 |
| full CI set, seeds 1-20 | `--test clock_sim -- --ignored --nocapture` | - | 9.963 s (matrix) | 44.1k +100ppm C1024 B1024 seed 13 |

All three pass with 0 failing runs. The margin to the 15 s bound is
3.32 s at 400 seeds, not 0.52 s. The number is unchanged since `139eac`,
so the later clock changes did not move the loss-free worst case.

What is still open is the story's second half: nobody has said what
drives the slow seeds, or whether a longer run can pass 15 s. `139eac`
recorded the worst value only. This story answers that by measurement.
It is test code and documentation only.

### Work

1. **Reproduce.** Run the first command above on the branch and confirm
   11.680 s at "48k −30ppm+0.3ppm/s C1024 B480 seed 352" (the sim is
   deterministic; if the value differs, find the commit that moved it
   and say so in the handoff note).
2. **Tail run.** Add one manual test, `manual_lock_time_tail`, to the
   `clock_sim_startup` target
   (`crates/lanmixer-dsp/tests/clock_sim_startup/main.rs`, helpers in
   `startup.rs`), `#[ignore = "manual: 160,000 runs, release"]`: the
   loss-free matrix (5 drifts × 4 capture × 4 render blocks) over seeds
   1 to 2000 at the default render start offset, run with `run_all` in
   parallel (about 6 min on 32 threads, from 74 s per 32,000). It prints:
   * a table per drift of the lock time by (capture, render) cell:
     median, p99, p99.9 and max, s;
   * the number of runs with lock time over 10, 12, 13.5 and 15 s, and
     the number with no lock;
   * the 20 slowest runs (scenario, C, B, seed, lock s);
   * the failing checks other than TH-6, if any (count and the first 20).

   It asserts only that every run locks within 15 s (TH-6). Add the
   command to the module doc of `clock_sim_startup/main.rs`. The test is
   not added to any CI job.
3. **Cause.** For the 10 slowest runs of the tail run and for seed 352
   above, add a printed probe (same target, part of the same test or a
   second `#[ignore]` test `manual_lock_time_cause`) that follows the
   lock criterion of SPEC §5.6.3 block by block and reports, per run:
   * the time (from the first Primed block) at which each condition was
     last false before the lock: 0.5 s in acquisition, `|ē| ≤ 0.01 ms`,
     DLL lock statistic ≤ 2.5 ppm with `d̂` finite;
   * the number of hold restarts before the lock and the time and cause
     of each (a `target_frames` change, or a condition going false);
   * the `target_ms` changes before the lock (time, old, new).

   Use the existing accessors of the clock (`hold_s`, `error_average`,
   `time_in_mode_s`, `sigma_r` and the like in
   `crates/lanmixer-dsp/src/clock.rs`) through the sim (`sim.rs` `Blk`
   may gain fields; the determinism digest in `clock_sim/main.rs` must
   not change). If a quantity is not readable, a read-only `#[must_use]`
   accessor may be added to `clock.rs` in the style of the existing
   ones. No other change under `crates/lanmixer-dsp/src`.
4. **Conclusion in the SPEC.** Add a row "TH-6 lock time" to Appendix
   B.1 of `docs/SPEC.md` with: the run (160,000 runs, seeds 1-2000,
   commit), worst lock time and its cell, the median, the counts over
   10, 12 and 13.5 s, and one or two sentences on the cause found in
   item 3 (which condition holds the lock back in the slow runs, and in
   which cells). Correct "median ≈ 5.7 s" in §5.6.3 "Acquisition wobble"
   if the measured median differs by more than 0.2 s. Do not change
   TH-6 or any other threshold.

### Limits

* **Stop rule** (SPEC §5.11, "Clock-loop thresholds are simulation
  thresholds"): if any run of the tail run locks later than 15 s or not
  at all, do not retune the loop and do not relax TH-6. Commit the test
  with the assertion as specified (it will fail when run by hand; it is
  `#[ignore]`), record the failing runs and the item 3 cause in a
  `--kind question` note, and move the story to Review with that stated.
* If item 3 shows a defect rather than noise (for example a hold that
  restarts for a reason §5.6.3 does not give), do not fix it here: file
  a story with the evidence (`epic:m1-core`, `model:opus`,
  `release:0.2.1`).
* Failing checks other than TH-6 at seeds 401-2000 are filed as one new
  story with the printed table, not fixed and not asserted here.
* Out of scope: the hold runs (`holds.rs`; the reconnect run's
  provisional 30 s lock bound), the pre-lock render-stall runs (`9a7ea3`
  measured at most 7.05 s) and the render start sweep. No hardware; the
  simulation runs on A or in any checkout.
* No `## Changelog` section: nothing user-visible changes.

### Original report

TH-6 time to lock took 14.48 s at worst over 400 seeds, against the 15 s bound. The margin is thin: find what drives the worst seed and whether it can exceed the bound. Reported by a worker, not yet reproduced independently.

## Acceptance

- [x] Reproduced: `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture manual_startup_400_seeds` passes on the branch, and the handoff note quotes its "TH-6 lock (s)" line (expected 11.680, 48k −30ppm+0.3ppm/s C1024 B480 seed 352)
- [x] `manual_lock_time_tail` exists in the `clock_sim_startup` target, runs seeds 1-2000 (160,000 runs), prints the per-cell median/p99/p99.9/max tables, the counts over 10, 12, 13.5 and 15 s, the 20 slowest runs and any non-TH-6 failures, and asserts every run locks within 15 s
- [x] `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture manual_lock_time_tail` was run; its worst lock time, worst cell, median and the four counts are in the handoff note with the commit hash and run time
- [x] The cause probe prints, for the 10 slowest runs and seed 352, the last-false time of each §5.6.3 lock condition, the hold restarts with their causes and the pre-lock `target_ms` changes; the handoff note states which condition delays the lock in the slow runs
- [x] SPEC Appendix B.1 has the "TH-6 lock time" row with those numbers and the cause; §5.6.3 median corrected if it is off by more than 0.2 s; TH-6 and all other thresholds unchanged
- [x] No behaviour change in `crates/lanmixer-dsp/src` (`git diff dev -- crates/lanmixer-dsp/src` is empty or adds read-only accessors only); `report_is_deterministic` passes unchanged
- [x] The full CI set still passes: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`
- [x] If a run exceeded 15 s, or item 3 found a defect, or other checks failed at seeds 401-2000: the question note or the new story exists and is named in the handoff note (otherwise the note says none occurred)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [fable] 2026-12-07 06:51 UTC · decision
Gate 1 (Fable): APPROVE with a rewritten scope, ready for a worker. No split.

Findings:
1. The claim as filed is stale. 14.48 s was measured on 2026-12-02, before 139eac (DLL rate bound, 2026-12-03), which recorded TH-6 worst 11.68 s (14.33 s before). I re-ran on dev at 8277d17, machine A, release: `manual_startup_400_seeds` (32,000 runs) gives TH-6 worst 11.680 s at "48k -30ppm+0.3ppm/s C1024 B480 seed 352", 0 failing runs; `manual_render_start_sweep` (56,000 runs) worst 9.963 s; the full CI set (`--test clock_sim -- --ignored`) passes, matrix worst 9.963 s. The margin is 3.32 s, not 0.52 s. c11f29, a00397 and 9a7ea3 did not move the 400-seed worst case (same value as 139eac recorded).
2. I could not find where 14.48 s came from (139eac's own "before" figure is 14.33 s); it is not reproducible on dev and is dropped.

Decisions:
1. Keep the story rather than close it: the question "what drives the slow seeds, and can a longer run pass 15 s" was never answered, and 400 seeds with a 3.3 s margin does not answer it. Scope is measurement only: a 2000-seed tail run (160,000 runs, about 6 min here), a cause probe on the 10 slowest runs, and a SPEC Appendix B.1 row. Title updated to the current number.
2. No loop change and no threshold change in this story. The SPEC §5.11 stop rule applies: a run over 15 s becomes a question for the human; a defect found by the probe becomes a new story.
3. The new tests are manual (`#[ignore]`, `clock_sim_startup` target), not CI: the committed CI seed set stays 1-20.
4. The tail test asserts TH-6 only. Other checks that fail at seeds 401-2000 are printed and filed, so an unrelated tail does not block this PR.
5. `model:opus` kept: the cause probe needs the lock criterion and DLL statistics read correctly. No hardware; A alone is enough and C is not needed.
6. Hold runs (reconnect, provisional 30 s lock), pre-lock stall runs and the render start sweep are out of scope; their lock times are already recorded and far from the bound, except the reconnect bound, which is its own provisional item.

## [opus-worker] 2026-12-07 07:13 UTC · handoff
Handoff (opus-worker): TH-6 lock-time tail measured; no run near 15 s; cause found; no defect.

Files changed:
* crates/lanmixer-dsp/src/clock.rs: two read-only `#[must_use]` accessors on `SlotClock`, `lock_statistic()` and `drift_estimate()` (the σ and d̂ of the last pre_block, which the loop update checks). Nothing else under src.
* crates/lanmixer-dsp/tests/clock_sim/sim.rs: `Blk` gains `pi_hold_s`, `pi_t_mode_s`, `pi_e_avg_ms`, `lock_sigma`, `d_hat` (not in the digest). pipeline_sim/harness.rs fills the same fields.
* crates/lanmixer-dsp/tests/clock_sim_startup/lock_tail.rs (new), main.rs (test `manual_lock_time_tail` + module doc), startup.rs (`probe_with`).
* docs/SPEC.md: Appendix B.1 row "TH-6 lock time"; §5.6.3 "Acquisition wobble" median 5.7 s -> 4.2 s.

1. Reproduced at 2036e45 (dev 8277d17 plus the Gate 1 and claim story commits; machine A, release, 75.4 s):
   `|                  TH-6 lock (s) | 11.680 | 48k -30ppm+0.3ppm/s C1024 B480 seed 352 off 0.05 |`
   32,000 runs, 0 failing, 0 underruns. Same as Gate 1.

2./3. `manual_lock_time_tail` at commit 8ef354c (machine A, 32 threads, release, 419 s test time, 7 min 2 s wall, with another worker building on the machine):
   160,000 runs; every run locks; median 4.224 s, p99 7.701 s, p99.9 8.792 s, worst 11.680 s (48k -30ppm+0.3ppm/s C1024 B480 seed 352, the 400-seed worst is also the 2000-seed worst).
   Counts: > 10 s: 9; > 12 s: 0; > 13.5 s: 0; > 15 s: 0; no lock: 0. Failing checks other than TH-6: 0 in 0 runs (so nothing to file for seeds 401-2000).
   Per-cell medians: C48/C128 3.1-3.7 s, C480 3.9-4.9 s, C1024 4.7-6.4 s; 8 of the 9 runs over 10 s are at C1024 (the ninth: ramp C480 B128 seed 1045, 11.104 s).
   (After the run, main.rs was changed only to not probe seed 352 twice when it is among the 10 slowest; no measured value depends on it.)

4. Cause (probe of the 10 slowest, seed 352 is #1):
   * t_acq (0.5 s in acquisition) is last false at <= 0.498 s in every run: never binding.
   * σ ≤ 2.5 ppm: last false at median 3.18 s over all 160,000 runs, at most 9.003 s; in the 10 slowest at 4.6-9.0 s, always > 1.5 s before the final hold starts. Not what delays them.
   * |ē| ≤ 0.01 ms is the last condition false in all 10 (at lock − 0.5 s by construction), and it is false because of a late pre-lock target_frames rise: last target change between 7.85 and 9.95 s (last step 0.05-0.98 ms), lock 1.0-2.3 s after it. Each rise restarts the hold and the error average (§5.6.3); ē starts at the full step and needs that long to come back within 0.01 ms. Hold restarts before lock: 0-4 per run, 24 in all: 18 coincide with a target change, 4 are σ false (5.9-6.5 s), 2 are ē alone about 1.0 s after a rise (seed 175, where it is the last restart, and seed 1045). Seed 423 had no restart (its hold never grew before the final one): σ was out until 9.0 s and the rises at 8.77 s (+0.77 ms) and 8.83 s (+0.25 ms) kept ē out until 10.58 s.
   * Seed 352: restarts at 7.47, 8.03, 8.95, 9.95 s, each a target change (+0.02, +0.06, +0.08, +0.48 ms); σ last false 7.44 s; lock 1.73 s after the last rise.
   * Over all runs, the final hold-breaking episode started with a target change in 20,792 runs (7 of the 9 > 10 s), and in all 9 runs over 10 s the final episode contains a target change.
   The target rises are new maxima of the burst estimate (window max of inter-arrival intervals at the exponential jitter budget), larger and later at C1024. That is noise, not a defect: every restart had a cause §5.6.3 gives. No new story filed.

5. SPEC: B.1 row added; median corrected (measured 4.224 s vs "≈ 5.7 s"). TH-6 and all thresholds unchanged.

6. `git diff dev -- crates/lanmixer-dsp/src` adds only the two accessors. `report_is_deterministic` passes (in cargo test --workspace).

7. Full CI set `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`: 6 passed, 12.2 s; its output is identical to the Gate 1 reviewer's dev 8277d17 output (full.txt) apart from timing lines.

8. No run over 15 s, no defect, no non-TH-6 failures at seeds 401-2000: no question note or new story needed.

9. cargo fmt --all --check, cargo clippy --workspace --all-targets -D warnings, cargo doc --workspace --no-deps (RUSTDOCFLAGS=-D warnings), cargo test --workspace: all pass.

Raw outputs (scratchpad, not committed): 1b66e7-repro.txt, 1b66e7-tail.txt, 1b66e7-full.txt.

## [fable] 2026-12-07 07:34 UTC · review
Gate 2 (Fable, fresh reviewer), PR #117: APPROVE, no blocking findings; CI green on all 10 checks. The only src change is two read-only getters on SlotClock. The reviewer reproduced `manual_startup_400_seeds` at HEAD: 32,000 runs, 0 failing, worst 11.680 s seed 352. All SPEC numbers match `1b66e7-tail.txt`, and the cause analysis is supported by the probe (|ē| is the last condition false in all 10 probed runs; t_acq never binds). Non-blocking findings 1-3 (SPEC B.1 row: the "median 3.2 s" scope, seed 423 where σ was out until 9.0 s, and the commit wording) were fixed by the orchestrator in the same row. Not acted on: the "about 6 min" run-time comment (measured 419 s on a shared machine), the duplicated TH6_S literal in a manual test, and `report_is_deterministic` comparing only in-process runs (pre-existing).
