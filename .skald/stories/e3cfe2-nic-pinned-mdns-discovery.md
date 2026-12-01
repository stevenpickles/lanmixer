---
title: "NIC-pinned mDNS discovery"
status: "ready"
rank: 420
tags: ["epic:m5-ui", "model:sonnet", "release:1.0.0"]
blocked_by: ["7793e1"]
created_at: "2026-12-01T15:03:23Z"
updated_at: "2026-12-01T15:07:00Z"
---
## Requirements

server_addr = "auto" via mdns-sd, advertising/browsing only on the bind_ip interface.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] Discovery works on the 10 GbE NIC and never on other interfaces
