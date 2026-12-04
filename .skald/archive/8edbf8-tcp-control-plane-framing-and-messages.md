---
title: "TCP control-plane framing and messages"
status: "done"
rank: 50
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "sonnet-control"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

Length-prefixed JSON control messages (ClientHello, ServerWelcome, FormatUpdate, Ping/Pong,
Goodbye) with an incremental decoder.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `FrameDecoder` in `lanmixer-protocol/src/control.rs` is sans-I/O (no sockets, timers or tokio); handles byte-at-a-time input and several frames in one feed
- [x] `N = 0` and `N > 4096` rejected as soon as the 4 length bytes are seen; the decoder owns one fixed 4096 B buffer allocated in `new()` and is poisoned after an error
- [x] `is_mid_frame()` exposed so the session layer can arm the 2 s partial-frame deadline
- [x] Two-stage decode: probe `type` first (typed `UnknownType`); for `client_hello`/`server_welcome` probe `protocol_version` before full decode, giving `VersionMismatch` even when other fields are missing or malformed
- [x] Typed `ProtocolError` for: missing field, wrong JSON type, float/exponent for an integer, out-of-width integer, duplicate `type` or declared field, non-object payload, trailing data, invalid UTF-8; unknown fields ignored
- [x] Every error maps to a `GoodbyeReason` via a method
- [x] Round trip of all six messages with and without optional fields; encode byte-exact against the four SPEC example payloads (§4.A, ~L489–492) and the 53-byte ping frame `00 00 00 35` (~L375)
- [x] Encoding rejects payloads over 4096 B
- [x] Never panics: table-driven cases plus a seeded byte-mutation loop of ≥ 10k inputs

## Gate 1 decisions (Fable)

1. serde internally tagged enum, `tag = "type"`, snake_case; optional fields `Option` with `skip_serializing_if`.
2. `GoodbyeReason` gets `#[serde(other)] Unknown` (decodes, never sent). `os` is a closed enum.
3. Version probe: any non-negative JSON integer other than 1 → `VersionMismatch`; missing or non-integer → `ProtocolError`.
4. `sample_rate`, `channels`, `sample_format` decode unvalidated (out-of-set must become `bad_format`, not `protocol_error`); test that 12345 Hz decodes.
5. Stateless field rules are `ProtocolError`: UUID form, client-name rule, heartbeat 100–10000, `session_id ≠ 0`, `message ≤ 256`. Export `is_valid_client_name`.
6. No new dependencies: hand-written `Display`/`Error` (no thiserror, proptest, uuid). No no-alloc assertions (control is not a §5.1 hot path).
7. SPEC gap to note (not fix): a duplicate unknown key is accepted.
8. Files: only `crates/lanmixer-protocol/src/control*` (+ its tests). No manifest or SPEC edits; if a dependency seems necessary, stop and note it.

## Out of scope

- Sockets, timeouts, state machines, session-id/epoch checks, UUID generation, fuzz targets (a7e546).

## [fable] 2026-12-01 15:57 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.

## [sonnet-control] 2026-12-01 16:02 UTC
SPEC gaps: (1) a duplicated unknown key is accepted (Gate 1 #7). (2) JSON integer literals >= 2^64 parse as floats in serde_json (no arbitrary_precision), so they give NotInteger instead of OutOfRange / VersionMismatch; all still map to protocol_error except a version literal >= 2^64, which gives protocol_error rather than version_mismatch. (3) SPEC does not say whether null for an optional field is absent; treated as WrongType. (4) SPEC does not say whether session_id=0 in goodbye is invalid; treated as invalid (A.4: 0 never valid).

## [sonnet-control] 2026-12-01 16:02 UTC · handoff
Implemented crates/lanmixer-protocol/src/control.rs (+ control_tests.rs, 21 tests). Public API: FrameDecoder::{new, decode(&mut self, &mut &[u8]) -> Result<Option<ControlMessage>, ProtocolError> (call until Ok(None)), is_mid_frame, is_poisoned}; decode_payload, encode_payload, encode_frame; ControlMessage enum (ClientHello, ServerWelcome, FormatUpdate, Ping, Pong, Goodbye structs); GoodbyeReason (+Unknown), Os; ProtocolError (+goodbye_reason()), EncodeError; is_valid_client_name; consts MAX_PAYLOAD, PROTOCOL_VERSION, MAX_GOODBYE_MESSAGE_CHARS. Decoder poisons on any error (length or payload). Decoding hand-extracts fields from an ordered key list (serde_json::Value) to detect duplicates; encoding uses serde internally tagged derive. Verified natively (--locked): fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug and release, RUSTDOCFLAGS=-D warnings doc: all pass. Mutation loop: 20k seeded inputs.

## [fable] 2026-12-01 16:08 UTC · decision
Gate 2 (Fable): APPROVE, no blocking findings. Non-blocking items filed as 5da587. SPEC follow-ups for later SPEC triage: §4.A.2 duplicate unknown keys accepted (reword); null on optional field = wrong type; version literal >= 2^64 yields protocol_error.
