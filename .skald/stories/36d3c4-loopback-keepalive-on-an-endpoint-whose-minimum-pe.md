---
title: "Loopback keepalive on an endpoint whose minimum period over-consumes (Sonic Studio): measure, then reuse the e96666 period check"
status: "ready"
rank: 780
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["e96666"]
created_at: "2026-12-08T20:34:23Z"
updated_at: "2026-12-08T20:34:23Z"
---
## Requirements

## Found by

Gate 1 of e96666 (2026-12-08). On A, "Speakers (Sonic Studio Virtual Mixer)" advertises a minimum engine period of 128 frames, and a render stream opened at that period has frames taken at 64,000 per second (a 128-frame packet every 2 ms) while the endpoint plays at 48 kHz (S1 probe, 10 s: +333,333 ppm against the wake time, `IAudioClock::GetPosition` −28 ppm). At the default period (480) the same endpoint is at −1 ppm. e96666 adds a consumption check and a default-period fallback to the server's playback open only.

The loopback capture's silent keepalive (`crates/lanmixer-audio/src/win_capture.rs`, thread `lanmixer-wasapi-keepalive`) opens its render stream through the same `init_shared_event`, at the minimum period (SPEC §6.2), and the loopback packet size follows the keepalive's period. What a client captures from such an endpoint is not measured: the packets may arrive at 128 frames per 2 ms (64,000 frames/s on a 48 kHz stream), which the packetizer and the server's arrival DLL (±1000 ppm) cannot carry.

## Requirements

1. Measure first, on A, agent-only, naming the endpoint directly (no default or device setting changed):
   * `LANMIXER_HW_DAC="Sonic Studio"` with the `wasapi_hw_loopback_*` hardware tests in `win_capture.rs` (they print callbacks and frames per second), on dev after e96666 is merged.
   * A local client with `capture_mode = "loopback"`, `capture_device = "Sonic Studio"` against a server on the WAV backend or on Realtek, 60 s, scratch `state_dir`: the client's frames per second, the server's `lost`, `late`, `overrun`, `underrun` and `delta_ppm`.
2. If the capture runs at the nominal rate, record the numbers in SPEC §6.2 and close with no code change.
3. If it does not, make the keepalive use the same consumption check and default-period fallback as the playback open of e96666 (reuse its functions in `wasapi_core`; no second copy), report the fallback in `KeepaliveInfo` and the client's open log, and update SPEC §6.2.

## Acceptance

- [ ] The two measurements of requirement 1 are in a hardware-report note, with the open lines.
- [ ] Either: SPEC §6.2 records that loopback on this endpoint runs at the nominal rate, and no code changes.
- [ ] Or: with the fix, the 60 s client run shows `lost`, `late`, `overrun` and `underrun` 0 on the server from 15 s on, `delta_ppm` within ±30 of the capture clock's offset, and the keepalive open line names the fallback; the `wasapi_hw_loopback_*` tests pass with `LANMIXER_HW_DAC="Sonic Studio"`; unit tests cover the keepalive's use of the check with the fake device; CI green.
