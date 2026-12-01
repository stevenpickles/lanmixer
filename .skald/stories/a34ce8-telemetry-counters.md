---
title: "Telemetry counters"
status: "backlog"
rank: 250
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["891428"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T15:03:20Z"
---
## Requirements

Lock-free per-slot counters readable off the RT thread: filtered fill, trim ppm, packets
lost/late/duplicate, underruns, overruns, limiter gain reduction. Periodic log summary.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Counters updated without allocation or locks on RT/network threads
- [ ] Periodic summary logged from a non-RT thread
- [ ] Values used by hw verification report template
