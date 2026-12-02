---
title: "Clock sim: TH-6 worst lock time 14.48 s at 400 seeds (bound 15 s)"
status: "backlog"
rank: 220
tags: ["epic:m1-core", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-02T20:49:41Z"
updated_at: "2026-12-02T21:03:08Z"
---
## Requirements

TH-6 time to lock took 14.48 s at worst over 400 seeds, against the 15 s bound. The margin is thin: find what drives the worst seed and whether it can exceed the bound. Reported by a worker, not yet reproduced independently.

## Acceptance

- [ ] Worst seed reproduced; cause found; fixed, or the bound stated in the SPEC with the human decision
