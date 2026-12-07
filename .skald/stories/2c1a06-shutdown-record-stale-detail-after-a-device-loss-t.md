---
title: "Shutdown record: stale detail after a device loss; two test-strength nits"
status: "ready"
rank: 740
tags: ["release:0.2.1", "shutdown", "tests"]
blocked_by: []
created_at: "2026-12-07T18:50:19Z"
updated_at: "2026-12-07T18:50:19Z"
---
## Requirements

## Background
Gate 2 of 11a734 (PR #132) found four non-blocking points in the device-stop record.

## Requirements
- R1. `ShutdownTimings::device_stop_detail` must not show a record from an earlier stop. Today `runtime.rs` (~1021) reads it by path whatever `host.device_lost()` did. A stop while the device is away (within 1 s of a loss, or while reopen keeps failing) can print an earlier stop's record, or the abandoned pending sink's, beside a microsecond device stop. Keep the detail only if its `requested_ns` is at or after a `monotonic_ns()` read taken just before `device_lost()`, or only when the host was open.
- R2. `tests/mock.rs` `wav_sink_stop_record_names_a_long_callback` must be true on any host. Skip the block asserts when `released < requested_ns`, as the long-write test does. Drop or relax `flush + sync + close < join`; the 11a734 batch saw a 309 ms flush.
- R3. Add a test that a finalize error still leaves the stop record (reuse the flush-failure fixture).

## Acceptance
- [ ] Gate 1 decision
- [ ] A `server_runtime` test stops the server during the away window and shows `device_stop_detail` is `None`, or is one whose request is after the stop began
- [ ] R2 changes made; the test still fails if the record's block or join fields are zeroed
- [ ] R3 test
- [ ] fmt, clippy, doc, `cargo test --workspace --locked` pass; CI green
