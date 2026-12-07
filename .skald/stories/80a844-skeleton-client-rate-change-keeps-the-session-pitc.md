---
title: "Skeleton: client_rate_change_keeps_the_session pitch check fails during a legitimate rate-loop slew"
status: "ready"
rank: 580
tags: ["epic:m2-windows", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T01:45:37Z"
updated_at: "2026-12-07T01:45:37Z"
---
## Requirements

`client_rate_change_keeps_the_session` (`crates/lanmixer/tests/skeleton.rs`, about line 1364, added by fc1f21 / PR #102) measures the tone's pitch over the last 2 s of the run and requires 997 ±1 Hz. That window can contain a legitimate clock-loop slew:
- PR #106 CI, run 47730380266, `skeleton (ubuntu-latest)`, 2026-12-07 01:39 UTC: about 2 s after the 44.1 kHz restart, the burst estimate rose (burst 10.9 → 13.3 ms), so the target went from 52.02 to 55.26 ms and the loop ran at `delta_ppm=-2000.00`, then -1627. The last-2-s pitch was 995.10 Hz (-1.9 Hz ≈ -1900 ppm), and the test failed. `wrong_epoch` was +0, with no dropped frames and no underrun, so the server behaved as designed.
- macOS nightly dispatch 47727918206 (2026-12-07): 998.99 Hz, with `wrong_epoch` +11 and the client's `dropped_frames` 960 (see b1a48d). That may be a second, macOS-specific cause.

The pitch check must test what it means to test: that the rate change leaves no lasting pitch error from a wrong rate. A rate-loop slew during the window is not that. Options, to be chosen at Gate 1:
- (a) measure over a window where the telemetry shows |`delta_ppm`| below a bound (e.g. 100 ppm) for the whole window, and wait for such a window up to a deadline;
- (b) widen the bound by the loop's limit (2000 ppm ≈ ±2 Hz) and add a separate check that the rate is correct (e.g. the mean `delta_ppm` over a longer window);
- (c) compensate the measured frequency by the reported `delta_ppm` over the window.
Do not change the clock loop or any SPEC §5 threshold here.

## Acceptance

- [ ] The pitch check is robust to a legitimate slew: a unit-level or replay test feeds it the failing run's telemetry shape and it does not fail; a real 44.1-vs-48 kHz mislabel (about 8.8 % off) still fails it.
- [ ] `client_rate_change_keeps_the_session` passes 20 runs in a row on A, including at least 5 with background CPU load.
- [ ] The macOS 998.99 Hz / `wrong_epoch` +11 case is either explained (and fixed, or moved to b1a48d with the explanation) or recorded on b1a48d as still open.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI skeleton green on Windows and Ubuntu.
