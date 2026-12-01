---
title: "Triage: CI workflow Gate 2 hardening (01a000)"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-citriage"
created_at: "2026-12-01T16:09:38Z"
updated_at: "2026-12-01T16:24:00Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #6 (CI, story 01a000).

1. `.github/workflows/ci.yml` concurrency (L13–14): push runs to dev/main share one group per branch, so GitHub drops an older pending run when a newer one queues, leaving intermediate commits without a CI result. Use `group: ci-${{ github.workflow }}-${{ github.event_name == 'pull_request' && github.ref || github.sha }}`.
2. Add `with: persist-credentials: false` to both `actions/checkout` steps (L29, L63).
3. Record a genuine warm-cache run time in CONTRIBUTING or the story note (the original evidence was cold-cache only).

## Acceptance

- [ ] Items 1–2 applied; a PR run and the post-merge push run on dev are green on all three OS
- [ ] Warm-cache timing recorded

## [claude] 2026-12-01 16:24 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).
