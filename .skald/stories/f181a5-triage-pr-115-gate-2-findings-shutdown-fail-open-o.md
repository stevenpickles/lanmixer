---
title: "Triage: PR #115 Gate 2 findings (shutdown fail-open, on_clock test, credited residual, event count)"
status: "backlog"
rank: 390
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T06:51:25Z"
updated_at: "2026-12-07T06:51:25Z"
---
## Requirements

Non-blocking Gate 2 findings on PR #115 (story 326842), all in `crates/lanmixer/tests/common/mod.rs`:

1. `check_shutdown` (about lines 288-291) fails open: a record with `start: None` maps `returned` to `Duration::MAX`, so every overshoot is credited, and no test drives the `Instant` conversion. Add a test that `overshoots()` returns `start: Some(_)` and one that drives the `Instant` path, or make `start` non-optional for real records.
2. `Overshoots::on_clock` (about lines 126-134) has no unit test. Add one with two records whose starts differ and whose entries overlap only after the shift.
3. `credited` (about lines 219-225) credits a whole overshoot whose sleep began before `returned` even if the stall fell after it. Credit only the part before `returned`, or state the residual in the doc comment.
4. Add the merged event count (`stall_events`) and the gap count to the `STALLS tone` line, so passing runs show them.

## Acceptance

- [ ] Tests for items 1 and 2 exist and fail on the bug they guard (show the failure once by a temporary patch)
- [ ] Item 3 fixed or documented
- [ ] `STALLS tone` line carries the event and gap counts
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green
