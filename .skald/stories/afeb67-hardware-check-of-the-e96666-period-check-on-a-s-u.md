---
title: "Hardware check of the e96666 period check on A's USB DAC (minimum 336) and one open line on C"
status: "ready"
rank: 790
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet"]
blocked_by: ["e96666"]
created_at: "2026-12-08T20:34:24Z"
updated_at: "2026-12-08T20:58:49Z"
---
## Found by

Gate 1 of e96666 (2026-12-08). e96666 adds a consumption check to the server's WASAPI playback open: a stream opened below the engine's default period is measured for 200 ms, and an endpoint that takes frames more than 10 % too fast is reopened at the default period. On A it could be run only on Sonic Studio (minimum 128, faulty) and Realtek (minimum = default = 480, never checked). A's USB DAC ("Mesh Card", minimum 336, default 480) was not connected that day; S1 (`f69926`) measured it healthy at 336 (wake interval p99 7.3 ms).

## Requirements

Hardware run only; no code change expected.

1. **Human step:** connect A's USB DAC, or say that it stays away (then close this story with that note).
2. Agent, on A, naming the DAC directly (no default or device setting changed, scratch `state_dir`):
   * `LANMIXER_HW_DAC=<DAC name> cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw`.
   * A server with `output_device` naming the DAC and one local mock client (997 Hz, −40 dBFS, +100 ppm), 60 s.
3. On C, at the next session there: the server or selftest open line of one run, to confirm no check runs (every endpoint on C has minimum = default = 480).
4. If the DAC falls back to the default period, or the check fails there, file a story with the measured rate; do not fix here.

## Acceptance

- [ ] A's DAC opens with `period_frames=336` and `init=IAudioClient3 at the minimum period (336)`, with no fallback warning, in the hardware test and in the server run; the measured open duration is recorded.
- [ ] The 60 s server run has `underrun`, `rebuffers`, `reacquires` and `render_faults` 0, `state=streaming` and `|fill_ms − target_ms|` ≤ 1.0 from 15 s on.
- [ ] SPEC §6.1's measured notes get the DAC's check result (the measured rate at 336) and open duration.
- [ ] Loopback on the DAC (moved from 36d3c4 H2): `LANMIXER_HW_LOOPBACK="Mesh Card" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_loopback` passes (all three tests) with `period_frames: 336`, `keepalive.period_frames: 336`, `keepalive.refused_period: None`; the keepalive open duration is recorded, and SPEC §6.2's "not yet measured, afeb67" notes are replaced with the measured values.
- [ ] C: one open line recorded, period 480, no check (may be ticked at the next C session; does not block anything).

## [orchestrator] 2026-12-08 20:58 UTC · decision
From e96666's Gate 2 (finding 5): if another client holds the engine at the small period, the fallback `IAudioClient::Initialize` stream may also run fast, giving `DeviceRate` on every 1 s retry until that client leaves. It is unmeasured; check it here if a device and a holding client are available.
