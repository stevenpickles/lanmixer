---
title: "Repository hygiene for open source"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-hygiene"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:12:19Z"
---
## Requirements

Add README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY.md, CLAUDE.md,
.gitattributes (LF normalization), GitHub issue and PR templates, and `docs/hw-report-template.md`.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] LICENSE is MIT (added in d10f08); Cargo.toml license = "MIT"
- [ ] SECURITY.md states the trusted-LAN threat model and a private reporting channel
- [ ] README states the honest latency goal, platform minimums (macOS 14.2+), and project status
- [ ] CONTRIBUTING documents branching, merge-commit policy, Skald workflow, review gates, RT rules
- [ ] CLAUDE.md points to .skald/AGENTS.md, docs/PLAN.md gates, and RT-safety rules
- [ ] docs/hw-report-template.md captures machine, OS, device, build, commands run, telemetry, verdict
