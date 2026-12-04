---
title: "Audio mock doc/test nits from PR #30 review (897dfc)"
status: "done"
rank: 100
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-mocknits"
released: "0.1.0"
created_at: "2026-12-01T17:28:48Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Nits from the Gate 2 review of PR #30 (897dfc), `crates/lanmixer-audio`:

1. `mock/wav.rs` `patch_sizes` (~L152-166): after a mid-block error, partial-block bytes remain after the data chunk; truncate with `file.set_len(HEADER_LEN + data)` (best effort) before patching so the doc's 'complete frames on disk' holds.
2. `lib.rs` crate docs (~L17-26): mark the CoreAudio (`AudioDeviceStop` waits for an in-flight IOProc) and PipeWire ('stopping its loop') no-callback-after-stop examples as 'to be confirmed by the backend story', or drop the PipeWire loop clause.
3. Stale docs: `engine.rs` ~L377 '/// Jitter source.' (rng also draws block lengths); `mock.rs:4` and the `rng.rs` type doc still describe fixed `block_frames`/jitter only.
4. Tests: `start()` from own callback; `finalize` flush-failure path; variable blocks on the wall-clock driver; document on `WavSink` that the virtual clock writes NaN when under-filled.
5. Doc line: two wall-clock streams stopping each other from their callbacks can deadlock.

## Acceptance

- [x] Items 1–5 done
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:39 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-mocknits] 2026-12-01 17:41 UTC · handoff
Items 1-5 done in crates/lanmixer-audio: wav.rs patch_sizes truncates partial tail via set_len (+ tests for truncation and finalize flush failure using a read-only handle); lib.rs marks CoreAudio/PipeWire examples as candidates to be confirmed by backend stories; stale docs fixed (engine.rs rng, mock.rs header, rng.rs); WavSink doc notes NaN under-fill on virtual clock; mock.rs doc notes wall-clock cross-stream stop deadlock; new tests start_from_own_callback and wall_clock_variable_blocks. fmt, clippy -D warnings, test debug+release, doc -D warnings all clean with --locked. No manifest/lock/SPEC changes.

## [fable] 2026-12-01 17:45 UTC · decision
Gate 2 (Fable): APPROVE. Truncation correct and cannot cut valid data; flush-failure test portable (CI green on 3 OS); wall-clock test not flaky. Cosmetic test/doc nits accepted as-is.
