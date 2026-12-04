---
title: "Control decoder: version-first for hello/welcome + doc/test follow-ups (e29aca)"
status: "done"
rank: 130
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-versionfirst"
released: "0.1.0"
created_at: "2026-12-01T18:21:12Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #37 (e29aca), `crates/lanmixer-protocol/src/control.rs`:

1. Version-first gap (control.rs ~786-792, pre-existing): `{"type":"client_hello","protocol_version":2,"os":1e999}` gives MalformedJson instead of VersionMismatch(2) (likewise an invalid `client_name` or welcome `udp_port`), contradicting SPEC §4.A.2 (only `type` and `protocol_version` are decoded first). For hello/welcome, parse with a mask of just `type`+`protocol_version` and do the version check before the full pass; add tests.
2. Module doc (~30-32): include serde_json scratch/skip-stack allocations in the bound; extend `hostile_frames_allocate_little` with a hello shape.
3. Pin the pass-1-before-pass-2 error precedence shifts with tests (duplicate `type` vs own-field value error; trailing data; unknown type).
4. Document that an own field holding `{"\ud800":1}` is MalformedJson while `["\ud800"]` is WrongType.
5. Nits: avoid retaining `type` again in pass 2; make per-message masks `const`.

## Acceptance

- [x] Items 1–5 done with tests
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:28 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-versionfirst] 2026-12-01 18:33 UTC · handoff
Items 1-5 done in control.rs/control_tests.rs; no manifest, lock or SPEC changes. Gates (all --locked, Windows MSVC): fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug and --release, RUSTDOCFLAGS=-D warnings doc --no-deps all clean. tests/fuzz_seeds.rs is not on dev, so not run.
Design: pass 1 retains only type; hello/welcome then get a version-only pass (mask = protocol_version only, since type is already known and not re-retained) with the version check before the full pass. Full pass masks exclude type. Masks are const (const fn mask_of).
New tests: version_is_checked_before_other_fields (os 1e999, bad client_name, welcome udp_port 1e999 with v2 -> VersionMismatch(2); dup protocol_version stays DuplicateField), pass_one_errors_precede_own_field_errors, own_field_container_with_lone_surrogate, masks_exclude_type_and_cover_declared_fields.
Allocations (allocs/reallocs, identical debug and release; 4096 B frames): deep 5/16, wide 3/0, keys 5/0, dupes 3/0, foreign 3/0 (was <=4 allocs), new hello shape (valid hello + 1900-deep unknown field) 14/24. Asserted per shape in hostile_frames_allocate_little (hello <=14/24, wide/dupes/foreign <=3/0, others <=5/16). Module doc updated with the three-pass model, pass-1 error precedence, {"\ud800":1} MalformedJson vs ["\ud800"] WrongType, and the allocation bound including the serde_json skip stack.

## [fable] 2026-12-01 18:44 UTC · decision
Gate 2 (Fable): APPROVE. Version-first verified by an independent oracle over 1.8M cases; 4M-payload differential vs dev: only hello/welcome MalformedJson->version verdicts changed, other types identical; ~1.5x cost on hostile 4 KiB hello. Doc/test nits filed as 7bc2be.
