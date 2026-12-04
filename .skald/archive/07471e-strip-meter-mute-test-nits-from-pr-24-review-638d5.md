---
title: "Strip meter/mute test nits from PR #24 review (638d5a)"
status: "done"
rank: 90
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-stripnits"
released: "0.1.0"
created_at: "2026-12-01T17:04:57Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Nits from the Gate 2 review of PR #24 (strip triage 638d5a), `crates/lanmixer-dsp`:

1. `MeterReader::read` latency doc: after a pause, the first reading is a normal-length window from before the pause and the *second* spans the whole pause — correct the wording.
2. `meter_thread_smoke`: assert a minimum number of readings (so it cannot pass vacuously on a slow reader) and assert `peak[0] == peak[1]` for the identical-channel signal.
3. Add a test pinning that Inf/NaN input passes through for up to the 5 ms mute ramp before output reaches exact 0 (document the behaviour).

## Acceptance

- [x] Items 1–3 done
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:13 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-stripnits] 2026-12-01 17:15 UTC · handoff
Items 1-3 done. (1) MeterReader::read latency doc: first read after a pause is a normal window from before the pause, second spans the pause; UI discards the second. (2) meter_thread_smoke asserts >=10 readings and peak[0]==peak[1]. (3) New test non_finite_input_passes_through_until_mute_ramp_ends: Inf/-Inf/NaN pass through for ramp_frames-1 frames, then exact 0. Verified --locked: fmt, clippy -D warnings, test debug+release, meter test 3x each profile, doc -D warnings. No manifest/lock/SPEC changes.

## [sonnet-stripnits] 2026-12-01 17:22 UTC · handoff
Gate 2 flakiness fix: meter_thread_smoke writer now runs until the reader has counted 50 readings (shared AtomicU32), capped at 1M blocks (16M < 2^24, exact in f32) with a loud panic if the cap is hit; yield_now every 64 blocks and when the reader gets None. Contention results (test exe run 10x each): debug and release, pinned to 1 core: 0/10 failures; 2 cores: 0/10; unpinned: 0/10. Also: read() doc says first post-pause reading is normal-length but old; ChannelStrip docs now state Inf/NaN pass-through during the mute ramp. fmt, clippy -D warnings, test debug+release, doc -D warnings all clean with --locked.

## [fable] 2026-12-01 17:33 UTC · decision
Gate 2 round 2 (Fable): APPROVE. 0 failures across a full contention matrix (1-3 cores, up to 3 competing busy processes; 440+ runs); no deadlock/livelock; signal exact in f32; docs match code.
