---
title: "pipeline_sim: low-fill real-time drop case for the n term (95a11c follow-up)"
status: "backlog"
rank: 520
tags: ["epic:m1-foundation", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-12T23:41:59Z"
updated_at: "2026-12-12T23:41:59Z"
---
## Found by

Gate 2 of PR #167 (95a11c), 2026-12-12. Not on 0.2.1.

## Requirements

1. Try a pipeline_sim drop case that starts at a fill well below `T`. 95a11c tried only three windows (58, 70 and 100 ms) at one fill, 71.7 ms. Measure whether a real-time refill then needs the `n` term in `tone_gap_limit`. If it does, add it to the restart-gap table with its exact counters. If it doesn't, record the table and close. Either way, tune nothing. This keeps 7fd335 Gate 2 finding 2 open: the sim does not reproduce run 241's 130 ms. Case (vi) gave 80 ms at the same inputs.
2. Fix the ragged wrap in the doc of `restart_gap_is_within_the_priming_bound` (`pipeline_sim/main.rs:332-334`).

## Acceptance

- [ ] Item 1 measured, and the outcome recorded in the story and the `restart_gap.rs` module doc
- [ ] Item 2 done; fmt, clippy, tests, CI green
