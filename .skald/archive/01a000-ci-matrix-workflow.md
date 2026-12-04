---
title: "CI matrix workflow"
status: "done"
rank: 40
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-ci"
released: "0.1.0"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

GitHub Actions workflow on windows-latest, macos-latest, ubuntu-latest running fmt, clippy,
test, doc and cargo-deny. Linux installs libpipewire-0.3-dev and clang.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `.github/workflows/ci.yml` (workflow name `CI`) has job `check` with matrix `os: [windows-latest, macos-latest, ubuntu-latest]`, `fail-fast: false`, running in order: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
- [x] Job `deny` (ubuntu only) runs `cargo deny check` against the existing `deny.toml`
- [x] Job `ci-ok` (`needs: [check, deny]`, `if: always()`) fails unless every needed job succeeded; it is the single required check
- [x] Triggers: `pull_request` and `push`, both limited to `dev` and `main`
- [x] Toolchain comes from `rust-toolchain.toml` (no version in the workflow); the log shows 1.100
- [x] Ubuntu installs `libpipewire-0.3-dev` and `clang`
- [x] Cargo caching is on; a warm-cache run finishes under 15 minutes; `timeout-minutes: 20` per job
- [x] Top-level `permissions: contents: read`; concurrency group per ref, cancel-in-progress for PRs only
- [x] All actions are pinned to a full commit SHA with a `# vX.Y.Z` comment
- [x] A failing-lint run is linked in a story note; the junk commit is not in the PR's final history
- [x] The story's own PR is green on all three OS
- [x] CONTRIBUTING "CI checks" lists the jobs, names `ci-ok` as the required check, and "Local checks" mirrors the CI commands
- [x] 2c441c item 7 is ticked with a note linking the green `windows-latest` run (native build on win-a was also verified by the orchestrator on 2026-12-01 after VS Build Tools install)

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

## [sonnet-ci] 2026-12-01 16:02 UTC · handoff
CI matrix workflow done. Draft PR: https://github.com/stevenpickles/lanmixer/pull/6

Green run (all 3 OS + deny + ci-ok): https://github.com/stevenpickles/lanmixer/actions/runs/46682384530
Timings: windows 69s, ubuntu 37s, deny 39s, macos 30s (rerun). The first attempt's macos job was "abandoned" after 15 min with no runner (GitHub capacity, not our config); `gh run rerun --failed` fixed it, and ci-ok correctly went red meanwhile. rustc log shows 1.100.1 (from rust-toolchain.toml via `rustup toolchain install`).

Red lint proof: https://github.com/stevenpickles/lanmixer/actions/runs/46685832694 (clippy::len_zero fails Clippy step on ubuntu and windows; proof PR #10 closed unmerged, branch deleted). An earlier attempt (run 46684142811, PR #8) failed at Format because of my unformatted junk, so it was redone; that PR is also closed. Junk commits are not in PR #6 history. Note: macos in the proof run stayed queued (runner capacity).

Pinned action SHAs (resolved via gh api, tags dereferenced):
- actions/checkout 3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1
- Swatinem/rust-cache d1527c8f67ef9af357290475d4af4b0fab8f12e0 # v2.9.3
- EmbarkStudios/cargo-deny-action bb119f768ea239e765aeaef5769558d4f21213aa # v2.1.5

No existing-code fixes were needed (decision 11). 2c441c item 7 ticked with note. CONTRIBUTING edited only from Local checks through CI checks.

## [fable] 2026-12-01 16:09 UTC · decision
Gate 2 (Fable): APPROVE, no blocking findings. Pinned SHAs independently re-resolved; ci-ok semantics verified (cancelled -> red). Queued macOS on HEAD run not blocking (HEAD differs from fully green 34f1e75 only in story files). Non-blocking items filed as b60a69.
