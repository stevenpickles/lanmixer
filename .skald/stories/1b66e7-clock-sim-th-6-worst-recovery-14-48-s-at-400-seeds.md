---
title: "Clock sim: TH-6 lock-time tail (worst 11.68 s at 400 seeds, bound 15 s): cause and margin"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-07T06:52:28Z"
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

- [ ] Reproduced: `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture manual_startup_400_seeds` passes on the branch, and the handoff note quotes its "TH-6 lock (s)" line (expected 11.680, 48k −30ppm+0.3ppm/s C1024 B480 seed 352)
- [ ] `manual_lock_time_tail` exists in the `clock_sim_startup` target, runs seeds 1-2000 (160,000 runs), prints the per-cell median/p99/p99.9/max tables, the counts over 10, 12, 13.5 and 15 s, the 20 slowest runs and any non-TH-6 failures, and asserts every run locks within 15 s
- [ ] `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture manual_lock_time_tail` was run; its worst lock time, worst cell, median and the four counts are in the handoff note with the commit hash and run time
- [ ] The cause probe prints, for the 10 slowest runs and seed 352, the last-false time of each §5.6.3 lock condition, the hold restarts with their causes and the pre-lock `target_ms` changes; the handoff note states which condition delays the lock in the slow runs
- [ ] SPEC Appendix B.1 has the "TH-6 lock time" row with those numbers and the cause; §5.6.3 median corrected if it is off by more than 0.2 s; TH-6 and all other thresholds unchanged
- [ ] No behaviour change in `crates/lanmixer-dsp/src` (`git diff dev -- crates/lanmixer-dsp/src` is empty or adds read-only accessors only); `report_is_deterministic` passes unchanged
- [ ] The full CI set still passes: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`
- [ ] If a run exceeded 15 s, or item 3 found a defect, or other checks failed at seeds 401-2000: the question note or the new story exists and is named in the handoff note (otherwise the note says none occurred)
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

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
