---
title: "Audio backend traits and block-I/O mock"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-traits"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T16:10:29Z"
---
## Requirements

Define AudioCapture/AudioPlayback/DeviceInfo traits in lanmixer-audio (block push/pull with
device-reported period, RT contract documented) and a deterministic mock: seeded, with
configurable rate, ppm drift, block size and callback jitter, driven by a virtual clock.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `lib.rs` defines `AudioCapture`, `AudioPlayback`, `DeviceInfo`, `StreamFormat { sample_rate, channels }`, `#[non_exhaustive] BlockInfo { timestamp_ns }` (monotonic backend wake time) and `#[non_exhaustive] AudioError`
- [x] Callback model: `start(Box<dyn FnMut(&[f32], &BlockInfo) + Send>)` for capture and `&mut [f32]` for playback; interleaved f32 with `format().channels`; slice length authoritative; `period_frames()` is the nominal device-reported period; `stop()` and `Drop` guarantee no callback afterwards
- [x] Trait rustdoc states the §5.1 contract: no allocation, locks, unbounded blocking, logging, file I/O or panicking index; one thread at a time; a panic must abort in real backends
- [x] `mock::VirtualClock` (u64 ns) plus scheduler `run_for`/`run_until` firing callbacks in timestamp order with a deterministic tie-break
- [x] `MockCapture` (seeded sine: rate, channels, frequency, level, `drift_ppm`, `block_frames`, `jitter`) and `MockPlayback`; constructors return `Err` outside §3.3 ranges, incl. `block_frames` 16–4096 and ≤ 40 ms
- [x] Same seed → bit-identical samples and timestamps; different seed with jitter > 0 differs
- [x] Block k's ideal time computed from k, not accumulated: 60 s at +100 ppm, 48 kHz yields 2,880,288 frames ± one block; jitter moves delivery timestamps only and stays monotone
- [x] Capture 480 / render 128 and capture 48 / render 1024 interleave correctly
- [x] 60 s virtual at 48 kHz (capture 48, render 128) runs in < 2 s wall time in the test profile
- [x] WAV sink in `mock.rs`: 2-ch float32, header on open, RIFF and `data` sizes finalized on clean stop; file writes outside the render callback; a test reads the header back
- [x] Wall-clock driver: own thread, deadline-based pacing scaled by drift, joins on stop; smoke test only
- [x] Steady-state mock stepping (capture and playback callbacks) is asserted allocation-free with `lanmixer_testkit::no_alloc::assert_no_alloc`

## Gate 1 decisions (Fable, with orchestrator amendment)

1. No new external dependencies: hand-written SplitMix64-style PRNG and WAV writer (no `rand`, `hound`, serde).
2. Orchestrator amendment: 1d69af has merged to dev. Merge `dev` into this branch first, then add `lanmixer-testkit = { workspace = true }` as a `[dev-dependencies]` entry of `lanmixer-audio` (the only manifest/lock edit allowed) and use `assert_no_alloc` for the steady-state stepping test.
3. Parameters are plain structs (`MockCaptureParams`, `WavSinkParams`), not config types; 9e8f77 maps config to them.
4. Left open: §5.10 channel mapping and PCM conversion (9e27ae); format-change events (M2 stories). `DeviceInfo` minimal: `name`, `id`, `is_default`.
5. Files: `crates/lanmixer-audio/src/{lib.rs,mock*}`, its tests, and its Cargo.toml dev-dependency line. No SPEC edits (record gaps as notes).

## Out of scope

- OS backends, FTZ/DAZ, loss and NaN injection (2bacdb), device enumeration.

## [fable] 2026-12-01 15:57 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.

## [opus-traits] 2026-12-01 16:10 UTC · decision
SPEC gaps and choices made in 842a4d (SPEC.md not edited):
1. Time base. SPEC §5.6.2 needs render and arrival timestamps on one monotonic axis but names none. Added `lanmixer_audio::monotonic_ns()` (std Instant, zero at first call; call once at init). BlockInfo.timestamp_ns uses it in real backends and the wall-clock mock; network arrival timestamps must use it too. Device-position timestamps remain TBD (S1/S4).
2. Block length. SPEC gives no upper bound on a callback slice. Contract: non-zero whole frames, may differ from period_frames() and between blocks, no upper bound promised; callbacks with fixed scratch process in sub-blocks.
3. Streams are single-use: start after stop returns AudioError::Stopped; re-init opens a new stream (matches WASAPI device invalidation flow).
4. Test-only knobs not in §3.3: jitter_ns (0..=40 ms, MAX_JITTER_NS) and seed. 9e8f77 should map config with jitter_ns = 0 and any fixed seed. MockPlayback channels 1..=32 (§4.C server output range).
5. Schedule: capture block k at t0 + round((k+1)·B·1e9/(fs(1+d·1e-6))) (block complete), playback block k at t0 + round(k·B·…) (needed now). Tie-break at equal ns: capture before playback, then creation order on the clock.
6. Determinism: timestamps/jitter bit-identical everywhere; sine samples bit-identical per platform only (f64::sin is platform libm).
7. WAV: IEEE-float format needs an 18-byte fmt chunk (cbSize) and a fact chunk, so the header is 58 bytes, not 44. Data capped at the 4 GiB RIFF limit (~3 h at 48 kHz stereo); later blocks dropped and stop() returns an error after finalizing a valid header.
8. §5.1 vs WAV sink: file writes happen on the driver thread after the render callback returns (never inside it). In the wall-clock runtime that thread is the render thread, which §5.1 forbids for real backends; acceptable for a test backend, flagged here for review. The mock also takes an uncontended internal Mutex around each callback so stop() can wait for an in-flight one.
