---
title: "Server shutdown hits the 1 s network join limit under all-core load with no stall seen"
status: "ready"
rank: 640
tags: ["epic:m1-foundation", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T05:04:17Z"
updated_at: "2026-12-07T05:04:17Z"
---
## Requirements

## Problem

Found by e00bda's load runs on A (Windows 11, 32 logical CPUs, debug,
`cargo test --locked -p lanmixer --test skeleton --test server_runtime`,
one busy loop per logical CPU at normal priority).

In 1 of 30 loaded runs before e00bda (run 29) and 1 of 30 after it
(run 24), the same three early `server_runtime` tests, which run in
parallel, failed the shutdown bound together:
`binds_only_bind_ip_and_reports_addresses`,
`net_thread_priority_is_reported`,
`oversized_datagrams_do_not_throttle_the_loop`.

* Before: `shutdown took 1.2530645s`, `1.2265489s`, `1.4851766s`.
* After (with e00bda's shutdown monitor): `shutdown took 1.2213902s
  (limit 1s: 1 s plus 0ns of monitor overshoots of 10ms or more during
  the call, worst overshoot 523.2µs)`, `1.2027889s` (worst 548.5µs),
  `1.2133933s` (worst 522.6µs).

The 2 ms monitor saw no stall during any of the three calls, so e00bda's
rule (correctly) does not excuse them. 1.2 s is the network thread's
`JOIN_LIMIT` (1 s, `runtime/net.rs`, `stop_threads`) plus the control
stop sequence: it looks as if no wake datagram reached the network
thread within 1 s, in all three servers at once, while a sleeping test
thread was scheduled on time. Unloaded: none in 20 runs after e00bda.

## Task

Find why the wake does not reach the network thread under all-core load
(or why the thread does not run), and whether that is a server defect
(the bound is the contract) or a host property a test can measure. Do
not raise the 1 s bound without evidence the test measured.
