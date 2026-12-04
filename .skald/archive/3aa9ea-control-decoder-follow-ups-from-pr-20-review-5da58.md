---
title: "Control decoder follow-ups from PR #20 review (5da587)"
status: "done"
rank: 90
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ctlfix"
released: "0.1.0"
created_at: "2026-12-01T16:35:44Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #20 (control triage 5da587), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. The allocation bound covers unknown fields only: repeated declared-but-irrelevant keys are all retained (a 4 KiB frame of `"os":"a",` repeated + a valid ping: 451 allocs, decodes Ok). In `visit_map`, track seen keys with a bitmask over the `KNOWN_FIELDS` index; keep the first value, skip repeats with `IgnoredAny`, record a duplicate mask for `check_duplicates`; use `Vec::with_capacity(KNOWN_FIELDS.len())`. Add that case to `hostile_frames_allocate_little`.
2. Document (module doc) and pin with a test that unknown fields are syntax-checked only: `"x":1e999` and a lone surrogate `"x":"\ud800"` in an unknown field now decode.
3. Pin with a test that a reason differing only in case (`"Timeout"`) and the literal `"unknown"` decode as `Unknown`.

## Acceptance

- [x] Items 1–3 done with tests; the hostile-frame bound holds for repeated declared keys
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:12 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-ctlfix] 2026-12-01 17:17 UTC · handoff
Items 1-3 done in control.rs / control_tests.rs; fmt --check, clippy --workspace --all-targets -D warnings, test --workspace (debug and --release), RUSTDOCFLAGS=-D warnings doc all clean with --locked; no manifest/lock/SPEC changes.

1. RawObject now keeps the first value of each declared key (bitmask `seen` over the KNOWN_FIELDS index, Vec::with_capacity(KNOWN_FIELDS.len())), skips repeats with IgnoredAny and records them in a `dups` mask; check_duplicates reads the mask (Pairs is now a small struct of first-values slice + mask), so DuplicateField is still reported for every declared field of the message type, while repeats of fields declared only by other messages are ignored without accumulating. A const assert guards KNOWN_FIELDS.len() <= 32. hostile_frames_allocate_little gained a 4 KiB `"os":"a",` run ending in a valid ping with the same bounds (allocs <= 4, reallocs <= 10). Measured (count_allocs, per 4096 B frame): deep 3 allocs / 8 reallocs; wide 2/0; keys 3/0; dupes 3/0 (was 451 allocs before the fix). New test repeated_declared_keys_keep_first_and_flag_own_duplicates pins own-field duplicates (seq, type, last_rtt_us with differing value types, hello os) and the ignored foreign `os` repeat in a ping.
2. Module doc now states unknown fields are syntax-checked only; unknown_fields_are_syntax_checked_only pins that "x":1e999 and a lone surrogate "x":"\ud800" decode, and that real syntax errors still give MalformedJson.
3. goodbye_reason_matching_is_exact_and_unknown_is_receivable pins "Timeout", "TIMEOUT", "unknown" and "from_the_future" all decode as GoodbyeReason::Unknown.

## [fable] 2026-12-01 17:23 UTC · decision
Gate 2 (Fable): APPROVE. 15,543 decode probes: DuplicateField for every declared field in every spelling; foreign keys ignored; bitmask sound; SPEC examples hold. Non-blocking follow-ups filed as e29aca.
