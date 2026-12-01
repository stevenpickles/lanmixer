---
title: "Config: server_addr must be unicast (SPEC + code)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["17cd03"]
assignee: "sonnet-serveraddr"
created_at: "2026-12-01T17:42:21Z"
updated_at: "2026-12-01T18:21:50Z"
---
## Requirements

Split from 52b81c (item 5) at Gate 1. Behaviour change: `network.server_addr` must follow the `bind_ip` rule — unicast or loopback, not `0.0.0.0`, multicast or `255.255.255.255`.

- SPEC §3.3 `network.server_addr` row: state the rule.
- `crates/lanmixer/src/config.rs`: factor the IP check out of `read_bind_ip` and apply it in `read_server_addr` after `parse_socket_addr`.
- Tests: extend the bad-address list with `0.0.0.0:5`, `224.0.0.1:5`, `255.255.255.255:5`; add a positive `127.0.0.1:5` case; §7 M1 test 3 mentions `server_addr`.

Blocked by 17cd03 (PR #19), which also edits config.rs.

## Acceptance

- [ ] SPEC row and code change land together with tests
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 18:21 UTC · decision
Gate 1: content specified by Fable during a prior review; treated as pre-reviewed (orchestrator decision).
