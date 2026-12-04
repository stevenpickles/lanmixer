---
title: "Triage: PR #46 Gate 2 nits (PLAN CI wording, nightly job name)"
status: "backlog"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-01T19:46:38Z"
updated_at: "2026-12-04T15:56:26Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #46 (bde7e5, macOS off required PR checks), Fable:

1. `docs/PLAN.md` ~118 still says CI runs on windows/macos/ubuntu; amend: macOS runs nightly/on demand until M4 (restore before 7fcbfa).
2. Rename the nightly job (`macos-nightly.yml` ~22) from `check (macos-latest)` to `macos-nightly` so the branch-protection picker can't offer a PR-required context that never reports.
3. `CONTRIBUTING.md` ~147: "no macOS-specific code exists yet" → "only an empty stub module"; add that a PR touching `cfg(target_os = "macos")` code should dispatch the nightly on its branch (`gh workflow run "macOS nightly" --ref <branch>`).
4. Add a line: check the latest nightly is green before starting M4; add a "keep in sync with ci.yml" comment in both workflow files.

## Acceptance

- [ ] Items 1-4 applied; CI green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 1 moved to 839bba; the rest moves to 0.2.0.
