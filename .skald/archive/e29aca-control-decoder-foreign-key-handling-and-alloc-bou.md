---
title: "Control decoder: foreign-key handling and alloc bound (3aa9ea)"
status: "done"
rank: 110
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-foreignkeys"
released: "0.1.0"
created_at: "2026-12-01T17:23:11Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #29 (3aa9ea), `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs`:

1. Value validity depends on position (control.rs:17-19, 457-464): the first occurrence of a key declared by *another* message is parsed as `Val` (so `"os":1e999` in a ping is MalformedJson) while a repeat is skipped syntax-only. Make foreign declared keys syntax-only on first occurrence too (skip with IgnoredAny), or document the exception precisely and pin it with a test. Fix the module doc so it is accurate.
2. The allocation test bound is not the worst case (control_tests.rs:618-647): one string value per distinct foreign declared key costs one alloc each (ping + 17 foreign string keys = 19 allocs; hello + 11 = 21 allocs, 5 reallocs). Add that shape with an `allocs <= KNOWN_FIELDS.len() + 3` bound (or tighter if item 1 removes it) and correct the 'at most 3 allocs' comment.
3. `check_duplicates` silently skips a name missing from `KNOWN_FIELDS` (control.rs:491): add a test asserting every `*_FIELDS` entry is in `KNOWN_FIELDS`.

## Acceptance

- [x] Items 1–3 done with tests
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:49 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-foreignkeys] 2026-12-01 17:53 UTC · handoff
Items 1-3 done in control.rs / control_tests.rs; fmt --check, clippy --workspace --all-targets -D warnings, test --workspace (debug and --release), RUSTDOCFLAGS=-D warnings doc all clean with --locked; no manifest/lock/SPEC changes. origin/dev had nothing new (PR #33 not yet landed), so SPEC 4.A.2 was not re-checked against the merged text; behaviour matches the SPEC wording given (unknown fields syntax-checked only; 1e999 / lone surrogate inside one implementation-defined).

1. decode_payload now parses twice via an ObjectSeed carrying a bitmask of fields to retain. Pass 1 retains only `type` (and flags a duplicate) and syntax-checks everything; pass 2 retains only the identified message type's declared fields. Every other key (undeclared or declared by another message), and every repeat, is skipped with IgnoredAny, so `"os":1e999` in a ping decodes whether first or repeated; own-field values are still parsed (seq:1e999 is MalformedJson) and own-field duplicates still give DuplicateField. Two passes were needed because `type` may appear after other keys. Module doc rewritten to describe exactly this. Test foreign_declared_keys_are_syntax_only_on_first_occurrence pins it.
2. hostile_frames_allocate_little gained the ping + 17 foreign string keys shape ("foreign"). Measured allocs/reallocs per 4096 B frame: deep 6/16, wide 4/0, keys 6/0, dupes 4/0, foreign 4/0 (was 19 allocs). Bound is allocs <= 6, reallocs <= 18 generally and allocs <= 4 for foreign (two vectors + two `type` strings); comment corrected. Reallocs doubled from 8 because the skip stack is now built in each pass.
3. every_message_field_is_in_known_fields asserts every *_FIELDS entry is in KNOWN_FIELDS and every KNOWN_FIELDS entry belongs to some message.

## [fable] 2026-12-01 18:21 UTC · decision
Gate 2 (Fable): APPROVE. Differential vs dev over 6M payloads: every difference is old MalformedJson on an invalid value under a foreign key (intended); no accepted message changed; VersionMismatch precedence and duplicate-type rejection intact; bounds hold (<=10 allocs worst over 300k random 4 KiB frames). Follow-ups filed as 2c49b9.
