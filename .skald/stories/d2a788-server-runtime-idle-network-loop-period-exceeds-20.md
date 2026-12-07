---
title: "server_runtime idle network loop period exceeds 20 ms under all-core load"
status: "ready"
rank: 650
tags: ["epic:m1-foundation", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T05:04:17Z"
updated_at: "2026-12-07T05:04:17Z"
---
## Requirements

## Problem

Found by e00bda's baseline load runs on A (Windows 11, 32 logical CPUs,
debug, one busy loop per logical CPU at normal priority), out of scope
there: `server_runtime.rs` `idle_network_loop_period_is_bounded` failed
in 1 of 30 loaded runs before e00bda (run 10): `idle network loop: 50
passes, 20.17 ms each; 50 polls, 20.17 ms each`, `idle period 20.17 ms`
against the 20 ms bound. 0 of 30 loaded runs after e00bda (which does not
touch this check), 0 of 20 unloaded.

## Task

Decide whether the 20 ms average idle period under all-core load is a
server property or a host one, and if the latter, whether the test can
measure the host stall (as e00bda does with the 2 ms monitor) before
anything is loosened.
