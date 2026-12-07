---
title: "Pipeline sim: show the alignment value in passing reports; run the 16-cell set"
status: "ready"
rank: 720
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T15:28:47Z"
updated_at: "2026-12-07T15:28:47Z"
---
## Requirements

From 3adacd Gate 2 (PR #133), non-blocking findings 3 and 4.

1. The "TH-14 level-probe alignment (ppm of DC)" check in `crates/lanmixer-dsp/tests/pipeline_sim/checks.rs` uses `.no_margin()` with no table column or info row, so its measured value is invisible in a passing report. At 44.1 kHz it sits at 46 % of its limit (4.01 vs 8.63), so drift toward the limit is unseen until it fails. Show it (an info row or a `reported` entry, or a table column).
2. `manual_full_16_cells` now carries the alignment check but has not been run since 3adacd. Run it once and record the per-cell alignment values against their limits.
