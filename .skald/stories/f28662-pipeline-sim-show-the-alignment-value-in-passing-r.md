---
title: "Pipeline sim: show the alignment value in passing reports; run the 16-cell set"
status: "done"
rank: 250
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T15:28:47Z"
updated_at: "2026-12-07T20:18:01Z"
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

- [x] `checks.rs`: one helper yields (measured, limit) in ppm of DC; `level_alignment` uses it; the check's name, limit and `.no_margin()` are unchanged
- [x] `impair_table` (random and burst loss) prints `align/limit ppm` and `align frames min` per scenario and cell; the injection table and the control table are unchanged
- [x] The render-stall report (`release_set_render_stall`) prints "TH-14 alignment / limit (ppm of DC)" and "alignment frames" per seed
- [x] `cargo test --locked -p lanmixer-dsp --test pipeline_sim` passes (8 tests, `report_is_deterministic` included), and `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture release_set` ends with `test result: ok. 6 passed`; the printed values agree with 3adacd's (48 kHz at most 0.3775/1.1118, 44.1 kHz 4.0134/8.6294, 96 kHz 0.3179/1.0663, render stall 0.2583/1.1118, `align_frames` at least 251 in loss runs and 191 in render-stall runs)
- [x] Release-set log against the base (`dev` at the branch point, same command): the only differences are the two new columns and the two new info rows (diff summarised in the handoff)
- [x] `manual_full_16_cells` run once in release on A; a note records commit, wall time, pass counts and the alignment value against its limit and the frame count for all 160 loss rows; every row at most its limit, or a blocker note and a new story name the rows that are not
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass; CI green

## [fable] 2026-12-07 16:15 UTC · decision
Gate 1 verdict: APPROVE, no split (checked against `dev` at 8277d17: `pipeline_sim/{checks,tables,main}.rs`, `clock_sim/{report,scenarios}.rs`, SPEC §7, the CI job; no code run, machine A was in an exclusive timing batch). Sonnet is right: test report code and one recorded run.

Decisions:
* D1: the value is shown where each run kind already reports: two columns in the loss tables (`impair_table`), two info rows in the render-stall table. The check keeps `.no_margin()`: dropping it would put the value in the "five thinnest passing margins" list only when it is among the five, and would change that list in every report; a column shows it always.
* D2: measured and limit come from one helper, so the printed pair cannot drift from the asserted pair.
* D3: no SPEC change (the report format is not specified; TH-14 and the alignment bound are unchanged). The CI grep `test result: ok. 6 passed` is unaffected: no test is added to the release set.
* D4: the 16-cell run is Windows on A only, agent-run, no human step, no machine C. It is deterministic, so host load does not change its numbers, but it loads every core for minutes: the orchestrator confirms the `lane:a-load` slot is free first. A failing row is recorded and filed, never fixed by widening a limit here.

No question for the human.

## [sonnet-worker] 2026-12-07 19:56 UTC
16-cell run (manual_full_16_cells), Windows release, machine A, HEAD acd8fd7 (feature/f28662 after merging origin/dev; code commit 45c998a).
Wall time 80 s (test reported 80.24 s). `test result: ok. 1 passed`. No Failures section has any row in any table.
Pass counts: loss-free control 80/80 cells at 3/3 each; random loss 80/80 cells at 20/20; burst loss 80/80 at 20/20; NaN/Inf injection 80/80 at 20/20 (5040 runs, all pass).
Closest to its limit per scenario (measured/limit ratio, row = C/B):
- random: 48k+100ppm 0.340 (C48/B48 0.3775/1.1118); 48k-100ppm 0.340 (48/128); 48k-30ppm+0.3ppm/s 0.340 (48/48); 44.1k 0.465 (C48/B48 4.0134/8.6294); 96k 0.298 (48/480 0.3179/1.0663).
- burst: 48k (all three) 0.232 (0.2583/1.1118, first at 48/48); 44.1k 0.451 (1024/1024 3.8942/8.6294); 96k 0.242 (48/128 0.2583/1.0663).
Overall closest: 44.1k random, 0.465 of the limit. Frame counts: random min 111982 (largest-lowest row); burst min 254 (48k), 251 (44.1k), 253 (96k): all above the 251/191 floors.
All 160 loss rows (scenario, C, B: align/limit ppm, align frames min):
random loss 2%:
  48k +100ppm C48 B48: 0.3775/1.1118, 113391
  48k +100ppm C48 B128: 0.3775/1.1118, 115270
  48k +100ppm C48 B480: 0.3775/1.1118, 115817
  48k +100ppm C48 B1024: 0.3775/1.1118, 113516
  48k +100ppm C128 B48: 0.3576/1.1118, 128465
  48k +100ppm C128 B128: 0.3378/1.1118, 123478
  48k +100ppm C128 B480: 0.3775/1.1118, 125575
  48k +100ppm C128 B1024: 0.3775/1.1118, 129025
  48k +100ppm C480 B48: 0.3775/1.1118, 113822
  48k +100ppm C480 B128: 0.3775/1.1118, 113862
  48k +100ppm C480 B480: 0.3576/1.1118, 114424
  48k +100ppm C480 B1024: 0.3775/1.1118, 115872
  48k +100ppm C1024 B48: 0.3576/1.1118, 121065
  48k +100ppm C1024 B128: 0.3775/1.1118, 118256
  48k +100ppm C1024 B480: 0.3775/1.1118, 114429
  48k +100ppm C1024 B1024: 0.3775/1.1118, 117998
  48k -100ppm C48 B48: 0.3378/1.1118, 118230
  48k -100ppm C48 B128: 0.3775/1.1118, 114636
  48k -100ppm C48 B480: 0.3775/1.1118, 114666
  48k -100ppm C48 B1024: 0.3576/1.1118, 112444
  48k -100ppm C128 B48: 0.3378/1.1118, 130571
  48k -100ppm C128 B128: 0.3775/1.1118, 131021
  48k -100ppm C128 B480: 0.3775/1.1118, 130613
  48k -100ppm C128 B1024: 0.3576/1.1118, 129316
  48k -100ppm C480 B48: 0.3576/1.1118, 115048
  48k -100ppm C480 B128: 0.3775/1.1118, 115152
  48k -100ppm C480 B480: 0.3775/1.1118, 113326
  48k -100ppm C480 B1024: 0.3775/1.1118, 118617
  48k -100ppm C1024 B48: 0.3775/1.1118, 118887
  48k -100ppm C1024 B128: 0.3775/1.1118, 120907
  48k -100ppm C1024 B480: 0.3576/1.1118, 119570
  48k -100ppm C1024 B1024: 0.3775/1.1118, 121559
  48k -30ppm+0.3ppm/s C48 B48: 0.3775/1.1118, 115012
  48k -30ppm+0.3ppm/s C48 B128: 0.3775/1.1118, 113168
  48k -30ppm+0.3ppm/s C48 B480: 0.3775/1.1118, 117264
  48k -30ppm+0.3ppm/s C48 B1024: 0.3775/1.1118, 113972
  48k -30ppm+0.3ppm/s C128 B48: 0.3775/1.1118, 130200
  48k -30ppm+0.3ppm/s C128 B128: 0.3775/1.1118, 128821
  48k -30ppm+0.3ppm/s C128 B480: 0.3775/1.1118, 131754
  48k -30ppm+0.3ppm/s C128 B1024: 0.3775/1.1118, 128106
  48k -30ppm+0.3ppm/s C480 B48: 0.3775/1.1118, 117206
  48k -30ppm+0.3ppm/s C480 B128: 0.3576/1.1118, 113980
  48k -30ppm+0.3ppm/s C480 B480: 0.3775/1.1118, 116648
  48k -30ppm+0.3ppm/s C480 B1024: 0.3775/1.1118, 111982
  48k -30ppm+0.3ppm/s C1024 B48: 0.3775/1.1118, 119257
  48k -30ppm+0.3ppm/s C1024 B128: 0.3775/1.1118, 121341
  48k -30ppm+0.3ppm/s C1024 B480: 0.3775/1.1118, 122057
  48k -30ppm+0.3ppm/s C1024 B1024: 0.3378/1.1118, 117233
  44.1k +100ppm C48 B48: 4.0134/8.6294, 201586
  44.1k +100ppm C48 B128: 4.0134/8.6294, 204438
  44.1k +100ppm C48 B480: 4.0134/8.6294, 198344
  44.1k +100ppm C48 B1024: 4.0134/8.6294, 198304
  44.1k +100ppm C128 B48: 4.0134/8.6294, 116631
  44.1k +100ppm C128 B128: 3.9736/8.6294, 119947
  44.1k +100ppm C128 B480: 4.0134/8.6294, 119024
  44.1k +100ppm C128 B1024: 4.0134/8.6294, 119658
  44.1k +100ppm C480 B48: 3.9736/8.6294, 116738
  44.1k +100ppm C480 B128: 4.0134/8.6294, 114697
  44.1k +100ppm C480 B480: 4.0134/8.6294, 113715
  44.1k +100ppm C480 B1024: 3.9736/8.6294, 114515
  44.1k +100ppm C1024 B48: 4.0134/8.6294, 120983
  44.1k +100ppm C1024 B128: 3.9736/8.6294, 112080
  44.1k +100ppm C1024 B480: 4.0134/8.6294, 120462
  44.1k +100ppm C1024 B1024: 3.9736/8.6294, 113149
  96k +100ppm C48 B48: 0.2583/1.0663, 220280
  96k +100ppm C48 B128: 0.2980/1.0663, 218361
  96k +100ppm C48 B480: 0.3179/1.0663, 215945
  96k +100ppm C48 B1024: 0.3179/1.0663, 215589
  96k +100ppm C128 B48: 0.2980/1.0663, 167742
  96k +100ppm C128 B128: 0.2583/1.0663, 171917
  96k +100ppm C128 B480: 0.2782/1.0663, 171546
  96k +100ppm C128 B1024: 0.3179/1.0663, 170160
  96k +100ppm C480 B48: 0.2583/1.0663, 114989
  96k +100ppm C480 B128: 0.2583/1.0663, 116458
  96k +100ppm C480 B480: 0.2583/1.0663, 117423
  96k +100ppm C480 B1024: 0.3179/1.0663, 113208
  96k +100ppm C1024 B48: 0.2583/1.0663, 119764
  96k +100ppm C1024 B128: 0.2583/1.0663, 119636
  96k +100ppm C1024 B480: 0.2583/1.0663, 117947
  96k +100ppm C1024 B1024: 0.2980/1.0663, 120628
burst loss 20ms:
  48k +100ppm C48 B48: 0.2583/1.1118, 254
  48k +100ppm C48 B128: 0.2583/1.1118, 254
  48k +100ppm C48 B480: 0.2583/1.1118, 254
  48k +100ppm C48 B1024: 0.2583/1.1118, 254
  48k +100ppm C128 B48: 0.2583/1.1118, 254
  48k +100ppm C128 B128: 0.2583/1.1118, 254
  48k +100ppm C128 B480: 0.2583/1.1118, 254
  48k +100ppm C128 B1024: 0.2583/1.1118, 254
  48k +100ppm C480 B48: 0.2583/1.1118, 254
  48k +100ppm C480 B128: 0.2583/1.1118, 254
  48k +100ppm C480 B480: 0.2583/1.1118, 254
  48k +100ppm C480 B1024: 0.2583/1.1118, 254
  48k +100ppm C1024 B48: 0.2583/1.1118, 254
  48k +100ppm C1024 B128: 0.2583/1.1118, 254
  48k +100ppm C1024 B480: 0.2583/1.1118, 254
  48k +100ppm C1024 B1024: 0.2384/1.1118, 254
  48k -100ppm C48 B48: 0.2583/1.1118, 254
  48k -100ppm C48 B128: 0.2384/1.1118, 254
  48k -100ppm C48 B480: 0.2583/1.1118, 254
  48k -100ppm C48 B1024: 0.2583/1.1118, 254
  48k -100ppm C128 B48: 0.2583/1.1118, 254
  48k -100ppm C128 B128: 0.2583/1.1118, 254
  48k -100ppm C128 B480: 0.2583/1.1118, 254
  48k -100ppm C128 B1024: 0.2583/1.1118, 254
  48k -100ppm C480 B48: 0.2583/1.1118, 254
  48k -100ppm C480 B128: 0.2583/1.1118, 254
  48k -100ppm C480 B480: 0.2583/1.1118, 254
  48k -100ppm C480 B1024: 0.2583/1.1118, 254
  48k -100ppm C1024 B48: 0.2583/1.1118, 254
  48k -100ppm C1024 B128: 0.2583/1.1118, 254
  48k -100ppm C1024 B480: 0.2583/1.1118, 254
  48k -100ppm C1024 B1024: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C48 B48: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C48 B128: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C48 B480: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C48 B1024: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C128 B48: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C128 B128: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C128 B480: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C128 B1024: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C480 B48: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C480 B128: 0.2384/1.1118, 254
  48k -30ppm+0.3ppm/s C480 B480: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C480 B1024: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C1024 B48: 0.2384/1.1118, 254
  48k -30ppm+0.3ppm/s C1024 B128: 0.2384/1.1118, 254
  48k -30ppm+0.3ppm/s C1024 B480: 0.2583/1.1118, 254
  48k -30ppm+0.3ppm/s C1024 B1024: 0.2583/1.1118, 254
  44.1k +100ppm C48 B48: 3.5365/8.6294, 251
  44.1k +100ppm C48 B128: 3.6160/8.6294, 251
  44.1k +100ppm C48 B480: 3.7750/8.6294, 251
  44.1k +100ppm C48 B1024: 3.6955/8.6294, 251
  44.1k +100ppm C128 B48: 3.6955/8.6294, 251
  44.1k +100ppm C128 B128: 3.8544/8.6294, 251
  44.1k +100ppm C128 B480: 3.7750/8.6294, 251
  44.1k +100ppm C128 B1024: 3.7750/8.6294, 251
  44.1k +100ppm C480 B48: 3.7750/8.6294, 251
  44.1k +100ppm C480 B128: 3.6160/8.6294, 251
  44.1k +100ppm C480 B480: 3.6558/8.6294, 251
  44.1k +100ppm C480 B1024: 3.7750/8.6294, 251
  44.1k +100ppm C1024 B48: 3.6558/8.6294, 251
  44.1k +100ppm C1024 B128: 3.7750/8.6294, 251
  44.1k +100ppm C1024 B480: 3.6160/8.6294, 251
  44.1k +100ppm C1024 B1024: 3.8942/8.6294, 251
  96k +100ppm C48 B48: 0.2384/1.0663, 253
  96k +100ppm C48 B128: 0.2583/1.0663, 253
  96k +100ppm C48 B480: 0.2583/1.0663, 253
  96k +100ppm C48 B1024: 0.2186/1.0663, 253
  96k +100ppm C128 B48: 0.2384/1.0663, 253
  96k +100ppm C128 B128: 0.2583/1.0663, 253
  96k +100ppm C128 B480: 0.1987/1.0663, 253
  96k +100ppm C128 B1024: 0.2583/1.0663, 253
  96k +100ppm C480 B48: 0.1987/1.0663, 253
  96k +100ppm C480 B128: 0.2583/1.0663, 253
  96k +100ppm C480 B480: 0.2583/1.0663, 253
  96k +100ppm C480 B1024: 0.2583/1.0663, 253
  96k +100ppm C1024 B48: 0.1987/1.0663, 253
  96k +100ppm C1024 B128: 0.2583/1.0663, 253
  96k +100ppm C1024 B480: 0.1987/1.0663, 253
  96k +100ppm C1024 B1024: 0.2583/1.0663, 253

## [sonnet-worker] 2026-12-07 19:56 UTC · handoff
Handoff. Files: crates/lanmixer-dsp/tests/pipeline_sim/checks.rs (alignment_ppm helper, ImpairMetrics align_ppm/align_limit_ppm/align_frames, two render-stall info rows), tables.rs (two loss-table columns). No src, SPEC, check, limit or seed change; no test added.
Results: pipeline_sim 8 passed; release_set 6 passed; values equal 3adacd (48k 0.3775/1.1118, 44.1k 4.0134/8.6294, 96k 0.3179/1.0663, render stall 0.2583/1.1118; frames >=251 loss, 191 stall). fmt, clippy -D warnings, doc -D warnings, cargo test --workspace green (before merging origin/dev).
Log diff vs base (release_set, --test-threads=1 both sides, since --nocapture output interleaves otherwise): only the 2 new columns and 2 new info rows differ; all 66 differing table rows equal the base row plus two cells.
16-cell run: see the note above: 80 s, all 5040 runs pass, 160 loss rows all within limit, closest 44.1k random at 0.465 of limit. Run at the merged head acd8fd7.
Unmet: CI green (not pushed); fmt/clippy/workspace tests not re-run after merging origin/dev (the 16-cell build did compile at that head).

## [fable] 2026-12-07 20:02 UTC · review
Gate 2 (Fable), PR #136 at 849f2b3: APPROVE, no blocking findings, conditional on CI.

Checked: the diff touches only `pipeline_sim/checks.rs`, `tables.rs` and the story; `alignment_ppm` is the single source of the asserted and printed pair, and `level_alignment` keeps its name, limit and `.no_margin()`. Base against new release-set log: 69 lines differ, each the base line plus exactly two cells; no existing number changed. All 160 loss rows in the 16-cell log equal the story note's; 80.24 s, every row at most its limit, closest 44.1 kHz random C48/B48 at 0.465. The run at acd8fd7 stands for the head (later commits are the story file only). Re-run at head: fmt and clippy clean, `pipeline_sim` 8 passed, release set 6 passed with output identical to `f28662-new.log` apart from timings.

Item 7 unticked by the orchestrator until CI is green (the worker ticked it before CI ran and before re-running checks after the dev merge).

Non-blocking findings (no change made):
1. The 16-cell note's "random min 111982" names no row (it is 48k -30ppm+0.3ppm/s, C480/B1024), and "above the 251/191 floors" is loose: the 44.1 kHz burst rows are exactly 251, and the 191 floor belongs to render stall, which is not in the 16-cell set.
2. `tables.rs:150`: the limit cell takes `max_of` over seeds; harmless while the limit depends only on `fs_in`.
3. The handoff's "66 differing table rows" is 69 lines (63 data rows plus 6 header and separator lines); the conclusion is unaffected.

## [orchestrator] 2026-12-07 20:17 UTC · review
CI at 733bc9e (run 47906700837): attempt 1 failed only `skeleton (windows-latest)`, in `two_clients_retry_after_a_render_stall` (gate missed twice), a test this story does not touch; filed as ad72f1. Attempt 2 (re-run of the failed job) green on Ubuntu and Windows, all jobs.
