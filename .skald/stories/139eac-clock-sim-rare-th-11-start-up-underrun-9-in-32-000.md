---
title: "Arrival DLL start-up rate spike causes start-up underruns (118/32,000 sim runs)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-dll"
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-03T05:41:56Z"
---
## Requirements

The clock simulation found 9 start-up underruns in 32,000 runs (TH-11 scenario). Find the cause; fix it or state the accepted rate in the SPEC. Reported by a worker, not yet reproduced independently.

## Acceptance

Base: dev at claim time. Worker: Opus, own worktree, no push. Scope: arrival/render DLL start-up (`clock.rs` `Dll`), SPEC §5.6.2 and B.1, clock_sim. Human decisions 2026-12-02: Q1 bound the DLL rate to nominal +-X ppm (X chosen by evidence; 1000 tried at Gate 1), optionally with the provisional seed (C); Q2 yes, loss-free sims assert zero start-up underruns. Stop rule: if the fix needs any §5.11 threshold relaxed, or TH-6/TH-7 fail on any seed, report worst cases and stop for the human.

- [ ] Reproduce before changing code (release, loss-free matrix, seeds 1–400 = 32,000 runs, about 70 s wall): expect 118 runs with a Concealing entry before 10 s (117 at C = 128), 0 failing checks, minimum TH-11 margin +0.023 ms. Reference runs: 44.1k +100 ppm C128 B1024 seed 99 (first DLL step dt 2.75 ms, +53,787 ppm at 0.0516 s; Primed 0.0714 s; underrun 0.0928 s) and seed 390 (+83,185 ppm, 15 entries); 44.1k +100 ppm C128 B48 seed 384 (282 entries to 1.75 s); 48k +100 ppm C128 B128 seed 207 (margin +0.023 ms). Record any difference from these figures.
- [ ] Confirm or correct the mechanism in the handoff: n = 2 least-squares step (k2 = 1/T) over a one-spacing baseline from the unfiltered seed; `Ŵ` overshoots; the prime skip discards real fill. State whether the render DLL has the same exposure.
- [ ] Render-start sweep: make the sim's render start offset configurable (default unchanged at 0.05 s, so existing digests and pipeline_sim are bit-identical) and run offsets {0, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5} s × the 80 cells × at least 100 seeds before the fix. Report runs with underruns per capture size and offset.
- [ ] Fix per the human's answer to Q1 (rate bound, optionally with the provisional seed), in `clock.rs`, RT-safe (no allocation, locks or syscalls). SPEC §5.6.2 "Seed and start-up" updated to match, with a B.1 row carrying the measured figures. TH IDs and headings unchanged.
- [ ] After the fix, seeds 1–400 × 80 cells (32,000 runs): 0 underruns over the whole run (from the first Primed block), 0 rebuffers, 0 reacquires, 0 failing checks, minimum TH-11 margin ≥ 2.0 ms (report the value). Same zero-underrun result over the render-start sweep above.
- [ ] No regression: report TH-6 worst lock time and TH-7 steady and settle-window peaks at 400 seeds, before and after (TH-6 must stay ≤ 15 s on every run). Full CI set passes (`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`, seeds 1–20, events and long-outage probe included). The pipeline-sim release set passes with max |Δδ| vs clock_sim still 0.
- [ ] Regression tests committed: (a) a `clock.rs` unit test: a seed point 0.6 ms late followed by on-time points one spacing apart at 1, 2.667 and 10 ms spacing; the rate after the first loop step stays within the chosen bound and `Ŵ` error stays ≤ 1 burst through the next window; (b) clock_sim default-run tests for 44.1k +100 ppm C128 B1024 seeds 99 and 390 asserting zero underruns from the first Primed block; (c) per the answer to Q2 (yes), a "start-up underruns == 0" check in `check_matrix` (and the pipeline_sim warm-up counts asserted again), with the SPEC §5.11 / §7 M1 item 5 note.
- [ ] The 400-seed and sweep runs are `#[ignore]` or manual, not added to CI; the clock-sim CI job stays inside its 20 min timeout (report its wall time).
- [ ] All `--locked`: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` (debug and release); `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings`; `cargo deny check`.
- [ ] Handoff note lists commands, seeds, before/after tables and the SPEC diff summary; commit carries `Skald-Story: 139eac`; title corrected via `skald set`.

## [claude] 2026-12-02 21:03 UTC · decision
Filed as 0.2.0 at first; moved to 0.1.0 after Fable's review of PR #77: it contradicts SPEC TH-11 (line ~2732), so it falls under the human's correctness/SPEC-accuracy rule.

## [claude] 2026-12-03 05:41 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced. The '9 in 32,000' figure (relayed in 64caf1) could not be reproduced and is not a TH-11 failure: at b6e3e1a, seeds 1-400 x 80 cells give 0 TH-11 failures (thinnest margin +0.023 ms) but 118 runs with start-up Concealing entries (117 at capture block 128), all inside the TH-12 10 s warm-up. Cause: the arrival DLL's first loop step (n = 2, k2 = 1/T) over a one-spacing baseline from the unfiltered seed gives rate spikes of +53,787 to +83,185 ppm; W-hat overshoots, the prime skip discards real fill, then underruns and up to 1.7 s at the acquisition clamp. A real defect in the specified start-up. The 21:03 note's claim that it contradicts TH-11 is corrected here. Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-03): Q1 bound the DLL rate to nominal +-X ppm (X by evidence), optionally with the provisional seed, SPEC 5.6.2 'Seed and start-up' may change; Q2 the loss-free sims assert zero start-up underruns from the first Primed block (SPEC 5.11 / 7 M1 item 5 note). Story retitled. Fable's scratch: scratchpad\g1-139eac (probe2.txt has the 118 runs).
