---
title: "pipeline_sim: a restart gap with a real-time sender and no backlog (7fd335 Gate 2: exercise the priming term)"
status: "backlog"
rank: 420
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T14:08:02Z"
updated_at: "2026-12-08T14:08:02Z"
---
## Requirements

## Found by

Gate 2 of 7fd335 (PR #148), finding 2. `restart_gap_is_within_the_priming_bound` passes the old limit (`cause + 30 ms`) in every case. Each hold releases its backlog as one burst, so Priming refills at once, and removing T, U or the n term from `bound_ms` fails nothing. The test reproduces none of the eight over-old-limit restart records (for example batch run 241: 130 ms against 99.7 ms).

## Requirements

Test code only, in `crates/lanmixer-dsp/tests/pipeline_sim/restart_gap.rs`.
1. Add a case where the sender resumes in real time with no backlog: datagrams dropped (not held) for 58 ms or more after a target raise, so that a restart in Streaming must prime from empty. The reviewer expects silence near `T + 30 ms`, above the old 88 ms; measure it.
2. Assert the silence is above the old limit and within the new bound, and that removing the n term from the bound would fail the case.
3. Replace `bound_ms`'s copy of the formula with a shared function, or add a test that compares the two.

## Acceptance
- [ ] Gate 1 decision
- [ ] The no-backlog case exists, its silence is above `cause + 30 ms` and within the bound, with the margin table printed
- [ ] The bound formula is shared with `tone_gap_limit`, or a test pins that they agree
- [ ] The default `pipeline_sim` set passes; fmt, clippy, doc, `cargo test --workspace --locked`; CI green
