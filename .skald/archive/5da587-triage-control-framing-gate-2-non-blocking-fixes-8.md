---
title: "Triage: control framing Gate 2 non-blocking fixes (8edbf8)"
status: "done"
rank: 70
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ctltriage"
released: "0.1.0"
created_at: "2026-12-01T16:08:38Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Items 1–6 done, each with a test where applicable
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`; no manifest/lock changes

## [claude] 2026-12-01 16:23 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-ctltriage] 2026-12-01 16:29 UTC · handoff
Items 1-6 done in control.rs / control_tests.rs; fmt, clippy -D warnings, test (debug + release), doc -D warnings all clean with --locked; no manifest/lock changes.

1. RawObject now keeps only declared keys (resolved to &'static str via a KNOWN_FIELDS lookup, so duplicate detection of declared keys is unchanged) and only number/string values (Val enum). Unknown keys and every non-scalar value are skipped with IgnoredAny. Measured bound per hostile 4096 B frame via count_allocs (hostile_frames_allocate_little: deep ~1900-level nesting, wide 4 KiB array, thousands of unknown keys): at most 3 allocs and 8 reallocs (wide: 2/0, keys: 3/0). Test asserts allocs <= 4 and reallocs <= 10. count_allocs counts calls, not bytes; the 8 reallocs are serde_json's 1-byte-per-level skip stack doubling to under 4 KiB. Old Value path made thousands of allocations.
   Behaviour change to note: IgnoredAny is iterative in serde_json, so the 128-level recursion limit no longer applies to unknown values (deep balanced nesting in unknown fields now decodes; unbalanced is still MalformedJson). The 4096 B cap bounds depth; documented in module docs and pinned by nesting_limit_inside_unknown_field (126/127/128/max depth ok). SPEC is silent on depth.
2. encode_payload applies the stateless rules via new EncodeError::InvalidField(&'static str) (protocol_version, UUID, client name, session_id != 0, heartbeat 100..=10000, goodbye message). Side effect: PayloadTooLarge is now reachable only through unvalidated fields (test uses a 5000 B sample_format).
3. Mutation test also mutates the payload and re-frames it with a correct length prefix (asserts >100 survivors); added nesting 126/127 table and a 4096 B frame of '[' through FrameDecoder.
4. goodbye.message rejects C0 controls (< U+0020) on decode and encode; documented on MAX_GOODBYE_MESSAGE_CHARS.
5. duplicate_protocol_version_is_protocol_error pins DuplicateField -> protocol_error for hello and welcome.
6. Uses PROTOCOL_VERSION; unreachable map_err in decode_goodbye session_id removed. Also dropped the Value-based Os/GoodbyeReason deserialization for explicit matches (same behaviour; unknown reason still maps to Unknown).

## [fable] 2026-12-01 16:35 UTC · decision
Gate 2 (Fable): APPROVE. Duplicate detection, WrongType for non-scalars, iterative nesting (2022-deep on 256 KiB stack), encode/decode symmetry over 200k messages verified. Dropping the 128-depth limit accepted (4 KiB cap bounds it). Follow-ups filed as 3aa9ea.
