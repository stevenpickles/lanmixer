---
title: "Triage: PR #58 Gate 2 nits (pin settle/recovery windows in harness unit test, §7 wording)"
status: "backlog"
rank: 80
tags: ["epic:m1-core", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-02T01:10:01Z"
updated_at: "2026-12-02T20:49:36Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #58 (aa635f, clock-sim), Fable round 2:

1. Two harness mutants survive: dropping the ±16 ppm bound on recovery-window blocks, and opening the window at the re-buffer block instead of the first tracking block. Add a synthetic-trace unit test of `classify`/`stats` in `crates/lanmixer-dsp/tests/clock_sim/` that pins both (and the 5 s settle window start/bound).
2. SPEC §7 M1 burst-step bullet: state that TH-7 is asserted with the 15 s post-refill recovery window (currently only B.1 says so).
3. Comment in the harness that `refill` and the end of the re-buffer exclusion coincide because a re-buffer always passes through Priming.

## Acceptance

- [ ] Items 1-3 applied; each new test fails against its mutant; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 2 moved to 839bba; the rest moves to 0.2.0.
