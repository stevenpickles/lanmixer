---
title: "Triage: PR #102 Gate 2 nits (epoch wrap test, untested R2 paths, stop racing a fault, ReopenLog module)"
status: "backlog"
rank: 370
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T00:37:30Z"
updated_at: "2026-12-07T00:37:30Z"
---
## Requirements

Non-blocking findings from the PR #102 (fc1f21, client capture re-init and format_update) Gate 2, 2026-12-07:
1. `crates/lanmixer/src/client/tests.rs` `epoch_wraps_255_to_0` does its own `wrapping_add`; the session's epoch counter (`session.rs` about line 514) is never driven past 255. Add a test that drives the session through 256 capture re-inits (Ready events) and checks the epoch wraps 255 → 0 with `seq` continuous.
2. Two fc1f21 R2 behaviours have no test: a session welcomed while the capture is away sends pings only, then `format_update` epoch 1 once the capture is back (`session.rs` about 507-537); a failed `format_update` send ends the session like a failed ping (`session.rs` about 521-524). Add both.
3. `crates/lanmixer/src/client/supervisor.rs` about 317-320: a stop request seen just before a fault makes `capture.stop()` return the fault error, so `run_client` prints `error: capture stop: ...` and exits 1 on a user-requested stop. For a supervised client, log the stop error at WARN and exit 0.
4. `supervisor.rs` about line 58 and `client/mod.rs` about line 75 import `ReopenLog` from `crate::server::runtime`; move it to a module shared by client and server.
5. `tests.rs` `capture_lost_sends_the_remaining_frames_with_eos_then_the_marker` relies on a 50 ms sleep for the sender to finish `discard_stale` before the push; replace it with a sync point.

## Acceptance

- [ ] New session-level epoch-wrap test passes (256 re-inits, epoch 255 → 0, `seq` continuous).
- [ ] New tests for "welcomed while capture away" and "failed format_update ends the session" pass.
- [ ] A stop racing a fault exits 0 with a WARN (test with the mock opener).
- [ ] `ReopenLog` lives in a shared module; no client import from `server::runtime`.
- [ ] No timing sleep left in the capture-lost sender test.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass.
