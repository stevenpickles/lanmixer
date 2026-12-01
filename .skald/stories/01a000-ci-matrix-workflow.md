---
title: "CI matrix workflow"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-ci"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:41:24Z"
---
## Requirements

GitHub Actions workflow on windows-latest, macos-latest, ubuntu-latest running fmt, clippy,
test, doc and cargo-deny. Linux installs libpipewire-0.3-dev and clang.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `.github/workflows/ci.yml` (workflow name `CI`) has job `check` with matrix `os: [windows-latest, macos-latest, ubuntu-latest]`, `fail-fast: false`, running in order: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
- [ ] Job `deny` (ubuntu only) runs `cargo deny check` against the existing `deny.toml`
- [ ] Job `ci-ok` (`needs: [check, deny]`, `if: always()`) fails unless every needed job succeeded; it is the single required check
- [ ] Triggers: `pull_request` and `push`, both limited to `dev` and `main`
- [ ] Toolchain comes from `rust-toolchain.toml` (no version in the workflow); the log shows 1.100
- [ ] Ubuntu installs `libpipewire-0.3-dev` and `clang`
- [ ] Cargo caching is on; a warm-cache run finishes under 15 minutes; `timeout-minutes: 20` per job
- [ ] Top-level `permissions: contents: read`; concurrency group per ref, cancel-in-progress for PRs only
- [ ] All actions are pinned to a full commit SHA with a `# vX.Y.Z` comment
- [ ] A failing-lint run is linked in a story note; the junk commit is not in the PR's final history
- [ ] The story's own PR is green on all three OS
- [ ] CONTRIBUTING "CI checks" lists the jobs, names `ci-ok` as the required check, and "Local checks" mirrors the CI commands
- [ ] 2c441c item 7 is ticked with a note linking the green `windows-latest` run (native build on win-a was also verified by the orchestrator on 2026-12-01 after VS Build Tools install)

## Gate 1 decisions (Fable)

1. Toolchain: use the preinstalled rustup: `rustup toolchain install` (no args, reads rust-toolchain.toml), then `rustc -V`. Do not use `dtolnay/rust-toolchain`.
2. Never set `RUSTFLAGS`, `CARGO_BUILD_WARNINGS=deny` or similar. The cargo `unused_dependencies` warnings accepted in 2c441c stay non-fatal; only the clippy and rustdoc flags above deny warnings.
3. Cache: `Swatinem/rust-cache`, default keys.
4. Deny runs on ubuntu only (host-independent; deliberate narrowing of PLAN §4). Use `EmbarkStudios/cargo-deny-action` or `taiki-e/install-action` + `cargo deny check`; no `cargo install`.
5. Pinning: resolve SHAs with `gh api`; never type one from memory.
6. Linux deps now: `sudo apt-get update && sudo apt-get install -y --no-install-recommends libpipewire-0.3-dev clang`.
7. `.gitattributes` forces LF, so `fmt --check` is safe on Windows; do not touch `rustfmt.toml`.
8. Lint proof: throwaway branch `ci-proof/01a000` cut from the feature branch, one clippy-failing commit, draft PR to `dev`; link the red run, then close the PR unmerged and delete the branch.
9. Pushing workflow files needs a token with `workflow` scope; if rejected, stop and post a blocker note.
10. CONTRIBUTING: edit only from `## Local checks` through the end of "CI checks". Nothing above (1d69af edits "Real-time rules" in parallel).
11. If Windows or macOS is red because of existing workspace code, make the minimal fix in this PR and note it.

## Out of scope

- Branch protection (29e9b7), release workflows (3aea44), Dependabot, coverage, MSRV matrix, Miri/sanitizers, new lints, `deny.toml` changes beyond what is needed to pass.

## [fable] 2026-12-01 15:41 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance replaced; decisions and out-of-scope recorded in story body.
