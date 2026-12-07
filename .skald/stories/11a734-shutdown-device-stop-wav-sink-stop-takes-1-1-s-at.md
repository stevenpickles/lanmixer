---
title: "Shutdown device stop (WAV sink stop) takes 1.1 s at times: split driver join from finalize"
status: "ready"
rank: 700
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T13:55:28Z"
updated_at: "2026-12-07T14:08:55Z"
---
## Requirements

From 495628 (the shutdown phase record). On loaded A (32 busy loops), one run in about 250 whole-binary `server_runtime` runs had five shutdowns fail together at 1.09 to 1.22 s: `binds_only_bind_ip_and_reports_addresses`, `net_thread_priority_is_reported`, `oversized_datagrams_do_not_throttle_the_loop`, `a_clean_shutdown_has_a_phase_record`, `a_non_reading_ping_flooder_is_closed_and_its_slot_freed`. That was 495628's phase-print batch at 7d614aa, run 15 of 40. In every record the slow phase was the **device stop** (`RenderHost::device_lost`, i.e. `WavSink::stop`): 1.078 to 1.090 s (868 ms for the ping flooder, whose control join took 200 ms). Each network thread was joined after `net::run` returned, and the monitor saw no stall of 20 ms or more (worst 0.5 ms; 14.9 ms for the ping flooder). The five device stops ran at the same time and ended at the same time, so they waited on one thing shared by the whole process or machine, not on five separate delays. The two Ubuntu CI failures of the tone test (2.52 s and 1.107 s, the test running alone) took longer than every server-chosen wait together, which leaves the same phase as the likely cause. PR #128's CI phase records can confirm it.

`WavSink::stop` (`lanmixer-audio` `mock/engine.rs` `Stream::stop`) is two steps, and the phase record cannot tell them apart:
1. the join of the wall-clock driver thread (bounded by one 2 ms sleep slice plus one block's callback and file write, **if that thread runs**), then the device state lock;
2. `WavWriter::finalize`: flush, size patch, `file.sync_all()`, and the close.

A temporary split instrument (not committed) over 60 more loaded whole-binary runs (1,240 stops, no 1 s event) measured join plus lock: median 4.6 ms, p99 138 ms, max 266 ms; finalize: median 3.6 ms, p99 24 ms, max 55 ms (`sync_all` max 46 ms). So under load the join has the long tail, but no 1 s event was caught with the split in place.

Proposal (Gate 1 decides):
1. Make the split permanent, lock-free, in the sink's existing delay record (`DriverDelays`, story 8e80f2): "stop: driver join" and "stop: finalize" (with `sync_all` alone), readable after `stop` through `wav_sink_delays` or a value that `stop` returns. The phase record of 495628 then prints it with the device stop phase.
2. If the join is slow: find what holds the driver thread (it runs at normal priority; d2a788 and 498115 found a normal-priority thread held back while the monitor is on time). If `sync_all` or the close is slow (ext4 writeback on CI, an NTFS or filter-driver delay on A): decide whether the test sink should sync at all. The CLI's WAV backend is a test and diagnostic output, and SPEC §6 must be checked.
3. No bound is raised (`SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `JOIN_LIMIT` unchanged).

## Acceptance

- [ ] Gate 1 decision on the instrument and on what a fix may change
- [ ] Device stop split (driver join, finalize, `sync_all`) recorded and printed in the shutdown phase record; tests show it
- [ ] The next loaded-A or CI occurrence names the step; the fix or a further story follows from it
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace` pass; CI green

## [orchestrator] 2026-12-07 14:08 UTC
From 495628 Gate 2: the device stop's join waits on a driver thread that may be inside `device.fire` (render callback plus WAV write), so a long render callback is a candidate cause alongside the finalize; see afbe54 (615 ms callback on loaded A). The sink's existing `DriverDelays` (wake, callback, output) can be printed with the device stop to separate "driver in a long callback" from "driver not scheduled" from "finalize".
