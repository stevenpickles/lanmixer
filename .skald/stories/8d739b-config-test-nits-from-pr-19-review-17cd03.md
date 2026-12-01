---
title: "Config test nits from PR #19 review (17cd03)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-cfgnits"
created_at: "2026-12-01T16:30:46Z"
updated_at: "2026-12-01T17:47:17Z"
---
## Requirements

Small follow-ups from the Gate 2 review of PR #19 (config triage 17cd03), `crates/lanmixer/src/config.rs`:

1. The `execute` test writes to a fixed `temp_dir()/lanmixer_cfg_unit/server.toml` (~L1781), so concurrent debug/release runs can race: include the process id (or a unique tempdir) in the path.
2. Pin that each example config with `role` removed yields exactly `["role: required"]` (~L1699).
3. Add accept-side `bind_ip` boundary tests: `223.255.255.255` and `127.0.0.1` parse OK (~L1410).
4. Cosmetic: quoted key segments use Rust `{:?}` escaping (~L350); use TOML basic-string escaping for control characters.

## Acceptance

- [ ] Items 1–4 done
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:47 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
