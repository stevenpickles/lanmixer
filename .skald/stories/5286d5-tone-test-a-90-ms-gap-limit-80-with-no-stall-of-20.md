---
title: "Tone test: a 90 ms gap (limit 80) with no stall of 20 ms under all-core load (11a734 run 189)"
status: "ready"
rank: 730
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T18:52:06Z"
updated_at: "2026-12-07T18:52:06Z"
---
## Requirements

## Found by

Story afbe54 (worker opus-worker), from the 11a734 250-run loaded batch on A (32 busy loops, debug): one failure in 250 of `raw_socket_session_writes_the_tone_to_the_wav` at the gap-limit check, not the after-tone ingest check that afbe54 covers. Log: session scratchpad `batch11a734/run-189.log` (it may be gone later, so the figures are here).

## What the log shows

* Panic: "a gap of 90 ms (limit 80ms) in [90, 10, 10, 10, 10, 10, 10], worst host stall 16.3214ms, worst sender pause 17.8262ms".
* STALLS line: monitor 1364 overshoots >= 10 ms, 0 >= 20 ms, worst 16.3 ms; sender 1576 pauses >= 10 ms, 0 >= 20 ms, worst 17.8 ms; WAV driver worst wake 16.4 ms, worst write 16.1 ms; 0 stall events, 7 gaps, 7 breaks.
* Ingest counters all 0; the after-tone check passed. Underruns were counted (telemetry showed underrun=6 early in the run, delta_ppm at the -2000 clamp).
* So the host's per-sleep delay was about 16 ms throughout (below `STALL`), no evidence of any kind existed, and the gap count held (7 gaps, 7 breaks); only one gap was 10 ms over `tone_gap_limit` (80 ms with no stall).

## Question for Gate 1

Whether a gap after a counted underrun (not a sender stall) can legitimately exceed 50 + 30 ms when the per-sleep delay is ~16 ms on every thread (render priming plus the sender's late catch-up), and if so what measured quantity should bound it; or whether this is a render-side issue. Do not loosen `tone_gap_limit` without a decision. Test code only unless Gate 1 finds otherwise.
