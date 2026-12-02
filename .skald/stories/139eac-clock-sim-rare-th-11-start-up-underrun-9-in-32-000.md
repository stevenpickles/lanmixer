---
title: "Clock sim: rare TH-11 start-up underrun (9 in 32,000 runs)"
status: "backlog"
rank: 210
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-02T21:03:09Z"
---
## Requirements

The clock simulation found 9 start-up underruns in 32,000 runs (TH-11 scenario). Find the cause; fix it or state the accepted rate in the SPEC. Reported by a worker, not yet reproduced independently.

## Acceptance

- [ ] Cause found with a seed that reproduces it; fixed, or accepted by the human with a SPEC note

## [claude] 2026-12-02 21:03 UTC · decision
Filed as 0.2.0 at first; moved to 0.1.0 after Fable's review of PR #77: it contradicts SPEC TH-11 (line ~2732), so it falls under the human's correctness/SPEC-accuracy rule.
