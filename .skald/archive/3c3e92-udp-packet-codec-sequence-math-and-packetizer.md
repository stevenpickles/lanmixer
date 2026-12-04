---
title: "UDP packet codec, sequence math and packetizer"
status: "done"
rank: 60
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af", "d28b0b"]
assignee: "sonnet-codec"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Implement the 24-byte header encode/decode in lanmixer-protocol per SPEC.md (including
frame_index/stream_epoch per approved amendment 4), wrapping seq/frame_index deltas, and a
packetizer that splits any callback size into evenly sized MTU-safe packets.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `encode`/`decode` on caller buffers; zero allocation proven in `crates/lanmixer-protocol/tests/packet_no_alloc.rs` (encode, decode, payload sample iteration, `Packetizer::split`)
- [x] Round-trip property test over seeded random valid headers and payloads, plus the §4.B.1 byte vector (`4C 4D 01 00 03 00 …`)
- [x] Every §4.B.3 rejection has a test and a distinct `DecodeError` variant: len < 24, len > 1400, magic, version, `flags & 0xFC`, sample_format, channels ∉ {1,2}, reserved, `frame_count = 0`, `session_id = 0`, len ≠ 24 + frames×ch×4
- [x] Decode never panics: ≥ 100k seeded random buffers of length 0..=1500, plus single-field mutations of valid datagrams
- [x] `delta`: `u32::MAX → 0` is +1, the reverse −1, `0x8000_0000` gives `i32::MIN` (before), `0x7FFF_FFFF` after
- [x] Packetizer reproduces both §4.B.6 tables exactly
- [x] For every rate × channels × m and n in 1..=8192: sizes sum to n, k = ceil(n/P), sizes differ by ≤ 1 (larger first), every datagram ≤ 1400 B

## Gate 1 decisions (Fable)

1. Everything in `lanmixer_protocol::packet`; do not edit `lib.rs` or `Cargo.toml`. Run cargo with `--locked`; a lock diff is a Gate 2 finding.
2. Names: consts `HEADER_LEN`, `MAX_DATAGRAM_LEN`, `MAX_PAYLOAD_LEN`, `RECV_BUF_LEN = 1500`, `FLAG_RESET_STREAM`, `FLAG_END_OF_STREAM`; `Header { flags, client_id, channels, session_id, seq, frame_index, frame_count, stream_epoch }`; `decode(&[u8]) -> Result<(Header, &[u8]), DecodeError>`; `encode(&Header, samples: &[f32], out: &mut [u8]) -> Result<usize, EncodeError>`; `payload_samples(&[u8]) -> impl Iterator<Item = f32>`; `delta(a, b) -> i32`; `Packetizer::new(fs_in, channels, packet_duration_ms) -> Result<_, _>`; `Packetizer::split(n) -> impl ExactSizeIterator<Item = u16>` (pure arithmetic; n = 0 yields nothing).
3. Error enums are `Copy` with no heap data. `encode` enforces the same invariants as `decode` and errors on a short `out`.
4. `Packetizer::new` rejects rates outside §4.C, channels ∉ {1,2}, m ∉ {1,2}.
5. No panicking indexing (`first_chunk::<24>()`, `chunks_exact(4)`); no `unwrap` outside tests.
6. No proptest: inline splitmix64 in the test file. Deep arbitrary-byte coverage belongs to fuzz story a7e546.

## Out of scope

- Ingest (42cc2c): `client_id < max_clients`, session/IP/epoch/channel-vs-format checks, tracking record, bitmap, counters, sanitize, mono up-mix.
- Sender state (seq/frame_index advance, EOS marker ×3). The `fuzz/` directory.

## [fable] 2026-12-01 16:04 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.

## [sonnet-codec] 2026-12-01 16:09 UTC · handoff
Handoff (sonnet-codec). Implemented in crates/lanmixer-protocol/src/packet.rs; tests in crates/lanmixer-protocol/tests/packet_codec.rs and packet_no_alloc.rs. No edits to lib.rs, Cargo.toml, Cargo.lock or SPEC.md.

API (lanmixer_protocol::packet): consts HEADER_LEN, MAX_DATAGRAM_LEN, MAX_PAYLOAD_LEN, RECV_BUF_LEN, FLAG_RESET_STREAM, FLAG_END_OF_STREAM. Header {flags, client_id, channels, session_id, seq, frame_index, frame_count, stream_epoch} with datagram_len(). decode(&[u8]) -> Result<(Header,&[u8]),DecodeError>; encode(&Header,&[f32],&mut [u8]) -> Result<usize,EncodeError>; payload_samples(&[u8]) -> impl Iterator<f32>; delta(a,b)->i32. DecodeError: TooShort, TooLong, BadMagic, BadVersion, BadFlags, BadSampleFormat, BadChannels, BadReserved, ZeroFrameCount, ZeroSessionId, LengthMismatch. EncodeError: BadFlags, BadChannels, ZeroFrameCount, ZeroSessionId, TooLong, SampleCountMismatch, OutputTooShort. Packetizer::new(fs,ch,m)->Result<_,PacketizerError{UnsupportedRate,BadChannels,BadPacketDuration}>; max_frames(); split(n: usize) -> Split (named struct, ExactSizeIterator<Item=u16>; n=0 yields nothing). All error enums are Copy and implement Display/Error. Decode check order: length, magic, version, flags, sample_format, channels, reserved, frame_count, session_id, length-match.

Verification (Windows MSVC, Rust 1.100, --locked): cargo fmt --check ok; clippy --workspace --all-targets -D warnings ok; cargo test --workspace ok in debug and --release (13 codec + 2 no-alloc tests pass in both); RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps ok. Cargo.lock unchanged. Coverage: round-trip 20k seeded headers, 150k random buffers 0..=1500, single-byte header mutations, both 4.B.6 tables, exhaustive 6 rates x 2 ch x 2 m x n 1..=8192.

SPEC gaps: none blocking. Minor: SPEC 4.B.3 does not fix the order of rejection checks, so which DecodeError a multiply-invalid datagram reports is implementation-defined (order above).

## [fable] 2026-12-01 16:16 UTC · decision
Gate 2 (Fable): APPROVE (conditional on macOS CI green). Header layout, all 11 rejections, boundaries 0..=1500, packetizer rows recomputed, no-alloc verified. Non-blocking items filed as 6b8cc2. SPEC follow-up: §4.B.3 rejection-check order unspecified.

## [sonnet-codectriage] 2026-12-01 17:32 UTC
Item 5 (Gate 2 triage): payload_samples and the encode body loop use slice::as_chunks::<4>() / as_chunks_mut::<4>() instead of chunks_exact(4). Equivalent (remainder ignored), non-panicking, and gives [u8;4] chunks directly with no try_into. Deviation recorded; no change needed.
