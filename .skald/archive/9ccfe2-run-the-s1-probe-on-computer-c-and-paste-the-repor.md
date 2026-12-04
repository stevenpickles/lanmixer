---
title: "Run the S1 probe on Computer C and paste the report"
status: "done"
rank: 460
tags: ["epic:spikes", "hw:win-c", "owner:human", "release:0.1.0"]
blocked_by: ["6eb280", "b09243", "f69926"]
released: "0.1.0"
created_at: "2026-12-01T15:53:38Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Follow `spikes/s1-wasapi-probe/RUN-ON-C.md` (delivered by f69926) on Computer C, the Windows client: run the probe (including the interactive volume/mute phase), then paste the generated report into a Skald note on this story using the docs/hw-report-template.md header.

## Acceptance

- [x] Probe report from C pasted as a note (hw:win-c), including loopback matrix and volume/mute phase

## [claude] 2026-12-04 14:10 UTC · context
S1 probe report from Computer C. The human ran it on 2026-12-04 per RUN-ON-C.md, with a local agent assisting, and pasted it into the orchestrator session. The header and every measurement table below are verbatim. Condensed: the endpoint list repeated in the `all` and `loopback` reports (identical to `list`), and the per-step detail lines of the `volume` report (kept: inter-packet p50/p99/max and the summary table; dropped: min, mean, sd and p99.9). The full .md reports and raw CSVs stay on Computer C in C:\s1.

Machine (hw:* tag):     hw:win-c
OS and build:           Windows 10.0 build 26300 (Windows 11 Pro)
Audio device:           [3] Speakers (3- SoundWire Speakers) (default); driver: Microsoft "SoundWire Speakers" on Intel SoundWire ACX streaming (SDW - Speaker)
Audio format:           48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32; engine periods default/min 480/480 frames (10/10 ms)
lanmixer commit:        8565ced Merge PR #82: SPEC accuracy sweep for 0.1.0 (839bba)
Commands run:           s1-wasapi-probe.exe --label win-c list
                        s1-wasapi-probe.exe --label win-c all --signal silent
                        s1-wasapi-probe.exe --label win-c loopback --signal playing
                        s1-wasapi-probe.exe --label win-c volume --tone
Duration:               about 4 min of probe runs (list <0.1, all 2.7, loopback 0.7, volume 0.8)

Telemetry
  Underruns:            n/a (probe)
  Overruns:             n/a (probe)
  Buffer fill:          n/a (probe)
  Trim (ppm):           ≈ -1 ±1
  Added latency:        n/a (probe)

Verdict:                PASS
Notes:                  All four runs completed; no errors, no wait timeouts, no Ctrl+C, no NO TONE PLAYED, no glitches heard.
                        Engine period is fixed at 480 frames on every endpoint (min = default = max = 480), so the
                        "min period" render ran at 480 frames and keepalive-on loopback chunks are 480, not 336 as on A.
                        Silent loopback with keepalive off stalled (0 packets in 20 s); keepalive on gave steady 480-frame packets.
                        Volume/mute: loopback RMS stayed at -43.0 dBFS (tone only) through a -16.94 dB endpoint change and
                        through mute, i.e. loopback on C is captured before endpoint volume and mute.
                        The volume step was run twice: the first attempt had music playing by mistake and was discarded
                        (kept locally, not included); the report below is the clean tone-only retest.
                        DATA_DISCONTINUITY 1 appears once per stream that captured data (first packet).

===== s1-win-c-list-20261204T133141Z.md =====

# S1 WASAPI probe report (win-c, `list`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261204T133141Z
- OS: Windows 10.0 build 26300
- endpoint under test: [3] Speakers (3- SoundWire Speakers) (default)
- command line: `s1-wasapi-probe.exe --label win-c list`

## Endpoints

### Endpoint 0: Headphones (5- Shure MV7)

- id: `{0.0.0.00000000}.{28b8a14e-de55-4f0d-8f57-59516c04ff95}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 1: DELL U2720Q (HD Audio Driver for Display Audio)

- id: `{0.0.0.00000000}.{530a1790-5f65-46df-a75d-3e0fd583a72c}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 2: DELL U3225QE (2- HD Audio Driver for Display Audio)

- id: `{0.0.0.00000000}.{5fd3a9c0-edc2-4569-83ea-7f36985c160d}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 3 (default): Speakers (3- SoundWire Speakers)

- id: `{0.0.0.00000000}.{7648bad4-a031-44ed-9029-67c2289481f5}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

===== s1-win-c-all-20261204T133213Z.md =====

# S1 WASAPI probe report (win-c, `all`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261204T133213Z
- OS: Windows 10.0 build 26300
- endpoint under test: [3] Speakers (3- SoundWire Speakers) (default)
- command line: `s1-wasapi-probe.exe --label win-c all --signal silent`

## Endpoints

(Endpoint list identical to the `list` report above: endpoints 0-3 all 48000 Hz F32 stereo; GetDevicePeriod default 10.000 ms, min 3.000 ms; GetSharedModeEnginePeriod default/fundamental/min/max all 480 frames (10.000 ms); current 480 frames.)

## Render timing (silence, AUDCLNT_BUFFERFLAGS_SILENT)

> before render min: engine period 480 frames (default 480)

### Render, min period (silence)

- init: IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 480 frames)
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- period used: 480 frames (10.000 ms); wait timeout 20 ms
- post-init GetBufferSize: 1056 frames (22.000 ms)
- post-init GetStreamLatency: 0.000 ms
- post-init GetCurrentSharedModeEnginePeriod: 480 frames (10.000 ms)
- IAudioClock frequency: 384000 Hz; MMCSS: Pro Audio (ok)
- run: 59.6 s, 5964 wakes (0 timed out), first 1 s excluded from stats
- inter-wake interval: n=5862 min=9166.4 p50=10000.2 p99=10165.4 p99.9=10320.5 max=10855.4 mean=10000.0 sd=65.7 us
- frames written per wake: min 480 / mode 480 / max 480; padding at wake min 576 / max 576

Inter-wake histogram:

| deviation from 10000 us | count | % |
| :--- | ---: | ---: |
| < -2000 | 0 | 0.00 |
| [-2000, -1000) | 0 | 0.00 |
| [-1000, -500) | 1 | 0.02 |
| [-500, -250) | 11 | 0.19 |
| [-250, -100) | 309 | 5.27 |
| [-100, -50) | 727 | 12.40 |
| [-50, 50) | 3766 | 64.24 |
| [50, 100) | 731 | 12.47 |
| [100, 250) | 306 | 5.22 |
| [250, 500) | 9 | 0.15 |
| [500, 1000) | 2 | 0.03 |
| [1000, 2000) | 0 | 0.00 |
| >= 2000 | 0 | 0.00 |

OI-3 timestamp quality (residuals against a linear fit t = a + b*frames):

| series | n | rms us | p99 abs us | max abs us | rate vs nominal ppm |
| :--- | ---: | ---: | ---: | ---: | ---: |
| (a) QPC at wake vs frames consumed | 5863 | 48.6 | 160.1 | 833.3 | ≈ -0 ±1 |
| (b) IAudioClock::GetPosition vs its QPC stamp | 5863 | 22.3 | 70.8 | 828.5 | ≈ -1 ±1 |

- wake QPC minus GetPosition QPC stamp: n=5863 min=-182.7 p50=-7.1 p99=-2.4 p99.9=-1.3 max=-1.1 mean=-7.3 sd=3.5 us
- GetPosition frames minus frames consumed (padding view): n=5863 min=-479.0 p50=-473.0 p99=-465.0 p99.9=-459.0 max=-455.0 mean=-472.5 sd=2.2 frames

- raw CSV: `s1-win-c-all-20261204T133213Z-render-min.csv`

> before render default: engine period 480 frames (default 480)

### Render, default period (silence)

- init: IAudioClient::Initialize(SHARED, EVENTCALLBACK, default period)
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- period used: 480 frames (10.000 ms); wait timeout 20 ms
- post-init GetBufferSize: 1056 frames (22.000 ms)
- post-init GetStreamLatency: 0.000 ms
- post-init GetCurrentSharedModeEnginePeriod: 480 frames (10.000 ms)
- IAudioClock frequency: 384000 Hz; MMCSS: Pro Audio (ok)
- run: 59.7 s, 5971 wakes (0 timed out), first 1 s excluded from stats
- inter-wake interval: n=5869 min=9557.6 p50=10001.0 p99=10172.0 p99.9=10325.7 max=10385.6 mean=10000.0 sd=64.7 us
- frames written per wake: min 480 / mode 480 / max 480; padding at wake min 576 / max 576

Inter-wake histogram:

| deviation from 10000 us | count | % |
| :--- | ---: | ---: |
| < -2000 | 0 | 0.00 |
| [-2000, -1000) | 0 | 0.00 |
| [-1000, -500) | 0 | 0.00 |
| [-500, -250) | 14 | 0.24 |
| [-250, -100) | 293 | 4.99 |
| [-100, -50) | 680 | 11.59 |
| [-50, 50) | 3905 | 66.54 |
| [50, 100) | 683 | 11.64 |
| [100, 250) | 278 | 4.74 |
| [250, 500) | 16 | 0.27 |
| [500, 1000) | 0 | 0.00 |
| [1000, 2000) | 0 | 0.00 |
| >= 2000 | 0 | 0.00 |

OI-3 timestamp quality (residuals against a linear fit t = a + b*frames):

| series | n | rms us | p99 abs us | max abs us | rate vs nominal ppm |
| :--- | ---: | ---: | ---: | ---: | ---: |
| (a) QPC at wake vs frames consumed | 5870 | 49.4 | 176.2 | 370.0 | ≈ -1 ±1 |
| (b) IAudioClock::GetPosition vs its QPC stamp | 5870 | 21.5 | 94.1 | 381.9 | ≈ -1 ±1 |

- wake QPC minus GetPosition QPC stamp: n=5870 min=-140.6 p50=-8.5 p99=-2.9 p99.9=-2.0 max=-1.3 mean=-8.8 sd=3.6 us
- GetPosition frames minus frames consumed (padding view): n=5870 min=-478.0 p50=-473.0 p99=-465.0 p99.9=-460.0 max=-454.0 mean=-472.5 sd=2.2 frames

- raw CSV: `s1-win-c-all-20261204T133213Z-render-default.csv`

## Loopback matrix

> before loopback keepalive off: engine period 480 frames (default 480)

### Loopback, keepalive off

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: OFF
- endpoint volume (read-only): scalar 0.400, -13.88 dB, mute false
- declared signal: silent
- run 20.1 s: 0 packets, 0 frames (0.0% of wall-clock frames)
- frames per GetBuffer: min 0 / mode 0 (0.000 ms) / max 0
- frame-count distribution (top 8, frames x packets): 
- flags: SILENT 0, DATA_DISCONTINUITY 0, TIMESTAMP_ERROR 0, other 0
- events 0 (wait timeouts at 100 ms: 184); events per 10 s window: [0, 0]; packets per window: [0, 0]
- stall check: longest gap without a packet 20074.6 ms; gaps > 100 ms: 1
- inter-packet interval, packet QPC stamps: n=0 min=0.0 p50=0.0 p99=0.0 p99.9=0.0 max=0.0 mean=0.0 sd=0.0 us
- inter-packet interval, QPC at GetBuffer: n=0 min=0.0 p50=0.0 p99=0.0 p99.9=0.0 max=0.0 mean=0.0 sd=0.0 us
- level: RMS -inf dBFS, peak -inf dBFS -> observed: no data (stalled)
- raw CSV: `s1-win-c-all-20261204T133213Z-loopback-ka-off.csv`

> before loopback keepalive on: engine period 480 frames (default 480)

### Loopback, keepalive on

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: ON, 480 frames (10.000 ms), IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 480 frames)
- engine period with keepalive running: 480 frames
- endpoint volume (read-only): scalar 0.400, -13.88 dB, mute false
- declared signal: silent
- run 20.0 s: 2001 packets, 960480 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 480 / mode 480 (10.000 ms) / max 480
- frame-count distribution (top 8, frames x packets): 480x2001
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2001 (wait timeouts at 100 ms: 0); events per 10 s window: [1000, 1001]; packets per window: [1000, 1001]
- stall check: longest gap without a packet 10.4 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2000 min=9860.9 p50=10000.4 p99=10036.8 p99.9=10118.8 max=10138.9 mean=10000.0 sd=15.6 us
- inter-packet interval, QPC at GetBuffer: n=2000 min=9652.9 p50=10000.5 p99=10145.9 p99.9=10292.7 max=10386.9 mean=10000.0 sd=57.0 us
- level: RMS -inf dBFS, peak -inf dBFS -> observed: digital silence
- raw CSV: `s1-win-c-all-20261204T133213Z-loopback-ka-on.csv`

## Summary

| render | period ms | buffer ms | stream latency ms | wake p50 us | p99 us | max us | timeouts | OI-3 wake rms us | OI-3 clock rms us |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| min | 10.000 | 22.000 | 0.000 | 10000.2 | 10165.4 | 10855.4 | 0 | 48.6 | 22.3 |
| default | 10.000 | 22.000 | 0.000 | 10001.0 | 10172.0 | 10385.6 | 0 | 49.4 | 21.5 |

| loopback (silent) | frames min/mode/max | events per 10 s | longest gap ms | inter-packet p99 us | RMS dBFS | observed |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- |
| keepalive off | 0/0/0 | [0, 0] | 20074.6 | 0.0 | -inf | no data (stalled) |
| keepalive on | 480/480/480 | [1000, 1001] | 10.4 | 10036.8 | -inf | digital silence |

===== s1-win-c-loopback-20261204T133655Z.md =====

# S1 WASAPI probe report (win-c, `loopback`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261204T133655Z
- OS: Windows 10.0 build 26300
- endpoint under test: [3] Speakers (3- SoundWire Speakers) (default)
- command line: `s1-wasapi-probe.exe --label win-c loopback --signal playing`

## Endpoint

(Endpoint 3 (default): Speakers (3- SoundWire Speakers), as in the `list` report.)

## Loopback matrix

> before loopback keepalive off: engine period 480 frames (default 480)

### Loopback, keepalive off

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: OFF
- endpoint volume (read-only): scalar 0.400, -13.88 dB, mute false
- declared signal: playing
- run 20.0 s: 2001 packets, 960480 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 480 / mode 480 (10.000 ms) / max 480
- frame-count distribution (top 8, frames x packets): 480x2001
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2001 (wait timeouts at 100 ms: 0); events per 10 s window: [1000, 1001]; packets per window: [1000, 1001]
- stall check: longest gap without a packet 10.4 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2000 min=9664.2 p50=9999.9 p99=10069.1 p99.9=10167.2 max=10326.6 mean=10000.0 sd=23.5 us
- inter-packet interval, QPC at GetBuffer: n=2000 min=9448.7 p50=9999.9 p99=10166.3 p99.9=10332.1 max=10365.2 mean=10000.0 sd=62.7 us
- level: RMS -31.3 dBFS, peak -14.6 dBFS -> observed: signal present
- raw CSV: `s1-win-c-loopback-20261204T133655Z-loopback-ka-off.csv`

> before loopback keepalive on: engine period 480 frames (default 480)

### Loopback, keepalive on

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: ON, 480 frames (10.000 ms), IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 480 frames)
- engine period with keepalive running: 480 frames
- endpoint volume (read-only): scalar 0.400, -13.88 dB, mute false
- declared signal: playing
- run 20.0 s: 2001 packets, 960480 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 480 / mode 480 (10.000 ms) / max 480
- frame-count distribution (top 8, frames x packets): 480x2001
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2001 (wait timeouts at 100 ms: 0); events per 10 s window: [1000, 1001]; packets per window: [1000, 1001]
- stall check: longest gap without a packet 10.8 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2000 min=9593.2 p50=10000.2 p99=10037.5 p99.9=10203.0 max=10408.9 mean=10000.0 sd=21.8 us
- inter-packet interval, QPC at GetBuffer: n=2000 min=9232.8 p50=10000.7 p99=10141.2 p99.9=10505.2 max=10816.0 mean=10000.0 sd=56.9 us
- level: RMS -30.6 dBFS, peak -13.4 dBFS -> observed: signal present
- raw CSV: `s1-win-c-loopback-20261204T133655Z-loopback-ka-on.csv`

## Summary

| loopback (playing) | frames min/mode/max | events per 10 s | longest gap ms | inter-packet p99 us | RMS dBFS | observed |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- |
| keepalive off | 480/480/480 | [1000, 1001] | 10.4 | 10069.1 | -31.3 | signal present |
| keepalive on | 480/480/480 | [1000, 1001] | 10.8 | 10037.5 | -30.6 | signal present |

===== s1-win-c-volume-20261204T140354Z.md =====

# S1 WASAPI probe report (win-c, `volume`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261204T140354Z
- OS: Windows 10.0 build 26300
- endpoint under test: [3] Speakers (3- SoundWire Speakers) (default)
- command line: `s1-wasapi-probe.exe --label win-c volume --tone`

## Volume / mute phase (interactive)

- signal: probe test tone; keepalive ON; 5 s capture per step
- every step: event-driven capture, 4800-frame capture buffer, keepalive ON at 480 frames, test tone ON (IAudioClient::Initialize SHARED default period), 5.0 s run, 501 packets, 240480 frames (100.0%), frames per GetBuffer 480/480/480, flags SILENT 0 / DATA_DISCONTINUITY 1 / TIMESTAMP_ERROR 0, 0 wait timeouts, longest gap 10.2-10.3 ms, 0 gaps > 100 ms, observed: signal present

| step | packet QPC inter-packet p50 / p99 / max us | GetBuffer QPC inter-packet p99 / max us |
| :--- | :--- | :--- |
| level-1 | 10000.7 / 10025.8 / 10133.6 | 10117.2 / 10195.8 |
| level-2 | 10000.2 / 10037.1 / 10102.3 | 10133.8 / 10245.6 |
| mute | 9999.7 / 10038.3 / 10233.5 | 10151.8 / 10202.7 |
| unmuted | 9999.7 / 10073.9 / 10251.7 | 10183.3 / 10300.2 |

### Volume / mute summary

| step | endpoint scalar | endpoint dB | mute | loopback RMS dBFS | peak dBFS | d(RMS) vs step 1 dB | d(endpoint) vs step 1 dB |
| :--- | ---: | ---: | :--- | ---: | ---: | ---: | ---: |
| level-1 | 0.400 | -13.89 | false | -43.0 | -40.0 | +0.0 | +0.00 |
| level-2 | 0.130 | -30.83 | false | -43.0 | -40.0 | +0.0 | -16.94 |
| mute | 0.130 | -30.83 | true | -43.0 | -40.0 | +0.0 | -16.94 |
| unmuted | 0.130 | -30.83 | false | -43.0 | -40.0 | +0.0 | -16.94 |

Reading: if d(RMS) tracks d(endpoint) and mute gives -inf, loopback is post-volume; if RMS stays constant, loopback is pre-volume. Music level varies, so compare within ~1-2 dB.
