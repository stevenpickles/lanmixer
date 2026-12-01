---
title: "Audio backend traits and block-I/O mock"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "opus-traits"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:57:01Z"
---
## Requirements

Define AudioCapture/AudioPlayback/DeviceInfo traits in lanmixer-audio (block push/pull with
device-reported period, RT contract documented) and a deterministic mock: seeded, with
configurable rate, ppm drift, block size and callback jitter, driven by a virtual clock.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `lib.rs` defines `AudioCapture`, `AudioPlayback`, `DeviceInfo`, `StreamFormat { sample_rate, channels }`, `#[non_exhaustive] BlockInfo { timestamp_ns }` (monotonic backend wake time) and `#[non_exhaustive] AudioError`
- [ ] Callback model: `start(Box<dyn FnMut(&[f32], &BlockInfo) + Send>)` for capture and `&mut [f32]` for playback; interleaved f32 with `format().channels`; slice length authoritative; `period_frames()` is the nominal device-reported period; `stop()` and `Drop` guarantee no callback afterwards
- [ ] Trait rustdoc states the §5.1 contract: no allocation, locks, unbounded blocking, logging, file I/O or panicking index; one thread at a time; a panic must abort in real backends
- [ ] `mock::VirtualClock` (u64 ns) plus scheduler `run_for`/`run_until` firing callbacks in timestamp order with a deterministic tie-break
- [ ] `MockCapture` (seeded sine: rate, channels, frequency, level, `drift_ppm`, `block_frames`, `jitter`) and `MockPlayback`; constructors return `Err` outside §3.3 ranges, incl. `block_frames` 16–4096 and ≤ 40 ms
- [ ] Same seed → bit-identical samples and timestamps; different seed with jitter > 0 differs
- [ ] Block k's ideal time computed from k, not accumulated: 60 s at +100 ppm, 48 kHz yields 2,880,288 frames ± one block; jitter moves delivery timestamps only and stays monotone
- [ ] Capture 480 / render 128 and capture 48 / render 1024 interleave correctly
- [ ] 60 s virtual at 48 kHz (capture 48, render 128) runs in < 2 s wall time in the test profile
- [ ] WAV sink in `mock.rs`: 2-ch float32, header on open, RIFF and `data` sizes finalized on clean stop; file writes outside the render callback; a test reads the header back
- [ ] Wall-clock driver: own thread, deadline-based pacing scaled by drift, joins on stop; smoke test only
- [ ] Steady-state mock stepping (capture and playback callbacks) is asserted allocation-free with `lanmixer_testkit::no_alloc::assert_no_alloc`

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
