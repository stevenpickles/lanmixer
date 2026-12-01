---
title: "RT-safety no-alloc test harness"
status: "backlog"
rank: 120
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:03:18Z"
---
## Requirements

Test helper/macro that fails on any allocation or deallocation in scope (e.g. assert_no_alloc
or a counting global allocator in test builds).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Helper fails a test on any alloc/dealloc in scope
- [ ] Self-test proves it catches Vec::push growth and Box::new
- [ ] Documented in CONTRIBUTING; required for DSP, ingest, mixer and codec hot paths
