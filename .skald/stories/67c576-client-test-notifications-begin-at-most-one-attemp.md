---
title: "Client test: notifications_begin_at_most_one_attempt_per_gap saw a 96.6 ms gap on CI"
status: "backlog"
rank: 530
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-12T23:50:18Z"
updated_at: "2026-12-12T23:50:18Z"
---
## Found by

CI run 49034368065 (PR #164, head 9f2bd46, story-only commit), `check (ubuntu-latest)`, 2026-12-12. It is the only failure of this test in the last 30 failed CI runs.

## Requirements

1. `client::tests::notifications_begin_at_most_one_attempt_per_gap` (`crates/lanmixer/src/client/tests.rs`, story 95f520 R5) failed with "attempts at [0ns, 96.595956ms] after the burst began". Two attempts were 96.6 ms apart (or less), against the test's `>= 100 ms` per-gap assertion.
2. Find where the spacing is measured. The client enforces the gap from some instant, and the mock `Script` records `calls` at another (for example attempt end against call start, or a clock read on a different thread). Decide whether the production gap can really fall below 100 ms (a bug), or whether the test measures from the wrong instant (fix the test and allow only a stated tolerance). Measure before deciding. Don't widen the bound without a reason recorded in the story.
3. If the gap can be shorter than SPEC says, fix the code and the SPEC's wording, with a test that fails on the old code.

## Acceptance

- [ ] Cause found and recorded, with the evidence (code paths and the instant each side measures from)
- [ ] Fix (test or code), with a mutant or a reproduction that fails before it
- [ ] 200 loops of the test locally on A pass; fmt, clippy, workspace tests; CI green
