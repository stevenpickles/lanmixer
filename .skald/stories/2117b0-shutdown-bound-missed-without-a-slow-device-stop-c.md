---
title: "Shutdown bound missed without a slow device stop: control join and network stop (be2d1b Gate 2)"
status: "backlog"
rank: 410
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T12:35:31Z"
updated_at: "2026-12-08T12:35:31Z"
---
## Requirements

## Found by

Gate 2 of be2d1b (PR #143), finding 7. Two loaded runs on A missed the 1 s shutdown bound with no slow device stop:

* be2d1b batch run 300, `net_thread_priority_is_reported`: 1.0009 s; control join 495 ms, network stop 260 ms.
* be2d1b regression batch (at 5d709d7), `oversized_datagrams_do_not_throttle_the_loop`: 1.052 s.

Logs: the orchestrator's scratchpad folders `be2d1b-batch` and `be2d1b-reg` (may be cleared). Both blocks ran under heavier load than specified (1.6 to 1.9 times slower per run).

## Requirements

Triage only: read the SHUTDOWN RECORD lines of both runs, say which phase took the time and whether it is the same path as 123304's long `join after exit`, then either propose a fix story or close with the reading. No bound is loosened here.

## Acceptance
- [ ] Gate 1 decision
- [ ] Both records read; the slow phase named for each
- [ ] Outcome: a fix story filed, or a closing note with the reading
