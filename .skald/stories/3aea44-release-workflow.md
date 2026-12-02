---
title: "Release workflow"
status: "ready"
rank: 100
tags: ["epic:m0-project", "model:sonnet", "release:0.1.0"]
blocked_by: ["01a000"]
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-02T03:01:58Z"
---
## Requirements

Tag-triggered GitHub workflow building per-OS binaries with checksums and release notes
from `skald release`. 0.1.0 is tag-only: the workflow skips artifact builds for v0.1.*; artifacts start at v0.2.0.
macOS packaging follows S2.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] v* tag (≥ v0.2.0) builds Windows, macOS, Linux artifacts with SHA-256 checksums
- [ ] Release notes generated from skald release changelog
- [ ] workflow_dispatch dry-run; nothing published on non-tag builds
- [ ] macOS packaging matches S2 decision
- [ ] Release process documented in CONTRIBUTING

## [steven] 2026-12-02 03:01 UTC · decision
Human decision 2026-12-01: 0.1.0 is Windows-only; no longer blocked by S2 (e33efc). macOS packaging is decided in M4 after S2.
