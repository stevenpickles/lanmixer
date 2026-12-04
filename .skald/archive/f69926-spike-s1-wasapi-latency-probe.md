---
title: "Spike S1: WASAPI latency probe"
status: "done"
rank: 60
tags: ["epic:spikes", "hw:win-a", "model:opus", "release:0.1.0"]
blocked_by: ["2c441c"]
assignee: "opus-s1"
released: "0.1.0"
created_at: "2026-12-01T15:03:18Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Throwaway probe binary (spikes/, not shipped) that measures on real hardware: shared-mode
engine periods (GetSharedModeEnginePeriod) of the USB DAC and of C's endpoint; loopback chunk
sizes with and without a silent IAudioClient3 render keepalive; whether endpoint volume/mute
affects loopback data; callback jitter histogram. Output decides the latency headline and
buffer-target defaults (PLAN §6.1, §6.5).

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] `spikes/s1-wasapi-probe/` builds in release on A with fmt and clippy clean, every HRESULT checked, and no root `Cargo.toml`, `deny.toml` or SPEC edits
- [x] Probe run on A's USB DAC; raw report attached as a Skald note in hw-report header format (`hw:win-a`)
- [x] Report covers mix format, `GetDevicePeriod` (default/min), `GetSharedModeEnginePeriod` (default/fundamental/min/max frames), and post-init `GetBufferSize`, `GetStreamLatency`, `GetCurrentSharedModeEnginePeriod`
- [x] Render jitter for 60 s at the minimum and at the default period: inter-wake interval p50/p99/max plus histogram
- [x] OI-3 data: QPC-at-wake jitter versus `IAudioClock::GetPosition` (position + its QPC stamp), as residuals against a linear fit
- [x] Loopback matrix {keepalive off/on} × {silent/playing}: frames per `GetBuffer` (min/mode/max), flags, event count per 10 s (stall check), inter-packet jitter
- [x] Volume/mute phase reports loopback RMS at ≥ 2 human-set volume levels and at mute (implemented; run on C)
- [x] A static-CRT x64 release exe and `spikes/s1-wasapi-probe/RUN-ON-C.md` are delivered with exact commands, expected duration and paste-back instructions; the exe is not committed
- [x] Decision note gives provisional N and target defaults derived from §5.6.4 with `H` symbolic, and proposed replacement text for OI-1/2/3, §6.1 and §6.2, marked "pending C"

## Gate 1 decisions (Fable)

1. Location: standalone crate `spikes/s1-wasapi-probe/` with its own empty `[workspace]` table and its own committed `Cargo.lock` (out of root members, root cargo-deny and CI).
2. Dependency: the `windows` crate only, pinned exactly (MIT/Apache).
3. One exe, subcommands `list`, `render`, `loopback`, `all`; default render endpoint unless `--device`; `--label win-a|win-c`.
4. Output: markdown report + CSV next to the exe. Never record hostname or username.
5. Loopback capture event-driven, falling back to polling if init fails; report which was used. Loopback on A allowed as a dry run, labelled non-authoritative.
6. Volume phase is interactive and run on C: prompt the human to change volume/mute; read `IAudioEndpointVolume` read-only.
7. Test signal: opt-in `--tone` at ≤ −40 dBFS with a 50 ms fade, or the human plays music.
8. The worker may run only the silent phases unattended on A.
9. f69926 closes on A's data plus the C kit; it does not wait for C (C's run is a separate owner:human story).

## Safety (hard rules)

- Shared mode only; never exclusive.
- Never set the default device, endpoint or session volume, mute, or the device format.
- The keepalive writes `AUDCLNT_BUFFERFLAGS_SILENT`.
- No admin, registry or network access.
- Total runtime ≤ 5 minutes, clean release on Ctrl+C.

## Out of scope

- Exclusive mode, production backend code in `crates/`, the latency measurement tool, load/stress jitter, editing `hw-report-template.md`, SPEC edits.

## [fable] 2026-12-01 15:53 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance, decisions, safety rules recorded in body. Split: C run is a separate owner:human story; SPEC fold stories created for S1 and S4. hw:win-c removed.

## [opus-s1] 2026-12-01 16:15 UTC
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro (RtlGetVersion: Windows 10.0 build 26300)
Audio device:           Speakers (Mesh Card), USB Audio Class (USB VID_30BE), default render endpoint
Audio format:           48000 Hz, 2 ch, 32-bit float WAVEFORMATEXTENSIBLE (mask 0x3); device period default 10.000 ms / min 3.000 ms; shared engine period default 480 / fundamental 1 / min 336 / max 480 frames
lanmixer commit:        5e86ea7 (spikes/s1-wasapi-probe, windows =0.101.0, static CRT release exe)
Commands run:           s1-wasapi-probe.exe --label win-a list
                        s1-wasapi-probe.exe --label win-a all            (USB DAC; silence-only render + loopback dry run)
                        s1-wasapi-probe.exe --label win-a loopback --device Realtek --signal silent   (idle onboard endpoint, stall check)
Duration:               all: 2 min 51 s; loopback: 1 min (each run < 5 min)

Telemetry
  Underruns:            n/a (probe)
  Overruns:             n/a (probe)
  Buffer fill:          n/a (probe)
  Trim (ppm):           DAC clock vs QPC: +8.3 ppm (GetPosition fit, min period), +7.8 ppm (default period)
  Added latency:        n/a (probe; see decision note for provisional N)

Verdict:                PASS (all silent phases completed on A; nothing audible played; no device setting changed)
Notes:                  
- Render at min period: IAudioClient3 336 frames (7.000 ms); buffer 738 frames (15.375 ms); GetStreamLatency 0 (driver reports 0 in shared mode);
  inter-wake p50 6999.6 / p99 7298.5 / max 7985.0 us; 0 wait timeouts in 60 s.
- Render at default period (IAudioClient::Initialize fallback path): 480 frames (10 ms); buffer 1056 frames (22 ms); p50 9995.4 / p99 10330.9 / max 11339.5 us; 0 timeouts.
- OI-3: IAudioClock::GetPosition + QPC stamp fits a line with rms 41 us / p99 183 us (min) and 82 / 224 us (default);
  QPC-at-wake vs consumed frames: rms 115 / p99 352 us (min), 125 / 396 us (default). Both give the same DAC rate (+8.3..+8.8 ppm vs QPC).
- Engine period lingers: after a 336-frame IAudioClient3 stream closes, the engine stays at 336 frames for ~10 s (settle waited 10.1 s).
  The first `all` run (before the probe waited for this) had a contaminated default-period run; that run is superseded by the one below.
- Loopback dry run on the DAC is NON-AUTHORITATIVE (C is the loopback client) and the human's audio was playing (RMS -18 dBFS),
  so the "silent" cells on the DAC were not measurable. Keepalive off: 480-frame packets every 10 ms; keepalive on: 336-frame packets every 7 ms
  (keepalive pulls the engine, and loopback, to the minimum period). Host-side inter-packet max 12.9 ms (off) / 7.5 ms (on).
- Silence stall reproduced on the idle Realtek endpoint: keepalive off = 0 packets / 0 events in 20 s (stall for the whole run);
  keepalive on = 480-frame packets every 10 ms, 1000 events per 10 s, packets carry near-silence (-195 dBFS, not flagged SILENT).
- Volume/mute phase: implemented (`volume` subcommand), not run on A by rule; it is in RUN-ON-C.md step 4 (story 9ccfe2).
- Ctrl+C path not exercised interactively on A.

===== Raw report 1: s1-win-a-all-20261201T160825Z.md =====

# S1 WASAPI probe report (win-a, `all`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261201T160825Z
- OS: Windows 10.0 build 26300
- endpoint under test: [3] Speakers (Mesh Card) (default)
- command line: `s1-wasapi-probe.exe --label win-a all --out C:\Users\<redacted>\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\s1out`

## Endpoints

### Endpoint 0: Speakers (Sonic Studio Virtual Mixer)

- id: `{0.0.0.00000000}.{2bcfd70c-26c3-4a81-96ed-bda9dabe4739}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 2.667 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 1 (0.021 ms), min 128 (2.667 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 1: Speakers (Realtek(R) Audio)

- id: `{0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 2: DELL U3225QE (NVIDIA High Definition Audio)

- id: `{0.0.0.00000000}.{d9a93ce7-b38b-40c3-8f0b-694caea27437}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

### Endpoint 3 (default): Speakers (Mesh Card)

- id: `{0.0.0.00000000}.{e49f6b66-1d1f-4de1-a737-08514f617923}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 1 (0.021 ms), min 336 (7.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

## Render timing (silence, AUDCLNT_BUFFERFLAGS_SILENT)

> before render min: engine period 480 frames (default 480)

### Render, min period (silence)

- init: IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 336 frames)
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- period used: 336 frames (7.000 ms); wait timeout 14 ms
- post-init GetBufferSize: 738 frames (15.375 ms)
- post-init GetStreamLatency: 0.000 ms
- post-init GetCurrentSharedModeEnginePeriod: 336 frames (7.000 ms)
- IAudioClock frequency: 384000 Hz; MMCSS: Pro Audio (ok)
- run: 60.0 s, 8568 wakes (0 timed out), first 1 s excluded from stats
- inter-wake interval: n=8424 min=6067.8 p50=6999.6 p99=7298.5 p99.9=7483.0 max=7985.0 mean=7000.0 sd=102.3 us
- frames written per wake: min 336 / mode 336 / max 336; padding at wake min 402 / max 402

Inter-wake histogram:

| deviation from 7000 us | count | % |
| :--- | ---: | ---: |
| < -2000 | 0 | 0.00 |
| [-2000, -1000) | 0 | 0.00 |
| [-1000, -500) | 9 | 0.11 |
| [-500, -250) | 154 | 1.83 |
| [-250, -100) | 739 | 8.77 |
| [-100, -50) | 886 | 10.52 |
| [-50, 50) | 4782 | 56.77 |
| [50, 100) | 968 | 11.49 |
| [100, 250) | 729 | 8.65 |
| [250, 500) | 151 | 1.79 |
| [500, 1000) | 6 | 0.07 |
| [1000, 2000) | 0 | 0.00 |
| >= 2000 | 0 | 0.00 |

OI-3 timestamp quality (residuals against a linear fit t = a + b*frames):

| series | n | rms us | p99 abs us | max abs us | rate vs nominal ppm |
| :--- | ---: | ---: | ---: | ---: | ---: |
| (a) QPC at wake vs frames consumed | 8425 | 115.3 | 352.0 | 1019.8 | +8.5 |
| (b) IAudioClock::GetPosition vs its QPC stamp | 8425 | 41.0 | 182.6 | 350.5 | +8.3 |

- wake QPC minus GetPosition QPC stamp: n=8425 min=-536.4 p50=-15.3 p99=-4.8 p99.9=-3.5 max=-2.4 mean=-15.8 sd=12.1 us
- GetPosition frames minus frames consumed (padding view): n=8425 min=-725.0 p50=-708.0 p99=-690.0 p99.9=-682.0 max=-660.0 mean=-707.7 sd=5.7 frames

- raw CSV: `s1-win-a-all-20261201T160825Z-render-min.csv`

> before render default: engine period 480 frames (default 480), reached after waiting 10.1 s

### Render, default period (silence)

- init: IAudioClient::Initialize(SHARED, EVENTCALLBACK, default period)
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- period used: 480 frames (10.000 ms); wait timeout 20 ms
- post-init GetBufferSize: 1056 frames (22.000 ms)
- post-init GetStreamLatency: 0.000 ms
- post-init GetCurrentSharedModeEnginePeriod: 480 frames (10.000 ms)
- IAudioClock frequency: 384000 Hz; MMCSS: Pro Audio (ok)
- run: 60.0 s, 6001 wakes (0 timed out), first 1 s excluded from stats
- inter-wake interval: n=5900 min=8631.6 p50=9995.4 p99=10330.9 p99.9=10681.2 max=11339.5 mean=9999.9 sd=126.1 us
- frames written per wake: min 480 / mode 480 / max 480; padding at wake min 576 / max 576

Inter-wake histogram:

| deviation from 10000 us | count | % |
| :--- | ---: | ---: |
| < -2000 | 0 | 0.00 |
| [-2000, -1000) | 2 | 0.03 |
| [-1000, -500) | 9 | 0.15 |
| [-500, -250) | 136 | 2.31 |
| [-250, -100) | 704 | 11.93 |
| [-100, -50) | 801 | 13.58 |
| [-50, 50) | 2677 | 45.37 |
| [50, 100) | 656 | 11.12 |
| [100, 250) | 746 | 12.64 |
| [250, 500) | 153 | 2.59 |
| [500, 1000) | 14 | 0.24 |
| [1000, 2000) | 2 | 0.03 |
| >= 2000 | 0 | 0.00 |

OI-3 timestamp quality (residuals against a linear fit t = a + b*frames):

| series | n | rms us | p99 abs us | max abs us | rate vs nominal ppm |
| :--- | ---: | ---: | ---: | ---: | ---: |
| (a) QPC at wake vs frames consumed | 5901 | 124.5 | 396.1 | 1398.8 | +8.8 |
| (b) IAudioClock::GetPosition vs its QPC stamp | 5901 | 82.3 | 223.9 | 1271.1 | +7.8 |

- wake QPC minus GetPosition QPC stamp: n=5901 min=-370.8 p50=-13.5 p99=-6.1 p99.9=-4.2 max=-3.5 mean=-15.1 sd=9.8 us
- GetPosition frames minus frames consumed (padding view): n=5901 min=-995.0 p50=-937.0 p99=-917.0 p99.9=-906.0 max=-881.0 mean=-936.3 sd=6.5 frames

- raw CSV: `s1-win-a-all-20261201T160825Z-render-default.csv`

## Loopback matrix

> Dry run on A: NON-AUTHORITATIVE for §6.2 (C is the loopback client). Whatever A happened to be playing is reported as the observed signal.

> before loopback keepalive off: engine period 480 frames (default 480)

### Loopback, keepalive off

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: OFF
- endpoint volume (read-only): scalar 1.000, 0.00 dB, mute false
- declared signal: unspecified
- run 20.0 s: 2001 packets, 960480 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 480 / mode 480 (10.000 ms) / max 480
- frame-count distribution (top 8, frames x packets): 480x2001
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2001 (wait timeouts at 100 ms: 0); events per 10 s window: [1000, 1001]; packets per window: [1000, 1001]
- stall check: longest gap without a packet 12.9 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2000 min=9761.9 p50=10001.5 p99=10076.6 p99.9=10167.8 max=10194.7 mean=9999.9 sd=25.5 us
- inter-packet interval, QPC at GetBuffer: n=2000 min=7402.1 p50=9991.8 p99=10502.9 p99.9=12426.3 max=12873.6 mean=9999.8 sd=233.2 us
- level: RMS -18.4 dBFS, peak -4.9 dBFS -> observed: non-zero signal
- raw CSV: `s1-win-a-all-20261201T160825Z-loopback-ka-off.csv`

> before loopback keepalive on: engine period 480 frames (default 480)

### Loopback, keepalive on

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: ON, 336 frames (7.000 ms), IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 336 frames)
- engine period with keepalive running: 336 frames
- endpoint volume (read-only): scalar 1.000, 0.00 dB, mute false
- declared signal: unspecified
- run 20.0 s: 2859 packets, 960624 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 336 / mode 336 (7.000 ms) / max 336
- frame-count distribution (top 8, frames x packets): 336x2859
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2859 (wait timeouts at 100 ms: 0); events per 10 s window: [1429, 1430]; packets per window: [1429, 1430]
- stall check: longest gap without a packet 7.5 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2858 min=6884.9 p50=7000.1 p99=7020.0 p99.9=7075.7 max=7078.6 mean=7000.0 sd=11.5 us
- inter-packet interval, QPC at GetBuffer: n=2858 min=6535.2 p50=6999.5 p99=7213.9 p99.9=7420.7 max=7471.6 mean=7000.0 sd=75.6 us
- level: RMS -15.6 dBFS, peak -4.8 dBFS -> observed: non-zero signal
- raw CSV: `s1-win-a-all-20261201T160825Z-loopback-ka-on.csv`

## Summary

| render | period ms | buffer ms | stream latency ms | wake p50 us | p99 us | max us | timeouts | OI-3 wake rms us | OI-3 clock rms us |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| min | 7.000 | 15.375 | 0.000 | 6999.6 | 7298.5 | 7985.0 | 0 | 115.3 | 41.0 |
| default | 10.000 | 22.000 | 0.000 | 9995.4 | 10330.9 | 11339.5 | 0 | 124.5 | 82.3 |

| loopback (unspecified) | frames min/mode/max | events per 10 s | longest gap ms | inter-packet p99 us | RMS dBFS | observed |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- |
| keepalive off | 480/480/480 | [1000, 1001] | 12.9 | 10076.6 | -18.4 | non-zero signal |
| keepalive on | 336/336/336 | [1429, 1430] | 7.5 | 7020.0 | -15.6 | non-zero signal |


===== Raw report 2: s1-win-a-loopback-20261201T161248Z.md (idle Realtek endpoint) =====

# S1 WASAPI probe report (win-a, `loopback`)

- probe: s1-wasapi-probe 0.0.0
- UTC: 20261201T161248Z
- OS: Windows 10.0 build 26300
- endpoint under test: [1] Speakers (Realtek(R) Audio)
- command line: `s1-wasapi-probe.exe --label win-a loopback --device Realtek --signal silent --out C:\Users\<redacted>\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\s1out`

## Endpoint

### Endpoint 1: Speakers (Realtek(R) Audio)

- id: `{0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2}`
- mix format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- GetDevicePeriod: default 10.000 ms, min 3.000 ms
- GetSharedModeEnginePeriod (frames): default 480 (10.000 ms), fundamental 480 (10.000 ms), min 480 (10.000 ms), max 480 (10.000 ms)
- GetCurrentSharedModeEnginePeriod (before probe streams): 480 frames (10.000 ms)

## Loopback matrix

> Dry run on A: NON-AUTHORITATIVE for §6.2 (C is the loopback client). Whatever A happened to be playing is reported as the observed signal.

> before loopback keepalive off: engine period 480 frames (default 480)

### Loopback, keepalive off

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: OFF
- endpoint volume (read-only): scalar 0.669, -6.00 dB, mute false
- declared signal: silent
- run 20.1 s: 0 packets, 0 frames (0.0% of wall-clock frames)
- frames per GetBuffer: min 0 / mode 0 (0.000 ms) / max 0
- frame-count distribution (top 8, frames x packets): 
- flags: SILENT 0, DATA_DISCONTINUITY 0, TIMESTAMP_ERROR 0, other 0
- events 0 (wait timeouts at 100 ms: 185); events per 10 s window: [0, 0]; packets per window: [0, 0]
- stall check: longest gap without a packet 20078.2 ms; gaps > 100 ms: 1
- inter-packet interval, packet QPC stamps: n=0 min=0.0 p50=0.0 p99=0.0 p99.9=0.0 max=0.0 mean=0.0 sd=0.0 us
- inter-packet interval, QPC at GetBuffer: n=0 min=0.0 p50=0.0 p99=0.0 p99.9=0.0 max=0.0 mean=0.0 sd=0.0 us
- level: RMS -inf dBFS, peak -inf dBFS -> observed: no data (stalled)
- raw CSV: `s1-win-a-loopback-20261201T161248Z-loopback-ka-off.csv`

> before loopback keepalive on: engine period 480 frames (default 480)

### Loopback, keepalive on

- capture mode: event-driven
- format: 48000 Hz, 2 ch, 32 bits (32 valid), block 8 B, tag EXTENSIBLE, subformat float, mask 0x3 -> F32
- capture buffer: 4800 frames (100.000 ms)
- keepalive: ON, 480 frames (10.000 ms), IAudioClient3::InitializeSharedAudioStream(EVENTCALLBACK, 480 frames)
- engine period with keepalive running: 480 frames
- endpoint volume (read-only): scalar 0.669, -6.00 dB, mute false
- declared signal: silent
- run 20.0 s: 2001 packets, 960480 frames (100.0% of wall-clock frames)
- frames per GetBuffer: min 480 / mode 480 (10.000 ms) / max 480
- frame-count distribution (top 8, frames x packets): 480x2001
- flags: SILENT 0, DATA_DISCONTINUITY 1, TIMESTAMP_ERROR 0, other 0
- events 2001 (wait timeouts at 100 ms: 0); events per 10 s window: [1000, 1001]; packets per window: [1000, 1001]
- stall check: longest gap without a packet 13.1 ms; gaps > 100 ms: 0
- inter-packet interval, packet QPC stamps: n=2000 min=9979.2 p50=10000.0 p99=10017.7 p99.9=10020.5 max=10020.5 mean=10000.0 sd=7.3 us
- inter-packet interval, QPC at GetBuffer: n=2000 min=7297.3 p50=9999.1 p99=10207.6 p99.9=12384.4 max=13110.4 mean=10000.0 sd=136.5 us
- level: RMS -195.2 dBFS, peak -188.0 dBFS -> observed: near-silence (peak < -120 dBFS)
- raw CSV: `s1-win-a-loopback-20261201T161248Z-loopback-ka-on.csv`

## Summary

| loopback (silent) | frames min/mode/max | events per 10 s | longest gap ms | inter-packet p99 us | RMS dBFS | observed |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- |
| keepalive off | 0/0/0 | [0, 0] | 20078.2 | 0.0 | -inf | no data (stalled) |
| keepalive on | 480/480/480 | [1000, 1001] | 13.1 | 10017.7 | -195.2 | near-silence (peak < -120 dBFS) |

## [opus-s1] 2026-12-01 16:16 UTC · decision
S1 provisional decision (from A only; everything below is PENDING C, story 9ccfe2, and S4 for H). SPEC is not edited here; fold story 29fca1 applies it.

## Inputs measured on A (hw:win-a, USB DAC "Mesh Card", 48 kHz f32 stereo)
- Shared engine period: default 480, fundamental 1, min 336, max 480 frames → server render B = 336 (7.000 ms) via IAudioClient3; fallback B = 480 (10 ms).
- Loopback (dry run on A's DAC): 480-frame packets keepalive off, 336 with keepalive (keepalive pulls loopback to the engine minimum). Host-side max inter-packet: 12.9 ms (off), 7.5 ms (on).
- C's endpoint: unknown. Assumed provisionally to behave like A: bursts of 10 ms (480) without, and 7 ms (336) or 10 ms with, the keepalive.

## §5.6.4 evaluated (fs_out = 48 kHz, B = 336 → T_block = 7 ms, H symbolic, exact integer arithmetic)
W_low (48 kHz in) = (2·48000 + 1000·336)·48000/(1000·48000) = 432 + H.  W_low (44.1 kHz in) = ceil(396.9) = 397 + H.

| Case | plan_ms → plan_frames | burst + W_low + 1 ms | target_frames |
| :--- | :--- | :--- | :--- |
| 48k in, 10 ms bursts (480), B = 336 | 10+7+2 = 19 → 912 | 480 + (432+H) + 48 = 960 + H | **960 + H** (20.0 ms + H) |
| 48k in, 7 ms bursts (336, keepalive), B = 336 | 7+7+2 = 16 → 768 | 336 + (432+H) + 48 = 816 + H | **816 + H** (17.0 ms + H) |
| 48k in, 7.5 ms observed max burst (A dry run, keepalive on) | 16.5 → 792 | 360 + 432 + 48 + H = 840 + H | **840 + H** (17.5 ms + H) |
| 48k in, 12.9 ms observed max burst (A dry run, keepalive off) | 21.9 → ceil(1051.2) = 1052 | 620 + 432 + 48 + H = 1100 + H | **1100 + H** (22.92 ms + H) |
| 44.1k in, 10 ms bursts (441), B = 336 | 19 → ceil(837.9) = 838 | 441 + (397+H) + 44 = 882 + H | **882 + H** (20.0 ms + H) |
| 48k in, 128-frame bursts, B = 336 | 2.667+7+2 → 560 | 128 + 432 + 48 + H = 608 + H | **608 + H** (12.67 ms + H) |
| Fallback B = 480, 48k, 10 ms bursts | 22 → 1056 | 1104 + H | **1104 + H** (23.0 ms + H) (SPEC row 2) |

Note: observed_burst_ms is a max over 10 s, so host wake jitter on C adds directly to the target (12.9 ms vs 10 ms nominal on A).

## Provisional N (OI-1)
Added latency ≈ capture delivery (≤ one loopback period on C) + jitter-buffer residency (≈ target_ms) + network/stack allowance (1 ms on 10 GbE). Render paths on A are the same engine for lanmixer and local playback, so taken as 0.
- C at 10 ms bursts, A at 336: 10 + 20.0 + 1 = 31 ms + H/fs_in.  With measured 12.9 ms max burst: 10 + 22.9 + 1 = 33.9 ms + H.
- C at 7 ms bursts (keepalive at a 336-frame minimum): 7 + 17.5 + 1 = 25.5 ms + H.
- A fallback (B = 480): 10 + 23 + 1 = 34 ms + H.
**Provisional N = 35 ms**, valid while H ≤ 48 input frames (1 ms at 48 kHz; a 64-tap polyphase needs ~32). Pending C (C's engine minimum and loopback jitter decide whether N can drop to ~26 ms) and S4 (H).

## Target defaults (provisional)
- `target_latency_ms`: stays unset by default (adaptive §5.6.4); no fixed default.
- Server render: IAudioClient3 at the engine minimum (336 frames on A). 
- Client C: `client_hello.capture_block_frames` = loopback packet size with the keepalive running (336 on A-like endpoints, 480 if the endpoint minimum is 480).
- Before 10 s of data, the seed gives target 816 + H (7 ms seed) or 960 + H (10 ms seed) at 48 kHz.

## Proposed SPEC replacement text (pending C)

**Appendix B, OI-1** — Item: "Latency headline N (§1.2, §7 M2)". Decided by: "S1 (`f69926`): provisional **N = 35 ms**, pending C (`9ccfe2`) and S4 (H ≤ 48 frames)".

**Appendix B, OI-2** — Decided by: "S1 (`f69926`), A only; C pending (`9ccfe2`). A's USB DAC: 48 kHz f32 stereo mix format; shared engine period default 480 / fundamental 1 / min 336 / max 480 frames. Loopback (A dry run): 480-frame packets without the keepalive, 336 with it; an idle endpoint without the keepalive delivered no packets and no events for 20 s. Render wake jitter at 336 frames: p99 +0.30 ms, max +0.99 ms; at 480: p99 +0.33 ms, max +1.34 ms; no 2 × period wait timeouts. Volume/mute effect: pending C."

**Appendix B, OI-3** — Decided by: "S1 (`f69926`): `IAudioClock::GetPosition` with its QPC stamp (A: 41 µs rms / 183 µs p99 residual vs 115 / 352 µs for wake-time QPC). S4 confirms with the DLL design."
And in §5.6.2 replace "The render timestamp source (wake-up time or a device clock position) is `TBD (spike S1/S4)`." with: "`t_j` and `Y_j` come from one `IAudioClock::GetPosition` call per render block: `t_j` is its QPC stamp and `Y_j` is the position converted to output frames (`position × fs_out / GetFrequency()`). Only differences of `Y` are used, so the constant offset between device position and frames written (about 708 frames at a 336-frame period on A) cancels. If `GetPosition` fails, the block uses wake-up QPC and cumulative frames written."

**§6.1** — replace the first and last bullets with:
* "`IAudioClient3::InitializeSharedAudioStream`, event-driven, at the **minimum** period from `GetSharedModeEnginePeriod`. If it returns `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED`, initialize at `GetCurrentSharedModeEnginePeriod`. If `IAudioClient3` is unavailable, fall back to `IAudioClient::Initialize`, shared, event-driven, at the default period. Exclusive mode is not used."
* "Measured on A (S1, `f69926`): engine default 480, minimum 336 frames at 48 kHz (10 / 7 ms). `GetStreamLatency` returns 0 in shared mode, so latency accounting MUST NOT use it. After a minimum-period stream closes, the engine keeps that period for about 10 s. With a whole-buffer prefill, 402 frames (8.4 ms) at the minimum period and 576 frames (12 ms) at the default were already queued at each wake; the render loop SHOULD prefill and keep about one period queued, and the M2 latency tool confirms the saving. Resulting buffer targets: §5.6.4 (960 + H frames for 10 ms bursts at 48 kHz). C's values: pending C."
* Add: "The bounded wait (2 × period) never timed out in 60 s at either period on A."

**§6.2** — replace "Loopback chunk sizes with and without the keepalive, and the effect of endpoint volume or mute on loopback data, are `TBD (spike S1)`." with: "Loopback packets are one engine period: without the keepalive the endpoint's default period (480 frames on A's DAC), with it the minimum (336). Without the keepalive, an idle endpoint delivered no packets and no events for 20 s; with it, one packet per period of near-silent data (about −195 dBFS, not flagged `SILENT`). Event-driven loopback initialized on Windows build 26300 without the polling fallback. `client_hello.capture_block_frames` is the keepalive-on packet size. The effect of endpoint volume and mute on loopback data, and C's packet sizes and jitter: pending C (`9ccfe2`)."

## [opus-s1] 2026-12-01 16:17 UTC · handoff
Handoff (opus-s1): S1 probe built, A's silent phases measured, C kit delivered. Moving to review.

What changed
- New standalone crate spikes/s1-wasapi-probe/ (own [workspace] + Cargo.lock, windows =0.101.0 only, static CRT via .cargo/config.toml). Subcommands list/render/loopback/volume/all, --label win-a|win-c, --device, --out. Markdown report + CSVs next to the exe.
- Root Cargo.toml, deny.toml, SPEC.md untouched. Verified: cargo fmt --check, cargo clippy --all-targets -D warnings, 5 unit tests, release build; dumpbin shows no vcruntime/ucrt DLL imports (static CRT).

Key numbers on A (USB DAC "Mesh Card", 48 kHz f32 stereo)
- Engine period default 480 / fundamental 1 / min 336 / max 480 frames; GetDevicePeriod 10 / 3 ms.
- Render min (IAudioClient3, 336 = 7 ms): buffer 738 frames, GetStreamLatency 0; wake p50 6999.6 / p99 7298.5 / max 7985.0 us; 0 timeouts in 60 s.
- Render default (IAudioClient::Initialize, 480 = 10 ms): buffer 1056 frames; wake p50 9995.4 / p99 10330.9 / max 11339.5 us; 0 timeouts.
- OI-3: GetPosition+QPC residual rms 41 us (min) / 82 us (default) vs wake-QPC 115 / 125 us; DAC vs QPC about +8.3 ppm. Recommend GetPosition.
- Loopback (dry run, human audio playing): 480-frame packets keepalive off, 336 keepalive on. Silence stall reproduced on the idle Realtek endpoint: 0 packets in 20 s without keepalive, steady 480-frame packets with it.
- Engine keeps a low-latency period ~10 s after the stream closes; the probe now waits for the engine to settle (≤ 15 s) between phases.
- Provisional N = 35 ms; target 960 + H frames (20 ms + H) for 10 ms bursts at 48 kHz with B = 336. See the decision note.

Where things are
- C kit: spikes/s1-wasapi-probe/RUN-ON-C.md (for story 9ccfe2, owner:human). 4 commands, about 10 min.
- Built exe (outside git, ignored by **/target/):
  %LOCALAPPDATA%\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\wt\f69926\spikes\s1-wasapi-probe\target\x86_64-pc-windows-msvc\release\s1-wasapi-probe.exe
  It is in a temporary worktree, so copy it to C soon. To rebuild after merge: `cd spikes\s1-wasapi-probe && cargo build --release`. If the path is long and link fails with LNK1104, set CARGO_BUILD_BUILD_DIR=C:\s1b first.
- A's raw reports/CSVs (temporary): %LOCALAPPDATA%\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\s1out\ (the .md content is in the hw:win-a note).

Not done / caveats
- Volume/mute phase and --tone: implemented, never run on A (rule). C runs it (RUN-ON-C step 4).
- Loopback silent cell on the DAC itself not measurable (human audio playing); the silent cell came from the idle onboard endpoint instead. All loopback data on A is non-authoritative for §6.2.
- Ctrl+C path not exercised interactively (no console in this session); streams are released through Drop guards.
- Next: 9ccfe2 (human runs C), then 29fca1 folds the decision note into SPEC.

## [fable] 2026-12-01 16:23 UTC · decision
Gate 2 (Fable): APPROVE. Safety rules verified in code (shared mode only, read-only volume, SILENT flag, tone guards, runtime bounds, COM balance); N arithmetic recomputed. Pre-C-run fixes filed as b09243 (blocks 9ccfe2); margin caveats noted on 29fca1.
