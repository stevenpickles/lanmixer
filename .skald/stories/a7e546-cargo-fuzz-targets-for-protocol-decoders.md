---
title: "cargo-fuzz targets for protocol decoders"
status: "backlog"
rank: 240
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["3c3e92", "8edbf8"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T15:03:20Z"
---
## Requirements

Fuzz targets for UDP header decode and control-frame decoder; corpus seeded from tests.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Fuzz targets build with cargo-fuzz on Linux
- [ ] Each runs 10 minutes without crash locally; documented how to run
- [ ] Optional short CI fuzz smoke job
