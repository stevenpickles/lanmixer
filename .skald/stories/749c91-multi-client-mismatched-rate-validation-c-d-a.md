---
title: "Multi-client mismatched-rate validation (C + D → A)"
status: "ready"
rank: 370
tags: ["epic:m3-linux", "hw:linux-d", "hw:win-a", "hw:win-c", "owner:human", "release:0.3.0"]
blocked_by: ["7793e1", "907c1a"]
created_at: "2026-12-01T15:03:22Z"
updated_at: "2026-12-01T15:09:47Z"
---
## Requirements

SPEC §7 M3 verification: 44.1k + 48k into a 96k DAC, gain/mute, limiter on two 0 dBFS
signals, graceful client sleep/disconnect.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Concurrent streams with zero underruns for 1 h
- [ ] Limiter engages without clipping
- [ ] Client sleep fades out cleanly
