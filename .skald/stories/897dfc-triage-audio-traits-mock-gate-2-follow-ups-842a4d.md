---
title: "Triage: audio traits/mock Gate 2 follow-ups (842a4d)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-traitsfix"
created_at: "2026-12-01T16:17:19Z"
updated_at: "2026-12-01T17:12:51Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #15 (audio traits + mock, story 842a4d). Items 1, 3 and 5 should land before the OS backend stories start. Refs at the PR head.

1. RT rules only bind callback code (lib.rs:32–47, 162–165): add that a backend's own audio-thread code around the callback follows the same rules; the mock's per-callback mutex is a test-harness exception; real backends get "no callback after stop" from an atomic flag + join or the OS stop call.
2. `monotonic_ns()` cannot map OS timestamps (lib.rs:295): document the limitation against OI-3; when S1/S4 land, add a helper converting raw platform clock values (QPC, mach host time, pw_time) to this base.
3. Mock zeroes the playback buffer before the callback (mock/engine.rs:349): pre-fill with NaN (or a sentinel) in the virtual driver so under-filling runtimes fail tests.
4. Add a variable/over-long block option to the mock (trait allows variable slices; nothing exercises it).
5. `WavSink::finalize` returns a latched write error before patching sizes (mock/wav.rs:116–118): patch sizes best-effort, then return the error.
6. Doc nit (mock/engine.rs:109–110): a playback started at `now` does fire on `run_until(now)`.
7. Stop from a stream's own callback hangs in virtual mode (mock/engine.rs:467): detect via `try_lock` + thread id and panic with a message.
8. Drift test (tests/mock.rs:585): add an independent B=48 assertion of exactly 2,880,288 frames.

## Acceptance

- [ ] Items 1–8 done with tests where applicable
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:12 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
