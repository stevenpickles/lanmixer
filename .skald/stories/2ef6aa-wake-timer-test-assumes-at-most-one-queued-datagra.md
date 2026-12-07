---
title: "Wake-timer test assumes at most one queued datagram; small 495628 nits"
status: "ready"
rank: 710
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T14:08:56Z"
updated_at: "2026-12-07T14:08:56Z"
---
## Requirements

From 495628 Gate 2 finding 3. `the_wake_timer_runs_until_the_network_thread_exits` (`crates/lanmixer/src/runtime/net.rs`, near line 827) asserts `record.wakes_sent >= 8`, resting on the comment that at most one datagram was queued before the stop. That is not an invariant: the wake timer starts before `stop_threads` snapshots the counter, so if the fake network thread is held back about 15 ms or more just then (d2a788 measured 13 ms hold-backs on loaded A), three or more wakes queue before the snapshot and fewer than 8 are sent in the wait.

Also fold in the Gate 2 nits from 495628: `runtime.rs` (near line 1087) hardcodes "within 1 s" in the join warning instead of formatting `JOIN_LIMIT`; the `SHUTDOWN SLOW` line takes the test name from the thread name, which prints "main" or "?" when a test runs on the main thread.
