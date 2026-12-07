---
title: "Triage: PR #100 Gate 2 nits (workflow continuations, mock timing assertion, lock wait, stall hook)"
status: "backlog"
rank: 360
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T23:34:58Z"
updated_at: "2026-12-06T23:34:58Z"
---
## Requirements

Non-blocking findings from the PR #100 (8e80f2, skeleton retry on a host stall) Gate 2, 2026-12-06:
1. `.github/workflows/ci.yml` (about lines 161 and 180) and `.github/workflows/macos-nightly.yml` (about lines 82 and 101): the skeleton step commands lost their `\` line continuations and are one long line of spaces. Restore the `\` form the drift step uses.
2. `crates/lanmixer-audio/tests/mock.rs` (about line 1317) asserts `d.wake.duration < SLOW_CALLBACK` (60 ms) in a test that runs in the parallel debug `check` job; a 60 ms runner stall would fail it. Drop that assertion or only print the value (the `callback` and `output` assertions already prove the kinds are kept apart).
3. Time the mock WAV driver waits for `device.state` (`crates/lanmixer-audio/src/mock/engine.rs` about line 773) is in no timing category; record it (or say in the diagnostic line that it is excluded).
4. `inject_wav_sink_stall` is public in `lanmixer_audio::mock`, which backs the shipped `wav` backend: mark it `#[doc(hidden)]` or add a "test only" line to its doc.

## Acceptance

- [ ] Workflow skeleton steps use `\` continuations; CI green.
- [ ] No host-timing upper bound left in the default (non-ignored) mock tests; `cargo test --workspace` passes.
- [ ] The driver diagnostic line accounts for lock wait (recorded or stated as excluded).
- [ ] `inject_wav_sink_stall` documented as test-only or hidden.
