---
title: "Release workflow hardening before v0.1.0 (stray draft, tag move, merge-back doc)"
status: "done"
rank: 290
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-relfix"
released: "0.1.0"
created_at: "2026-12-02T03:24:23Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Gate 2 findings from PR #64 (3aea44, release workflow), Fable. Do before the v0.1.0 tag (the release job's first real run is that tag).

1. `release.yml:224-231`: a mid-step failure leaves a stray draft and re-running isn't clean. Before `gh release create`, `gh release view "$TAG" --json isDraft`: delete an existing draft (without `--cleanup-tag`), hard-fail if a published release exists. Add "recovering from a failed release" to CONTRIBUTING.
2. `release.yml:227`: the tag can move between `plan` and `release` (`--verify-tag` only checks existence). In `release`, resolve the tag (dereference the annotated tag object) and compare with `github.sha`; fail on mismatch.
3. `CONTRIBUTING.md:241` step 7: merge-back `main` → `dev` needs a PR (dev is protected: PR, merge commits, strict ci-ok) and must happen before the next release.
4. `CONTRIBUTING.md:232` step 2: say to commit `Cargo.lock` after the version bump.
5. 3aea44 acceptance item 10 wording: `timeout-minutes` on every job except the reusable-workflow caller `ci`.

## Acceptance

- [x] Items 1-5 applied; actionlint clean; a dispatch dry run on the branch passes

## [claude] 2026-12-02 04:08 UTC · decision
Gate 1: Fable-authored (PR #64 Gate 2); pre-reviewed.

## [sonnet-relfix] 2026-12-02 04:08 UTC · handoff
Items 1-5 applied. release.yml: two new release-job steps before Create release: "Verify tag has not moved" (gh api git/ref/tags, follows annotated tag object, compares with github.sha via env COMMIT_SHA) and "Clear stray draft" (gh release view --json isDraft; draft deleted without --cleanup-tag; published fails; "release not found" continues; any other error fails). No new permissions, no inline expressions in run. CONTRIBUTING: step 2 Cargo.lock, step 7 PR-based merge-back before next release, new "Recovering from a failed release" subsection. 3aea44 acceptance item 10 reworded. actionlint (docker) clean. NOT verified: the dispatch dry run (orchestrator to run; it never reaches the release job, so the new steps were reasoned through statically). Acceptance item left unticked for that reason. Dispatch: gh workflow run release.yml --ref feature/a2aca9/release-hardening -f version=0.2.0

## [fable] 2026-12-02 04:13 UTC · decision
Dispatch dry run on the branch passed: https://github.com/stevenpickles/lanmixer/actions/runs/46807824063 (plan, ci, Windows build; release skipped; no releases/tags). Gate 2 (Fable): APPROVE; new release-job steps verified statically (gh 'release not found' wording and tag-ref 404 behaviour probed). Non-blocking: 045214.
