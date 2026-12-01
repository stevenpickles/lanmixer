---
title: "Spike S1: WASAPI latency probe"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "hw:win-a", "hw:win-c", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "opus-s1"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-01T15:50:29Z"
---
## Requirements

Throwaway probe binary (spikes/, not shipped) that measures on real hardware: shared-mode
engine periods (GetSharedModeEnginePeriod) of the USB DAC and of C's endpoint; loopback chunk
sizes with and without a silent IAudioClient3 render keepalive; whether endpoint volume/mute
affects loopback data; callback jitter histogram. Output decides the latency headline and
buffer-target defaults (PLAN §6.1, §6.5).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Probe builds and runs on A and C; raw output attached as hw reports
- [ ] Findings note states: min/default periods, loopback chunk size with/without keepalive, volume effect, jitter p50/p99
- [ ] Recommendation for latency headline N and default buffer target recorded as a decision note
