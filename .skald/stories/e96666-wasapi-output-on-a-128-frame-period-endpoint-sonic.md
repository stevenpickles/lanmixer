---
title: "WASAPI output on a 128-frame-period endpoint (Sonic Studio Virtual Mixer): fill grows about 70 ms/s with about 14 underruns/s"
status: "ready"
rank: 770
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T17:40:55Z"
updated_at: "2026-12-08T21:13:05Z"
---
## Found by

The orchestrator's e89c32 H2 run on A, 2026-12-08 17:37 to 17:38 UTC (logs in the orchestrator's scratchpad `hw-e89c32/h2a-server.log`; the scratchpad may be cleared). The server follows the default device and reopened on "Speakers (Sonic Studio Virtual Mixer)", 21 ms away, with: `period_frames=128 buffer_frames=280 init=IAudioClient3 at the minimum period (128) mmcss=ok`. Realtek, before and after, opens at 480 frames and streams cleanly.

## What the log shows

1 Hz telemetry for the one mock client (997 Hz, -40 dBFS, +100 ppm), from the reopen:

* At +0.3 s the slot is Priming, with fill 32.4 ms and target 23.6 ms.
* From then on, fill grows by about 60 to 90 ms each second: 92 ms at +1.3 s, 221 ms at +3.3 s, 762 ms at +11.3 s, 1480 ms at +25 s.
* `underrun` rises by about 14 each second (7, 22, 36, ... 364), with `rebuffers` 0 and `reacq` 0.
* The state cycles between priming, concealing and stalled, and is streaming only briefly.
* `delta_ppm` stays pinned at +2000.
* After the switch back to Realtek, the fill is back at 30.9 ms within 0.7 s and Streaming, with no further underruns.

The jitter buffer fills while the render path counts underruns. So the render side consumes far less than 48 kHz on this endpoint, or it pulls in a way that the PLC reads as an underrun every few blocks, while the network side keeps delivering. Not yet known: whether the cause is the 128-frame period with lanmixer's render block, the virtual endpoint's own clock or event cadence, or the buffer of 280 frames.

## Requirements (to be set at Gate 1)

* Reproduce with `output_device = "Sonic Studio"` named, which changes no default and is agent-runnable. Record the render callback cadence and the frames written per event against the device clock.
* Name the cause: the lanmixer render path at small periods, or the endpoint.
* If it is lanmixer, fix it with a test at a 128-frame period, for example in the WASAPI hardware tests or a mock host with that period. If it is the endpoint, document the limit and, if the evidence supports it, refuse or warn at open.
* Check whether other devices with small minimum periods are affected; machine C is next weekend.

* Baseline (from e89c32's Gate 2): run dev with `output_device` naming Sonic Studio directly, so the fault is confirmed as the 128-frame path and not specific to reopening from a 480-frame device. Use a scratch `state_dir`.

## [orchestrator] 2026-12-08 21:13 UTC · hardware-report
H1 re-run by the orchestrator after 3a7416d (e96666 head b40be86, 2026-12-08), LANMIXER_HW_DAC="Sonic Studio": wasapi_hw_dac_by_name_renders_silence passed; period_frames 480, init "IAudioClient at the default period (480; minimum 128 refused: it consumed 63855 frames/s at 48000 Hz)", 500 calls, mean interval 10.002 ms against 10.000 ms. No device setting changed; the test writes silence to the named endpoint only.
