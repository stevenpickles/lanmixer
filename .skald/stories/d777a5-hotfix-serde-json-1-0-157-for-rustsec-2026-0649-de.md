---
title: "Hotfix: serde_json 1.0.157 for RUSTSEC-2026-0649 (deny gate red)"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T09:10:36Z"
updated_at: "2026-12-07T09:10:36Z"
---
## Requirements

cargo-deny's advisories check (CI job `deny`, part of `ci-ok`) fails on every PR from 2026-12-07 on: RUSTSEC-2026-0649 against `serde_json` 1.0.154 ("Deserializing RawValue from Map skips JSON validation"; solution: upgrade to >= 1.0.157). lanmixer does not use `RawValue` (no `raw_value` feature, no `RawValue` in `crates/`), so it is not exploitable here, but the gate blocks merges. Raise the workspace requirement to `serde_json = "1.0.157"` and update `Cargo.lock`.

## Acceptance

- [x] `Cargo.toml` requires `serde_json = "1.0.157"`; `Cargo.lock` has 1.0.157; no other package changed
- [x] `cargo deny check advisories` passes locally; `cargo test -p lanmixer-protocol` passes
- [ ] CI green, including `deny`
