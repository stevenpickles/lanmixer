---
title: "UDP packet codec, sequence math and packetizer"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af", "d28b0b"]
assignee: "sonnet-codec"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T16:04:40Z"
---
## Requirements

Implement the 24-byte header encode/decode in lanmixer-protocol per SPEC.md (including
frame_index/stream_epoch per approved amendment 4), wrapping seq/frame_index deltas, and a
packetizer that splits any callback size into evenly sized MTU-safe packets.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `encode`/`decode` on caller buffers; zero allocation proven in `crates/lanmixer-protocol/tests/packet_no_alloc.rs` (encode, decode, payload sample iteration, `Packetizer::split`)
- [ ] Round-trip property test over seeded random valid headers and payloads, plus the §4.B.1 byte vector (`4C 4D 01 00 03 00 …`)
- [ ] Every §4.B.3 rejection has a test and a distinct `DecodeError` variant: len < 24, len > 1400, magic, version, `flags & 0xFC`, sample_format, channels ∉ {1,2}, reserved, `frame_count = 0`, `session_id = 0`, len ≠ 24 + frames×ch×4
- [ ] Decode never panics: ≥ 100k seeded random buffers of length 0..=1500, plus single-field mutations of valid datagrams
- [ ] `delta`: `u32::MAX → 0` is +1, the reverse −1, `0x8000_0000` gives `i32::MIN` (before), `0x7FFF_FFFF` after
- [ ] Packetizer reproduces both §4.B.6 tables exactly
- [ ] For every rate × channels × m and n in 1..=8192: sizes sum to n, k = ceil(n/P), sizes differ by ≤ 1 (larger first), every datagram ≤ 1400 B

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
