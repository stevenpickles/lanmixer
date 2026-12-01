---
title: "Telemetry counters"
status: "ready"
rank: 250
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["891428"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T18:51:57Z"
---
## Requirements

Lock-free per-slot counters readable off the RT thread: filtered fill, trim ppm, packets
lost/late/duplicate, underruns, overruns, limiter gain reduction. Periodic log summary.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Counters updated without allocation or locks on RT/network threads
- [ ] Periodic summary logged from a non-RT thread
- [ ] Values used by hw verification report template

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.12 now lists `rebuffers` directly after `underrun` (re-buffers per §5.5.2; a re-buffer is not counted as `underrun`). §7 M1 item 5 asserts `rebuffers == 0` in loss-free runs and `rebuffers == 1` in the burst-step run. Implement against §5.12.
