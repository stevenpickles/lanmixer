---
title: "Config schema, validation and CLI"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "sonnet-config"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T15:57:00Z"
---
## Requirements

serde/toml config for server and client roles, validation, and clap CLI with --config,
--validate-config (and stub --list-devices).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `config/{server,client}.example.toml` exist; a test compares them to the §3.4/§3.5 fenced blocks extracted from `docs/SPEC.md` (CRLF-normalized)
- [ ] Both examples pass schema validation on every OS
- [ ] An unknown key in every table is rejected with its full dotted path, incl. `silence_gate_db`. Tables: root, network, server, `server.clients.<n>`, `server.wav`, client, `client.mock`
- [ ] Validation returns all errors, each `<key.path>: <msg>`: role/section mismatch, other-role `network` keys, every range in §3.3, bad IPs, `api_bind` not loopback or equal to `bind_ip:control_port`, client-name rule, `packet_duration_ms` not 1.0 or 2.0
- [ ] `server.wav` required iff backend is `wav`; `client.mock` forbidden unless mode is `mock`
- [ ] `block_frames` 40 ms boundaries: 1764/1765 @44.1k, 1920/1921 @48k, 3528/3529 @88.2k, 4096/4097 @192k
- [ ] Integer literal accepted for float keys; NaN and inf rejected
- [ ] `platform_check(&Config, Os)` is separate and takes the OS as a parameter, so every branch is tested on every OS: `wasapi` off Windows, `loopback`/`process_tap`/`pipewire_sink` off their OS are errors; `mute_local_output`/`capture_device` mismatch is a warning
- [ ] CLI integration tests via `CARGO_BIN_EXE_lanmixer`: `--validate-config` prints `ok`, exit 0; invalid config, missing `--config` file, or no file found (listing paths tried) exits 2 with errors on stderr
- [ ] On non-Windows, the server example exits 2 naming `server.output_backend`
- [ ] `--list-devices` validates config, prints `not supported on this platform/backend`, exits 0; conflicts with `--validate-config`
- [ ] `cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))` on the config module

## Gate 1 decisions (Fable)

1. Everything in `crates/lanmixer/src/config.rs` (private submodules allowed), incl. the clap `Cli`. `main.rs` stays thin.
2. Run without flags: after validation print "runtime not implemented" and exit 1 (9e8f77 replaces it).
3. Mechanism: parse to `toml::Table` with a hand-written typed extractor (take keys; leftovers are unknown-key errors). SPEC §3.2 "`deny_unknown_fields`" is a behaviour requirement, not a required serde attribute (orchestrator-confirmed). serde-derive is acceptable only if the full-path tests pass.
4. Private raw layer, then validated `Config` with `Role::{Server, Client}`. Ints read as i64 and range-checked. `server.clients` is a `BTreeMap`.
5. File lookup is a pure function with injected env and cwd (edition 2024 `set_var` is unsafe): no `dirs` crate, no env mutation in tests.
6. Warnings returned as a list, printed as `warning:` on stderr. The mDNS warning is deferred to the runtime.
7. Config owns the `[server.wav]` and `[client.mock]` schema types; it does not depend on `lanmixer-audio` or `lanmixer-protocol`. Client-name rule and rate set are private local copies (9e8f77 dedupes).
8. No new dependencies; hand-written errors; no tidying of unused dependencies in manifests.
9. Files: `crates/lanmixer/src/{config*,main.rs,lib.rs}`, `config/`, `crates/lanmixer/tests/`. No SPEC edits (record gaps as notes).

## Out of scope

- Runtime interface and device checks, real device listing (632685), logging config beyond a default stderr subscriber.

## [fable] 2026-12-01 15:57 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions and out-of-scope recorded in story body.
