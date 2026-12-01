---
title: "Cargo workspace skeleton, toolchain and lints"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "lane:workspace", "model:sonnet", "release:0.1.0"]
blocked_by: ["47cbe8"]
assignee: "sonnet-workspace"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:22:38Z"
---
## Requirements

Create the virtual workspace with all four crates and module stubs from the spec layout,
`[workspace.dependencies]`, `[workspace.lints]`, rust-toolchain.toml, rustfmt.toml, deny.toml,
and integration-test location crates/lanmixer/tests/. Example configs belong to f504a9.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Root `Cargo.toml` is a virtual workspace: `members = ["crates/*"]`, `resolver = "3"`, and `[workspace.package]` with edition 2024, `rust-version = "1.100"`, `license = "MIT"`, `publish = false`; every crate inherits these
- [ ] `rust-toolchain.toml` has `channel = "1.100"` with components rustfmt and clippy
- [ ] Five crates exist with the module stubs listed in Decisions: lanmixer-protocol, lanmixer-dsp, lanmixer-audio, lanmixer (lib + bin), lanmixer-testkit
- [ ] Every crate has `[lints] workspace = true`; `[workspace.lints]` denies `unsafe_op_in_unsafe_fn` and `clippy::undocumented_unsafe_blocks`
- [ ] `#![forbid(unsafe_code)]` in the `lib.rs` of protocol and dsp
- [ ] `#![warn(clippy::unwrap_used)]` in protocol `lib.rs` and lanmixer `lib.rs` + `main.rs`; `clippy.toml` sets `allow-unwrap-in-tests = true`
- [ ] OS backend modules are `#[cfg(target_os = …)]`-gated and no OS-specific dependency is added; Windows build verified locally, macOS/Linux deferred to CI (01a000)
- [ ] `[profile.release] panic = "abort"`; dev and test profiles untouched
- [ ] `deny.toml` present and `cargo deny check` passes
- [ ] `Cargo.lock` committed
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` are clean
- [ ] `crates/lanmixer/tests/workspace_smoke.rs` exists with one trivial passing test

## Gate 1 decisions (Fable)

1. Toolchain: `"1.100"` in both places (rustup will fetch it).
2. Lints: crates using `[lints] workspace = true` cannot add per-crate manifest lints, so per-crate lints are crate-root attributes as listed. Add no other lints.
3. Module stubs: each file holds only a one-line `//!` doc comment using amended PLAN §6 wording; no placeholder types, traits or `todo!()`. `lib.rs` declares modules as `pub mod`.
   - protocol: `packet`, `control`, `discovery`
   - dsp: `ringbuf`, `clock` (timestamp DLLs + PI), `asrc` (polyphase windowed-sinc), `plc`, `channel`, `limiter` (sample-peak), `ingest`, `slot`
   - audio: `mock`, plus cfg-gated `win_playback`, `win_capture`, `macos_capture`, `linux_capture`
   - lanmixer: `lib.rs` with `config`, `server/{mod,mixer_state,control_api}`, `client/mod`; `main.rs` is a thin `fn main()`. The lib target lets integration tests reach the code.
4. Test support: `crates/lanmixer-testkit` with stub modules `no_alloc` (for 1d69af) and `analysis` (for d24d2d); a `[dev-dependencies]` entry of protocol, dsp and lanmixer; it must not depend on those crates.
5. `[workspace.dependencies]` now: the four internal path crates plus settled externals, wired where used: protocol `serde` (derive), `serde_json`; dsp `rtrb`; lanmixer `clap` (derive), `serde`, `toml`, `tracing`, `tracing-subscriber`, `socket2`. Versions via `cargo add` (current stable, caret). Defer `windows`, `pipewire`, `coreaudio-sys`/`objc2`, `mdns-sd`, `rubato`, `tokio`.
6. `deny.toml`: licenses allow MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, Unicode-3.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib (anything else: stop and note; never add copyleft). Bans: `multiple-versions = "warn"`, `wildcards = "deny"`, `allow-wildcard-paths = true`. Sources: unknown registry and unknown git `"deny"`. Install with `cargo install cargo-deny --locked` (authorized by the orchestrator).
7. Release profile: only `panic = "abort"`, with a comment that dev/test still unwind so FFI callbacks need `catch_unwind` → abort guards in later stories.
8. `rustfmt.toml`: `edition = "2024"`, `newline_style = "Unix"`.
9. Do not create `config/*.toml` (f504a9 owns them).
10. Do not edit README.md, CONTRIBUTING.md or docs/ (047a1b and d28b0b are editing those in parallel).

## [fable] 2026-12-01 15:22 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance replaced; decisions recorded in story body. Orchestrator authorizes cargo install cargo-deny. Fifth crate lanmixer-testkit accepted. Example configs moved to f504a9.
