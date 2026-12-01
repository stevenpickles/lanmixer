---
title: "Control decoder: version-first for hello/welcome + doc/test follow-ups (e29aca)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-versionfirst"
created_at: "2026-12-01T18:21:12Z"
updated_at: "2026-12-01T18:28:33Z"
---
## Requirements

Follow-ups from the Gate 2 review of PR #37 (e29aca), `crates/lanmixer-protocol/src/control.rs`:

1. Version-first gap (control.rs ~786-792, pre-existing): `{"type":"client_hello","protocol_version":2,"os":1e999}` gives MalformedJson instead of VersionMismatch(2) (likewise an invalid `client_name` or welcome `udp_port`), contradicting SPEC §4.A.2 (only `type` and `protocol_version` are decoded first). For hello/welcome, parse with a mask of just `type`+`protocol_version` and do the version check before the full pass; add tests.
2. Module doc (~30-32): include serde_json scratch/skip-stack allocations in the bound; extend `hostile_frames_allocate_little` with a hello shape.
3. Pin the pass-1-before-pass-2 error precedence shifts with tests (duplicate `type` vs own-field value error; trailing data; unknown type).
4. Document that an own field holding `{"\ud800":1}` is MalformedJson while `["\ud800"]` is WrongType.
5. Nits: avoid retaining `type` again in pass 2; make per-message masks `const`.

## Acceptance

- [ ] Items 1–5 done with tests
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:28 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
