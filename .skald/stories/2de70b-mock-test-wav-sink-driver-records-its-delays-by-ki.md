---
title: "Mock test wav_sink_driver_records_its_delays_by_kind flakes when a host write before the injection is the worst"
status: "ready"
rank: 680
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T08:55:44Z"
updated_at: "2026-12-07T08:55:44Z"
---
## Requirements

`crates/lanmixer-audio/tests/mock.rs` `wav_sink_driver_records_its_delays_by_kind` (from story 8e80f2) flaked on CI: PR #121 run 47783724761, job `check (windows-latest)`, panicked at mock.rs:1314 (`d.output.at_ns > injected_at`) with `DriverDelays { wake: 1.0339ms, callback: 60.3412ms at 213666100, output: 241.5668ms at 465270600 }`. `DriverDelays` keeps only the worst delay of each kind, recorded at its end. The injected stall is 150 ms (`STALL`); a host file write of about 241 ms on the hosted runner that ended before the injection was recorded as the worst output delay, so the injected one was not kept and the "after injection" assertion failed. The test's premise (no host write longer than 150 ms in the first 30 blocks) does not hold on a hosted Windows runner.

Fix the test, not the driver: for example call `reset_wav_sink_delays` just before `inject_wav_sink_stall` (and check the callback record before the reset), so the output record after injection can only come from the injected stall or later host noise; then assert `output.duration >= STALL` and `at_ns > injected_at`. If later host noise can still exceed `STALL`, make `STALL` clearly larger than plausible runner writes, or assert on the injected stall in a way worst-only recording cannot lose. Keep the virtual-clock test unchanged.

## Acceptance

- [ ] The test can no longer fail because of a host write before the injection (reasoned in the handoff, and shown by a temporary patch that adds a 300 ms sleep in the driver's write path before injection: the test still passes)
- [ ] The callback-kind and wake-kind assertions keep their strength
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green
