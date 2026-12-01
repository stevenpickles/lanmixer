---
title: "Cargo workspace skeleton, toolchain and lints"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "lane:workspace", "model:sonnet", "release:0.1.0"]
blocked_by: ["47cbe8"]
assignee: "sonnet-workspace"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:19:39Z"
---
## Requirements

Create the virtual workspace with all four crates and module stubs from the spec layout,
`[workspace.dependencies]`, `[workspace.lints]`, rust-toolchain.toml, rustfmt.toml, deny.toml,
example configs under config/, and integration-test location crates/lanmixer/tests/.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] All four crates plus module stubs build on Windows, macOS and Linux
- [ ] [workspace.dependencies] and [workspace.lints] in root; crates inherit them
- [ ] unsafe_code = "forbid" in lanmixer-protocol and lanmixer-dsp
- [ ] rust-toolchain.toml channel matches workspace.package.rust-version
- [ ] workspace.package license = "MIT" inherited by all crates
- [ ] cargo deny check passes; panic = "abort" in release profile
- [ ] cargo fmt --check and clippy -D warnings clean
