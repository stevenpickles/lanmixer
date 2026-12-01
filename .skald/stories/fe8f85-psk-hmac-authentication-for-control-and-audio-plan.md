---
title: "PSK/HMAC authentication for control and audio planes"
status: "ready"
rank: 460
tags: ["epic:post-1.0", "model:opus"]
blocked_by: []
created_at: "2026-12-01T15:03:23Z"
updated_at: "2026-12-01T15:07:02Z"
---
## Requirements

Optional pre-shared key authenticating control sessions and HMAC on UDP packets for
untrusted-LAN deployments.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Design reviewed by Fable before implementation
