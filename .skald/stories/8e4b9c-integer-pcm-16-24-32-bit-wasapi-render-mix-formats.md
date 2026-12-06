---
title: "Integer PCM (16/24/32-bit) WASAPI render mix formats"
status: "done"
rank: 10
tags: ["epic:m2-windows", "model:opus"]
blocked_by: []
created_at: "2026-12-06T20:20:23Z"
updated_at: "2026-12-06T20:24:59Z"
---
## Requirements

Split from 06af49 (WASAPI device invalidation recovery) at Gate 1 (2026-12-06). The 0.2.0 render backend accepts only a 32-bit float device mix format (9e27ae Gate 1 decision D7, `classify_render_format` in `crates/lanmixer-audio/src/wasapi_core.rs`). SPEC §5.10 and §6.1 also described 16/24/32-bit integer PCM mix formats; 06af49 changes that text to "32-bit float only; integer PCM is refused at open, see this story".

If this story is kept: accept `WAVE_FORMAT_PCM` and the `WAVE_FORMAT_EXTENSIBLE` PCM subformat at 16, 24 (3-byte and 24-in-32) and 32 bits in `classify_render_format`, and convert in the render write path with the SPEC §5.10 formula `clamp(round(x * 2^(b-1)), -2^(b-1), 2^(b-1) - 1)` (no dither), without allocation on the render thread. Restore the SPEC §5.10 and §6.1 text.

Why it is in the backlog and not planned: in shared mode `IAudioClient::GetMixFormat` returns the audio engine's format, which is 32-bit float on every endpoint measured so far (A's USB DAC and Realtek, C's default endpoint; the "16 bit" or "24 bit" in Sound settings is the device format behind the engine, not the mix format). The integer path could not be run on any project machine, so it would ship without a hardware check.

## Acceptance

To be written at Gate 1, if the human keeps the story (see the question).

## [fable] 2026-12-06 20:22 UTC · question
Drop integer PCM render formats from v1, or keep this story? Recommended: drop (close this story; SPEC §5.10/§6.1 then stay float-only as 06af49 (WASAPI device invalidation recovery) writes them). Reason: shared-mode `GetMixFormat` has been 32-bit float on every endpoint measured, so the integer path cannot be hardware-checked on A or C. Keeping it means a release tag and a Gate 1 for this story.

## [claude] 2026-12-06 20:24 UTC · decision
Dropped from v1 by the human, 2026-12-06. SPEC §6.1 and §5.10 are float-only (06af49).

## [claude] 2026-12-06 20:24 UTC · decision
Answers Q1 [fable] 2026-12-06 20:22 UTC · Drop integer PCM render formats from v1, or keep this story? Recommended: drop (close this story; SPEC §5.10/§6.1 then stay float-only as 06af49 (WASAPI device invalidation recovery) writes them). Reason: shared-mode `GetMixFormat` has been 32-bit float on every endpoint measured, so the integer path cannot be hardware-checked on A or C. Keeping it means a release tag and a Gate 1 for this story.
Drop (human, 2026-12-06).
