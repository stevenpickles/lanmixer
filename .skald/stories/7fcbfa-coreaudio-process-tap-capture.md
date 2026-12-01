---
title: "CoreAudio Process Tap capture"
status: "ready"
rank: 380
tags: ["epic:m4-macos", "hw:mac-b", "model:opus", "release:0.4.0"]
blocked_by: ["897dfc", "c2320d", "e33efc"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-01T19:26:31Z"
---
## Requirements

Process Tap + aggregate device per S2, mute_local_output, permission-denial detection,
bounded FFI module.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Captures system audio; mutedWhenTapped honored
- [ ] Denied permission reported clearly
- [ ] Pre-merge hw smoke report from B

## [claude] 2026-12-01 17:28 UTC
From 897dfc Gate 2: the lanmixer-audio crate docs' no-callback-after-stop example for this platform is unverified (CoreAudio: AudioDeviceStop waiting for an in-flight IOProc; PipeWire: process runs on the data loop). This backend story must verify the real guarantee and correct the doc.

## [sonnet-macci] 2026-12-01 19:26 UTC
Restore macos-latest to the required PR check matrix (ci.yml + ci-ok) before starting this story.
