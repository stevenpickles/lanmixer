---
title: "Configure GitHub branch protection and repo settings"
status: "done"
rank: 190
tags: ["epic:m0-project", "owner:human", "release:0.1.0"]
blocked_by: ["01a000"]
assignee: "Steven Pickles"
released: "0.1.0"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Protect `dev` and `main`: require CI status checks, disallow force-push, allow merge
commits only (disable squash and rebase merge). Do not require approving reviews.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] dev and main protected with required CI checks
- [ ] Squash and rebase merge disabled in repo settings
- [ ] Default branch is dev
- [ ] GitHub private vulnerability reporting enabled (SECURITY.md and the issue template link to it)

## [claude] 2026-12-01 15:15 UTC
Also enable GitHub private vulnerability reporting (Settings > Security); SECURITY.md from 47cbe8 points to it.

## [claude] 2026-12-01 19:46 UTC · context
When configuring branch protection, require ONLY the `ci-ok` status check. Do not require `check (macos-latest)`: since bde7e5 it runs only nightly/on demand and never reports on PRs.

## [Steven Pickles] 2026-12-01 21:14 UTC
This is done.
