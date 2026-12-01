---
title: "Repository hygiene for open source"
status: "backlog"
rank: 20
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: []
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:03:17Z"
---
## Requirements

Add LICENSE file(s), README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY.md, CLAUDE.md,
.gitignore, GitHub issue and PR templates, and `docs/hw-report-template.md`.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] License texts match the SPDX expression chosen on d10f08 (and later used in Cargo.toml)
- [ ] SECURITY.md states the trusted-LAN threat model and a private reporting channel
- [ ] README states the honest latency goal, platform minimums (macOS 14.2+), and project status
- [ ] CONTRIBUTING documents branching, merge-commit policy, Skald workflow, review gates, RT rules
- [ ] CLAUDE.md points to .skald/AGENTS.md, docs/PLAN.md gates, and RT-safety rules
- [ ] docs/hw-report-template.md captures machine, OS, device, build, commands run, telemetry, verdict
