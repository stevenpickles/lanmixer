---
title: "Service templates and permission docs"
status: "ready"
rank: 400
tags: ["epic:m4-macos", "hw:linux-d", "hw:mac-b", "hw:win-a", "model:sonnet", "release:0.4.0"]
blocked_by: ["7fcbfa"]
created_at: "2026-12-01T15:03:23Z"
updated_at: "2026-12-01T15:09:48Z"
---
## Requirements

launchd agent, systemd --user unit, Windows Task Scheduler template; macOS permission setup docs.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Each template tested on its OS (hw report or note)
