---
title: "Config schema, validation and CLI"
status: "done"
rank: 50
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c", "d28b0b"]
assignee: "sonnet-config"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

serde/toml config for server and client roles, validation, and clap CLI with --config,
--validate-config (and stub --list-devices).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `config/{server,client}.example.toml` exist; a test compares them to the §3.4/§3.5 fenced blocks extracted from `docs/SPEC.md` (CRLF-normalized)
- [x] Both examples pass schema validation on every OS
- [x] An unknown key in every table is rejected with its full dotted path, incl. `silence_gate_db`. Tables: root, network, server, `server.clients.<n>`, `server.wav`, client, `client.mock`
- [x] Validation returns all errors, each `<key.path>: <msg>`: role/section mismatch, other-role `network` keys, every range in §3.3, bad IPs, `api_bind` not loopback or equal to `bind_ip:control_port`, client-name rule, `packet_duration_ms` not 1.0 or 2.0
- [x] `server.wav` required iff backend is `wav`; `client.mock` forbidden unless mode is `mock`
- [x] `block_frames` 40 ms boundaries: 1764/1765 @44.1k, 1920/1921 @48k, 3528/3529 @88.2k, 4096/4097 @192k
- [x] Integer literal accepted for float keys; NaN and inf rejected
- [x] `platform_check(&Config, Os)` is separate and takes the OS as a parameter, so every branch is tested on every OS: `wasapi` off Windows, `loopback`/`process_tap`/`pipewire_sink` off their OS are errors; `mute_local_output`/`capture_device` mismatch is a warning
- [x] CLI integration tests via `CARGO_BIN_EXE_lanmixer`: `--validate-config` prints `ok`, exit 0; invalid config, missing `--config` file, or no file found (listing paths tried) exits 2 with errors on stderr
- [x] On non-Windows, the server example exits 2 naming `server.output_backend`
- [x] `--list-devices` validates config, prints `not supported on this platform/backend`, exits 0; conflicts with `--validate-config`
- [x] `cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))` on the config module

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

## [sonnet-config] 2026-12-01 16:03 UTC · gap
SPEC notes (SPEC.md not edited):
1. 3.2/3.3 say role=server "requires [server]", yet every server key is optional. Implemented literally: a missing [server]/[client] table is an error, even though an empty table would be valid.
2. server.api_bind default 127.0.0.1:55102 can collide with bind_ip:control_port (loopback bind_ip + control_port 55102). Treated as an error on server.api_bind even when defaulted.
3. 3.3 does not say whether [client.mock] may be omitted when capture_mode="mock". Implemented: omitted means all defaults.
4. Client example sets mute_local_output = true, so it produces a platform warning (not an error) on Windows/Linux; 3.2 only says "warn log". Warnings print on stderr as "warning: ...".
5. server_addr "IPv4:port" accepts any IPv4 (incl. 0.0.0.0); 3.3 gives no unicast restriction there.
6. 3.3 default server.output_backend=wasapi means a server config with no backend key fails the platform check off Windows; intended per Q2.

## [sonnet-config] 2026-12-01 16:03 UTC · handoff
Implemented in crates/lanmixer/src/config.rs (+ thin main.rs, config/*.example.toml, tests/config_cli.rs, tests/config_examples.rs). No new deps.
CLI: --config PATH, --validate-config, --list-devices (conflicts with validate), clap --help/--version. Flow: locate file (--config, else ./lanmixer.toml then OS dir; pure find_config with injected LookupEnv) -> parse+validate (all errors, "error: <key.path>: <msg>" on stderr, exit 2) -> platform_check(&Config, Os) (warnings "warning: ..." on stderr; errors exit 2) -> --validate-config prints "ok" exit 0; --list-devices prints "not supported on this platform/backend" exit 0; no flags prints "runtime not implemented" on stderr, exit 1. Missing --config file or no file found (lists paths tried) exit 2. clap usage errors exit 2.
API: Config::parse(&str) -> Result<Config, Vec<String>>; Config{role,network,server:Option,client:Option}; role-only network keys live in ServerConfig/ClientConfig. client.mock is Some iff mode=mock; server.wav is Some iff backend=wav.
Verification (Windows MSVC, Rust 1.100, --locked): cargo fmt --check OK; clippy --workspace --all-targets -D warnings OK; cargo test --workspace OK in debug and --release (17 config unit tests, 10 CLI tests, 2 example-vs-SPEC tests); RUSTDOCFLAGS=-D warnings cargo doc OK. Non-Windows paths (server example exits 2 naming server.output_backend) covered by platform_check unit tests with Os param and a cfg!(windows)-branched CLI test; not run natively on Linux/macOS.

## [fable] 2026-12-01 16:07 UTC · decision
Gate 2 (Fable): APPROVE, no blocking findings. Non-blocking items 1-6 filed as 17cd03. SPEC follow-up for later SPEC triage: server_addr should reject 0.0.0.0, multicast and broadcast (§3.3); state that omitted [client.mock] means defaults.
