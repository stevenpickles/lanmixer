---
title: "Triage: PR #79 Gate 2 nits (version helper, wake-check wording, test margins)"
status: "backlog"
rank: 260
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-03T03:37:47Z"
updated_at: "2026-12-04T15:56:33Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #79 (fcf759), Fable. The SPEC goodbye-table item (nit 2) went to 839bba.

1. `crates/lanmixer-protocol/src/control.rs:244`: `ProtocolError::goodbye_reason()` returns `VersionMismatch` without context and has no production caller. Remove it, or take the expected `Versioned` as a parameter, so no future caller reintroduces the bug fcf759 fixed.
2. Wake check: the code tests "no receive has returned" (`passes < 2`); a datagram also returns a receive, so with traffic but dead wakes in the first 100 ms there is no warning. Align the SPEC §5.1 clause and the warn text with what is checked, or check wakes specifically.
3. `crates/lanmixer/src/server/runtime.rs:1048`: the `wake_check_failed` assert needs the host loop's 100 ms check before the stopper's 300 ms stop (200 ms margin). Lengthen the stopper sleep.
4. `crates/lanmixer/src/server/session.rs:342`: the heartbeat clamp is silent; log when the configured value is changed.
5. `crates/lanmixer/src/server/render_host.rs:52-60` "Panics" docs: `shutdown` consumes `self`, so the lost Mixer is not observable after it; the list omits a `take_home` panic in `open`'s failed-`start` branch.
6. `crates/lanmixer-dsp/tests/mixer.rs:516`: the comment means `src/mixer.rs` (`release_with_no_bind_publishes_gate_off_under_the_old_tag`); say so.
7. Meter discard, request unanswered at the rebind (device closed or slot Off): one clean reading more than needed is discarded, and the path has no test. Harmless; add a test.

## Acceptance

- [ ] Each item fixed, or closed with a recorded reason
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
