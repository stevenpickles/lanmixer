---
title: "WASAPI loopback capture with IAudioClient3 keepalive"
status: "ready"
rank: 290
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T14:28:16Z"
---
## Requirements

Loopback capture plus silent IAudioClient3 render keepalive (fixes silence stall, shrinks
period). Callback → SPSC ring → sender thread. Virtual endpoint selection (e.g. VB-Cable).
Default-device change triggers FormatUpdate.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

> Coarse story: split and pass Gate 1 (Fable feature review, docs/PLAN.md §3) at claim time, before a worker is spawned.

## Acceptance

- [ ] No stall when nothing plays on C
- [ ] Default-device change handled
- [ ] Pre-merge hw smoke report from C

## [opus-worker] 2026-12-04 14:28 UTC · context
From 29fca1 (S1 fold into SPEC, 2026-12-04), C's values (9ccfe2, hw:win-c), now in SPEC §6.1/§6.2:

- Engine period on C is fixed at 480 frames (default = fundamental = min = max = 480) on every endpoint, so the IAudioClient3 keepalive at the "minimum" period is 480 and does not shrink the loopback period there. Loopback packets are 480 frames (10 ms) with and without the keepalive. (A's DAC: 480 without, 336 with.)
- `client_hello.capture_block_frames` = keepalive-on packet size = 480 on C.
- Loopback on C (SoundWire speakers, one endpoint) is captured before endpoint volume and before mute: RMS constant at −43.0 dBFS through a −16.94 dB change and through mute. Possibly device-dependent. lanmixer does not follow endpoint volume/mute; level is set on the server strip (no client requirement, human decision Q3).
- Stall: keepalive off + nothing playing = 0 packets / 0 events in 20 s (C default endpoint; also A's idle Realtek). Keepalive on = steady 480-frame packets every 10 ms, digital silence on C (−195 dBFS on A's Realtek), not flagged SILENT.
- First packet of each stream carries DATA_DISCONTINUITY (one per stream); the capture path must not treat it as a real gap if that matters for §4.B.4 accounting.
- Event-driven loopback worked on build 26300 (A and C); no polling fallback needed.
- Host-side packet intervals on C (QPC at GetBuffer), keepalive on: p99 ~10.14 ms, max 10.816 ms over the runs. The server-side burst interval C → A was not measured; N = 40 ms (§1.2) holds while server-side observed_burst_ms ≤ 12.0 ms at B = 480.
