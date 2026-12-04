---
title: "Triage: PR #71 Gate 2 nits (release recovery wording, temp-file trap)"
status: "backlog"
rank: 170
tags: ["epic:m0-project", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-02T13:00:18Z"
updated_at: "2026-12-02T20:49:35Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #71 (045214), Fable:

1. CONTRIBUTING recovery note: name the workflow artifacts (`release-notes`, and `dist` from v0.2.0), both kept 7 days.
2. After 7 days, "re-run all jobs" regenerates the artifacts; only "re-run failed jobs" needs them. Clarify, and reconcile "re-push the tag" with "do not move tags" (delete and re-create on the same commit).
3. `release.yml` stray-draft step: `trap 'rm -f "$err"' EXIT`; include the stderr text in the `::error::` annotation.
4. Recovery bullet: separate the "does not resolve to a commit" case from the moved-tag explanation.

## Acceptance

- [ ] Items 1-4 applied; actionlint clean

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
