---
title: "Triage: PR #58 Gate 2 nits (pin settle/recovery windows in harness unit test, §7 wording)"
status: "done"
rank: 460
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T01:10:01Z"
updated_at: "2026-12-12T22:27:07Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #58 (aa635f (Clock loop closed-loop CI simulation and B.1 validation)). Rewritten at Gate 1 on 2026-12-12 against `dev` at 8277d17. Done in one PR with 017cf5, 03efa8, 901ac0 and 99844c; do this story last, it is the largest. Test-harness changes only (`crates/lanmixer-dsp/tests/clock_sim/`): no change to `crates/*/src`, no SPEC change.

Background. `classify` and `stats` in `crates/lanmixer-dsp/tests/clock_sim/scenarios.rs` (lines 358 and 473) decide which TH-7 rule of SPEC §5.11 each block falls under. Nothing tests them on a known trace, so two mutants survive the whole `clock_sim` set: (M1) dropping the ±16 ppm bound on post-refill recovery-window blocks, and (M2) opening the recovery window at the re-buffer block instead of at the first Streaming block in tracking after it. Since PR #58 the functions also gained the setpoint-ramp window (c11f29); that is out of scope here.

1. **Synthetic-trace test.** Add a `#[test] fn th7_windows_synthetic` (not `#[ignore]`; it must run in the default `cargo test`) in a new module `crates/lanmixer-dsp/tests/clock_sim/th7_windows.rs`, declared in `main.rs`. Build a `Trace` by hand: take the `Trace` of one short real run (`sim::run` of `scenarios::matrix_config(Drift::Plus100, 480, 480, 1)`, or a literal) and replace `blocks` with synthetic `Blk` values made by a small helper (render 480 at `FS_OUT` 48 kHz, so 100 blocks per second; `t_ns` rising by 10 ms; `delta` set to `(cfg.drift_at(t) + err_ppm) · 1e-6`; `setpoint_frames == target_frames as f64` in every block so that no ramp window opens). Call `classify(&tr, None)` and `stats(&tr, &cls, None)` and assert, with the block index of each event fixed in the test:
   * **Settle window start and length.** With a lock switch at block `j` (first block with `tracking`, cause not `Primed`): an error of 12 ppm at block `j` and at block `j + 499` goes to `th7_settle_peak` and not to `th7_peak`; the same error at block `j + 500` goes to `th7_peak`. `th7_n` counts exactly the steady blocks.
   * **Settle bound.** A trace with 17 ppm at block `j + 10` gives a `th7_settle_peak` of 17 and `th7_peak` unchanged, and `th7_checks` (through `check_matrix` or directly) reports "TH-7 settle peak" as failed; with 15 ppm it passes.
   * **Recovery window start (kills M2).** A re-buffer in Streaming well after the settle window: block `k` has `rebuffered`, `after` Priming, cause `Rebuffer`; blocks `k+1 .. k+4` are Priming; block `k+5` has cause `Primed`, `after` Streaming, `tracking`. Assert `cls[k+5].refill` and no other block has `refill`; `cls[i].after_lock` is false for `k ..= k+4` and true at `k+5`. An error of 12 ppm at block `k + 5 + 1499` goes to `th7_settle_peak`; at `k + 5 + 1500` it goes to `th7_peak`. With the window opened at block `k` instead, block `k + 5 + 1499` is `k + 1504` blocks' frames from `k` and falls outside, so M2 fails this assertion.
   * **Recovery bound (kills M1).** 17 ppm at block `k + 5 + 700` (outside every settle window) gives a `th7_settle_peak` of 17, is not in `th7_peak` or the rms, and fails "TH-7 settle peak".
   * **Excluded blocks.** An error of 500 ppm in blocks `k ..= k+4` changes no TH-7 figure.
   `Blk` has no `Default`: add a helper in the new module that fills every field (or derive `Default` on `Blk` if every field type allows it; both are inside `tests/clock_sim/`). Keep `tracking` and `locked_once` true in every block from `j` on, the Priming blocks of the re-buffer included, so that the re-buffer opens no settle window (a lock switch is `tracking` after a block without it). Compare peaks with a tolerance of 1e-6 ppm, not `==`.
2. **Comment in `classify`** (above the `refill` assignment, line 387): say that for a re-buffer that takes more than one block, the end of the re-buffer exclusion (`in_rebuf` cleared) and `refill` fall on the same block, the first Streaming block in tracking after the `Primed` block that ends the re-buffer's Priming, as SPEC §5.11 requires. Say also that a re-buffer applied in Concealing can exit Priming in the same block (the plan has `rebuffered`, cause `Primed`, `after` Streaming): there `in_rebuf` is cleared in that block and `refill` is set on the next Streaming block in tracking, and that story 48eec6 tracks this difference from §5.11. Do not change the code of `classify` or `stats`, and do not pin the one-block case in the test.

Dropped at Gate 1:

* Old item 2 (SPEC §7 M1 burst-step bullet) was moved to 839bba, which is done: §7 M1 now names the 15 s post-refill recovery window (line 4425).
* The original item 3's wording ("coincide because a re-buffer always passes through Priming") is not true for the one-block Concealing re-buffer; item 2 above replaces it, and 48eec6 (new, off the release) covers the harness difference.

## Acceptance

- [x] `cargo test -p lanmixer-dsp --test clock_sim th7_windows_synthetic` passes in a default (not `--ignored`) run and takes under 5 s in a debug build
- [x] Mutant M1, recorded in the handoff note and reverted: in `stats`, with `|| since_refill.is_some_and(|f| f < recovery_frames)` removed from `settle`, the test fails
- [x] Mutant M2, recorded and reverted: in `classify`, with `refill` set on the block with `b.rebuffered` instead, the test fails
- [x] Mutant M3, recorded and reverted: with `settle_frames` changed to `4 * u64::from(FS_OUT)`, and separately with the "TH-7 settle peak" bound changed from 16.0 to 20.0, the test fails
- [x] The comment of item 2 is in `classify` and names 48eec6; `git diff dev -- crates/lanmixer-dsp/tests/clock_sim/scenarios.rs` has comment lines only (and visibility changes, if the test needs `th7_checks`)
- [x] `cargo test --release --locked -p lanmixer-dsp --test clock_sim` (default set) passes; the full `--ignored` set is left to CI
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 2 moved to 839bba; the rest moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch: APPROVE, rewritten. Stays on 0.2.1; do it last in the PR, and it can be left for a later PR if it stalls (it is harness-only and blocks nothing).
- Item 1 is still open: there is no synthetic-trace test of `classify`/`stats` in `tests/clock_sim/`. Requirements now give the trace, the block indices and three named mutants (M1 recovery bound, M2 recovery start, M3 settle length and bound). The test is of the test harness, not of the real-time path, so it carries no release risk.
- Item 2 went to 839bba (done; SPEC §7 line 4425 names the window).
- Item 3's wording was wrong for today's code: a re-buffer applied in Concealing can exit Priming in the same block (plan `rebuffered`, cause `Primed`, `after` Streaming). There `classify` ends the exclusion on that block but opens the recovery window one block later (`!b.rebuffered`), so that block is judged steady (rule 5) where SPEC §5.11 says rule 4. Strict side, hides no failure. The comment now has to describe both cases; the difference itself is new story 48eec6 (backlog, no release tag, blocked by this story). The worker must not change `classify` or pin the one-block case.
- Size: medium (a test module of about 150-250 lines and a comment).

## [sonnet-worker] 2026-12-12 22:07 UTC · handoff
Files: crates/lanmixer-dsp/tests/clock_sim/th7_windows.rs (new, `th7_windows_synthetic`), main.rs (`mod th7_windows;`), scenarios.rs (comment above the `refill` assignment in `classify`, naming 48eec6; `th7_checks` made `pub`, nothing else; no code change in `classify` or `stats`).
Test: synthetic Trace (a 1 s `sim::run` of matrix_config(Plus100, 480, 480, 1) with `blocks` replaced by hand-built `Blk`s, all fields filled by a helper; setpoint == target; J = 10 lock switch, K = J + 800 re-buffer, Priming K+1..K+4, Primed K+5). Asserts: lock switch only at J; settle window (12 ppm at J and 13 at J+499 -> settle peak 13, steady peak 0; 12 at J+500 -> steady peak 12); th7_n == steady block count; settle bound (17 -> settle peak 17 and "TH-7 settle peak" fails; 15 passes); refill only at K+5, after_lock false for K..K+4 and true at K+5; recovery window end (12 at K+5+1499 -> settle; at K+5+1500 -> steady); recovery bound (17 at K+5+700 -> settle peak 17, not in peak or rms, check fails); 500 ppm in K..K+4 changes no TH-7 figure. Peaks compared at 1e-6 ppm. Runs in 0.12 s (debug), default (not ignored).
Mutants (each applied alone, test FAILED, then reverted from a saved copy; scenarios.rs diff afterwards is the comment and `pub` only):
- M1 `|| since_refill...` removed from `settle`: FAILED (th7_windows.rs line 188, the th7_n count of the re-buffer trace).
- M2 `refill = b.rebuffered`: FAILED (line 182, refill block list is not [K+5]).
- M3a `settle_frames = 4 * FS_OUT`: FAILED (line 139, settle peak 12 vs 13).
- M3b settle bound 16.0 -> 20.0: FAILED (line 173, 17 ppm no longer fails).
Results: `cargo test --release --locked -p lanmixer-dsp --test clock_sim` (default set) 28 passed, 9 ignored; `cargo test --workspace --locked` all green; fmt, clippy -D warnings, doc -D warnings clean.

## [orchestrator] 2026-12-12 22:26 UTC · review
Gate 2 (Fable, PR #164): round 1 CHANGES REQUIRED (901ac0 doc note overstated saturation), round 2 APPROVE at 5cd40af; mutants re-checked by the reviewer. 99844c item 2 was reworded to the reviewer's narrow-mutant text (Fable's wording, orchestrator-approved). CI green on 5cd40af (all 10 checks).
