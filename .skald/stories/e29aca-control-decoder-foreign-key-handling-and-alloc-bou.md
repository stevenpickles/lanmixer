---
title: "Control decoder: foreign-key handling and alloc bound (3aa9ea)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-foreignkeys"
created_at: "2026-12-01T17:23:11Z"
updated_at: "2026-12-01T17:49:17Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #29 (3aa9ea), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. Value validity depends on position (control.rs:17-19, 457-464): the first occurrence of a key declared by *another* message is parsed as `Val` (so `"os":1e999` in a ping is MalformedJson) while a repeat is skipped syntax-only. Make foreign declared keys syntax-only on first occurrence too (skip with IgnoredAny), or document the exception precisely and pin it with a test. Fix the module doc so it is accurate.
2. The allocation test bound is not the worst case (control_tests.rs:618-647): one string value per distinct foreign declared key costs one alloc each (ping + 17 foreign string keys = 19 allocs; hello + 11 = 21 allocs, 5 reallocs). Add that shape with an `allocs <= KNOWN_FIELDS.len() + 3` bound (or tighter if item 1 removes it) and correct the 'at most 3 allocs' comment.
3. `check_duplicates` silently skips a name missing from `KNOWN_FIELDS` (control.rs:491): add a test asserting every `*_FIELDS` entry is in `KNOWN_FIELDS`.

## Acceptance

- [ ] Items 1–3 done with tests
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:49 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
