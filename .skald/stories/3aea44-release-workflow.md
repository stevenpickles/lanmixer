---
title: "Release workflow"
status: "backlog"
rank: 100
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["01a000", "e33efc"]
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:03:18Z"
---
## Requirements

Tag-triggered GitHub workflow building per-OS binaries with checksums and release notes
from `skald release`. 0.1.0 is tag-only (no binaries); artifacts start at 0.2.0.
macOS packaging follows S2.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] v* tag builds Windows, macOS, Linux artifacts with SHA-256 checksums
- [ ] Release notes generated from skald release changelog
- [ ] workflow_dispatch dry-run; nothing published on non-tag builds
- [ ] macOS packaging matches S2 decision
- [ ] Release process documented in CONTRIBUTING
