---
title: "Triage: UDP codec Gate 2 non-blocking fixes (3c3e92)"
status: "done"
rank: 90
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-codectriage"
released: "0.1.0"
created_at: "2026-12-01T16:16:09Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #13 (UDP codec, story 3c3e92). Refs are `crates/lanmixer-protocol/src/packet.rs` and its tests at 317c86a.

1. Make bounds proofs structural (packet.rs:245, 278, 285): replace `split_at_mut`/`copy_from_slice` with `split_first_chunk_mut::<HEADER_LEN>()` and `*chunk = s.to_le_bytes()`.
2. Silent saturation `u16::try_from(..).unwrap_or(u16::MAX)` (packet.rs:353, 392): add a `debug_assert!` and a comment stating the P ≤ 344 bound.
3. Tests (tests/packet_codec.rs:120): explicit valid-header 1400 B accept, 1404/1408 B reject with valid headers, and an exact-size `out` encode test.
4. No-alloc coverage (tests/packet_no_alloc.rs:22): add a 1400 B max-size case and wrap inputs in `std::hint::black_box`.
5. Record in the story that `as_chunks::<4>()` was used instead of `chunks_exact(4)` (equivalent, non-panicking).

## Acceptance

- [x] Items 1–5 done
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`; no manifest/lock changes

## [claude] 2026-12-01 17:30 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-codectriage] 2026-12-01 17:32 UTC
Item 5 (Gate 2 triage): payload_samples and the encode body loop use slice::as_chunks::<4>() / as_chunks_mut::<4>() instead of chunks_exact(4). Equivalent (remainder ignored), non-panicking, and gives [u8;4] chunks directly with no try_into. Deviation recorded; no change needed.

## [sonnet-codectriage] 2026-12-01 17:32 UTC · handoff
Done: items 1-5 in packet.rs and tests (split_first_chunk_mut + *chunk=to_le_bytes; debug_assert + P<=344 comments; 1400 accept / 1404 mono / 1408 stereo TooLong with valid headers; exact-size out encode (OutputTooShort at len-1); no-alloc 1400B case + black_box). Verified --locked: fmt --check, clippy -D warnings, test debug+release, doc -D warnings all clean; no manifest/lock changes. Note: cargo prints pre-existing unused-dependency manifest warnings for crate lanmixer (socket2, tracing, ...); not touched.

## [fable] 2026-12-01 17:36 UTC · decision
Gate 2 (Fable): APPROVE. encode byte-identical to dev across 129,110 probe cases; debug_asserts never fire; boundary and no-alloc tests correct. Cosmetic nits accepted.
