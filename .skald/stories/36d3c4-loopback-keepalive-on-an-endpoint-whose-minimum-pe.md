---
title: "Loopback keepalive on an endpoint whose minimum period over-consumes (Sonic Studio): measure, then reuse the e96666 period check"
status: "ready"
rank: 780
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["e96666"]
created_at: "2026-12-08T20:34:23Z"
updated_at: "2026-12-08T21:51:37Z"
---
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

## [opus-worker] 2026-12-08 21:45 UTC
Measured during 95f520 H1 (hw:win-a, 2026-12-08, commit d41cada, release; orchestrator-run under the human's Q1 answer on 95f520). A loopback client with `capture_device = "default"` followed the default to Speakers (Sonic Studio Virtual Mixer) and captured it for 25.7 s (21:42:32.511Z to 21:42:58.196Z); server on the WAV backend at 48 kHz, 1 ms packets, nothing playing (keepalive silence only).

* Open line: capture_block_frames=128, buffer_frames=4800, keepalive_period_frames=128, keepalive_buffer_frames=280, keepalive_init=IAudioClient3 (the keepalive at the endpoint's minimum period).
* Captured rate, estimated: the client sent 90,917 datagrams in its 78.17 s session; the 52.47 s on Realtek at 1,000 datagrams/s (arm b measured 999.8/s) leave about 38,450 datagrams in the 25.7 s leg, 1,496/s; a 128-frame block splits into 3 datagrams at 1 ms (48+48+32), so about 63,800 frames/s, +33 % over 48 kHz. This matches e96666's render-side 64,000 frames/s at 128 frames: the loopback delivers what the over-consuming render engine consumes.
* Server slot (one row per second): fill rose 44.5 -> 98.8 -> 150 -> 422 -> 686 -> 912 ms in the first 5 s, then swung between -1334 and +912 ms for the rest of the leg; lost 0 -> 79 -> 847 -> ... -> 4858 at the end; late 0; underrun 0; delta_ppm -23 .. +32 (the loop cannot absorb +33 %).
* Back on Realtek (480 frames) the slot was Streaming at 44.5 ms within 1.3 s, no underrun in the last 15 s.
Logs: session scratchpad `hw-95f520/h1a-client.log`, `h1a-server.log`.

## [orchestrator] 2026-12-08 21:51 UTC · decision
From 95f520's Gate 2 (finding 6): the 63,800 frames/s estimate for the loopback on Sonic Studio at 128 frames assumes 3 datagrams per 128-frame block (48+48+32). With plain 48-frame datagrams the same count (about 1,496/s) would be about 71,800 frames/s. Measure the capture rate directly here. Also during that leg the server counted rebuffers 0 to 3 and restarts 0 to 5 (h1a-server.log).
