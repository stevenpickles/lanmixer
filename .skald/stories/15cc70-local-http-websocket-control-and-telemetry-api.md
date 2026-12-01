---
title: "Local HTTP/WebSocket control and telemetry API"
status: "ready"
rank: 430
tags: ["epic:m5-ui", "model:sonnet", "release:1.0.0"]
blocked_by: ["7793e1"]
created_at: "2026-12-01T15:03:23Z"
updated_at: "2026-12-01T15:07:01Z"
---
## Requirements

GET /status, live meters/ppm/RTT over WebSocket, POST /clients/{name}, POST /config/save.
Host/Origin checks and JSON-only content type. Gate 2 must include a security review.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] CSRF and DNS-rebinding requests rejected (tests)
- [ ] Bound to api_bind only
