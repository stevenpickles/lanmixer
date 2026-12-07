---
title: "Deps: pin-project-lite 0.2.18 is yanked (cargo-deny warning)"
status: "ready"
rank: 680
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T09:19:51Z"
updated_at: "2026-12-07T09:19:51Z"
---
## Requirements

`cargo deny check` warns that `pin-project-lite` 0.2.18 (pulled in by `tracing` 0.1.44) is a yanked version (seen at the Gate 2 of PR #124, 2026-12-07). Today it is a warning, not a failure, but a yanked crate can become an advisory or a ban. Update the lockfile to a non-yanked `pin-project-lite` (`cargo update -p pin-project-lite`, and in `fuzz/Cargo.lock`), check that nothing else moves, and decide whether `deny.toml` should treat yanked crates as an error (`yanked = "deny"`) so this is caught at once in future.

## Acceptance

- [ ] Both lockfiles use a non-yanked pin-project-lite; no other package changed (or each change is listed and justified)
- [ ] `cargo deny check` passes with no yanked warning; decision on `yanked = "deny"` recorded (and applied if chosen)
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green
