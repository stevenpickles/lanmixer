---
title: "Lock-free ring wrapper and channel strip"
status: "done"
rank: 60
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af"]
assignee: "sonnet-strip"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

SPSC frame ring wrapper (rtrb or ringbuf) and per-client channel strip: smoothed gain, mute,
pan, peak/RMS meters.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `ringbuf`: capacity exactly the requested frames (38,400 tested); wrap-around, full and empty tests; all-or-nothing push; a two-thread ordered-sequence stress test
- [x] No allocation after construction for push, pop, skip, event push/pop, `ChannelStrip::process`, command publish/load and meter read (tests in `crates/lanmixer-dsp/tests/`)
- [x] Gain ramp lasts exactly `(fs_out×5+500)/1000` frames (221, 240, 480, 960 at 44.1/48/96/192 kHz), linear and monotonic, lands bit-exactly on the target; a retarget mid-ramp starts a full new ramp from the current value
- [x] Mute and unmute are the same ramp to and from 0
- [x] Pan law `gL = min(1, 1−p)`, `gR = min(1, 1+p)` tested at p = −1, −0.5, 0, 0.5, 1 and documented in rustdoc
- [x] Peak and RMS within 0.1 dB of analytic values for sine (A, A/√2), DC and square, per channel; empty window reads 0
- [x] Command word round-trips params and generation; quantization documented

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

## [sonnet-strip] 2026-12-01 16:11 UTC · handoff
Implemented per Gate 1.
API: ringbuf.rs - SLOT_RING_FRAMES=38400, SLOT_EVENT_CAPACITY=256, frame_ring(cap)->(FrameProducer, FrameConsumer) [free_frames, push_frames, push_with, push_zeros / available_frames, pop_frames, skip, capacity], event_queue::<T: Copy>(cap) [push/free, pop/len/is_empty]. Safe rtrb chunk API only, no panics, no manifest change.
channel.rs - ChannelStrip::new(fs_out) / new_metered(fs_out)->(strip, MeterReader), set_params(StripParams{gain_db,pan,muted}), reset_to (no ramp), process(&mut [[f32;2]]); ramp_frames(fs), pan_gains, db_to_lin, lin_to_db. Ramp: frame j of N uses start+(t-start)*(j+1)/N, Nth frame bit-exact; identical target = no restart; non-finite fields ignored, clamps -60..+12 / +-1. Meters: request/ack AtomicU32 + peak/rms AtomicU64 words; MeterReader::read() returns Option (first call only arms). StripCommandCell(AtomicU64) publish Release / load Acquire.
Command word layout: gen u32 [63:32], pan Q15 i16 [31:16], gain centi-dB 15-bit two's complement [15:1], mute [0]. Decision deviation: spec'd 'gain i16' does not leave a bit for mute alongside u32 gen + i16 pan, so gain uses 15 bits (range -6000..1200 fits). Non-finite encodes as 0 dB / centre.
Notes for slot story: slot compares StripCommand.generation itself; MeterWriter is owned by the strip.
SPEC gaps: none blocking. SPEC 5.5.4 says round(fs*0.005) (44.1k -> 220 by round-half-even/up ambiguity 220.5); story/acceptance fixes (fs*5+500)/1000 = 221, which I followed.
Verification (native Windows MSVC, --locked): cargo fmt --check ok; clippy --workspace --all-targets -D warnings ok; cargo test --workspace ok in debug and --release (ring two-thread 2M-frame stress run 8x across both profiles, no-alloc tests pass in both); RUSTDOCFLAGS=-D warnings cargo doc ok.

## [fable] 2026-12-01 16:18 UTC · decision
Gate 2 (Fable): APPROVE. All 4 deviations accepted (ramp length is not a deviation: SPEC round = half away from zero). Ramp, command word and meter race verified with exhaustive/9M-window probes. Non-blocking items filed as 638d5a; publish-validation constraint noted on 891428.
