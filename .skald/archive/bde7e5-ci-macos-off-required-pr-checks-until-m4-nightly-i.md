---
title: "CI: macOS off required PR checks until M4 (nightly instead)"
status: "done"
rank: 150
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-macci"
released: "0.1.0"
created_at: "2026-12-01T19:20:40Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Human decision (2026-12-01): macOS is taken out of the required PR checks until M4 (CoreAudio work). GitHub's macOS runner queue was adding 15–45 min and manual reruns to every merge, while no macOS-specific code exists yet.

Change `.github/workflows/ci.yml` (and CONTRIBUTING):
1. The PR/push `check` matrix becomes `[windows-latest, ubuntu-latest]`; `ci-ok` needs only `check` (both OSes) and `deny`.
2. Add a separate workflow `.github/workflows/macos-nightly.yml` (or a job in ci.yml gated to `schedule`/`workflow_dispatch`) running the same fmt/clippy/test/doc steps on `macos-latest` nightly and on demand; not part of `ci-ok`; same action SHA pins, `permissions: contents: read`, `persist-credentials: false`, timeout.
3. Keep everything else identical: toolchain from rust-toolchain.toml, `--locked`, no RUSTFLAGS, concurrency rules from b60a69, rust-cache.
4. CONTRIBUTING "CI checks": document the change, that macOS runs nightly/on demand, and that macOS becomes a required PR check again when the M4 epic (macOS backend, stories 7fcbfa/af9a82) starts.
5. Add a Skald note on 7fcbfa: "Restore macos-latest to the required PR check matrix (ci.yml + ci-ok) before starting this story."

Gate 1: waived — human-directed change with explicit requirements (orchestrator decision); Gate 2 still applies.

## Acceptance

- [x] PR CI runs only Windows + Ubuntu + deny; `ci-ok` passes without macOS
- [x] Nightly/on-demand macOS workflow exists and was triggered once via `workflow_dispatch` (link the run in a note); not part of `ci-ok`
- [x] Pins, permissions, persist-credentials, concurrency, `--locked` unchanged
- [x] CONTRIBUTING updated; note on 7fcbfa added

## [claude] 2026-12-01 19:20 UTC · decision
Gate 1 waived: human-directed change with explicit requirements (orchestrator decision); Gate 2 applies.

## [sonnet-macci] 2026-12-01 19:44 UTC
workflow_dispatch verified: macOS nightly run https://github.com/stevenpickles/lanmixer/actions/runs/46728621583 succeeded (dispatched via gh workflow run --ref on the branch, no temp trigger needed). An earlier dispatch (https://github.com/stevenpickles/lanmixer/actions/runs/46725702992) was cancelled after ~15 min queued for a macOS runner. PR #46 CI (run https://github.com/stevenpickles/lanmixer/actions/runs/46726386488): check windows+ubuntu, deny, ci-ok all pass, no macOS job.

## [sonnet-macci] 2026-12-01 19:44 UTC · handoff
Draft PR #46. ci.yml matrix is now [windows-latest, ubuntu-latest]; ci-ok needs check+deny (unchanged). New .github/workflows/macos-nightly.yml (cron 03:17 UTC + workflow_dispatch; same pins, permissions, persist-credentials, --locked, rust-cache, timeout 20; not in ci-ok). CONTRIBUTING CI checks updated; note added on 7fcbfa. Verified runs: PR CI https://github.com/stevenpickles/lanmixer/actions/runs/46726386488, macOS dispatch https://github.com/stevenpickles/lanmixer/actions/runs/46728621583. fuzz.yml untouched. Not merged, still draft.

## [fable] 2026-12-01 19:46 UTC · decision
Gate 2 (Fable): APPROVE. ci.yml change minimal and correct; nightly workflow pinned/least-privilege and tests dev (default branch); dispatch run 46728621583 green. Non-blocking: 2f1cdd; note on 29e9b7 to require only ci-ok.
