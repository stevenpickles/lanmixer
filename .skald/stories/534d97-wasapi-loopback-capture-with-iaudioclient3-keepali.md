---
title: "WASAPI loopback capture with IAudioClient3 keepalive"
status: "ready"
rank: 290
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-04T15:56:56Z"
---
## Requirements

Fast-path 0.2.0 scope (human decision 2026-12-04): the smallest client change that sends C's system audio. Absorbs c2320d (client wiring).

`client.capture_mode = "loopback"` captures the endpoint named by `client.capture_device` ("default" or a friendly-name substring) with event-driven WASAPI loopback, plus the mandatory silent IAudioClient3 render keepalive (SPEC §6.2: without it loopback stalls when nothing plays). Float mix format only, 1 or 2 channels at a rate the server accepts; refuse anything else with a clear error naming the format. The SPEC §4.C downmix of more than 2 channels and the 5 s retry on an unsupported rate are 0.2.1 (fc1f21). The callback pushes to the existing SPSC capture ring and wakes the sender, exactly like the mock source; hello carries the keepalive-on packet size as `capture_block_frames`. `capture_mode = "auto"` (the default, SPEC §3.3) resolves to loopback on Windows. CLI `capture_mode = "loopback"` runs end to end against the existing client runtime (handshake, sender, reconnect with backoff).

Out of scope (0.2.1): default-device change, capture re-init and FormatUpdate (SPEC §6.2; fc1f21), virtual-endpoint conveniences beyond name matching, `--list-devices`.

Inputs: SPEC §6.2 and the C report on 9ccfe2 (archived) and the context notes on this story from 29fca1. Computer C's pre-merge smoke is run by the human (as for S1).

## Acceptance

- [ ] No stall when nothing plays on C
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

## [claude] 2026-12-04 15:56 UTC · decision
Human decision 2026-12-04 (see the decision note on 9e27ae): fast-path 0.2.0. Requirements rescoped; c2320d (client wiring) is absorbed into this story; default-device change and FormatUpdate move to 0.2.1. Acceptance is rewritten at Gate 1.
