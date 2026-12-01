---
title: "macOS signing and notarization"
status: "ready"
rank: 390
tags: ["epic:m4-macos", "model:sonnet", "release:0.4.0"]
blocked_by: ["3aea44", "7fcbfa"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-01T15:06:59Z"
---
## Requirements

Signing/notarization (or ad-hoc) pipeline per S2 packaging decision.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Released macOS artifact launches and obtains audio-capture permission
