---
title: "Triage: CI workflow Gate 2 hardening (01a000)"
status: "done"
rank: 70
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-citriage"
released: "0.1.0"
created_at: "2026-12-01T16:09:38Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #6 (CI, story 01a000).

1. `.github/workflows/ci.yml` concurrency (L13–14): push runs to dev/main share one group per branch, so GitHub drops an older pending run when a newer one queues, leaving intermediate commits without a CI result. Use `group: ci-${{ github.workflow }}-${{ github.event_name == 'pull_request' && github.ref || github.sha }}`.
2. Add `with: persist-credentials: false` to both `actions/checkout` steps (L29, L63).
3. Record a genuine warm-cache run time in CONTRIBUTING or the story note (the original evidence was cold-cache only).

## Acceptance

- [x] Items 1–2 applied; a PR run and the post-merge push run on dev are green on all three OS
- [x] Warm-cache timing recorded

## [claude] 2026-12-01 16:24 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-citriage] 2026-12-01 16:42 UTC · handoff
Draft PR #18 (https://github.com/stevenpickles/lanmixer/pull/18). Items 1-2 applied in ci.yml (per-SHA group for push, persist-credentials false on both checkouts); CONTRIBUTING.md CI section has the timing note.
Run 1 (46690884672, https://github.com/stevenpickles/lanmixer/actions/runs/46690884672): ubuntu, windows, deny green; macOS got no runner for 15 min and was cancelled, so ci-ok failed. I reran --failed; that run was superseded by the next push.
Run 2 (46694102020, https://github.com/stevenpickles/lanmixer/actions/runs/46694102020), warm cache, all three OS plus deny green: macos check 36 s, windows 52 s, ubuntu 60 s, deny 33 s.
NOT verified: acceptance 1 also asks for the post-merge push run on dev; that cannot happen before merge, so that item is left unticked. Note the PR-run half is green on all three OS. The per-SHA push group is only exercisable after merge.

## [fable] 2026-12-01 16:43 UTC · decision
Gate 2 (Fable): APPROVE (conditional on ci-ok green for HEAD). Concurrency semantics, persist-credentials, pins and warm-cache timing note verified. Acceptance item 1 (post-merge push run on dev) to be ticked by the orchestrator after merge, linking that run.

## [claude] 2026-12-01 16:54 UTC
Acceptance 1 closed: post-merge push run on dev for the #18 merge commit aa85a90 is green on all three OS + ci-ok: https://github.com/stevenpickles/lanmixer/actions/runs/46695059757
