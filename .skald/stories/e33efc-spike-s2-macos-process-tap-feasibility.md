---
title: "Spike S2: macOS Process Tap feasibility"
status: "ready"
rank: 70
tags: ["epic:spikes", "hw:mac-b", "model:opus", "release:0.4.0"]
blocked_by: ["2c441c"]
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-02T03:01:57Z"
---
## Requirements

Prove capture of system audio via AudioHardwareCreateProcessTap + aggregate device from
Rust. Determine: CLI binary with embedded __info_plist vs .app bundle; ad-hoc signing needs;
TCC behavior launched from Terminal vs launchd; how to detect permission denial (silent
zeros); tap stream format; mutedWhenTapped behavior.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Minimal Rust prototype captures system audio to a WAV on macOS 14.2+
- [ ] Packaging decision (single binary vs bundle) with evidence recorded as a decision note
- [ ] TCC behavior under Terminal and launchd documented
- [ ] Denial-detection approach identified
- [ ] Impact on release workflow noted for the release story

## [steven] 2026-12-02 03:01 UTC · decision
Human decision 2026-12-01: 0.1.0 is Windows-only. S2 (macOS Process Tap) moves to 0.4.0 (M4); still gates 7fcbfa.
