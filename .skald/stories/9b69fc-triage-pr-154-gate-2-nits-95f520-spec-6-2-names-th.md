---
title: "Triage: PR #154 Gate 2 nits (95f520: SPEC §6.2 names the guard difference; session ended prints capture_default_follows)"
status: "backlog"
rank: 450
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T21:51:37Z"
updated_at: "2026-12-08T21:51:37Z"
---
## Found by

Gate 2 of 95f520 (PR #154), findings 4 and 5; see its review note.

## Requirements

1. SPEC §6.2: add one sentence saying the client's reopen-loop guard is cleared only by an open landing on the default. The server's is also cleared by any reopen a default change did not begin. This keeps the two roles from being assumed identical.
2. Add `capture_default_follows` to the client's `session ended` summary line, next to `capture_faults` and `capture_reopens`. Update the tests that pin that line.

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 and 2 done; the line test pins the new field
- [ ] fmt, clippy, doc, `cargo test --workspace --locked`; CI green
