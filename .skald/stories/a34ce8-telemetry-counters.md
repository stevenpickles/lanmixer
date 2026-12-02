---
title: "Telemetry counters"
status: "ready"
rank: 250
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["891428"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T01:58:51Z"
---
## Requirements

Lock-free per-slot counters readable off the RT thread: filtered fill, trim ppm, packets
lost/late/duplicate, underruns, overruns, limiter gain reduction. Periodic log summary.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Counters updated without allocation or locks on RT/network threads
- [ ] Periodic summary logged from a non-RT thread
- [ ] Values used by hw verification report template

## [sonnet-specr2] 2026-12-01 18:37 UTC
From 5bd3a9 Gate 2: per-slot ingest counters are not cleared on generation rebind (42cc2c ruling 5); telemetry must snapshot or reset them on rebind if §5.12 values are per session.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.12 now lists `rebuffers` directly after `underrun` (re-buffers per §5.5.2; a re-buffer is not counted as `underrun`). §7 M1 item 5 asserts `rebuffers == 0` in loss-free runs and `rebuffers == 1` in the burst-step run. Implement against §5.12.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC §5.12 adds `reacquires` after `rebuffers` (clock-loop returns from tracking to acquisition after the first lock, §5.6.3; a re-buffer is not one). §7 M1 loss-free runs assert reacquires == 0 and rebuffers == 0.

## [opus-s4fold] 2026-12-01 19:11 UTC
From e103f6 fix round 1: SPEC §5.12 also adds `pending_overflow` after `event_overflow` (render-side pending-list drops or replacements, §5.5.3).

## [claude] 2026-12-02 01:58 UTC · context
From 891428 Gate 1: the 'telemetry exchange' requirement moves here; SlotShared is left extensible for telemetry words.
