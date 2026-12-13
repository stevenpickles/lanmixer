---
title: "Injection test (300 ms, inside the ring) fails its gap check under all-core load: 440 ms gap, restart, no monitor stall"
status: "ready"
rank: 850
tags: ["epic:m1-foundation", "lane:a-load"]
blocked_by: []
created_at: "2026-12-13T04:32:06Z"
updated_at: "2026-12-13T05:05:01Z"
---
## Requirements

## Problem

Found by 498115's batch 3 (loaded A, 32 busy loops, whole `server_runtime` binary at dcae428, run 24 of 30): `an_injected_render_stall_inside_the_ring_does_not_overrun` (the 300 ms injection of afbe54) failed its gap check:

> a gap of 440 ms (limit 149.712067ms) in [440], worst host stall 550.4Âµs, worst sender pause 15.9827ms; longest gap 440 ms at 860 ms (limit 149.7 ms); target 40.8..41.7 ms, burst 18.0 ms; underrun 2, rebuffers 1, restarts 0; before the gap none, after it [+0.6 s, Streaming, ...] (mapping error 353.7 ms); gap kind restart (1), n 1, T 41.7 ms, U 18.0 ms

The 2 ms monitor saw no stall (`stalls:` empty); the sender paused 10 to 16 ms many times (the per-sleep delay of a loaded host). be2d1b's 300-run batch saw the same test fail its gap check 4 times (runs 51, 233, 287, 289; gaps 90 to 340 ms) and filed nothing for it; this is the first one at 440 ms. 1 failure in 30 loaded whole-binary runs here.

## To decide at Gate 1

Whether the 300 ms injection's gap limit should account for the injected stall plus a re-buffer (gap kind restart after the injection), or whether the gap shows a defect; what evidence the test has to read (the injected stall is known to the test). The run's log is in the 498115 session scratchpad (`b498115/b3/run-24.log`); the note on 498115 has the message.

## [opus-worker] 2026-12-13 04:59 UTC
Second occurrence (498115 batch 3b run 13, loaded A, dcae428): a gap of 160 ms (limit 149.179833ms), worst host stall 460.6µs, worst sender pause 15.7145ms, gap kind restart; STALLS: monitor worst 0.5 ms, WAV driver worst write 303.5 ms. So 2 in 60 loaded whole-binary runs.

## [orchestrator] 2026-12-13 05:05 UTC · decision
Orchestrator, 2026-12-13, on Gate 2 of PR #172 (Fable): `release:0.2.1` removed. Not caused by 498115, not a 0.2.1 regression (be2d1b saw the same check fail 4 times in 300 runs), load-only (2 in 60 whole-binary runs under 32 busy loops, none idle or on CI). The record is not obviously a test-limit problem (after the 300 ms injected stall: `underrun=2`, a 440 ms gap, mapping error 353.7 ms, slot ending `stalled` with fill 992 ms, ingest counters 0), so this story's Gate 1 decides product behaviour versus evidence rule and retags it to a release only if it finds a product defect.
