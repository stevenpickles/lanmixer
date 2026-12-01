---
title: "UDP packet codec, sequence math and packetizer"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["1d69af", "d28b0b"]
assignee: "sonnet-codec"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T16:00:40Z"
---
## Requirements

Implement the 24-byte header encode/decode in lanmixer-protocol per SPEC.md (including
frame_index/stream_epoch per approved amendment 4), wrapping seq/frame_index deltas, and a
packetizer that splits any callback size into evenly sized MTU-safe packets.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Encode/decode into caller buffers with zero allocation, proven by the no-alloc harness
- [ ] Round-trip property test
- [ ] Rejects bad magic, version, format, channels not in {1,2}, nonzero reserved, length != 24+frames*ch*4, size > 1400 B
- [ ] Decode never panics on arbitrary bytes (proptest)
- [ ] Wrapping delta tests across u32::MAX→0 and ±2^31 edges
- [ ] Packetizer: every packet ≤ 1400 B for all supported rates/channels; 192 kHz 1 ms splits evenly
