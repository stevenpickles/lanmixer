---
title: "Catch-up credit: pin the renewal, the unchanged best point and the limit of 1 in unit tests (7e8817 Gate 2)"
status: "ready"
rank: 760
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T20:20:36Z"
updated_at: "2026-12-07T20:20:36Z"
---
## Requirements

## Background
Gate 2 of 7e8817 (PR #137) found, by mutation, three behaviours of the catch-up pause credit that no unit test pins, plus one dead branch and a thin margin.

## Requirements
- R1. A unit row or state assertion that fails if the credit is not renewed by a gain-test re-base in the open window (`clock.rs` ~766, `self.catch_up_credit_used = 0`). The generator may need a fourth pause, or assert on the fields as `pause_credit_state_is_cleared` does.
- R2. A test that fails if a credit re-base also sets `catch_up_pause_best` (it must stay unchanged).
- R3. A row that separates `CATCH_UP_PAUSE_CREDIT` = 1 from 2, or a SPEC line that the value is not pinned by a test.
- R4. `clock.rs` ~743-744: the `if on_credit` arm in the window-not-open branch is unreachable (`catch_up_pause_best` is only `Some` once the window is open). Remove it or comment why it stays.
- R5. Note in the `mixed_bursts_leave_the_catch_up` doc that a random probe reached 0.594 s against its 0.6 s bound at 5 ms jitter, so a later re-base path (3c5627) must re-check the margin.

## Acceptance
- [ ] Gate 1 decision
- [ ] Each of the three mutations (a) no renewal, (b) best point set on credit, (c) credit 2 makes at least one named unit test fail (or R3's SPEC line)
- [ ] R4 and R5 done; all existing `clock` unit tables unchanged
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass; CI green
