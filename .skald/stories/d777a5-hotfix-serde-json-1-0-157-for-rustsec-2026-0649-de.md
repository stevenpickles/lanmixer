---
title: "Hotfix: serde_json 1.0.157 for RUSTSEC-2026-0649 (deny gate red)"
status: "done"
rank: 170
tags: ["epic:m0-project", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T09:10:36Z"
updated_at: "2026-12-07T09:19:51Z"
---
## Requirements

cargo-deny's advisories check (CI job `deny`, part of `ci-ok`) fails on every PR from 2026-12-07 on: RUSTSEC-2026-0649 against `serde_json` 1.0.154 ("Deserializing RawValue from Map skips JSON validation"; solution: upgrade to >= 1.0.157). lanmixer does not use `RawValue` (no `raw_value` feature, no `RawValue` in `crates/`), so it is not exploitable here, but the gate blocks merges. Raise the workspace requirement to `serde_json = "1.0.157"` and update `Cargo.lock`.

## Acceptance

- [x] `Cargo.toml` requires `serde_json = "1.0.157"`; `Cargo.lock` has 1.0.157; no other package changed
- [x] `cargo deny check advisories` passes locally; `cargo test -p lanmixer-protocol` passes
- [x] CI green, including `deny`

## [fable] 2026-12-07 09:19 UTC · review
Gate 2 (Fable, fresh reviewer), PR #124 head c9c7da3: APPROVE, no blocking findings. Only serde_json (version and checksum) changed in Cargo.lock and fuzz/Cargo.lock. No RawValue, raw_value, arbitrary_precision or preserve_order anywhere; `cargo tree -i serde_json -e features` shows only default and std; only dependent is lanmixer-protocol, whose tests pass. Local cargo-deny 0.22.2: advisories, bans, licenses, sources ok (also for fuzz). Release and licence tooling pins no version (notices are generated from the lockfile). Toolchain unchanged at 1.100. CI on c9c7da3: all 14 checks green including deny, ci-ok and the fuzz jobs (acceptance 3). Non-blocking: cargo-deny warns that pin-project-lite 0.2.18 (via tracing 0.1.44) is yanked: filed as a follow-up. No CHANGELOG line: the changelog is written per release, and this bump is not exploitable here; the 0.2.1 notes can mention it.
