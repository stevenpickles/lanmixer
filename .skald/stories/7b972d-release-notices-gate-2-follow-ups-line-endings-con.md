---
title: "Release notices: Gate 2 follow-ups (line endings, CONTRIBUTING dry-run text, tool toolchain)"
status: "ready"
rank: 540
tags: ["epic:m0-project", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T18:12:19Z"
updated_at: "2026-12-06T18:12:19Z"
---
## Requirements

Non-blocking Gate 2 notes from PR #93 (8e59a3, 2026-12-06):
- THIRD-PARTY-NOTICES.txt mixes LF (template) and CRLF (some upstream texts); harmless, normalize if cheap.
- `tracing-core` appears in two MIT blocks (Tokio text and an embedded 2014 text); correct but redundant.
- CONTRIBUTING's older "Dry run" paragraph still says zip and SHA256SUMS only with `--ref dev`; point it at the new notices dry-run paragraph.
- The cargo-about install in the `notices` job uses the runner's unpinned `stable` toolchain; consider pinning it to the repository toolchain.

## Acceptance

To be written at Gate 1.
