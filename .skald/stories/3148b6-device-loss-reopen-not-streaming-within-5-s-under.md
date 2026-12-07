---
title: "Device-loss reopen not Streaming within 5 s under all-core load, in a ~2.4 s file I/O episode (afbe54 loaded run 31)"
status: "ready"
rank: 740
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T19:52:52Z"
updated_at: "2026-12-07T19:52:52Z"
---
## Requirements

## Found by

Story afbe54's loaded batch on A (60 runs of the whole `server_runtime` binary, 32 busy loops, debug, `--locked`, commit 7f02a84). Run 31 of 60 was the only failing run. Log: session scratchpad `afbe54-runs/loaded/run31.log` (it may be gone later, so the figures are here).

## What the log shows

One host episode failed 9 tests together:

* 8 shutdown-bound failures (`device_loss_runs_service_passes_and_reopens_after_1_s`, `no_state_file_without_an_explicit_state_dir`, `a_corrupt_state_file_is_ignored_and_replaced`, `burst_memory_survives_a_server_restart`, `oversized_datagrams_count_malformed_without_stalling`, `a_peer_that_never_closes_after_goodbye_is_dropped_in_about_1_s`, `malformed_and_unknown_session_datagrams_are_counted`, `idle_network_loop_period_is_bounded`). Each shutdown took 1.50 to 2.51 s, and in every one the time was in `device stop` (1.48 to 2.49 s). The other phases took a few ms, and the monitor's worst overshoot was 15 to 20 ms (credited at most 20.3 ms). That is the open problem of story 11a734 (WAV sink stop: driver join against finalize). Those 8 failures go to 11a734, not here.
* `a_session_survives_device_loss_and_reopen` (server_runtime.rs:1650): "not Streaming again after 5.0026084s" (`back` None, expected Some(1)). The sender's pauses were 10 to 15 ms; nothing of 20 ms or more was recorded.
* In the same run the tone test passed, and its STALLS line had the WAV driver's worst file write at 333.5 ms (monitor and sender worst 19.4 and 19.3 ms). So the episode looks like slow file I/O (the WAV finalize, flush or sync, and the WAV open on reopen), not CPU starvation.

## This story

Only the reopen failure: whether the device-loss reopen (a new WAV open on the driver thread) can take more than about 4 s in a file I/O episode that the test does not measure, and what the test should take as evidence (for example the WAV driver's write record, or a reopen-phase timing in `stats()`), or whether reopen has a defect. Do not loosen the 5 s limit without a Gate 1 decision. Seen once in 60 loaded runs; it was not seen in 20 idle runs.
