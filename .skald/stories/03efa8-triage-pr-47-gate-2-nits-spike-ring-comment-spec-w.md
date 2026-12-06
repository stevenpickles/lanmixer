---
title: "Triage: PR #47 Gate 2 nits (spike ring comment, SPEC wrap)"
status: "backlog"
rank: 20
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-01T20:00:47Z"
updated_at: "2026-12-04T15:56:24Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #47 (88fc99, slot ring 57,600), Fable:

1. `spikes/s4-clock-asrc/src/sim.rs:16` keeps `RING_CAPACITY = 38_400.0` (drives overrun logic and the TH-11 check). Do not change the value (committed spike results used it); add a one-line comment that the spike used the pre-88fc99 capacity.
2. `docs/SPEC.md` ~945: re-wrap the ~150-char line in §5.3.1.
3. `docs/SPEC.md` B.1 render-period row: optionally state that the Priming fit holds up to a ~60 ms render period (34,316 + 384·T frames at 192 kHz → 44.1 kHz, 50 ms bursts).

## Acceptance

- [ ] Items 1-3 applied; CI green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
