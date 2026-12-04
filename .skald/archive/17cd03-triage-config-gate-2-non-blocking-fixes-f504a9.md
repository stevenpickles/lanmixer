---
title: "Triage: config Gate 2 non-blocking fixes (f504a9)"
status: "done"
rank: 70
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-cfgtriage"
released: "0.1.0"
created_at: "2026-12-01T16:07:33Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #12 (config, story f504a9). Line refs are `crates/lanmixer/src/config.rs` at 3bdf5d1.

1. A missing or invalid `role` hides other errors (L628–636): on the role-less path, still type-check the other `[network]` keys and run unknown-key detection against the union of both roles' keys; optionally validate whichever role table is present.
2. Fragile error de-duplication via `starts_with` scans (L550, 613, 621, 651, 907); `!r.has("path")` at L550 is always true after removal. Use a `had` boolean as `read_bind_ip` does (L729).
3. `bind_ip` accepts non-unicast addresses (L744–750): reject first octet 0 or ≥ 240 (SPEC: unicast or loopback).
4. Ambiguous paths for odd client names (L883–886): quote the `server.clients.<name>` segment when it is not a TOML bare key (e.g. `"a.b"`, empty name).
5. Test gaps: an `execute()` test with injected `os: Linux` proving the server example exits 2 naming `server.output_backend`; tests for the 257-char `output_device`/`capture_device` limit, a bad `server.wav.sample_rate`, and `pan = -1.1`.
6. Ignore a relative `XDG_CONFIG_HOME` (XDG spec) (L121–129).

## Acceptance

- [x] Items 1–6 fixed with tests for each
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`; no manifest/lock changes

## [claude] 2026-12-01 16:23 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-cfgtriage] 2026-12-01 16:27 UTC · handoff
Items 1-6 done in crates/lanmixer/src/config.rs with tests. (1) role-less path now type-checks all [network] keys, flags unknown keys vs union, and validates present server/client tables. (2) had_* booleans replace starts_with scans. (3) bind_ip rejects first octet 0 or >=240. (4) Reader::key_path quotes non-bare keys (server.clients."a.b"); existing test updated. (5) new tests: execute() with Os::Linux exit 2 naming server.output_backend, 257-char devices, wav sample_rate, pan -1.1. (6) relative XDG_CONFIG_HOME ignored in config_candidates (tests use absolute temp_dir path). fmt, clippy -D warnings, test debug+release, doc -D warnings all clean with --locked; no manifest/lock changes (pre-existing unused-dependency manifest warnings untouched).

## [fable] 2026-12-01 16:30 UTC · decision
Gate 2 (Fable): APPROVE. Items 1-6 verified with probes; no regressions. Test nits (incl. temp-dir race) filed as 8d739b.
