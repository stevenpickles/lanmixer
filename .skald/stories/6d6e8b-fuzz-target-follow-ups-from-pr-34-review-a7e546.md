---
title: "Fuzz target follow-ups from PR #34 review (a7e546)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-fuzzfix"
created_at: "2026-12-01T18:27:36Z"
updated_at: "2026-12-01T18:41:22Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #34 (fuzz targets, a7e546):

1. `fuzz/fuzz_targets/control_payload.rs:15`: return early when `data.len() > MAX_PAYLOAD` (inputs > 4096 B can decode then hit PayloadTooLarge in the catch-all panic — false crash under manual `-max_len`).
2. `control_frames.rs:59`: allow chunk size 0 (empty feeds mid-frame); in `feed` (L23) assert the input slice is empty on `Ok(None)`.
3. CONTRIBUTING Fuzzing commands: add `MSYS_NO_PATHCONV=1` (Git Bash on Windows) or a PowerShell form; pin the Docker image and cargo-fuzz version to match CI.
4. Align `fuzz.yml`'s pinned nightly with the documented toolchain (or note the difference).
5. Run each target 600 s again on current code (post seed change and #29/#31/#37 codec changes) and record the libFuzzer summaries.
6. `crates/lanmixer-protocol/tests/fuzz_seeds.rs:298`: regenerate only when `LANMIXER_REGEN_FUZZ_SEEDS == "1"`.
7. Optional: run `cargo fmt --check`/clippy for `fuzz/` in fuzz.yml; use `--locked` for `cargo fuzz run` where supported.

## Acceptance

- [ ] Items 1–6 done (7 optional); fuzz smoke CI green

## [claude] 2026-12-01 18:41 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
