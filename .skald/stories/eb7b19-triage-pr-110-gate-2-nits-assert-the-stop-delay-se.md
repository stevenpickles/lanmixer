---
title: "Triage: PR #110 Gate 2 nits (assert the stop delay, settle deadline after a00397)"
status: "backlog"
rank: 360
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T03:04:54Z"
updated_at: "2026-12-07T03:04:54Z"
---
## Requirements

Non-blocking findings from the PR #110 (80a844, settled pitch window in `client_rate_change_keeps_the_session`) Gate 2, 2026-12-07:
1. `crates/lanmixer/tests/skeleton.rs` about 1530-1536: requirement 1 aimed to stop within 100 ms of the third settled sample. The code only prints the delay (25 ms idle, 126-130 ms under load). Beyond about 0.5 s the tail would leave the settled span and fail as a confusing level miss. Assert `t_settled.elapsed() < 400 ms` with a clear message.
2. `SETTLE_DEADLINE` (25 s, about line 1335) would silently pass a settle several times slower than today's 4-10 s. After a00397 (render-gap rule) merges, compare the printed settle waits on CI and A, and tighten the deadline if the waits allow it (with a decision note).
3. `settle_fails_at_the_deadline_with_the_samples` (about line 1697) tests `settle`'s dry-source path, not the live closure (`SETTLE_DEADLINE.checked_sub(t_back.elapsed())` with `Samples::until`). Optional: cover the closure.

## Acceptance

- [ ] The stop delay is asserted under 400 ms with a message naming the delay.
- [ ] Settle waits after a00397 are recorded from at least 3 CI runs and 5 runs on A; the deadline is kept or tightened, with a note.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI skeleton green on Windows and Ubuntu.
