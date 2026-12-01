---
title: "CI matrix workflow"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "sonnet-ci"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:38:57Z"
---
## Requirements

GitHub Actions workflow on windows-latest, macos-latest, ubuntu-latest running fmt, clippy,
test, doc and cargo-deny. Linux installs libpipewire-0.3-dev and clang.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Three-OS matrix runs fmt --check, clippy -D warnings, test, doc -D warnings, deny
- [ ] Triggers on PRs to dev and main and on pushes to dev/main
- [ ] Cargo caching; full run under 15 minutes
- [ ] A deliberately failing lint was shown to fail CI (link the run in a note)
- [ ] Required-check job names are stable and listed in CONTRIBUTING
