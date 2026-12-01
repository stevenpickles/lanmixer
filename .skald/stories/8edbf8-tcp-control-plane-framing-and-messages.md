---
title: "TCP control-plane framing and messages"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "sonnet-control"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:50:31Z"
---
## Requirements

Length-prefixed JSON control messages (ClientHello, ServerWelcome, FormatUpdate, Ping/Pong,
Goodbye) with an incremental decoder.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Incremental decoder handles byte-at-a-time and coalesced frames
- [ ] Oversize length (> 4 KiB cap from SPEC) rejected before allocating
- [ ] Unknown type and protocol-version mismatch return typed errors
- [ ] Malformed JSON / invalid UTF-8 never panic
- [ ] Round-trip test for every message type
