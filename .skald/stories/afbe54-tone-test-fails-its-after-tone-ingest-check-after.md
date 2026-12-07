---
title: "Tone test fails its after-tone ingest check after a 0.6 s render stall under all-core load"
status: "ready"
rank: 690
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T12:34:29Z"
updated_at: "2026-12-07T12:34:29Z"
---
## Requirements

Found by 495628's loaded batch 1 on A (Windows 11, 32 logical CPUs, 32 busy loops, debug, `cargo test --locked --no-fail-fast -p lanmixer --test server_runtime` at 7d614aa), run 27 of 150 (the only failure of that batch):

`raw_socket_session_writes_the_tone_to_the_wav` panicked at `server_runtime.rs:762` (the sample read after the tone): "a sample after the tone: ingest counters IngestCounters { wrong_epoch: 0, lost: 249, late: 0, duplicate: 0, timeline_reset: 1, overrun: 249, event_overflow: 0 }, expected all 0".

The same attempt recorded a host stall: WAV driver worst wake-up overshoot 27.6 ms, longest render callback 615.1 ms (ending 19.0 s in), longest file write 14.3 ms; worst monitor overshoot 241.98 ms; worst sender pause 62.14 ms. Telemetry: underrun=18, lost=249, overrun=249, timeline_reset=1, target_ms 67.19 (burst_ms 43.46). So the render callback was held for about 0.6 s, the slot ring overran and a timeline reset followed: a consequence of the stall, not a loopback loss.

The after-tone check demands all-zero ingest counters with no evidence rule, while the gate and the gap checks allow for measured stalls (story e00bda, 326842). Decide at Gate 1 whether this check gets an evidence rule (for example: `overrun`, `lost` and `timeline_reset` allowed only when the monitor or the WAV driver's record shows a stall at least as long as the ring's capacity), or whether a 615 ms render callback on a loaded host is a defect to chase. Out of scope for 495628 (shutdown only).

## Acceptance

- [ ] Gate 1 decision recorded (evidence rule for the after-tone ingest check, or a server investigation)
- [ ] If a rule: unit test of the rule (needs a stall; none without), and the loaded batch method of e00bda shows no failure of this check without a stall
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace` pass; CI green
