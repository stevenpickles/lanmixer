---
title: "Triage: PR #147 Gate 2 nits (123304 reopen records: bursty cutoff, Pauses::since test, reopen-before-stop branch)"
status: "backlog"
rank: 420
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T13:56:51Z"
updated_at: "2026-12-08T13:56:51Z"
---
## Requirements

## Found by

Gate 2 of 123304 (PR #147); details are in its review note.

## Requirements

Test code and CONTRIBUTING only.
1. `bursty_row` (`crates/lanmixer/tests/server_runtime.rs`, about line 2196): count non-Streaming samples with `after_reopen(at_ns, run.reopen_ns)` instead of `x.at >= 2 s`, and rename the column to "not Streaming after the reopen".
2. Unit test for `Pauses::since` (`crates/lanmixer/tests/common/mod.rs`) with a hand-made record covering: an entry before `from`, an entry after it, a windowed worst of `None`, and `from = None` giving the exact worst. Fix `CONTRIBUTING.md` (about lines 220-221): the "worst under 10ms" form applies to the sender's windowed record only.
3. One assertion for the reopen-before-stop-end branch (`common/mod.rs`, about lines 926-940): it expects `after the stop -…` and `mean host tick none`.

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 to 3 done with their tests
- [ ] fmt, clippy, doc, `cargo test --workspace --locked` pass; CI green
