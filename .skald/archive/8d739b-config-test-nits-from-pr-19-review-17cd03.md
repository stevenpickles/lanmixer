---
title: "Config test nits from PR #19 review (17cd03)"
status: "done"
rank: 110
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-cfgnits"
released: "0.1.0"
created_at: "2026-12-01T16:30:46Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Small follow-ups from the Gate 2 review of PR #19 (config triage 17cd03), `crates/lanmixer/src/config.rs`:

1. The `execute` test writes to a fixed `temp_dir()/lanmixer_cfg_unit/server.toml` (~L1781), so concurrent debug/release runs can race: include the process id (or a unique tempdir) in the path.
2. Pin that each example config with `role` removed yields exactly `["role: required"]` (~L1699).
3. Add accept-side `bind_ip` boundary tests: `223.255.255.255` and `127.0.0.1` parse OK (~L1410).
4. Cosmetic: quoted key segments use Rust `{:?}` escaping (~L350); use TOML basic-string escaping for control characters.

## Acceptance

- [x] Items 1–4 done
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`

## [claude] 2026-12-01 17:47 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-cfgnits] 2026-12-01 17:50 UTC · handoff
Items 1-4 done in crates/lanmixer/src/config.rs. (1) execute test uses per-test dir lanmixer_cfg_unit_<pid>_<testname>_<atomic counter>, removed best-effort after. (2) missing_role_is_the_only_error_in_examples: both examples minus role line yield exactly ["role: required"]. (3) bind_ip accept tests for 223.255.255.255 and 127.0.0.1 in ips_and_addresses. (4) new toml_basic_string helper used by Reader::key_path (escapes quote, backslash, \b \t \n \f \r, other control chars as \uXXXX) with unit test. Verified natively (Windows MSVC, --locked): fmt --check, clippy -D warnings, test debug + release, config tests re-run 4x, doc -D warnings all clean. No manifest/lock/SPEC changes; server_addr untouched.

## [fable] 2026-12-01 17:53 UTC · decision
Gate 2 (Fable): APPROVE. Concurrent debug+release runs race-free; toml_basic_string round-trips 341 hostile names through the toml crate; scope clean. Cosmetic nits accepted.
