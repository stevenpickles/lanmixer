---
title: "Configure GitHub branch protection and repo settings"
status: "backlog"
rank: 50
tags: ["epic:m0-project", "owner:human", "release:0.1.0"]
blocked_by: ["01a000"]
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:03:17Z"
---
## Requirements

Protect `dev` and `main`: require CI status checks, disallow force-push, allow merge
commits only (disable squash and rebase merge). Do not require approving reviews.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] dev and main protected with required CI checks
- [ ] Squash and rebase merge disabled in repo settings
- [ ] Default branch is dev
