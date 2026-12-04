---
title: "DLL start-up rate spike (arrival and render) caused start-up underruns (118/32,000 sim runs)"
status: "done"
rank: 420
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-dll"
released: "0.1.0"
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

The clock simulation found 9 start-up underruns in 32,000 runs (TH-11 scenario). Find the cause; fix it or state the accepted rate in the SPEC. Reported by a worker, not yet reproduced independently.

## Changelog

Fixed a rare dropout in the first second or two after a client starts streaming, caused by the clock recovery overestimating the stream rate at start-up.

## Acceptance

Base: dev at claim time. Worker: Opus, own worktree, no push. Scope: arrival/render DLL start-up (`clock.rs` `Dll`), SPEC §5.6.2 and B.1, clock_sim. Human decisions 2026-12-02: Q1 bound the DLL rate to nominal +-X ppm (X chosen by evidence; 1000 tried at Gate 1), optionally with the provisional seed (C); Q2 yes, loss-free sims assert zero start-up underruns. Stop rule: if the fix needs any §5.11 threshold relaxed, or TH-6/TH-7 fail on any seed, report worst cases and stop for the human.

- [x] Reproduce before changing code (release, loss-free matrix, seeds 1–400 = 32,000 runs, about 70 s wall): expect 118 runs with a Concealing entry before 10 s (117 at C = 128), 0 failing checks, minimum TH-11 margin +0.023 ms. Reference runs: 44.1k +100 ppm C128 B1024 seed 99 (first DLL step dt 2.75 ms, +53,787 ppm at 0.0516 s; Primed 0.0714 s; underrun 0.0928 s) and seed 390 (+83,185 ppm, 15 entries); 44.1k +100 ppm C128 B48 seed 384 (282 entries to 1.75 s); 48k +100 ppm C128 B128 seed 207 (margin +0.023 ms). Record any difference from these figures.
- [x] Confirm or correct the mechanism in the handoff: n = 2 least-squares step (k2 = 1/T) over a one-spacing baseline from the unfiltered seed; `Ŵ` overshoots; the prime skip discards real fill. State whether the render DLL has the same exposure.
- [x] Render-start sweep: make the sim's render start offset configurable (default unchanged at 0.05 s, so existing digests and pipeline_sim are bit-identical) and run offsets {0, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5} s × the 80 cells × at least 100 seeds before the fix. Report runs with underruns per capture size and offset.
- [x] Fix per the human's answer to Q1 (rate bound, optionally with the provisional seed), in `clock.rs`, RT-safe (no allocation, locks or syscalls). SPEC §5.6.2 "Seed and start-up" updated to match, with a B.1 row carrying the measured figures. TH IDs and headings unchanged.
- [x] After the fix, seeds 1–400 × 80 cells (32,000 runs): 0 underruns over the whole run (from the first Primed block), 0 rebuffers, 0 reacquires, 0 failing checks, minimum TH-11 margin ≥ 2.0 ms (report the value). Same zero-underrun result over the render-start sweep above.
- [x] No regression: report TH-6 worst lock time and TH-7 steady and settle-window peaks at 400 seeds, before and after (TH-6 must stay ≤ 15 s on every run). Full CI set passes (`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`, seeds 1–20, events and long-outage probe included). The pipeline-sim release set passes with max |Δδ| vs clock_sim still 0.
- [x] Regression tests committed: (a) a `clock.rs` unit test: a seed point 0.6 ms late followed by on-time points one spacing apart at 1, 2.667 and 10 ms spacing; the rate after the first loop step stays within the chosen bound and `Ŵ` error stays ≤ 1 burst through the next window; (b) clock_sim default-run tests for 44.1k +100 ppm C128 B1024 seeds 99 and 390 asserting zero underruns from the first Primed block; (c) per the answer to Q2 (yes), a "start-up underruns == 0" check in `check_matrix` (and the pipeline_sim warm-up counts asserted again), with the SPEC §5.11 / §7 M1 item 5 note.
- [x] The 400-seed and sweep runs are `#[ignore]` or manual, not added to CI; the clock-sim CI job stays inside its 20 min timeout (report its wall time).
- [x] All `--locked`: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (debug and release); `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`; `cargo deny check`.
- [x] Handoff note lists commands, seeds, before/after tables and the SPEC diff summary; commit carries `Skald-Story: 139eac`; title corrected via `skald set`.

## [claude] 2026-12-02 21:03 UTC · decision
Filed as 0.2.0 at first; moved to 0.1.0 after Fable's review of PR #77: it contradicts SPEC TH-11 (line ~2732), so it falls under the human's correctness/SPEC-accuracy rule.

## [claude] 2026-12-03 05:41 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced. The '9 in 32,000' figure (relayed in 64caf1) could not be reproduced and is not a TH-11 failure: at b6e3e1a, seeds 1-400 x 80 cells give 0 TH-11 failures (thinnest margin +0.023 ms) but 118 runs with start-up Concealing entries (117 at capture block 128), all inside the TH-12 10 s warm-up. Cause: the arrival DLL's first loop step (n = 2, k2 = 1/T) over a one-spacing baseline from the unfiltered seed gives rate spikes of +53,787 to +83,185 ppm; W-hat overshoots, the prime skip discards real fill, then underruns and up to 1.7 s at the acquisition clamp. A real defect in the specified start-up. The 21:03 note's claim that it contradicts TH-11 is corrected here. Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-03): Q1 bound the DLL rate to nominal +-X ppm (X by evidence), optionally with the provisional seed, SPEC 5.6.2 'Seed and start-up' may change; Q2 the loss-free sims assert zero start-up underruns from the first Primed block (SPEC 5.11 / 7 M1 item 5 note). Story retitled. Fable's scratch: scratchpad\g1-139eac (probe2.txt has the 118 runs).

## [agent] 2026-12-03 06:02 UTC · audit
paths      0 checked, all present
changed since the story was created (2026-12-02): nothing

## [opus-dll] 2026-12-03 06:19 UTC · handoff
Handoff (opus-dll). Fix: both DLLs clamp `r` to nominal × (1 ± 1000 ppm) after every loop step (`clock.rs` `DLL_RATE_BOUND`, `Dll::step`; max/min, no allocation, lock, syscall or panic path). The provisional-seed option (C) was not needed and is not implemented.

**Reproduction (before, dev 74e4b0d code + sim instrumentation only).** `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture manual_startup_400_seeds` (seeds 1-400 x 80 cells = 32,000 runs, 71 s): 118 runs with Concealing entries (117 at C128, 1 at 96k C480 B1024 seed 367), 2525 entries, 0 after 10 s, 0 failing checks, thinnest TH-11 margin +0.023 ms (48k +100ppm C128 B128 seed 207). Reference runs match Gate 1 exactly: 44.1k +100ppm C128 B1024 seed 99 first step at 0.0516 s, dt 2.754 ms, +53,787 ppm, Primed 0.0714 s, 1 entry at 0.0928 s; seed 390 +83,185 ppm, 15 entries (0.094-0.969 s); C128 B48 seed 384 +201,979 ppm, 282 entries to 1.748 s; 48k C128 B128 seed 207 +331,257 ppm, margin 0.023 ms. No difference from the Gate 1 figures.

**Mechanism: confirmed, with one precision.** Traced offers for seed 99: the seed is the first burst point (t 1.749 ms, unfiltered, never a window candidate); the first window (16·S = 45 ms) keeps as its best the very next point (t 4.503 ms), the earliest relative to the nominal line, because the seed itself was late. At the close (0.0516 s) the n = 2 step (k1 = 1, k2 = 1/T, T = 2.754 ms) sees e = 6.5 frames and moves r by 2372 frames/s; p is set at t_p = 4.5 ms, so Ŵ extrapolates the spiked rate over the whole next window and is about 3 ms high at the Primed block; the prime skip then discards real fill, the slot underruns and the loop spends up to 1.7 s at the acquisition clamp. The baseline is one spacing only when the window's best is the point after the seed (it can be anywhere in the first window); the spike is (seed delay − best delay)/baseline. **The render DLL has the same exposure** (same code, seed = first wake, 0.1 ms p99 jitter over 1-21 ms spacings): peak |r_Y/fs_out − 1| before the fix 262,306 ppm (96k C1024 B48 seed 118); arrival peak 1,240,964 ppm (96k C128 B128 seed 268). The bound covers both.

**Render-start sweep** (`Config::render_start_s`, default `RENDER_START_S` = 0.05; clock_sim full CI report byte-identical before/after this change, serial run; pipeline_sim shares `Timing` with the same default). `--test clock_sim_startup ... manual_render_start_sweep`: offsets {0, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5} s x 80 cells x seeds 1-100 = 56,000 runs, 2 min. Runs with Concealing entries, before -> after:

| offset s | C48 | C128 | C480 | C1024 | all |
|---|---|---|---|---|---|
| 0.00 | 9 -> 0 | 2 -> 0 | 0 | 0 | 11 -> 0 |
| 0.01 | 9 -> 0 | 2 -> 0 | 0 | 0 | 11 -> 0 |
| 0.02 | 26 -> 0 | 6 -> 0 | 0 | 0 | 32 -> 0 |
| 0.05 | 0 | 27 -> 0 | 0 | 0 | 27 -> 0 |
| 0.10 | 0 | 0 | 10 -> 0 | 0 | 10 -> 0 |
| 0.20 | 0 | 0 | 29 -> 0 | 15 -> 0 | 44 -> 0 |
| 0.50 | 0 | 0 | 0 | 0 | 0 |

(each cell out of 2000). Before the fix the sweep also had 6 TH-11 failures (worst −3.32 ms, 96k C1024 B480 seed 51 off 0.20); the default 0.05 s offset hid every capture size except C128. After: 0 entries, 0 failing runs, thinnest TH-11 margin 4.227 ms.

**Choice of X.** Same 32,000 runs at X = 300, 1000, 3000, 10000 ppm (temporary env override, removed): all 0 underruns, 0 failing, TH-11 min 4.124 / 4.116 / 4.112 / 4.110 ms, TH-6 worst 11.68 s each; X = 10000 also 0 underruns over the 56,000-run sweep. The simulation does not discriminate, so X is set by what the bound must pass: real clock offsets (the tracking clamp is 500 ppm, so 1000 ppm per DLL is twice that, and the ratio of two bounded DLLs spans the ±2000 ppm acquisition clamp) while keeping a start-up rate error small (1000 ppm = 0.1 ms of Ŵ per 0.1 s window). In the sim the rate is last at the bound at most 0.38 s (arrival) and 0.72 s (render) into a run.

**400 seeds before -> after (X = 1000):**

| quantity | before | after |
|---|---|---|
| runs with entries / entries | 118 / 2525 | 0 / 0 |
| failing / rebuffers / reacquires | 0 / 0 / 0 | 0 / 0 / 0 |
| TH-11 min margin | 0.023 ms (48k C128 B128 s207) | 4.116 ms (96k C48 B48 s363) |
| TH-6 worst lock | 14.327 s (48k −100 C480 B48 s250) | 11.680 s (ramp C1024 B480 s352) |
| TH-7 steady peak | 8.457 ppm (ramp C1024 B480 s287, limit 10) | 8.457 ppm (same run) |
| TH-7 rms | 2.221 | 2.301 ppm (ramp C1024 B480 s189) |
| TH-7 settle peak | 11.619 ppm | 8.847 ppm |
| TH-8 / TH-10 | 7.907 ppm/s / 0.0389 ms | 8.000 ppm/s / 0.0353 ms |
| arrival / render peak rate offset | 1,240,964 / 262,306 ppm | 1000 / 1000 ppm |

Reference runs after: seeds 99, 390, 384, 207 all 0 entries (first step +1000 ppm), TH-11 min 5.231 / 6.333 / 5.686 / 5.485 ms.

**CI full set** (`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`, seeds 1-20): pass, 0 failures, 6.1 s wall on 32 threads (Windows). Matrix worst lock 8.08-9.96 s (was 9.65-11.41), TH-7 peak ≤ 5.38 ppm, settle ≤ 8.35 ppm; long-outage probe unchanged (max |dr| 2.1/3.4/11.4/25.7 ppm, TH-15 ≤ 0.03 s; EOS pause 78.9 ppm, 3.02 s). Pipeline-sim release set (`--test pipeline_sim -- --ignored --nocapture release_set`): 5/5 pass, 30 s, max |d delta| vs clock_sim 0.0000 in all 30 control rows, warm-up URs and unattributed warm-up entries 0 everywhere (now asserted).

**Tests (each shown failing before the clamp, logs in scratchpad\dll139\fail_*.txt):** `clock::tests::late_seed_first_step_stays_within_the_rate_bound` (before: +600,000 / +224,972 / +60,000 ppm and Ŵ errors 461 / 461 / 288 frames vs bursts 48 / 128 / 480 at 1 / 2.667 / 10 ms spacing); `clock::tests::rate_bound_holds_for_any_error`; clock_sim `startup_44k1_c128_b1024_seed_99` and `_seed_390` (before: Concealing entries). `check_matrix` gains "start-up underruns" == 0; pipeline_sim asserts "unattributed underruns (warm-up)" and "underrun (warm-up)" == 0 again. Manual: `manual_startup_400_seeds` (71 s) and `manual_render_start_sweep` (2 min) are `#[ignore]` tests in a separate target, `tests/clock_sim_startup/` (clock_sim modules via `#[path]`, as pipeline_sim does), because the clock-sim CI job runs every ignored test of `--test clock_sim`; they are not in CI. Run: `cargo test --release --locked -p lanmixer-dsp --test clock_sim_startup -- --ignored --nocapture <name>`. The CI job still runs its 3 ignored tests: 6.1 s wall on Windows (32 threads), far inside 20 min.

**SPEC diff summary.** §5.6.2: new "Rate bound" bullet after "Seed and start-up" (±1000 ppm, both DLLs, after every loop step, mechanism, why 1000); Long gaps bullet notes the bound caps the rate, not the step. §5.11: warm-up note (loss-free runs allow no underrun from the first Primed block). §7 M1 item 5: loss-free runs assert no underrun including the warm-up; loss/injection runs: impairments start after the warm-up, so it allows no entry. B.1: new "DLL rate bound" row with the measured figures. No TH IDs or headings changed.

Checks (all --locked): fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug (664 passed) and release (664 passed; lanmixer-dsp release re-run after the target move: 353 passed), doc --no-deps with -D warnings, deny check: pass. Linux: `docker run --rm -e CARGO_TARGET_DIR=/tmp/target -v <wt>:/work -w /work rust:1.100 cargo test -p lanmixer-dsp --locked`: pass, container removed.

## [claude] 2026-12-03 13:12 UTC · decision
Gate 2 approved by Fable (PR #81, round 1, head eb1f541): no blockers; the before and after sweeps (32,000 and 56,000 runs) and the reference seeds reproduced exactly; removing the clamp fails both unit tests, both seeded sim tests and the CI full set; CI green. Nits in triage 9ecba6 (0.2.0); three SPEC items to 839bba. The date in the acceptance (2026-12-02) vs the note (2026-12-03) is a time-zone difference (local vs UTC).
