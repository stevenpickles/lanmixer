---
title: "Triage: PR #66 Gate 2 nits (merge-back steps, draft note, stderr capture)"
status: "done"
rank: 340
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
assignee: "sonnet-relnits"
released: "0.1.0"
created_at: "2026-12-02T04:13:57Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #66 (a2aca9), Fable. Doc items 1, 2 and 4 should land before the v0.1.0 tag.

1. CONTRIBUTING step 7 (merge-back): with strict `ci-ok`, a direct `main`→`dev` PR only merges if `dev` hasn't moved; "Update branch" would merge `dev` into protected `main`. Say: cut `chore/merge-back-vX.Y.Z` from `dev`, merge `main` into it, PR that.
2. CONTRIBUTING: do not pre-create a draft release for the tag (the workflow deletes any draft for the tag).
3. `release.yml` "Clear stray draft": capture stderr separately from the JSON so a gh notice on success can't turn into a misleading "published release already exists" error.
4. CONTRIBUTING recovery section: re-running the failed release job depends on the `dist` artifact (kept 7 days); after that, re-push the tag.
5. Tag-of-a-tag error message ("tag moved") is misleading; say "tag does not resolve to a commit".

## Acceptance

- [x] Items 1-5 applied; actionlint clean

## [sonnet-relnits] 2026-12-02 12:52 UTC · handoff
Items 1-5 applied in CONTRIBUTING.md and release.yml. Clear stray draft now captures stderr to a temp file (not found continues; other errors print stderr and fail; JSON parsed from stdout only). Tag verification now checks the resolved object type is commit and says 'tag does not resolve to a commit'. actionlint (Docker) clean. Not pushed.

## [fable] 2026-12-02 13:00 UTC · decision
Gate 2 (Fable): APPROVE. Stray-draft stderr capture correct under set -euo pipefail; tag-of-a-tag check correct for both tag kinds; CONTRIBUTING matches the live ruleset; dry run 46885659575 passed. Non-blocking: 46a8ca.
