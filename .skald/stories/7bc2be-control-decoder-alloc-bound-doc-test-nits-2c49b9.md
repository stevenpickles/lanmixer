---
title: "Control decoder alloc-bound doc/test nits (2c49b9)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-allocnits"
created_at: "2026-12-01T18:44:26Z"
updated_at: "2026-12-01T18:47:41Z"
---
## Requirements

Doc/test follow-ups from the Gate 2 review of PR #40 (2c49b9), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. Module doc: the growing buffer is serde_json's scratch buffer, which also grows for escaped keys and escaped retained strings — not only for deep nesting. Fix the sentence.
2. Module doc: '3 to 5 allocations for a non-hello frame' is wrong for goodbye (reason + message + deep nesting measures 8/16). Correct the bound.
3. `hostile_frames_allocate_little`: add an escaped-unknown-key hello shape (reviewer measured 14 allocs / 27 reallocs vs the asserted 24) and a goodbye shape; set honest asserted bounds for each.
4. If the fuzz seed-sync test or seeds are affected by the version-first change, regenerate per CONTRIBUTING.

## Acceptance

- [ ] Items 1–4 done
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:47 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
