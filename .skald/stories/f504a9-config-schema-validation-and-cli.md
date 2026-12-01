---
title: "Config schema, validation and CLI"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "sonnet-config"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:50:34Z"
---
## Requirements

serde/toml config for server and client roles, validation, and clap CLI with --config,
--validate-config (and stub --list-devices).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Creates config/server.example.toml and config/client.example.toml matching SPEC
- [ ] Both example configs parse in tests
- [ ] deny_unknown_fields everywhere
- [ ] Role/section mismatch, out-of-range values and invalid IPs each error naming the key
- [ ] --validate-config exits 0 on valid, nonzero on invalid
- [ ] No unwrap/expect on input paths
