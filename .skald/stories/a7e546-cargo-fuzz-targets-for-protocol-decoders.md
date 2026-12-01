---
title: "cargo-fuzz targets for protocol decoders"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["3c3e92", "8edbf8"]
assignee: "sonnet-fuzz"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T17:30:00Z"
---
## Requirements

Fuzz targets for UDP header decode and control-frame decoder; seed inputs committed under fuzz/seeds/ (fuzz/corpus/ is gitignored).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Fuzz targets build with cargo-fuzz on Linux
- [ ] Each runs 10 minutes without crash locally; documented how to run
- [ ] Optional short CI fuzz smoke job
