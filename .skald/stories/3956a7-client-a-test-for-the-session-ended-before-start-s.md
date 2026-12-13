---
title: "Client: a test for the 'session ended before start' summary line (needs a seam)"
status: "backlog"
rank: 540
tags: ["epic:m2-windows", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-13T00:22:34Z"
updated_at: "2026-12-13T00:22:34Z"
---
## Requirements

## Found by

Gate 2 of PR #166 (item 5 of story fabce7), split off at fabce7's Gate 1, 2026-12-12.

## Requirements

1. The client logs `session ended before start` in place of `session ended` when the audio socket or the first `step` fails after the welcome and before `session started` is logged (`crates/lanmixer/src/client/session.rs`, module doc step 3 and the `summary!` macro near line 358). No automated test reaches that path: `tests/skeleton.rs` only asserts that the line is absent in a normal run.
2. Add a seam that makes one of the two failures happen in a test (for example an audio-socket bind that fails, or a scripted capture whose re-init makes the first `step` fail), and a test that asserts: exactly one `session ended before start` line, no `session started` line and no `session ended` line for that session, and `sessions` counted once.
3. The seam must not change behaviour outside tests. If it needs more than a small test-only hook, stop and record the options in a note.

## Acceptance

- [ ] A named test fails when the `started` branch is removed (both paths print `session ended`)
- [ ] fmt, clippy, workspace tests; CI green
