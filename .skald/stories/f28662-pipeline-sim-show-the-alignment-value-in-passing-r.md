---
title: "Pipeline sim: show the alignment value in passing reports; run the 16-cell set"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T15:28:47Z"
updated_at: "2026-12-07T18:43:47Z"
---
## Requirements

From 3adacd Gate 2 (PR #133), non-blocking findings 3 and 4. Test code only: `crates/lanmixer-dsp/tests/pipeline_sim/{checks,tables}.rs` (and `main.rs` only if a doc line needs it). Nothing under `crates/*/src` changes, no check, limit, seed or run set changes, and the CI job `pipeline-sim` still ends with `test result: ok. 6 passed`.

### R1. Show the level-probe alignment in passing reports

The check "TH-14 level-probe alignment (ppm of DC)" (`checks.rs`, `level_alignment`) is `.no_margin()` and has no column or info row, so a passing report does not show how close it is to its limit (release set, 3adacd: 4.0134 against 8.6294 at 44.1 kHz, 46 %).

1. One source for the two numbers: a helper in `checks.rs` that returns (measured, limit) in ppm of DC, `align_err / DC · 1e6` and `(2·kernel_dc_dev(fs_in) + 1e-6) · 1e6`; `level_alignment` builds its `Check` from it. The check keeps its name, its limit and `.no_margin()` (so the "five thinnest passing margins" tables do not change).
2. Loss runs (`check_impair`, Random and Burst): `ImpairMetrics` gains the measured value, the limit and `align_frames`. `tables.rs::impair_table`, loss kinds only, gains two columns after "zeroed/(DC lvl/F)": `align/limit ppm` (the largest measured value over the row's seeds and the limit, four decimals each, e.g. `4.0134/8.6294`; the limit depends only on `fs_in`, so it is one number per row) and `align frames min` (the smallest `align_frames` over the seeds). The injection table is unchanged.
3. Render stall (`check_render_stall`): two info rows, "TH-14 alignment / limit (ppm of DC)" and "alignment frames", next to the existing TH-14 info rows, so `report::event_table` prints them per seed.
4. No new assertion and no changed number: apart from the added columns and info rows, the default and release-set reports are the same as on the base (`dev` at the branch point).

No SPEC change: the report format is not specified, and TH-14 and the alignment bound (SPEC §7, "TH-14 in `pipeline_sim`") are unchanged.

### R2. Run the 16-cell manual set once and record it

`manual_full_16_cells` carries the alignment check since 3adacd and has not been run with it. After R1, on machine A (Windows, release):

`cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture manual_full_16_cells`

(5 scenarios × 16 cells × (3 control seeds + 3 kinds × 20 seeds) = 5040 runs; the 1203-run release set took 32.5 s, so expect a few minutes on every core.) Record in a note on this story: the commit, the wall time, the pass count of each table, and for the random and burst tables the `align/limit ppm` and `align frames min` columns of all 80 rows each (scenario, C, B). Name the row closest to its limit per scenario.

If any check of the manual set fails (alignment or other), do not change a limit: record the failing rows in a `--kind blocker` note, file a story for the cause, and finish R1 and the record of the run here.

The run is deterministic and its results do not depend on host load, but it loads every core: start it only when the orchestrator confirms that no exclusive timing batch (`lane:a-load`) is running on A. Windows on A only; the other OSes are not required here (machine C is not needed).

## Acceptance

- [ ] `checks.rs`: one helper yields (measured, limit) in ppm of DC; `level_alignment` uses it; the check's name, limit and `.no_margin()` are unchanged
- [ ] `impair_table` (random and burst loss) prints `align/limit ppm` and `align frames min` per scenario and cell; the injection table and the control table are unchanged
- [ ] The render-stall report (`release_set_render_stall`) prints "TH-14 alignment / limit (ppm of DC)" and "alignment frames" per seed
- [ ] `cargo test --locked -p lanmixer-dsp --test pipeline_sim` passes (8 tests, `report_is_deterministic` included), and `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture release_set` ends with `test result: ok. 6 passed`; the printed values agree with 3adacd's (48 kHz at most 0.3775/1.1118, 44.1 kHz 4.0134/8.6294, 96 kHz 0.3179/1.0663, render stall 0.2583/1.1118, `align_frames` at least 251 in loss runs and 191 in render-stall runs)
- [ ] Release-set log against the base (`dev` at the branch point, same command): the only differences are the two new columns and the two new info rows (diff summarised in the handoff)
- [ ] `manual_full_16_cells` run once in release on A; a note records commit, wall time, pass counts and the alignment value against its limit and the frame count for all 160 loss rows; every row at most its limit, or a blocker note and a new story name the rows that are not
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; CI green

## [fable] 2026-12-07 16:15 UTC · decision
Gate 1 verdict: APPROVE, no split (checked against `dev` at 8277d17: `pipeline_sim/{checks,tables,main}.rs`, `clock_sim/{report,scenarios}.rs`, SPEC §7, the CI job; no code run, machine A was in an exclusive timing batch). Sonnet is right: test report code and one recorded run.

Decisions:
* D1: the value is shown where each run kind already reports: two columns in the loss tables (`impair_table`), two info rows in the render-stall table. The check keeps `.no_margin()`: dropping it would put the value in the "five thinnest passing margins" list only when it is among the five, and would change that list in every report; a column shows it always.
* D2: measured and limit come from one helper, so the printed pair cannot drift from the asserted pair.
* D3: no SPEC change (the report format is not specified; TH-14 and the alignment bound are unchanged). The CI grep `test result: ok. 6 passed` is unaffected: no test is added to the release set.
* D4: the 16-cell run is Windows on A only, agent-run, no human step, no machine C. It is deterministic, so host load does not change its numbers, but it loads every core for minutes: the orchestrator confirms the `lane:a-load` slot is free first. A failing row is recorded and filed, never fixed by widening a limit here.

No question for the human.
