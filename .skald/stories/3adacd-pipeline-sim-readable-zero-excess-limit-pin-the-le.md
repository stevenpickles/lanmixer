---
title: "Pipeline sim: readable zero_excess limit; pin the level-probe alignment"
status: "ready"
rank: 720
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T14:23:40Z"
updated_at: "2026-12-07T14:23:40Z"
---
## Requirements

From 0af2c8 Gate 2 (PR #130), non-blocking findings 2 and 4.

1. `crates/lanmixer-dsp/tests/pipeline_sim/checks.rs` `zero_excess()`: the limit `DC·1e-6` (5e-7) prints as `<= 0.0000` in the failure table. Print it so it is readable (scientific notation, or assert the excess as a ratio to DC with a readable limit).
2. Optional: commit the alignment check the 0af2c8 handoff ran by hand: a two-sided `|v − DC·level/F|` bound on clean, non-straddled DC frames with a partial level (measured ≤ 1.8e-7; a one-frame probe/gain shift gives about 5e-3). It would catch a one-frame shift between the level probe and the applied gain.
