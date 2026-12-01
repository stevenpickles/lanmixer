---
title: "Lock-free ring wrapper and channel strip"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af"]
assignee: "sonnet-strip"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T16:04:41Z"
---
## Requirements

SPSC frame ring wrapper (rtrb or ringbuf) and per-client channel strip: smoothed gain, mute,
pan, peak/RMS meters.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `ringbuf`: capacity exactly the requested frames (38,400 tested); wrap-around, full and empty tests; all-or-nothing push; a two-thread ordered-sequence stress test
- [ ] No allocation after construction for push, pop, skip, event push/pop, `ChannelStrip::process`, command publish/load and meter read (tests in `crates/lanmixer-dsp/tests/`)
- [ ] Gain ramp lasts exactly `(fs_out×5+500)/1000` frames (221, 240, 480, 960 at 44.1/48/96/192 kHz), linear and monotonic, lands bit-exactly on the target; a retarget mid-ramp starts a full new ramp from the current value
- [ ] Mute and unmute are the same ramp to and from 0
- [ ] Pan law `gL = min(1, 1−p)`, `gR = min(1, 1+p)` tested at p = −1, −0.5, 0, 0.5, 1 and documented in rustdoc
- [ ] Peak and RMS within 0.1 dB of analytic values for sine (A, A/√2), DC and square, per channel; empty window reads 0
- [ ] Command word round-trips params and generation; quantization documented

## Gate 1 decisions (Fable)

1. Use rtrb (already a dependency) via the safe `write_chunk`/`read_chunk` API; no manifest change; cargo with `--locked`.
2. `ringbuf.rs`: `SLOT_RING_FRAMES = 38_400`, `SLOT_EVENT_CAPACITY = 256`; `frame_ring(cap) -> (FrameProducer, FrameConsumer)`, frame-granular over `[f32; 2]`; producer `free_frames()`, `push_frames(&[[f32; 2]]) -> bool`, `push_with(n, FnMut(usize) -> [f32; 2]) -> bool`, `push_zeros(n) -> bool`; consumer `available_frames()`, `pop_frames(&mut [[f32; 2]]) -> usize`, `skip(n) -> usize`; generic `event_queue::<T: Copy>(cap)`. Cumulative W/R indices are not in the wrapper.
3. `channel.rs`: `ChannelStrip::new(fs_out)`, `set_params(StripParams { gain_db, pan, muted })`, `process(&mut [[f32; 2]])` in place. Ramp the per-channel total gain `lin(gain_db) × pan gain` (0 when muted). Clamp gain −60..+12 dB and pan ±1; ignore non-finite targets.
4. Transport: `StripCommandCell(AtomicU64)` holding generation u32, gain centi-dB i16, pan Q15 i16, mute; `publish` Release, `load` Acquire; the caller (slot story) compares generations.
5. Meters post-strip: render side accumulates locally (peak f32, Σx² f64, n); at block end, if the reader's request counter changed, publish peak L/R and RMS L/R as two `AtomicU64` words and reset. Single reader. Provide `lin_to_db` (0 → −∞) and `db_to_lin`; 1.0 = 0 dBFS; no peak hold or decay.

## Out of scope

- Fades/concealment (`plc.rs`), bus sum/master gain/limiter, generation state machine and telemetry words (`slot.rs`), mono up-mix, loom.

## [fable] 2026-12-01 16:04 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.
