---
title: "Triage: control framing Gate 2 non-blocking fixes (8edbf8)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ctltriage"
created_at: "2026-12-01T16:08:38Z"
updated_at: "2026-12-01T16:23:57Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #11 (control framing, story 8edbf8). Line refs are `crates/lanmixer-protocol/src/control.rs` / `control_tests.rs` at 1ba543d.

1. Transient allocation up to ~97× payload (control.rs:283–286, `RawObject`): unknown values are materialized as `serde_json::Value` (~400 KB peak for one hostile 4 KiB frame). For keys outside the declared set, deserialize with `serde::de::IgnoredAny` (keep the key for duplicate detection). Add a test bounding peak allocation per frame with `lanmixer_testkit::no_alloc::count_allocs`.
2. Encode is laxer than decode (control.rs:237–252): apply the Gate 1 #5 stateless rules in `encode_payload` (session_id ≠ 0, heartbeat 100–10000, message ≤ 256, UUID form, client-name rule, protocol_version) via `EncodeError::InvalidField(&'static str)`.
3. Mutation loop barely reaches payload decoding through `FrameDecoder` (control_tests.rs:454–484): re-frame mutated payloads with a correct length prefix; add table cases for nesting 126/127 inside an unknown field and a 4096 B frame of `[` through `FrameDecoder`.
4. `goodbye.message` accepts C0 control characters (control.rs:493–502): reject them at decode (and encode), documented.
5. Add a test pinning that a duplicate `protocol_version` yields `DuplicateField` (protocol_error), not version_mismatch (control.rs:538).
6. Nits: use `PROTOCOL_VERSION` instead of literal `1` (control.rs:545); remove unreachable `map_err` (control.rs:484).

## Acceptance

- [ ] Items 1–6 done, each with a test where applicable
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`; no manifest/lock changes

## [claude] 2026-12-01 16:23 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
