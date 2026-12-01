---
title: "WASAPI device invalidation recovery"
status: "backlog"
rank: 280
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["9e27ae"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-01T15:03:21Z"
---
## Requirements

Handle AUDCLNT_E_DEVICE_INVALIDATED (unplug, power-cycle, format change): drain silently,
reopen in a reconnect loop, clients keep streaming.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) before moving to Ready.

## Acceptance

- [ ] Unplug/replug and Sound-settings rate change recover without server restart
- [ ] Pre-merge hw smoke report from A
