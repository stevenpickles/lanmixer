---
title: "Triage: PR #96 Gate 2 nit (notices CR normalization strips only trailing CR)"
status: "backlog"
rank: 350
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T20:37:34Z"
updated_at: "2026-12-06T20:37:34Z"
---
## Requirements

Non-blocking Gate 2 note from PR #96 (7b972d (Release notices: Gate 2 follow-ups), 2026-12-06): the "Normalize line endings" step in `.github/workflows/release.yml` (notices job) uses `sed -i 's/\r$//'`, which strips only a CR at the end of a line. A bare CR or `\r\r\n` in a future upstream licence text would survive and fail the "Check notices" CR check (fails closed). Consider `sed -i 's/\r//g'` or `tr -d '\r'`.

## Acceptance

To be written at Gate 1.
