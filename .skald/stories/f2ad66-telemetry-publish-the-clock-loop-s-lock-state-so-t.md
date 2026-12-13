---
title: "Telemetry: publish the clock loop's lock state so the end-to-end gates require locked, not steady (5fdf58 item 2)"
status: "backlog"
rank: 500
tags: ["epic:m1-foundation", "model:opus"]
blocked_by: []
created_at: "2026-12-12T23:13:37Z"
updated_at: "2026-12-12T23:21:11Z"
---
## Requirements

From 5fdf58 item 2 (Gate 2 of PR #76), taken off 0.2.1 at Gate 1 on 2026-12-12 because it adds a word to the render thread's telemetry publish and a field to the telemetry types.

The end-to-end gates (`clean_pair` in `crates/lanmixer/tests/server_runtime.rs`, `unclean_slot` in `crates/lanmixer/tests/skeleton.rs`) show "steady" (five or twelve 1 Hz pairs whose trim respects the tracking slew limit), not "locked": a clock loop that never leaves acquisition but stays quiet passes them. The doc comment of `TRACKING_CLAMP_PPM` in `server_runtime.rs` says so.

Publish the clock loop's mode (at least locked / not locked) in the render part of the slot telemetry (`RenderSample`, `RenderTelemetryCell` flags in `crates/lanmixer-dsp/src/telemetry.rs`; SPEC §5.12), and have both gates require it.

Open points for this story's own Gate 1:

* One flag bit (bits 3 and up of the render head's flag byte are free) or the mode as a small enum; what "locked" means across a hold, a re-acquire and a re-buffer (SPEC §5.6.3).
* Real-time rules (PLAN §6 item 11): the publisher stays one store per word, no loop; `publish_and_read_paths_do_not_allocate` covers it.
* Whether the summary line (`TelemetrySample::summary_line`) and SPEC §5.12's field table carry it.
* The mutant the gates must then fail: a clock loop that never enters tracking.

## Acceptance

- [ ] Gate 1 has settled the open points and replaced this list with testable items

## [fable] 2026-12-12 23:21 UTC
Filed at Gate 1 of 5fdf58 (Fable, 2026-12-12): item 2 taken off 0.2.1 (render-thread publish and telemetry type change). Needs its own Gate 1 before work.
