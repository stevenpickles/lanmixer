---
title: "Triage: PR #150 Gate 2 nits (36c322 mock driver elevation: report the outcome, a test that sees it, SPEC §5.1)"
status: "backlog"
rank: 430
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T20:06:27Z"
updated_at: "2026-12-08T20:06:27Z"
---
## Found by

Gate 2 of 36c322 (PR #150), findings 1, 2 and 4; see its review note.

## Requirements

1. Store the mock driver's elevation outcome (`Priority::to_bits`) in an atomic on the mock `Device`, and print it on the client's `session started` line as `capture_priority=`, as `sender_priority=` is printed.
2. Give `mock_capture_elevate_flag_keeps_delivery` a test-only read of that outcome. With `elevate` set it must be `Elevated` or `Failed` on Windows and `Unsupported` elsewhere; without `elevate` it must be absent. The test must then fail if `set_elevate` or the `elevate.then(...)` line is removed.
3. In SPEC §5.1 (around lines 1176-1179) and the `thread_priority.rs` module doc, name the mock driver as a third user and say how its outcome is reported.

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 to 3 done; the test fails with the elevation removed (run once, reverted, named in the handoff)
- [ ] fmt, clippy, doc, `cargo test --workspace --locked`; CI green
