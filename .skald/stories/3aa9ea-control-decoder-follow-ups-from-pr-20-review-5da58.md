---
title: "Control decoder follow-ups from PR #20 review (5da587)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ctlfix"
created_at: "2026-12-01T16:35:44Z"
updated_at: "2026-12-01T17:12:55Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #20 (control triage 5da587), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. The allocation bound covers unknown fields only: repeated declared-but-irrelevant keys are all retained (a 4 KiB frame of `"os":"a",` repeated + a valid ping: 451 allocs, decodes Ok). In `visit_map`, track seen keys with a bitmask over the `KNOWN_FIELDS` index; keep the first value, skip repeats with `IgnoredAny`, record a duplicate mask for `check_duplicates`; use `Vec::with_capacity(KNOWN_FIELDS.len())`. Add that case to `hostile_frames_allocate_little`.
2. Document (module doc) and pin with a test that unknown fields are syntax-checked only: `"x":1e999` and a lone surrogate `"x":"\ud800"` in an unknown field now decode.
3. Pin with a test that a reason differing only in case (`"Timeout"`) and the literal `"unknown"` decode as `Unknown`.

## Acceptance

- [ ] Items 1–3 done with tests; the hostile-frame bound holds for repeated declared keys
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:12 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
