---
title: "Triage: audio traits/mock Gate 2 follow-ups (842a4d)"
status: "done"
rank: 90
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-traitsfix"
released: "0.1.0"
created_at: "2026-12-01T16:17:19Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Items 1–8 done with tests where applicable
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:12 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [opus-traitsfix] 2026-12-01 17:22 UTC · decision
Choices made in 897dfc (no SPEC edits):
1. Item 7: detection uses a thread-local marker (address of the device whose callback or output tap is running on this thread, set by an RAII guard in fire() that also restores on unwind) instead of try_lock + thread id. It is exact thread identity without ThreadId::as_u64 (unstable) and works for the wall-clock driver too, where stop() would otherwise self-join before any lock is tried. start() and set_output_tap() are guarded the same way (they take the same lock). Virtual: panic propagates out of run_until. Wall-clock: panic aborts (existing callback-panic rule).
2. Item 3: NaN pre-fill only on the virtual driver, as asked. The wall-clock driver keeps zero pre-fill because it backs the runtime's output_backend = "wav", where an under-filled block should be silence, not NaN in the file.
3. Item 4: new public enum mock::BlockSizes { Fixed (default), Variable { min_frames, max_frames } } as a block_sizes field on MockCaptureParams and MockPlaybackParams (not WavSink). 1 <= min <= max <= MAX_VARIABLE_BLOCK_FRAMES = 16384 (4 x 4096), deliberately not limited to 40 ms so over-long blocks are possible. block_frames stays the nominal period_frames(). Schedule now runs on the integer frame position (capture due at end frame, playback at start frame), which is identical to the old k*B form for fixed blocks; lengths are drawn from the seeded rng before each block's jitter, and only when variable, so existing fixed-block jitter sequences and timestamps are unchanged.
4. Item 5: finalize() takes the File out of the BufWriter (discarding the unflushable buffer on a flush error, so a later drop cannot write it at the header position), patches sizes to the complete frames that are both counted and on disk, then returns the latched error first, then flush, patch, truncation errors.
5. Item 2: documented only (monotonic_ns rustdoc "Limitation" section + crate Timestamps section, citing OI-3 / S1/S4); no platform clock helper, per orchestrator.

## [opus-traitsfix] 2026-12-01 17:23 UTC · handoff
Done; ready for Gate 2. Branch feature/897dfc/traits-followups (not pushed). Files: crates/lanmixer-audio/src/{lib.rs, mock.rs, mock/engine.rs, mock/wav.rs}, tests/mock.rs. No manifest/lock/SPEC changes, no new deps.

ITEMS
1. lib.rs crate docs: new "Backend code on the audio thread" paragraph (rules bind the backend's own audio-thread code around the callback; only extra allowance is the API-contract bounded wait) and "No callback after stop in real backends" (atomic flag + join, or an OS stop/teardown call that waits for an in-flight callback; never a per-callback lock; mock's mutex is a test-harness exception). AudioCapture trait doc points at both. mock.rs "Real-time behavior" and engine.rs module docs say the same.
2. monotonic_ns() rustdoc gains "Limitation: OS timestamps cannot be mapped yet" (QPC / mach host time / pw_time.now cannot be converted; backends stamp with monotonic_ns() on wake; helper deferred to OI-3, S1/S4). Crate Timestamps section updated. No helper added.
3. Virtual driver pre-fills playback blocks with NaN (wall-clock keeps 0.0, see decision note). MockPlayback docs updated. Test virtual_playback_buffer_is_prefilled_with_nan. Zero-fill reliance check: every existing playback/WAV callback in tests/mock.rs writes the whole block, all tests pass; `cargo tree -i lanmixer-audio` shows no other workspace crate depends on lanmixer-audio (it is only listed in [workspace.dependencies]), so nothing else could rely on it. Mutation (prefill 0.0) fails the new test.
4. mock::BlockSizes { Fixed, Variable { min_frames, max_frames } } + MAX_VARIABLE_BLOCK_FRAMES (16384) on capture and playback params; schedule on integer frame position. Tests variable_capture_blocks (short and >4096-frame blocks, closed-form timestamps from cumulative frames, sine bit-identical to a fixed run with the same seed, deterministic, invalid ranges rejected) and variable_playback_blocks_are_allocation_free (3 ch, jitter, assert_no_alloc over 5 s, timestamps within [ideal, ideal+J] and monotone).
5. WavWriter::finalize patches sizes best effort before returning the latched error. Unit test mock::wav::tests::latched_error_still_patches_sizes; mutation (early return) fails it.
6. run_until docs corrected; test playback_started_at_now_fires_on_run_until_now.
7. start/stop/set_output_tap from the stream's own callback or tap panic ("... called from inside the stream's own callback ...") instead of hanging. Tests stop_from_own_callback_panics_instead_of_hanging, set_tap_from_own_callback_panics_instead_of_hanging.
8. Test drift_60s_at_block_48_is_exact: B=48, +100 ppm, 60 s -> exactly 60,006 callbacks, 2,880,288 frames, last timestamp exactly 60 s.

VERIFICATION (Windows MSVC, rustc 1.100.1, all --locked)
- cargo fmt --check: clean.
- cargo clippy --workspace --all-targets -- -D warnings: clean (only the pre-existing cargo "unused workspace dependency"/"unused dependency" manifest warnings).
- cargo test --workspace: pass in debug and --release (lanmixer-audio: 4 unit + 26 integration).
- RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps: clean.

FOR REVIEW
- MockCaptureParams/MockPlaybackParams gained a public field (block_sizes); struct-literal users must add it or use ..Default (only this crate's tests construct them today).
- Item 7 uses a thread-local marker rather than try_lock + thread id (rationale in the decision note).

## [fable] 2026-12-01 17:28 UTC · decision
Gate 2 (Fable): APPROVE. engine.rs re-read in full after the restore: no lost/stale logic. Fixed blocks bit-identical to dev across 600 configs; variable blocks deterministic; finalize correct; all 3 departures accepted. Nits filed as 13a5fc; unverified OS-stop doc claims noted on 7fcbfa/907c1a.
