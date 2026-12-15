# lanmixer — Technical Specification

Status: **v1** (Skald story `d28b0b`). This document supersedes the
preliminary spec in story `d10f08`. It folds in every amendment in
`docs/PLAN.md` §6, the PLAN §6 numeric thresholds, and the Gate 1 decisions
recorded on `d28b0b`. Appendix A maps each amendment to the section that
implements it. Appendix B lists the values that depend on spikes and are
not yet decided.

Section numbers 1–9 match the preliminary spec. PLAN cites SPEC §5, §7 and
§8 by number, so these numbers are stable.

### Conventions

* **MUST**, **MUST NOT**, **SHOULD**, **MAY** are used as in RFC 2119.
* `TBD (spike Sx)` marks a value that spike Sx (PLAN §7) decides. Code MUST
  NOT hard-code a guess for such a value without a `TODO(Sx)` comment, and
  SPEC.md is updated when the spike reports.
* *Provisional* marks a choice this document makes to close a gap that
  PLAN and the Gate 1 decisions do not settle. Every provisional choice is
  listed in Appendix B. Implement it as written; it can change only by a
  SPEC update. Choices that were raised as questions Q1–Q4 on `d28b0b` and
  answered are recorded as *Ruled (Qn)* and are normative.
* Rates are in Hz and durations in ms unless a unit is stated. "Frame"
  means one sample per channel. `round(x)` rounds half away from zero.
  `ceil` and `floor` are the usual integer functions.
* Multi-byte fields on the UDP wire are **little-endian**. The TCP length
  prefix is **big-endian**.
* `fs_in` is a client stream's sample rate. `fs_out` is the server output
  device's sample rate.

---

## 1. System Overview

`lanmixer` is a **single Rust executable** whose role (`server` or `client`)
is set by a TOML configuration file (`lanmixer.toml`, §3). It streams
uncompressed audio over a **10 GbE Ethernet LAN** from several machines into
one central Windows host connected to a USB DAC.

### 1.1 Target Topology

| Node | OS | Role | Audio subsystem |
| :--- | :--- | :--- | :--- |
| **Computer A** | Windows | **Server** (always-on hub and mixer) | WASAPI shared mode (`IAudioClient3`) → USB DAC → speakers |
| **Computer B** | macOS 14.2+ | Client | CoreAudio Process Tap (`AudioHardwareCreateProcessTap`) |
| **Computer C** | Windows | Client | WASAPI loopback capture plus a silent render keepalive |
| **Computer D** | Linux | Client | PipeWire virtual sink (`libpipewire`) |

### 1.2 Core Engineering Goals

1. **Lossless uncompressed transport.** Clients send raw interleaved
   32-bit float PCM (`f32` LE) over UDP. There is no codec and no lossy
   compression. Samples are exact **on the wire only**. On the server,
   sanitization (§5.2), ASRC (§5.7), gain (§5.8) and the limiter (§5.9)
   change them before output.
2. **Latency headline: lanmixer adds ≤ N ms over local playback**, where
   **N = 40 ms**. N is a computed design bound for the reference setup
   (48 kHz, capture and render engine periods ≤ 10 ms, wired LAN), derived
   below. The M2 latency tool (story `1a0079`) and the C → A soak
   (`7793e1`) confirm, tighten or revise it. "Added latency" is measured
   as `L_mix`, "mix point to mix point", by the M2 latency tool
   (`crates/lanmixer/examples/latency.rs`, §7 M2): the time from a
   signal's appearance in the engine mix of the client's captured render
   endpoint (the WASAPI loopback tap the client reads, §6.2) to its
   appearance in the engine mix of the server's output endpoint (a
   loopback tap on `server.output_device`). Each tap's frames are placed
   on the lower envelope of (frames delivered, block wake time). Both taps
   are behind the same kind of engine, so everything after the mix
   (driver, USB, DAC) is outside the figure on both sides, as "over local
   playback" requires. `L_mix` includes the server render stream's queue
   in the WASAPI buffer (`padding / fs`, about 8.4 ms at 336 frames on A,
   §6.1), which the derivation below counts as 0; story `0d662d` reports
   that term separately. The repeatability figure of ±0.5 ms (§7 M2)
   applies to run medians. The per-client buffer target is adaptive
   (§5.6.4).
3. **Glitch-free multi-clock operation.** Computer A's output device is the
   only master clock. Each client stream has its own jitter buffer and a
   continuous asynchronous sample-rate converter (ASRC). A timestamp-based
   clock-recovery loop (§5.6) drives each ASRC. Together they absorb crystal
   drift (±10–100 ppm typical) and sample-rate mismatch without clicks or
   audible pitch artifacts.
4. **Real-time safety.** Audio threads do **no allocation, no locks and no
   unbounded blocking** (§5.1).
5. **Single binary.** One `lanmixer` binary per OS, configured by
   `lanmixer.toml`, with CLI helpers (§3.1). On macOS, whether the binary
   must ship inside a `.app` bundle is `TBD (spike S2)` (§6.4).

**Derivation of N (OI-1).** N is computed from the S1 measurements
(`f69926` on hw:win-a, `9ccfe2` on hw:win-c) and the §5.5.1 and §5.6.4
formulas, not measured end to end. Added latency is taken as capture
delivery + jitter-buffer residency + network:

* capture delivery ≤ one loopback period: 10 ms on C (480 frames, §6.2);
* residency = `target_frames` (§5.6.4) with `H = 32`, the `δ` margin `M`
  of `W_low` (§5.5.1) and the 2 ms minimum head (`period_ms` = 10 ms, so
  the head is 2 ms in every row below);
* network: a 1 ms allowance;
* render path: 0, because lanmixer and local playback on A go through the
  same engine and device.

At 48 kHz in and out, computed exactly:

| Render period `B` | `observed_burst_ms` | `W_low` | `required_frames` | `target_frames` | Added latency |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 336 (7 ms, A's minimum) | 10 (C's packet period) | 432 + 2 + 32 = 466 | max(912, 480 + 466 + 48) = 994 | 994 + 96 = 1090 (22.71 ms) | 10 + 22.71 + 1 = **33.71 ms** |
| 336 | 10.816 (C's largest host-side inter-packet interval) | 466 | max(952, 520 + 466 + 48) = 1034 | 1034 + 96 = 1130 (23.54 ms) | 10 + 23.54 + 1 = **34.54 ms** |
| 480 (10 ms, fallback and C-like engines) | 10 | 576 + 3 + 32 = 611 | max(1056, 480 + 611 + 48) = 1139 | 1139 + 96 = 1235 (25.73 ms) | 10 + 25.73 + 1 = **36.73 ms** |
| 480 | 10.816 | 611 | max(1096, 520 + 611 + 48) = 1179 | 1179 + 96 = 1275 (26.56 ms) | 10 + 26.56 + 1 = **37.56 ms** |

With these assumptions the bound holds for a path whose largest arrival
interval plus carried lateness (the server-side `observed_burst_ms`,
§5.6.4; story `efd07a`) stays at or below 12.0 ms
at `B` = 480, or 13.2 ms at `B` = 336 (above 11.33 ms the head grows with
the excess, §5.6.4). N = 40 ms is a bound for such a path only. Longer
holds raise the target (§5.6.4, story `c11f29`) for as long as they
recur within the 600 s burst window, unless `server.max_target_ms`
(§3.3) caps it: continuity wins over latency by default (human decision
2026-12-06). On A's path on 2026-12-06 (NIC receive holds about every
30 s, `B` = 336) a first interval of 23.5 ms gives a target of 44.21 ms
(`required_frames` 1642 + a 10 ms head), so about 10 + 44.21 + 1 = 55 ms
is added while the holds recur, instead of 33.71 ms.
A's dry-run loopback showed host-side maxima of 12.9 and 13.1 ms
(`f69926`), above the `B` = 480 limit.
Unmeasured assumptions: the render path is 0; the network adds at most
1 ms; the server-side `observed_burst_ms` for C → A was not measured (S1
measured host-side packet intervals on C only); the S1 runs were made
without CPU or network load. The M2 latency tool (`1a0079`) and the soak
(`7793e1`) confirm, tighten or revise N.

### 1.3 Trust Model (amendment 15)

lanmixer v1 assumes a **trusted LAN**. Every host that can reach the
server's `bind_ip` is assumed to be non-malicious. v1 has no authentication
and no encryption. Within that model, the server still defends against
accidents, stale sessions and resource exhaustion:

* `session_id` is random (§4.A.4). `client_id` is bounds-checked. A UDP
  datagram's source IP MUST equal the IP of its session's TCP control peer.
  The port is not checked.
* Control frames are capped at 4 KiB. Reads time out. The number of
  connections that have not yet sent `client_hello` is capped, at most one
  admission per slot is parked after a `replaced`, and closing connections
  are capped (§4.A.5, §4.A.6).
* Sockets bind only to the configured `bind_ip` and never to the
  unspecified address (§3).
* The M5 local HTTP API checks `Host` and `Origin` and accepts only JSON
  bodies, which defends against CSRF and DNS rebinding (§7, M5).
* The M2 latency tool (§7 M2) is a developer example, not part of the
  `lanmixer` binary. Its UDP socket exists only while `latency listen`
  or `latency probe` runs. `listen` binds exactly `--bind` (a unicast or
  loopback IPv4 address; `0.0.0.0` is a usage error) and answers only
  datagrams whose source IP is `--peer`; anything else is dropped
  without a reply and counted. There are two fixed-size datagrams
  (request 64 bytes, reply 224 bytes) with a magic, a version and a
  kind; any other length, magic, version or kind is dropped, decoding
  allocates nothing and cannot panic, and there is at most one reply per
  request. Nothing received is written to a path or run: peer values
  reach only the arithmetic and the report, and a non-finite or
  out-of-range value, or times implying a clock drift above 1000 ppm,
  make the sample unused. A datagram of any size is received whole (a
  64 KiB buffer) and then dropped by its length. The layout is in the
  module docs of `lanmixer-testkit`'s `latency.rs`; it is not part of
  the lanmixer protocol (§4).
* The burst memory (§5.6.5) is a fixed 64-entry table keyed by the
  validated `client_name`, kept on the control thread and saved to a
  state file with a fixed name, `burst-memory.toml` under
  `server.state_dir` (§3.1); names are compared as strings and never used
  to build a path. A peer that uses a free name can change only that
  name's entry (raise its next starting target by at most 50 ms of
  `observed_burst_ms`, never above `server.max_target_ms` when it is set,
  or lower it); a full table drops the least recently updated name
  without a live session, never a live one. Through the file a peer can
  therefore cause at most 64 names of at most 32 characters, with values
  of at most 50 ms, to be stored. The file is untrusted input at startup:
  at most 16 KiB is read, any defect rejects the whole file, and a bad
  file is never fatal (§5.6.5 "State file").
* PSK/HMAC authentication of control and audio is post-1.0 (story
  `fe8f85`). *Placeholder:* not specified in v1.

### 1.4 Non-goals for v1

No compression; no authentication or encryption; IPv6 (§3.3); WASAPI exclusive mode; more than 2 channels per client stream;
a timer-clocked silence or heartbeat fallback on the audio path (§6.2).

---

## 2. Cargo Workspace Architecture

The layout below is normative. It matches the workspace skeleton (story
`2c441c`). Later stories MAY add private submodules under these modules.
They MUST NOT add crates or top-level modules without updating this
section.

* Virtual workspace: root `Cargo.toml` has `members = ["crates/*"]`,
  edition 2024, `rust-version = "1.100"`, license MIT.
* There is no workspace-level test directory, because a virtual manifest
  has no package to own one. Integration tests live in
  `crates/lanmixer/tests/` (amendment 16). The §7 M1 item 5 simulations
  (`clock_sim`, `pipeline_sim`) live in `crates/lanmixer-dsp/tests/`.

```text
lanmixer/
├── Cargo.toml                    # virtual manifest: members = ["crates/*"],
│                                 # [workspace.dependencies], [workspace.lints]
├── rust-toolchain.toml           # channel = workspace rust-version (1.100)
├── rustfmt.toml, deny.toml
├── LICENSE                       # MIT
├── config/
│   ├── server.example.toml       # created by story f504a9; MUST equal §3.4
│   └── client.example.toml       # created by story f504a9; MUST equal §3.5
├── docs/
│   ├── PLAN.md
│   ├── SPEC.md                   # this document
│   └── design/clock-asrc.md      # spike S4 design note
├── fuzz/                         # cargo-fuzz; not a workspace member
│   ├── fuzz_targets/             # UDP header decode, control-frame decoder
│   └── seeds/                    # committed seeds (fuzz/corpus/ is gitignored)
├── spikes/                       # throwaway spike crates; not workspace members
└── crates/
    ├── lanmixer-protocol/        # wire protocol; unsafe_code = "forbid"
    │   └── src/
    │       ├── lib.rs
    │       ├── packet.rs         # 24-byte UDP header codec, wrapping deltas,
    │       │                     # packetizer (§4.B.6)
    │       ├── control.rs        # length-prefixed JSON control messages,
    │       │                     # incremental decoder (§4.A)
    │       └── discovery.rs      # NIC-pinned mDNS (M5; placeholder)
    ├── lanmixer-dsp/             # pure, deterministic, no I/O; unsafe_code = "forbid"
    │   ├── tests/                # clock_sim, clock_sim_startup, pipeline_sim (§7, M1 item 5);
    │   │                         # render_continuity.rs (TH-11 to TH-14)
    │   └── src/
    │       ├── lib.rs
    │       ├── ringbuf.rs        # SPSC stereo-frame ring + event queue wrapper (§5.3.2)
    │       ├── telemetry.rs      # lock-free telemetry words and snapshots (§5.12)
    │       ├── ingest.rs         # network-thread stream ingest + sanitize (§5.4)
    │       ├── slot.rs           # slot state machine, generation counters (§5.3)
    │       ├── plc.rs            # consumer-side concealment and fades (§5.5)
    │       ├── render.rs         # per-slot render path: ring, PLC, clock, ASRC (§5.5)
    │       ├── mixer.rs          # server mixer: per-block loop over slots, bus (§5.5, §5.8, §5.9)
    │       ├── clock.rs          # timestamp DLLs + PI trim controller (§5.6)
    │       ├── asrc.rs           # polyphase windowed-sinc resampler (§5.7)
    │       ├── channel.rs        # per-client strip: gain, mute, pan, meters (§5.8)
    │       └── limiter.rs        # bus sum, master gain, sample-peak limiter (§5.9)
    ├── lanmixer-audio/           # platform traits, OS backends, mock
    │   └── src/
    │       ├── lib.rs            # AudioCapture / AudioPlayback / DeviceInfo traits
    │       ├── denormals.rs      # FTZ/DAZ for the calling thread (§5.2)
    │       ├── device_watch.rs   # all OSes, no unsafe: DeviceSignal (endpoint events,
    │       │                     # default render ID) and DeviceWatch (§6.1, §6.2)
    │       ├── mock.rs           # seeded oscillator, drift/jitter, virtual clock,
    │       │                     # WAV-file playback sink (§3.6)
    │       ├── thread_priority.rs# all OSes, no unsafe: elevate the calling thread
    │       │                     # (Windows: MMCSS "Pro Audio"), guard reverts (§5.1)
    │       ├── wasapi_core.rs    # all OSes, no unsafe: WASAPI format rules, endpoint
    │       │                     # matching, capture downmix (§4.C), render and
    │       │                     # capture loops over device traits (§6.1, §6.2)
    │       ├── win_common.rs     # cfg(target_os = "windows"), private: COM, events,
    │       │                     # MMCSS, endpoints, shared-mode init (§6.1, §6.2)
    │       ├── win_playback.rs   # cfg(target_os = "windows"): WASAPI render (§6.1)
    │       ├── win_capture.rs    # cfg(target_os = "windows"): loopback with the
    │       │                     # silent render keepalive (§6.2)
    │       ├── win_notify.rs     # cfg(target_os = "windows"), private: the
    │       │                     # IMMNotificationClient and its watch thread (§6.1)
    │       ├── macos_capture.rs  # cfg(target_os = "macos"): Process Tap (§6.4)
    │       └── linux_capture.rs  # cfg(target_os = "linux"): PipeWire sink (§6.3)
    ├── lanmixer/                 # lib + bin; unsafe_code = "forbid"
    │   ├── src/
    │   │   ├── main.rs           # thin: parse CLI, init logging, call the lib
    │   │   ├── lib.rs            # declares config, dscp, reopen_log, server, client
    │   │   ├── config.rs         # TOML schema + validation (§3)
    │   │   ├── dscp.rs           # DSCP EF marking of the control and audio sockets (§4.D)
    │   │   ├── reopen_log.rs     # the reopen log rule shared by the server and the client (§6.1, §6.2)
    │   │   ├── server/
    │   │   │   ├── mod.rs        # declares the server modules
    │   │   │   ├── runtime.rs    # sockets, threads and timers around the parts below
    │   │   │   ├── runtime/
    │   │   │   │   ├── control.rs# control thread: TCP I/O, slot polls, 1 Hz summary
    │   │   │   │   └── net.rs    # network receive thread (§4.D, §5.4)
    │   │   │   ├── session.rs    # sans-I/O control-session manager (§4.A.5, §4.A.6)
    │   │   │   ├── render_host.rs# device runtime around the mixer (§5.3.4, §6.1)
    │   │   │   ├── telemetry.rs  # 1 Hz summary line (§5.12)
    │   │   │   ├── burst_memory.rs# per-client_name burst memory and its state file format (§5.6.5)
    │   │   │   ├── burst_state.rs# state file load and save (§5.6.5)
    │   │   │   ├── mixer_state.rs# lock-free commands/telemetry between threads
    │   │   │   └── control_api.rs# M5 local HTTP/WS API (placeholder)
    │   │   └── client/
    │   │       ├── mod.rs        # connect/reconnect, capture ring → sender thread
    │   │       ├── capture.rs    # SPSC capture ring (§6.5)
    │   │       ├── sender.rs     # packetize and send UDP (§4.B.6)
    │   │       ├── session.rs    # control session: hello, welcome, ping, backoff (§4.A.5)
    │   │       └── uuid.rs       # random v4 `client_uuid`
    │   ├── examples/
    │   │   └── latency.rs        # M2 latency tool (§1.2, §7 M2); not in lanmixer.exe,
    │   │                         # not packaged; builds everywhere, runs on Windows only
    │   └── tests/                # integration tests (§7, M1)
    └── lanmixer-testkit/         # dev-only (publish = false), used as a dev-dependency
        └── src/
            ├── lib.rs            # declares no_alloc, analysis, latency
            ├── no_alloc.rs       # allocation-detecting test harness
            ├── analysis.rs       # windowed FFT, THD+N, tone generators, alias measurement
            └── latency.rs        # latency tool arithmetic: pulse, detector, time lines,
                                  # clock offset, matching, validity, datagrams
```

Lint and safety rules for each crate are in PLAN §4. In shipping crates,
`unsafe` code lives only in `lanmixer-audio`: setting FTZ/DAZ (§5.2) with `core::arch::asm!`
in `denormals`, called by the render host's callback wrapper at the top of
every device callback (§5.2), and the WASAPI/COM FFI of the Windows
backends in `win_common`, `win_playback` (story `9e27ae`),
`win_capture` (story `534d97`) and `win_notify` (story `e89c32`).
`wasapi_core` holds their platform-independent logic without `unsafe`.
`lanmixer-dsp`, `lanmixer-protocol` and `lanmixer` stay `forbid(unsafe_code)`.

---

## 3. Unified Configuration Schema (`lanmixer.toml`)

### 3.1 CLI and file lookup

| Flag | Meaning |
| :--- | :--- |
| `--config <path>` | Use this file. If it is missing or unreadable, the program exits with an error. |
| `--validate-config` | Load and validate the config, print `ok` or the errors, then exit. |
| `--list-devices` | List the audio devices the role's device key can select, then exit (see "`--list-devices` output" below). Windows lists render endpoints; Linux and macOS still print "not supported on this platform/backend". |
| `--version`, `--help` | Standard `clap` behaviour. |

#### `--list-devices` output

The config is loaded, validated and platform-checked first (exit 2 on its
errors), because the role decides what is relevant.

| Config | Output |
| :--- | :--- |
| server, `output_backend = "wasapi"` (Windows) | the listing, headed `render endpoints (server.output_device):` |
| client, `capture_mode` `"auto"` or `"loopback"` (Windows) | the listing, headed `render endpoints (client.capture_device, loopback):` |
| server `output_backend = "wav"`, client `capture_mode = "mock"` (any OS) | one line: `no audio devices: <key> = "<value>" uses no device` |
| any other backend that passes the platform check (Linux `pipewire_sink`, macOS `process_tap`, and a Linux or macOS client on `auto`) | `not supported on this platform/backend` |

On Windows both roles select a render endpoint (`client.capture_device`
is the render endpoint to loop back, §6.2), so the listing is the active
render endpoints in enumeration order; capture endpoints are not listed.
Per endpoint, on stdout (`*` marks the default console endpoint):

```
render endpoints (server.output_device):
* Speakers (Mesh Card)
    id: {0.0.0.00000000}.{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}
    mix format: 48000 Hz, 2 ch, 32-bit float
    engine period (frames): default 480 (10.000 ms), fundamental 1, min 336 (7.000 ms), max 480 (10.000 ms)
```

* The name line is the friendly name exactly as the config matches it.
* `mix format`: rate, channels, then `<bits>-bit float` or `<bits>-bit PCM`
  (`<valid>-bit PCM in <bits>-bit` when the valid bits differ from the
  container bits; `format tag 0x<hex>` for another encoding); above 2
  channels `, mask 0x<hex>` when the format is extensible.
* `engine period`: `IAudioClient3::GetSharedModeEnginePeriod` for the mix
  format, the four values of §6.1's table, ms at the mix rate. Without
  `IAudioClient3`: `device period: default <frames> (<ms>) (IAudioClient3
  unavailable)` from `IAudioClient::GetDevicePeriod`.
* A failure on one endpoint prints `<field>: unavailable (<error>)` on that
  field's line and the listing continues; no endpoint prints `(none)`.
  When the mix format is unavailable, the period line says
  `unavailable (no mix format)` in place of repeating the error.
* Nothing is initialized: no stream, no engine-period change, no
  interruption of playing audio.

Exit codes: 0 when the enumeration ran (also with no endpoint or with
per-endpoint failures); 1 with `error: <text>` on stderr when COM
initialization or the enumeration itself fails; 2 for config, platform and
usage errors. `--list-devices` conflicts with `--validate-config`.

Lookup when `--config` is absent: `./lanmixer.toml`, then the OS config
directory: `%APPDATA%\lanmixer\lanmixer.toml` on Windows,
`~/Library/Application Support/lanmixer/lanmixer.toml` on macOS, and
`$XDG_CONFIG_HOME/lanmixer/lanmixer.toml` on Linux (falling back to
`~/.config/...`). The first file that exists is used. If none exists, the
program exits with an error that lists the paths it tried.

Exit codes: `0` success; `2` invalid config or CLI usage (`clap` already
uses 2 for usage errors); `1` runtime failure.

**State directory** (story `9c2f1b`). The server keeps the burst memory
(§5.6.5) in one file, `burst-memory.toml`, in `server.state_dir`. Its
default, `"default"`, is the per-user state directory:
`%LOCALAPPDATA%\lanmixer` on Windows, `~/Library/Application
Support/lanmixer` on macOS, and `$XDG_STATE_HOME/lanmixer` on Linux and
others when that variable is an absolute path, else
`~/.local/state/lanmixer`. If the variable it needs is missing, the server
logs one warning and runs without a state file (never a startup error).
`"none"` reads and writes no file; any other value is a directory, used
as given (a relative path is relative to the working directory, like
`server.wav.path`; a directory named `none` or `default` is written
`./none`). The file name is fixed and no part of the path comes from a
client name or the network. `"default"` is resolved only by the CLI; the
library entry points (`Server::start`, `Server::bind`) use a state file
only for an explicit directory. `--validate-config` and `--list-devices`
do not touch the file. `state_dir` should be on a local disk: a file
system that hangs stalls the control thread and the stop (§5.6.5).

### 3.2 Validation rules

* Every table uses `deny_unknown_fields`. An unknown key is an error.
* `role = "server"` requires `[server]` and forbids `[client]`.
  `role = "client"` requires `[client]` and forbids `[server]`. Role-only
  keys in `[network]` follow the "Role" column below. A key that belongs to
  the other role is an error.
* Every error message names the full key path (for example
  `server.max_clients: 40 is out of range 1..=16`). Validation reports all
  errors it finds, not just the first.
* Config parsing and validation MUST NOT `unwrap()` or `expect()` on input.
* **Cross-key rule** (story `c11f29`). When both `server.max_target_ms`
  and `server.target_latency_ms` are set, `max_target_ms` MUST NOT be
  below `target_latency_ms`; otherwise it is an error naming
  `server.max_target_ms`. A key of the other role's table (for example
  `server.max_target_ms` under `role = "client"`) is reported by its full
  path as well as the table.
* **Values are rejected, never clamped.** A value outside its range is a
  validation error; it is not clamped into range. This includes the saved
  strip defaults `server.clients.<name>.gain_db` and `.pan`: an
  out-of-range or non-finite value (TOML `nan`, `inf`) fails config load
  with the key path. Admission (§5.3.4) validates the defaults again
  before publishing them, as a backstop, but a config that loaded never
  fails that check. If it did, the session is admitted with the neutral
  strip (the one used when the client name has no saved entry) and a
  warning is logged.
* **Platform check.** Schema validation (parsing, types, ranges and
  cross-key rules) does not depend on the OS, so both examples in
  §3.4/§3.5 parse on every CI OS. A separate platform check rejects
  `output_backend = "wasapi"` off Windows, and any `capture_mode` the
  running OS does not support. It runs after schema validation, at
  startup and in `--validate-config` (exit code 2). *Ruled (Q2).*
* Validation is complete at startup. Runtime-only failures (an address
  that is not assigned to a local interface, a missing device) are reported
  when they happen, with the key path.

### 3.3 Schema

Types: `string`, `bool`, `int` (TOML integer), `float` (TOML float or
integer, read as f64). "IPv4" means a dotted-quad IPv4 literal. *Ruled (Q2):*
v1 accepts IPv4 only; IPv6 is post-1.0. Ranges are inclusive. **Req** means
required.

| Key | Type | Default | Range / allowed values | Req | Role | Purpose |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `role` | string | — | `"server"`, `"client"` | Req | both | Selects the runtime role. |
| `network.bind_ip` | string (IPv4) | — | Unicast or loopback; not `0.0.0.0`, multicast or broadcast | Req | both | All sockets (TCP, UDP, mDNS) bind only here, pinning traffic to the 10 GbE NIC. |
| `network.control_port` | int | `55101` | 1–65535 | opt | server | TCP control listener port. |
| `network.audio_port` | int | `55100` | 1–65535 | opt | server | UDP audio port; sent to clients as `server_welcome.udp_port`. |
| `network.mdns_enabled` | bool | `true` | — | opt | server | Advertise over mDNS (planned for 1.0). Until then it is accepted and has no effect, apart from a one-time `warn` log. |
| `network.dscp_ef` | bool | `true` | — | opt | both | Mark control and audio sockets DSCP EF (46, TOS byte `0xB8`). Best effort (§4.D). |
| `network.server_addr` | string | — | `"IPv4:port"` (port 1–65535) or `"auto"`; the IP follows the `bind_ip` rule: unicast or loopback, not `0.0.0.0`, multicast or `255.255.255.255` | Req | client | Server control endpoint. `"auto"` uses mDNS discovery (planned for 1.0). Until it lands, `"auto"` passes validation but fails at runtime with a clear error. |
| `server.output_device` | string | `"default"` | 1–256 chars | opt | server | Output device. `"default"` is the default console render endpoint. Otherwise the match is a case-insensitive exact friendly-name match first, then a unique case-insensitive substring match. No match or an ambiguous match is a startup error that lists the devices. |
| `server.output_backend` | string | `"wasapi"` | `"wasapi"`, `"wav"` | opt | server | `"wav"` is the test backend of §3.6. Schema validation accepts both values on every OS. Choosing `"wasapi"` on a non-Windows OS fails the platform check (§3.2), not the parse. *Ruled (Q2).* |
| `server.target_latency_ms` | float | **none** | 2.0–50.0 | opt | server | **Floor** for the adaptive per-client buffer target: `max(target_latency_ms, observed_burst + render_period + 2 ms)`, further floored by the low-watermark margin (§5.6.4). If absent, the adaptive term alone applies. |
| `server.max_target_ms` | float | **none** | 10.0–120.0, and not below `target_latency_ms` when both are set | opt | server | **Cap** on the adaptive per-client buffer target, server-wide (§5.6.4, story `c11f29`): the applied target is at most this, but never below what the client's typical burst period needs. If absent, the target is not capped: continuity wins over latency. With a cap, a network hold longer than the capped target covers costs a dropout. |
| `server.max_clients` | int | `8` | 1–16 | opt | server | Number of pre-allocated slots (§5.3). Valid `client_id` values are `0..max_clients`. |
| `server.master_gain_db` | float | `0.0` | −60.0–+6.0 | opt | server | Master bus gain applied before the limiter (§5.9). *Ruled (Q2).* |
| `server.limiter_ceiling_db` | float | `-0.3` | −20.0–0.0 | opt | server | Limiter ceiling in dBFS (§5.9). |
| `server.api_bind` | string | `"127.0.0.1:55102"` | `"IPv4:port"` with a loopback IP (*Ruled (Q2)*); MUST NOT equal `bind_ip:control_port` | opt | server | Local HTTP/WS API (planned for 1.0). Accepted but unused until then. |
| `server.clients.<name>` | table | — | `<name>` follows the client-name rule below | opt | server | Saved defaults for the client with that `client_name`. |
| `server.clients.<name>.gain_db` | float | `0.0` | −60.0–+12.0 | opt | server | Initial strip gain (§5.8). |
| `server.clients.<name>.muted` | bool | `false` | — | opt | server | Initial mute state. |
| `server.clients.<name>.pan` | float | `0.0` | −1.0–+1.0 | opt | server | Initial pan/balance (§5.8). *Ruled (Q2).* |
| `server.state_dir` | string | `"default"` | 1–1024 chars: `"default"`, `"none"` or a directory path | opt | server | Directory of the burst memory's state file `burst-memory.toml` (§3.1 "State directory", §5.6.5). `"default"` is the per-user state directory, `"none"` uses no file. |
| `server.wav.path` | string | — | Non-empty file path | Req if `output_backend = "wav"`; forbidden otherwise | server | WAV file the test sink writes (§3.6). |
| `server.wav.sample_rate` | int | `48000` | §4.C rate set | opt | server | Test sink's `fs_out`. |
| `server.wav.block_frames` | int | `480` | 16–4096, and `block_frames / sample_rate ≤ 40 ms` (≤ 1764 at 44.1 kHz, ≤ 1920 at 48 kHz) | opt | server | Test sink render block size. |
| `client.name` | string | — | Client-name rule | Req | client | Stable human-readable identity; sent as `client_hello.client_name`. |
| `client.packet_duration_ms` | float | `1.0` | Exactly `1.0` or `2.0` | opt | client | Nominal packet duration, which sets the packetizer's maximum packet size (§4.B.6). |
| `client.capture_mode` | string | `"auto"` | `"auto"`, `"process_tap"`, `"loopback"`, `"pipewire_sink"`, `"mock"` | opt | client | Capture backend. `"auto"` picks `loopback` on Windows, `process_tap` on macOS and `pipewire_sink` on Linux. A mode not supported on the running OS fails the platform check (§3.2), not the parse. `"mock"` is the test source of §3.6. |
| `client.capture_device` | string | `"default"` | 1–256 chars | opt | client | Windows: the render endpoint to loopback (`"default"` follows the default console endpoint; other values match like `output_device`). Linux: the virtual sink's `node.name` (`"default"` means `"lanmixer"`). macOS: ignored, with a `warn` log if it is not `"default"`. |
| `client.mute_local_output` | bool | `false` | — | opt | client | macOS only: tap with `CATapMuteBehavior.mutedWhenTapped`. Ignored on other OSes, with a `warn` log if it is `true`. |
| `client.reconnect_backoff_ms` | int | `500` | 100–5000 | opt | client | Initial reconnect delay. It doubles after each failure, up to a fixed cap of 5000 ms (§4.A.6). |
| `client.mock.frequency_hz` | float | `997.0` | 1.0–20000.0 | opt | client | Mock tone frequency (`capture_mode = "mock"` only; the table is forbidden otherwise). |
| `client.mock.level_dbfs` | float | `-20.0` | −120.0–0.0 | opt | client | Mock tone peak level. |
| `client.mock.sample_rate` | int | `48000` | §4.C rate set | opt | client | Mock stream rate. |
| `client.mock.channels` | int | `2` | 1, 2 | opt | client | Mock channel count. |
| `client.mock.block_frames` | int | `480` | 16–4096, and `block_frames / sample_rate ≤ 40 ms` (≤ 1764 at 44.1 kHz, ≤ 1920 at 48 kHz) | opt | client | Mock capture block size. |
| `client.mock.drift_ppm` | float | `0.0` | −1000.0–+1000.0 | opt | client | Mock clock error relative to the wall clock. |

When `capture_mode = "mock"`, an omitted `[client.mock]` table means all
defaults.

**Client-name rule:** 1–32 characters from `[A-Za-z0-9._-]`. Names are
case-sensitive.

There is **no** `silence_gate_db` key. v1 has no silence gate
(amendment 5). The key is rejected as unknown.

### 3.4 Server example (Computer A)

This file is reproduced verbatim as `config/server.example.toml`.

```toml
role = "server"

[network]
bind_ip = "10.0.10.1"           # the 10 GbE NIC address; never 0.0.0.0
control_port = 55101            # TCP control channel
audio_port = 55100              # UDP audio
mdns_enabled = true             # planned for 1.0; no effect yet
dscp_ef = true                  # best effort; Windows may need a QoS policy

[server]
output_device = "USB DAC"       # "default", or exact/substring friendly name
output_backend = "wasapi"
# target_latency_ms = 10.0      # optional floor (2.0-50.0); no default, adaptive if absent
# max_target_ms = 60.0          # optional cap (10.0-120.0); no default, uncapped if absent
max_clients = 8                 # 1-16 pre-allocated slots
master_gain_db = 0.0
limiter_ceiling_db = -0.3       # dBFS
api_bind = "127.0.0.1:55102"    # local API (planned for 1.0), loopback only
# state_dir = "default"         # burst memory file; "default", "none" or a directory

# Optional per-client saved defaults, matched by client_name
[server.clients."mac-b"]
gain_db = 0.0
muted = false
pan = 0.0

[server.clients."win-c"]
gain_db = 0.0
muted = false
pan = 0.0

[server.clients."linux-d"]
gain_db = -3.0
muted = false
pan = 0.0
```

### 3.5 Client example (Computers B, C, D)

This file is reproduced verbatim as `config/client.example.toml`.

```toml
role = "client"

[network]
bind_ip = "10.0.10.2"           # the 10 GbE NIC address
server_addr = "10.0.10.1:55101" # "IPv4:port", or "auto" (mDNS, planned for 1.0)
dscp_ef = true

[client]
name = "mac-b"                  # 1-32 chars of [A-Za-z0-9._-]
packet_duration_ms = 1.0        # 1.0 or 2.0
capture_mode = "auto"           # auto | process_tap | loopback | pipewire_sink | mock
capture_device = "default"      # Windows loopback endpoint / Linux sink name
mute_local_output = true        # macOS only
reconnect_backoff_ms = 500      # initial backoff; doubles up to 5000 ms
```

### 3.6 Test backends (*Ruled (Q2)*)

The walking skeleton (story `9e8f77`) and the integration tests run the
real server and client runtimes without audio hardware, on Windows and Linux
in the PR checks and on macOS in the nightly workflow:

* **Client `capture_mode = "mock"`** generates a sine wave
  (`client.mock.*`) in blocks of `block_frames`. Blocks are paced by the
  wall clock scaled by `(1 + drift_ppm·10⁻⁶)`. Each block goes through the
  normal capture ring → sender path. The client's mock capture driver
  thread runs at the same elevated priority as a real capture thread
  (§5.1; a failure to elevate is not fatal), so a mock client stands in
  for a real one on a busy host (story `36c322`).
* **Server `output_backend = "wav"`** uses the `[server.wav]` render sink.
  It pulls `block_frames` frames every `block_frames / sample_rate`
  seconds of wall clock and writes 2-channel 32-bit float WAV to
  `server.wav.path`. It reports a render period of `block_frames`. The
  sink writes the RIFF header with placeholder sizes when it opens the
  file and **finalizes the RIFF and `data` chunk sizes on clean
  shutdown**. A file left by a crash may have unfinalized sizes.
  Overdue blocks after a late wake-up are pulled back to back, each
  stamped with its actual wake time, so the file keeps every frame (the
  render DLL's render-gap rule, §5.6.2, keeps `Ŷ` on the device line
  across such a catch-up). The
  driver thread records, for tests, its worst sleep overshoot, longest
  render callback and longest file write, with the time of each, and a
  test can block it once after a file write (story `8e80f2`,
  `lanmixer_audio::mock::wav_sink_delays` and `inject_wav_sink_stall`).
  Neither changes the audio or the block timing of a run. The wait for the
  device lock before a block fires, and the driver's own bookkeeping
  between blocks, are not part of the record (a few microseconds on a
  running stream; a host stall there is in no kind). Its stop also
  records, for tests and the server's shutdown log, how long each step
  took: the driver thread's join (with the time the driver ended and the
  last block it fired), the device lock, and the finalize's flush and
  close (story `11a734`,
  `lanmixer_audio::mock::wav_sink_stop_delays`). This changes no audio,
  timing or wait. The sink finalizes the sizes and closes the file
  without syncing it to stable storage (story `be2d1b`); durability
  across a power loss or an OS crash is not required of a test and
  diagnostic backend, and a reader on the same machine sees the final
  sizes once the stop returns.
* In unit tests, the same mock types run on the virtual clock from
  `lanmixer-audio::mock` instead of the wall clock.

---

## 4. Network & Wire Protocol Specification

### 4.A Control Plane (TCP)

#### 4.A.1 Connection and framing

* The server listens on `bind_ip:control_port`. The client binds its
  socket to `bind_ip:0` before it connects to `server_addr`.
* Each frame is `[u32 big-endian length N][N bytes of UTF-8 JSON]`.
  **1 ≤ N ≤ 4096** (the 4 KiB cap). A receiver that reads `N = 0` or
  `N > 4096` MUST reject the frame before allocating anything. It treats
  this as a `protocol_error` (§4.A.5).
* The payload MUST be valid UTF-8 and exactly one JSON object.
* The decoder is incremental. It MUST handle frames that arrive one byte at
  a time and several frames that arrive in one read.

Example: the payload `{"type":"ping","seq":7,"client_monotonic_us":1234567}`
is 53 bytes, so the frame on the wire is `00 00 00 35` followed by those 53
bytes.

#### 4.A.2 JSON encoding rules

* Messages are **internally tagged**: each object has a `"type"` string
  whose value is the snake_case message name. Field names are snake_case.
* **Unknown fields are ignored.** This allows forward-compatible
  additions. A field is *unknown* when it is not in the field table of
  the message's `type` (§4.A.3). An unknown field's value MUST be
  syntactically valid JSON; receivers need not validate it further.
  Whether an out-of-range number (`1e999`) or a lone surrogate escape
  inside an unknown field is accepted is implementation-defined; senders
  MUST NOT send either. There is no nesting-depth limit beyond the
  4096 B cap (§4.A.1); decoders MUST skip unknown values without
  unbounded recursion.
* A known message with a missing required field, a field of the wrong JSON
  type, an integer out of range for its declared type, or a duplicate of
  a field declared for that message type is a `protocol_error`. Duplicate
  unknown keys are accepted and ignored. An integer field MUST be a JSON
  integer with no fraction or exponent.
* `null` is not "absent". An optional field (`ping.last_rtt_us`,
  `goodbye.session_id`, `goodbye.message`) present with `null` is a
  wrong-type `protocol_error`.
* An **unknown `type`** is a `protocol_error`.
* **Version first.** The receiver of `client_hello` (the server) or of
  `server_welcome` (the client) first decodes only `type` and
  `protocol_version`. The result is `version_mismatch` only when
  `protocol_version` is a JSON integer in 0–2⁶⁴−1 other than 1, including
  values above the `u32` range (an explicit exception to the integer-range
  rule above, in the bullet on out-of-range integer fields), and even
  when other fields are missing or malformed, because a future version
  may change them. A `protocol_version` that is missing,
  duplicated, not a number, negative, written with a fraction or
  exponent, or ≥ 2⁶⁴ is a `protocol_error`. The full decode, and any
  other `protocol_error`, happens only for version 1.
* Integer types: `u8` 0–255, `u16` 0–65535, `u32` 0–4294967295, and `u64`
  0–2⁶⁴−1. Field tables may narrow these ranges.

#### 4.A.3 Messages

`C→S` is client to server; `S→C` is server to client.

**`client_hello`** (C→S, first frame on the connection)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `protocol_version` | u32 | MUST be `1` (§4.A.5) |
| `client_uuid` | string | RFC 4122 UUID, 36-char lowercase hyphenated form. Generated once per client process (random v4) and reused on every reconnect from that process. |
| `client_name` | string | Client-name rule (§3.3) |
| `os` | string | `"windows"`, `"macos"`, `"linux"` |
| `sample_rate` | u32 | §4.C rate set |
| `channels` | u8 | 1 or 2 |
| `sample_format` | string | `"f32le"` |
| `packet_duration_ms` | u8 | 1 or 2 (informational) |
| `capture_block_frames` | u32 | ≥ 1, otherwise `bad_format`. The capture block size in stream frames; a client that cannot know it exactly sends its expected capture period in frames. Gives the hint of the burst estimate (§5.6.4). |

The stream epoch at `client_hello` is implicitly **0**.

**`server_welcome`** (S→C, reply to a valid `client_hello`)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `protocol_version` | u32 | `1` |
| `client_id` | u16 | Slot index, `< max_clients` |
| `session_id` | u32 | Random, nonzero, unique among live slots (§4.A.4) |
| `udp_port` | u16 | The server's `audio_port` |
| `server_sample_rate` | u32 | Current `fs_out`, or `0` if no output device is open |
| `heartbeat_interval_ms` | u32 | 100–10000; the server sends `1000` |

**`format_update`** (C→S, during a session)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `session_id` | u32 | MUST equal the session's `session_id`, otherwise `protocol_error` |
| `stream_epoch` | u8 | The new epoch: previous epoch + 1, wrapping 255 → 0. It MUST differ from the current epoch, otherwise `protocol_error`. |
| `sample_rate` | u32 | §4.C rate set, otherwise `bad_format` |
| `channels` | u8 | 1 or 2, otherwise `bad_format` |

There is no acknowledgement. The server adopts the new epoch and format
(§4.B.5). An unsupported format closes the session with `goodbye`
reason `bad_format`.

**`ping`** (C→S)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `seq` | u32 | Increments by 1 (wrapping) per ping; starts at 0 for each session |
| `client_monotonic_us` | u64 | Client monotonic clock in µs at send time |
| `last_rtt_us` | u64 | Optional. The client's most recent measured RTT, for server telemetry. |

**`pong`** (S→C, sent immediately on each `ping`)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `seq` | u32 | Echoed from the ping |
| `client_monotonic_us` | u64 | Echoed from the ping |

The client computes RTT = now − `client_monotonic_us`.

**`goodbye`** (either direction)

| Field | Type | Range / rule |
| :--- | :--- | :--- |
| `reason` | string | A reason code from the table below |
| `session_id` | u32 | Optional. Absent before `server_welcome`. |
| `message` | string | Optional human-readable detail, ≤ 256 chars |

After sending `goodbye`, the sender flushes, shuts down its write half and
closes the socket within 1 s. A receiver of `goodbye` closes the
connection.

| Reason code | Sent by | When |
| :--- | :--- | :--- |
| `version_mismatch` | either | The awaited handshake message carries a `protocol_version` that is a JSON integer in 0–2⁶⁴−1 other than 1 (§4.A.2): `client_hello` at the server in AwaitHello, `server_welcome` at the client in AwaitWelcome. Any other invalid `protocol_version`, and a bad version in any other message or state (a `server_welcome` received by the server as a connection's first frame; a hello or welcome inside a session), is a `protocol_error` |
| `server_full` | server | No free slot (all slots are Active or Releasing), or every `session_id` draw collided (§4.A.4) |
| `bad_format` | server | `sample_rate`, `channels` or `sample_format` is outside §4.C, or `capture_block_frames` is 0 |
| `timeout` | either | Hello deadline, heartbeat loss, partial-frame deadline, or a 3 s data-plane stall (§5.3.4) |
| `protocol_error` | either | Framing violation, malformed JSON, unknown `type`, a message invalid in the current state, or a bad field |
| `name_in_use` | server | `client_name` is held by a live session with a **different** `client_uuid` (*Ruled (Q3)*) |
| `replaced` | server | Sent on the **old** session when a new `client_hello` arrives with the same `client_uuid`; also sent, without `session_id`, to a parked admission that a newer `client_hello` with the same `client_uuid` supersedes (§4.A.5) |
| `shutdown` | either | Normal shutdown |

An unknown reason code is treated as `protocol_error` for logging. The
connection is closed either way.

Example frames (payloads):

```json
{"type":"client_hello","protocol_version":1,"client_uuid":"6f1c2a9e-3b7d-4c55-9a0e-2f4b8d1e7c33","client_name":"win-c","os":"windows","sample_rate":48000,"channels":2,"sample_format":"f32le","packet_duration_ms":1,"capture_block_frames":480}
{"type":"server_welcome","protocol_version":1,"client_id":2,"session_id":2914052317,"udp_port":55100,"server_sample_rate":48000,"heartbeat_interval_ms":1000}
{"type":"format_update","session_id":2914052317,"stream_epoch":1,"sample_rate":44100,"channels":2}
{"type":"goodbye","reason":"server_full","message":"8 of 8 slots in use"}
```

#### 4.A.4 Identifiers

* `session_id`: a random **nonzero** u32 from the OS CSPRNG, chosen per
  session and unique among all slots that are not Free. `0` is never
  valid. The server makes a bounded number of draws, skipping 0 and the
  ids of slots that are not Free. If every draw collides, the hello is
  refused with `server_full`.
* `client_id`: the index of the slot assigned to the session,
  `0 ≤ client_id < max_clients`. It is reused after the slot is freed;
  `session_id` tells sessions apart.
* `client_uuid`: identifies a client process across reconnects (see
  `replaced`).

#### 4.A.5 Session state machines

**Server, per accepted connection:**

1. **AwaitHello.** The first frame MUST be a `client_hello` and MUST arrive
   within **2 s** of accept. Otherwise the server sends `goodbye`
   (`timeout` or `protocol_error`) and closes.
2. **Validate the hello**, in this order:
   * `protocol_version ≠ 1` (decoded first, §4.A.2) → `version_mismatch`
     with a `message` stating "server supports protocol_version 1".
   * Format outside §4.C, or `capture_block_frames = 0` → `bad_format`.
   * A live session with the same `client_uuid` exists → that old session
     gets `goodbye replaced` and is released (§5.3). The new connection's
     admission is then **deferred** for up to **200 ms**, until that slot's
     render ack (Releasing → Free) arrives. A reconnect therefore normally
     gets the freed slot, not `server_full`. If no ack arrives within
     200 ms, the checks below run anyway. The deferral is a parked
     admission with a deadline, **not a blocking wait**. While it is
     pending, the control thread keeps serving every other session, the
     ≤ 100 ms `stalled_since` poll (§5.3.4) and other connections.
     A `client_hello` whose `client_uuid` matches a parked admission
     supersedes it: the parked connection gets `goodbye replaced` without a
     `session_id` (it never had a welcome), and the newcomer parks on the
     same slot with a fresh 200 ms deadline. At most one admission per
     `client_uuid`, and per slot, is therefore parked. A complete frame
     from a connection whose admission is parked is a `protocol_error`.
   * A live session with the same `client_name` and a different UUID
     exists → `name_in_use`.
   * No Free slot → `server_full`.
3. **Activate.** Take the lowest-index Free slot, generate `session_id`,
   store the slot's hint and burst seed (the burst memory entry of the
   hello's `client_name`, §5.6.5), activate the slot (§5.3), and send
   `server_welcome`.
4. **Session.** Valid frames are `ping` (answered with `pong`),
   `format_update` and `goodbye`. Any other type, including a second
   `client_hello`, is a `protocol_error`.
5. **Release.** On `goodbye`, EOF, an error, a timeout, or a server-side
   release, the slot is released (§5.3) and the socket is closed.

**Client:**

1. **Connect** with a **2 s** connect timeout. Send `client_hello`.
2. **AwaitWelcome.** `server_welcome` MUST arrive within **2 s**. If its
   `protocol_version ≠ 1` (decoded first, §4.A.2), send
   `goodbye version_mismatch` and close. Between `client_hello` and
   `server_welcome` the client sends nothing of its own accord (no `ping`,
   and no `goodbye` on shutdown or on the welcome timeout: it just
   closes); it sends a `goodbye` only in answer to an invalid frame from
   the server.
3. **Session.** Start sending UDP (§4.B) to `<server control IP>:udp_port`
   from a socket bound to `bind_ip:0`. Send `ping` every
   `heartbeat_interval_ms`. A session without a capture (it was lost and
   is not back yet, §6.2) sends pings only. A capture re-init that is not
   yet announced (it completed after the `client_hello` was sent, or while
   the capture was away) is announced by `format_update` before the first
   datagram (§4.B.5).
4. **Backoff.** After any failure or close, wait the backoff delay, then go
   to step 1. The delay starts at `reconnect_backoff_ms`, doubles after
   each failed attempt, is capped at **5000 ms**, and resets to the initial
   value after a `server_welcome` is received. After `version_mismatch`,
   the client logs an error and waits at the 5000 ms cap on every attempt.

#### 4.A.6 Timeouts and resource caps

| Rule | Value |
| :--- | :--- |
| Max control frame payload | 4096 B |
| Hello deadline (server) | 2 s from accept |
| Connections in AwaitHello at once | ≤ 4, counting only connections that have not yet sent a complete frame; a parked admission (§4.A.5) does not count. Further connections are accepted and closed at once, without a `goodbye`. |
| Parked admissions | At most one per `client_uuid` and per slot, so ≤ `max_clients`; each for ≤ 200 ms. |
| Closing connections (after a `goodbye`, until the peer closes or 1 s passes) | ≤ 64. One more drops the oldest closing connection at once. |
| Server stop | `goodbye shutdown` to every connection, then at most 200 ms for the render acks and for the peers to close; a connection still open then is dropped. Once shutdown has begun, no new connection is accepted: one that arrives is left unaccepted and ends, without a `goodbye`, when the listener closes. If the peer sends around the drop the close can become a reset, which on Windows can destroy a `goodbye` the peer has received but not yet read. `goodbye shutdown` is therefore best effort; a peer treats a connection that ends without one as an ordinary close. |
| Partial-frame deadline | Once the first byte of a frame (length prefix included) arrives, the whole frame MUST arrive within 2 s, otherwise `timeout`. |
| Send timeout | 2 s without progress. If it expires, close without a `goodbye`. |
| Heartbeat (client side) | If no `pong` arrives for 3 consecutive pings (3 × interval since the last pong), disconnect and back off. |
| Heartbeat (server side) | If no frame arrives for 3 × `heartbeat_interval_ms`, send `goodbye timeout` and release the slot. |
| Connect / welcome timeout (client) | 2 s each |
| Reconnect backoff | `reconnect_backoff_ms` doubling, capped at 5000 ms |

### 4.B Audio Data Plane (UDP)

#### 4.B.1 Header (24 bytes, little-endian)

| Offset | Size | Type | Field | Rule |
| :--- | :--- | :--- | :--- | :--- |
| 0 | 2 | `[u8; 2]` | `magic` | ASCII `"LM"` = `0x4C 0x4D` |
| 2 | 1 | `u8` | `version` | `1` |
| 3 | 1 | `u8` | `flags` | §4.B.2 |
| 4 | 2 | `u16` | `client_id` | `< max_clients` |
| 6 | 1 | `u8` | `channels` | `1` or `2` |
| 7 | 1 | `u8` | `sample_format` | `0` = f32 LE; anything else is rejected |
| 8 | 4 | `u32` | `session_id` | Nonzero; equal to the session's `session_id` |
| 12 | 4 | `u32` | `seq` | Wrapping datagram sequence number (§4.B.4) |
| 16 | 4 | `u32` | `frame_index` | Wrapping stream-rate index of the payload's first frame (§4.B.4) |
| 20 | 2 | `u16` | `frame_count` | Frames in the payload, **≥ 1** |
| 22 | 1 | `u8` | `stream_epoch` | Format epoch (§4.B.5) |
| 23 | 1 | `u8` | `reserved` | MUST be `0` |

Field sizes: 2+1+1+2+1+1+4+4+4+2+1+1 = **24 bytes**.

**Payload:** `frame_count × channels × 4` bytes of interleaved IEEE-754
binary32 little-endian samples: frame 0 channel 0, frame 0 channel 1,
frame 1 channel 0, and so on. There is no padding and no trailer.

**Datagram size:** `24 + frame_count × channels × 4` MUST NOT exceed
**1400 bytes**, so IP fragmentation never occurs on a 1500-byte MTU. The
payload is therefore at most 1376 bytes. The largest `frame_count` is
**344** for mono and **172** for stereo.

Encoding example: `client_id` 3, stereo, `session_id 0x1A2B3C4D`, `seq` 5,
`frame_index` 240, `frame_count` 48, epoch 0, no flags. The datagram is
24 + 48×2×4 = 408 bytes, and its header is:

```text
4C 4D 01 00 03 00 02 00 4D 3C 2B 1A 05 00 00 00 F0 00 00 00 30 00 00 00
```

#### 4.B.2 Flags

| Bit | Mask | Name | Meaning |
| :--- | :--- | :--- | :--- |
| 0 | `0x01` | `RESET_STREAM` | This datagram starts a new timeline (§4.B.4). |
| 1 | `0x02` | `END_OF_STREAM` | This datagram carries the last frames of the current timeline. |
| 2–7 | `0xFC` | — | MUST be 0. A datagram with any of these bits set is rejected. |

There is no silence flag. v1 never gates silence (amendment 5). Both bits
may be set on one datagram: a one-datagram timeline.

#### 4.B.3 Receiver validation (decode)

The decoder MUST NOT panic on any input. It rejects (drops and counts as
`malformed`) any datagram where:

1. the length is < 24 or > 1400;
2. `magic ≠ "LM"`, `version ≠ 1`, `flags & 0xFC ≠ 0`,
   `sample_format ≠ 0`, `channels ∉ {1, 2}`, `reserved ≠ 0`,
   `frame_count = 0`, or `session_id = 0`;
3. the length ≠ `24 + frame_count × channels × 4`.

The checks run in this order and the first failure is reported: length
< 24, length > 1400, `magic`, `version`, `flags`, `sample_format`,
`channels`, `reserved`, `frame_count`, `session_id`, length mismatch. The
order matters only for diagnostics; every failure counts as `malformed`.

The receive buffer MUST be at least 1500 bytes. A datagram truncated by
the OS fails check 3. Session-level checks (slot, session, source IP,
epoch, channels) follow in §5.4.

#### 4.B.4 `seq`, `frame_index` and timelines

**Wrapping comparison.** Every comparison of `seq` or `frame_index` uses
the wrapping signed delta:

```rust
fn delta(a: u32, b: u32) -> i32 { a.wrapping_sub(b) as i32 }
```

A positive delta means `a` is after `b`. A delta of exactly −2³¹ (bit
pattern `0x8000_0000`) counts as "before". Raw `<` and `>` on these fields
are forbidden.

**`seq` (sender rules).** The first datagram of a session has `seq = 0`.
Each later datagram increments `seq` by 1 (wrapping), across epochs and
resets, for the whole session. A retransmitted or duplicated datagram
keeps its `seq`; v1 senders never retransmit. The receiver uses `seq` only
to detect loss, duplicates and late arrivals.

**`frame_index` (sender rules).** `frame_index` is the stream-rate index of
the datagram's first frame, wrapping at 2³². A **timeline** is a run of
datagrams whose frame indices are contiguous. Within a timeline the next
datagram has `frame_index = prev.frame_index + prev.frame_count`
(wrapping). A new timeline starts with the first datagram of a session,
the first datagram of a new epoch, and every datagram with
`RESET_STREAM`. The sender SHOULD start a new timeline at `frame_index = 0`.
The receiver MUST accept any starting value.

**Sender discontinuities.** If the client's capture path loses frames
(capture-ring overrun, a device glitch reported by the OS):

* If the sender knows the exact number L of lost frames and
  L ≤ `round(fs_in × 0.050)`, it MAY skip ahead:
  `frame_index = expected + L`. The receiver zero-fills that gap.
* Otherwise it MUST set `RESET_STREAM` on its next datagram.

**`RESET_STREAM`.** The datagram is the first of a new timeline. The
receiver ends the current timeline (§5.5) and re-primes. `seq` is still
continuous, so a late `RESET_STREAM` datagram (seq delta < 0) is dropped
like any other late datagram.

**`END_OF_STREAM`.** The datagram's frames are the last of the current
timeline. The receiver plays out what is buffered, fades out at the end
(§5.5.3), and puts the stream in **Idle**. Idle is not a stall: the 50 ms
and 3 s stall timers (§5.3.4) are disarmed. The next accepted datagram
starts a new timeline, whether or not it has `RESET_STREAM`, and re-arms
the timers. A client sends `END_OF_STREAM`:

1. on the last datagram before `goodbye shutdown`;
2. on the last datagram before a `format_update` (a client whose capture
   was re-initialized ends the old timeline as case 3, which also
   satisfies this case; §4.B.5);
3. when its capture source stops delivering frames for a reason the client
   can observe. The case ends with the *EOS marker*: a single-frame
   datagram of 0.0 samples with `END_OF_STREAM` set (see below).

In case 3, the client first sends any remaining captured frames as
ordinary datagrams, with `END_OF_STREAM` set on the last of them. It then
**always** sends the EOS marker, **3 times, back to back, with identical
bytes (the same `seq`)**. This is the one exception to "each datagram
increments `seq`". The marker's `frame_index` continues the timeline
(`prev.frame_index + prev.frame_count`). Losing any single datagram,
including the frame-carrying EOS datagram, therefore still leaves the
slot Idle rather than armed for the 3 s stall release:

* If the frame-carrying EOS datagram arrived, the stream is already Idle.
  The first marker copy starts a one-frame timeline: `Reset`, then 1 zero
  frame, then `EndOfStream`. The render thread handles this from Priming
  (§5.5.3), so it is never audible.
* If it was lost, the first marker copy continues the timeline (or fills
  the gap), and its `END_OF_STREAM` puts the stream in Idle.

The receiver drops copies 2 and 3 as duplicates (§5.4 step 4).

A new session starts Idle-equivalent (§5.3.4). A client with no capture at
session start sends nothing until it has captured frames, and it does
**not** send an EOS marker. Clients MUST NOT send anything on a timer to
replace missing capture data. *Ruled (Q3).*

#### 4.B.5 `stream_epoch` and the FormatUpdate-vs-UDP race

The format of a stream (sample rate and channel count) is set on the
control plane: in `client_hello` for epoch 0 and in `format_update` for
each later epoch. Datagrams do not carry the rate. `stream_epoch` binds
each datagram to the format that applies to it.

* The epoch is `0` from `client_hello`. Each `format_update` increments it
  by 1, wrapping 255 → 0.
* **Sender order for a format change:**
  1. Send the last old-epoch datagram with `END_OF_STREAM`. For a
     capture re-init (§6.2) this step is the case-3 ending of §4.B.4: the
     remaining frames with `END_OF_STREAM` on the last datagram, then the
     EOS marker (3 copies).
  2. Send `format_update` with the new epoch and format on TCP.
  3. Send new-epoch datagrams. The first one starts a new timeline at
     `frame_index = 0`. `seq` continues from the old epoch's last datagram
     + 1 (the marker's copies count once, §4.B.4); no `RESET_STREAM` is
     needed.
* **Receiver:** the control thread validates the `format_update` and
  publishes `(epoch, rate, channels)` to the slot as one atomic word
  (§5.3.2). The network thread compares each datagram's `stream_epoch` to
  the slot's current epoch **for equality only**:
  * equal → continue with §5.4;
  * different → drop the datagram and count it in `wrong_epoch`.
* **The race.** TCP and UDP are not ordered relative to each other, so:
  * old-epoch datagrams that arrive *after* the server applies the update
    are dropped as `wrong_epoch`. The old timeline was already ended by
    `END_OF_STREAM`, or it is ended by the epoch switch;
  * new-epoch datagrams that arrive *before* the server applies the update
    are dropped as `wrong_epoch`. The new timeline starts with the first
    new-epoch datagram accepted after the switch. The loss of those first
    few milliseconds is accepted, because the stream re-primes anyway.
* Equality comparison of a u8 can in theory accept a datagram that is 256
  epochs stale. That needs 256 format changes within one datagram's
  flight time, which is not considered.

#### 4.B.6 Packetizer

The client sender thread drains its capture ring (§6.5). Each drain yields
a **block** of `n ≥ 1` frames. The sender splits the block into datagrams
with this rule:

```text
m          = packet_duration_ms            (integer: 1 or 2)
nominal    = round(fs_in × m / 1000)       = (fs_in × m + 500) / 1000  in integer arithmetic
max_dgram  = floor(1376 / (channels × 4))  = 344 (mono), 172 (stereo)
P          = min(nominal, max_dgram)       largest frame_count the sender uses
k          = ceil(n / P)                   datagrams for this block
q          = floor(n / k),  r = n mod k
sizes      = the first r datagrams carry q + 1 frames, the other k − r carry q frames
```

All `k` datagrams differ in size by at most one frame, and every size is
≤ `P` ≤ `max_dgram`, so every datagram is ≤ 1400 bytes. The proof: if
`r > 0` then `q < n/k ≤ P`, so `q + 1 ≤ P`.

When `n = nominal`, this reduces to the Gate 1 rule: "if nominal > max,
split into `ceil(nominal / max)` packets differing by ≤ 1 frame". The
general form also covers capture blocks that are not a multiple of
`nominal`, such as a 1024-frame PipeWire quantum. *Ruled (Q1):* the
sender does not hold frames back to fill a nominal packet.
Each drained block is sent at once, which adds no latency.

**Worked examples, one nominal block (`n = nominal`):**

| fs_in | m | nominal | Mono: frame_count per datagram → datagram size | Stereo: frame_count per datagram → datagram size |
| ---: | ---: | ---: | :--- | :--- |
| 44100 | 1 | 44 | 44 → 200 B | 44 → 376 B |
| 48000 | 1 | 48 | 48 → 216 B | 48 → 408 B |
| 88200 | 1 | 88 | 88 → 376 B | 88 → 728 B |
| 96000 | 1 | 96 | 96 → 408 B | 96 → 792 B |
| 176400 | 1 | 176 | 176 → 728 B | 176 > 172: 2 × 88 → 728 B each |
| 192000 | 1 | 192 | 192 → 792 B | 192 > 172: **2 × 96** → 792 B each |
| 44100 | 2 | 88 | 88 → 376 B | 88 → 728 B |
| 48000 | 2 | 96 | 96 → 408 B | 96 → 792 B |
| 88200 | 2 | 176 | 176 → 728 B | 2 × 88 → 728 B each |
| 96000 | 2 | 192 | 192 → 792 B | 2 × 96 → 792 B each |
| 176400 | 2 | 353 | 353 > 344: 177 + 176 → 732 B, 728 B | 3 datagrams: 118 + 118 + 117 → 968 B, 968 B, 960 B |
| 192000 | 2 | 384 | 384 > 344: 2 × 192 → 792 B each | 3 × 128 → 1048 B each |

Datagram size = 24 + frames × channels × 4. For example, 192 kHz stereo at
1 ms: nominal 192, max_dgram 172, P 172, k = ceil(192/172) = 2,
q = 96, r = 0. That gives two datagrams of 96 frames, each
24 + 96×8 = 792 B.

**Worked examples, capture blocks (stereo, m = 1):**

| fs_in | Block n | P | k | Sizes | Datagram bytes |
| ---: | ---: | ---: | ---: | :--- | :--- |
| 48000 | 480 (10 ms WASAPI) | 48 | 10 | 10 × 48 | 408 |
| 48000 | 1024 (PipeWire quantum) | 48 | 22 | 12 × 47 + 10 × 46 (564 + 460 = 1024) | 400 / 392 |
| 48000 | 128 | 48 | 3 | 43 + 43 + 42 | 368 / 368 / 360 |
| 44100 | 441 (10 ms) | 44 | 11 | 1 × 41 + 10 × 40 (41 + 400 = 441) | 352 / 344 |
| 192000 | 1920 (10 ms) | 172 | 12 | 12 × 160 | 1304 |

The datagrams of one block are sent back to back, in order, with
consecutive `seq` and contiguous `frame_index`.

### 4.C Supported stream formats (normative)

| Property | Supported values |
| :--- | :--- |
| Client stream sample rate `fs_in` | 44100, 48000, 88200, 96000, 176400, 192000 |
| Client stream channels | 1 (mono), 2 (stereo; channel 0 = left, 1 = right) |
| Sample format | f32 LE (`sample_format = 0`, `"f32le"`) |
| Server output rate `fs_out` | The same rate set. A device mix format at any other rate fails startup or reopen with an error. |
| Server output channels | 1–32 in the device mix format, mapped as in §5.10 |

**Slot pre-allocation is normative:** every slot is sized for the maximum
stream rate × channels, **192000 Hz × 2 channels**, so a format change
never allocates (§5.3.2).

A client whose capture source delivers a format outside this table MUST
convert it before sending (*Ruled (Q4)*). More than 2 channels are
downmixed to stereo:

```text
k = 0.7071
L = FL + k·(FC + SL + BL + FLC + TFL + TBL) + 0.5·(BC + TC + TFC + TBC)
R = FR + k·(FC + SR + BR + FRC + TFR + TBR) + 0.5·(BC + TC + TFC + TBC)
```

A term whose speaker is absent from the channel mask is omitted. For
example, 5.1 with side channels has no BL/BR terms, and 7.1 uses all of
them. LFE and any speaker above `SPEAKER_TOP_BACK_RIGHT` are discarded.
The FL, FR, FC, SL, SR, BL and BR terms are *Ruled (Q4)*; the FLC, FRC, BC
and top-speaker terms are *Provisional* (Appendix B.1). There is **no
normalization**. The largest per-side gain sum of 7.1 is 1 + 3k = 3.12
(+9.9 dB), below the server's ±4.0 ingest clamp (§5.2). 7.1.4 sums to
1 + 5k = 4.54 (+13.1 dB) per side, and a mask with every speaker of the
formula to 1 + 6k + 4·0.5 = 7.24 (+17.2 dB), so a layout with more
speakers than 7.1 can exceed ±4.0 when its channels are near full scale
and in phase. The ingest clamp then hard-limits that sample at ±4.0
before the limiter (§5.9); below ±4.0 the limiter alone handles the
level. A client that cannot get a supported rate at startup logs an error
naming `client.capture_device` and the format and retries the capture
init every 5 s without connecting; any other startup open error exits 1.
While running, every failed re-init (§6.2), whatever the error, is
retried 1 s after the first failure and then every 5 s, with the control
session kept.

### 4.D Socket options and threads

* DSCP EF (`IP_TOS = 0xB8`) on control and audio sockets when
  `dscp_ef = true`. This is best effort. Measured on a real wire
  (story `3ad29e`, 2026-12-14, Windows 11 on both ends: A build
  10.0.26300, C's build not recorded; one /24 through one switch, no QoS
  policy on either machine): C to A audio carried `0xB8` on all 151,353
  datagrams of the D0 session (Npcap on A); C to A control on all 310
  packets at C's NIC in D0 (`pktmon`, egress) and on all 2,428 packets at
  A's NIC in the later phase L capture of story `315a83` (same build and
  configs, no policy); A to C control on all 156 packets at C's NIC in
  D0 (`pktmon`). So on these two machines and this path Windows applied
  `IP_TOS` without a policy, as on A's loopback (story `1655a2`, S3). A path or a Windows setup that strips the mark was not
  measured; a Policy-based QoS policy (`New-NetQosPolicy ...
  -DSCPAction 46`) was not needed and not tested. A switch or router
  may re-mark packets. A failure to set the option is logged once per
  process at `warn` (one latch for all sockets) and is never fatal.
  Marked sockets: the server's TCP listener and UDP socket (before
  `bind`), every accepted control stream (marked explicitly, not left to
  inheritance from the listener), and the client's TCP control socket
  (before `connect`, so the SYN carries it) and UDP audio socket. The
  server's wake socket is local only and is not marked. With
  `dscp_ef = false` the option is not touched. The server's
  `server listening` line and the client's `session started` line carry
  `dscp_ef=on|off|failed`; `on` means the option call succeeded, not that
  the wire carries the mark.
* Server UDP socket: bound to `bind_ip:audio_port`. It SHOULD request
  `SO_RCVBUF` ≥ 1 MiB. One **network receive thread** serves all slots.
  It is in the latency path and runs at elevated priority (Windows: MMCSS
  task "Pro Audio"; failure is logged and not fatal). The thread never
  logs: it elevates itself before its loop and hands the outcome to the
  host thread, which logs it on the `server listening` line
  (`net_priority=ok|unsupported|failed`, a failure also as one `warn`).
  `failed` also stands for a thread that did not report within the wait
  (one `warn`); the statistics keep that as "no outcome". It uses a blocking
  receive without a timeout (on Windows a receive timeout can lose data).
  The server sends a wake datagram to the socket every **5 ms**, so the
  thread services stall timers and slot commands even when no traffic
  arrives. A wake is recognised by its exact source address and payload
  and is never counted. It timestamps each datagram
  with the monotonic clock right after the receive returns. The idle
  network-loop period, and so the stall-poll period, is at most 20 ms on
  average, on Windows too.
* **Time base.** For real backends and the wall-clock mock, the monotonic
  clock is `lanmixer_audio::monotonic_ns()`: process-wide,
  `Instant`-based, with its base captured at the first call. The process
  primes it once at startup. Render and capture block timestamps
  (`BlockInfo::timestamp_ns`) use the same base. The virtual mock backend
  instead uses its own `mock::VirtualClock`, which is not tied to this
  base. Render block timestamps are the wake-up time (§5.6.2, OI-3).
  OS-reported device positions and timestamps are not mixed in.
* Client: see §6.5.
* mDNS record format (M5, story `e3cfe2`). *Placeholder:* not specified in
  v1. mDNS MUST bind only to `bind_ip`'s interface.

---

## 5. Real-Time Audio & DSP Invariants

These are **hard requirements**, enforced in review (§8). Requirements
numbered `TH-n` (§5.11) are the testable numeric thresholds from PLAN §6.

### 5.1 Thread model and real-time rules (amendment 11)

**Audio threads** are the server render thread, OS capture callbacks or
capture event loops on clients, and the client sender thread. On them:

* **No allocation** (`Vec` growth, `String`, `Box`, `format!`, `clone` of
  heap data), **no locks** (`Mutex`, `RwLock`, `Condvar`), and **no
  unbounded blocking**. Logging macros and file I/O are forbidden.
  Indexing that can panic is forbidden; use checked access or proven
  bounds.
* **Allowed:** pre-allocated buffers, lock-free SPSC rings, atomics, bounded
  math, and **bounded waits** that are part of the audio API contract (a
  WASAPI event loop waiting on its event handle with a timeout). A
  non-blocking wake of another thread (`Thread::unpark`, `SetEvent`,
  eventfd write) is allowed.
* **CoreAudio IOProcs and PipeWire process callbacks** only copy frames
  into an SPSC ring, update atomics, and issue a non-blocking wake of the
  sender (§6.5). A separate **sender thread** performs `sendto`.
* The **server network receive thread** is in the latency path. It runs at
  elevated priority (§4.D). Its per-datagram path (§5.4) also follows the
  no-allocation and no-lock rules, and it makes exactly one
  blocking call: the receive, whose wait the 5 ms wake (§4.D) bounds. If
  wakes stop arriving, the thread runs only when a datagram arrives, so
  stall checks wait for traffic, and shutdown waits at most 1 s for the
  thread before it goes on without it. The server warns once when no
  receive of that thread has returned about 100 ms after start-up. A
  datagram also returns the receive, so traffic in that time hides
  undeliverable wakes (they are then reported at shutdown).
* Thread priority: Windows audio threads register with MMCSS
  `AvSetMmThreadCharacteristicsW("Pro Audio")` and revert it on drop.
  Other platforms use the audio API's own real-time thread where it has
  one. The server's network receive thread, the client's sender thread
  and the mock capture driver of `capture_mode = "mock"` are not
  audio-API threads: they elevate themselves through
  `lanmixer_audio::thread_priority` (Windows: MMCSS "Pro Audio"). The mock
  driver's outcome is on the client's `session started` line as
  `capture_priority=` (§6.5). A failure is logged and not fatal. On Linux
  and macOS this is unsupported until stories 907c1a and 7fcbfa.
* The no-alloc harness (`lanmixer-testkit::no_alloc`) MUST cover the codec,
  ingest, PLC, clock, ASRC, channel strip, limiter and mixer process
  paths. Review still checks for locks and syscalls, which the harness
  cannot detect.
* **Device notification callbacks** (`IMMNotificationClient` on Windows,
  §6.1) are OS callbacks on a system thread, not audio threads. Each does
  at most atomic operations and one non-blocking wake of the device watch
  thread: no allocation, lock, logging or COM call, and the endpoint ID
  argument is not read. All COM work of the watch (registration, default
  endpoint lookups, unregistration) happens on that thread.
* **Wake log writer** (§6.1, story `c59652`, diagnostic, only while
  `LANMIXER_WAKE_LOG` is set): `lanmixer-wake-log`, one per WASAPI render
  stream, normal priority, not an audio thread. It drains the render
  thread's SPSC ring, formats and writes the file, and is joined when the
  stream stops, after the render thread, with a last drain. The render
  thread never waits on it; its side is one clock read and one wait-free
  push per wake.
* A panic in any OS callback MUST abort the process (PLAN §4).

### 5.2 Numerics (amendment 9)

* **Sanitize at ingest**, on the network thread, while copying the payload
  into the slot ring and before any sample reaches the ASRC history:
  `s' = if !s.is_finite() { 0.0 } else { s.clamp(-4.0, 4.0) }`.
  For example, `NaN → 0.0`, `+Inf → 0.0`, `1e30 → 4.0` and
  `-7.5 → -4.0`.
* **FTZ and DAZ** are set before any audio is processed (x86-64: MXCSR
  bits 15 and 6; aarch64: FPCR.FZ). The render host's callback wrapper
  sets them at the top of every device callback, before it calls the
  mixer (story `5380bb`; `lanmixer_audio::denormals`, `unsafe` code
  of §2), so they hold whichever thread the backend runs the callback
  on. The mixer in `lanmixer-dsp` does not set them.
* All DSP runs in `f32`, except clock-recovery and phase accumulators,
  which use `f64` (cumulative frame counters are `u64`). One more
  exception: the meter sum of squares Σx² (§5.8) accumulates in `f64`.

### 5.3 Slots and slot lifecycle (amendment 8)

#### 5.3.1 Allocation

At startup the server pre-allocates `max_clients` slots. Nothing is
allocated after that for connect, disconnect, reset or format change. Each
slot owns:

* a **frame ring**: SPSC, element type `[f32; 2]` (one stereo frame),
  capacity **57,600 frames**. That is 300 ms at 192 kHz, about 461 KB per
  slot (57,600 × 8 bytes). The size is chosen so that the Priming occupancy
  bound of §5.6.4 fits at every rate for a render period up to 40 ms.
  The capacity is the same for every stream rate. Mono streams are
  written with `L = R = sample` at ingest, which implements the mono → L+R
  mapping of §5.10.
* an **event queue**: SPSC, capacity 256, carrying `IngestEvent` (§5.3.3)
  from the network thread to the render thread;
* ASRC state sized for the largest filter (§5.7), clock-recovery state,
  channel-strip state and meters;
* the atomic control words of §5.3.2.

#### 5.3.2 Shared state and generations

Fields that a reader must see together are packed into one atomic word, so
they can never tear. A suggested packing:

| Word | Contents | Writer | Readers |
| :--- | :--- | :--- | :--- |
| `state_gen: AtomicU64` | state (u8: Free=0, Active=1, Releasing=2) and generation (u32) | control thread | network, render |
| `session: AtomicU64` | `session_id` (u32) and peer IPv4 (u32) | control thread | network |
| `format: AtomicU64` | `fs_in` (u32), channels (u8), epoch (u8) | control thread | network |
| `stalled_since: AtomicU64` | `0` = not stalled. Otherwise it is **generation-tagged**: bits 63–32 hold the generation and bits 31–0 hold the time of the last accepted datagram, as monotonic ms since server start, wrapping u32 (§5.3.4) | network thread; zeroed by the control thread on Free → Active | control thread |
| `restart_request: AtomicU32` | `0` = none. Otherwise it holds the generation for which the render thread entered Stalled and asks the network thread to start a new timeline (§5.5.2) | render thread (set); network thread (take with `swap(0)`) | network thread |
| `render_ack: AtomicU32` | the last generation for which the render thread finished a release | render thread | control thread |
| strip command words | gain, mute and pan targets, each tagged with the generation (layout below) | control thread / API | render thread |
| telemetry words | §5.12 | network / render | telemetry reader |

A suggested packing for the strip row is one `AtomicU64`:

| Bits | Field |
| :--- | :--- |
| 63–32 | generation (u32) |
| 31–16 | pan, Q15 `i16`: `round(pan × 32767)` |
| 15–1 | gain, centi-dB, 15-bit two's complement |
| 0 | mute |

Gain is quantised to 0.01 dB and pan to 1/32767. Callers validate the
range before publishing. As a safety net the cell clamps, and encodes a
non-finite value as 0 dB (gain) or centre (pan).

The control thread increments the **generation** on every transition into
Active. Generations start at 0 for a never-used slot, so every Active
generation is ≥ 1 (wrapping u32 skips 0). That keeps a tagged
`stalled_since` word nonzero. Every command or telemetry value is tagged
with a generation, except the meter windows, whose rule is in §5.12.
Readers ignore any value whose generation differs from the one they have
bound (this handles stale packets and commands). Orderings: writers
publish with `Release` and readers load with `Acquire`.

**Releasing → Free keeps the generation.** The control thread stores
`state_gen = (Free, g)` with the generation `g` of the released session,
so readers that see Free still see the last generation. The next
activation increments from it.

**Network snapshot.** The network thread reads a slot's words in this
order, each with Acquire: `state_gen`, `session`, `format`, then
`state_gen` again. The re-read is load-bearing. One activation stores
`session` and `format` before `state_gen` (§5.3.4), but a release and a
new activation between the network thread's loads could otherwise pair
generation `g` with the next session's `session` or `format` word. If
the first read is not Active, the snapshot is that state. If the two
`state_gen` reads differ, the snapshot is **torn**: it is treated as not
Active, and the datagram is dropped and counted as `unknown_session`
(§5.4 step 1), like any datagram for a slot that is not Active. There is
no retry loop and no separate counter.

The implementation (`lanmixer_dsp::slot`) packs the words as follows
(informative; any packing that keeps each row in one word is
conforming):

| Word | Bits |
| :--- | :--- |
| `state_gen` | 39–32 state (Free 0, Active 1, Releasing 2); 31–0 generation |
| `session` | 63–32 `session_id`; 31–0 peer IPv4 |
| `format` | 63–32 `fs_in`; 15–8 channels; 7–0 epoch |

#### 5.3.3 Ingest events

The network thread keeps a cumulative **write index** `W: u64` (frames ever
pushed into the ring). The render thread keeps a cumulative **read index**
`R: u64`. Events carry `at = W` at the moment they are pushed, before any
frames they describe:

| Event | Fields | Meaning |
| :--- | :--- | :--- |
| `Reset` | `at`, `generation`, `fs_in`, `channels`, `epoch` | A new timeline starts at `at`. Every session start, epoch change, `RESET_STREAM`, over-limit gap and stall restart produces one. |
| `Gap` | `at`, `len` | Frames `[at, at+len)` are zero fill for lost datagrams. |
| `EndOfStream` | `at` | The current timeline ends at `at`. |

If the event queue has fewer free slots than a datagram needs (up to 2,
§5.4 step 5), the network thread drops the whole datagram and counts
`event_overflow` (§5.4 step 6). A contiguous datagram without
`END_OF_STREAM` needs no slot and is written even when the queue is full.
How the next datagram is handled is set in §5.4 step 6: normally it shows
a gap, but a dropped timeline-start datagram leaves the start pending.

#### 5.3.4 States and transitions

Slot states (control-plane view):

| From | Trigger | To | Actions |
| :--- | :--- | :--- | :--- |
| Free | Valid `client_hello`, slot chosen (§4.A.5) | Active | In this order: (1) store `stalled_since = 0` and `restart_request = 0`; (2) write the `session` and `format` (epoch 0) words; (3) write the strip command words with the saved defaults for the client name (the neutral strip, with a warning, if they fail the backstop, §3.2), tagged with the new generation; (4) generation += 1 (skipping 0) and store `state_gen` = (Active, generation) with Release; (5) send `server_welcome`. Readers that see the new `state_gen` (Acquire) therefore see the cleared and new words. |
| Active | `format_update` accepted | Active | Store the new `format` word. The generation is unchanged. |
| Active | `goodbye`, EOF, I/O error, heartbeat timeout, `replaced`, server shutdown | Releasing | Store `state_gen` (Releasing, same generation). The network thread drops all datagrams for the slot from then on. |
| Active | The control thread's poll (every ≤ 100 ms) loads the `stalled_since` word first, then samples `now_ms`, and finds the word ≠ 0, with a generation tag equal to the slot's current generation and `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000` (data-plane stall, see below) | Releasing | Send `goodbye timeout`, close the TCP connection. |
| Releasing | `render_ack == generation` | Free | Store `state_gen` (Free, same generation) (§5.3.2). The slot can be reused. |
| Releasing | No render ack within 100 ms **and** the render thread reports no device open | Free | Safety valve for when the render loop is not running at all. The 100 ms run on the control thread's monotonic ms clock from the release time: the time at which the control thread stored Releasing (for a stall release, the `now_ms` its poll sampled). Store `state_gen` (Free, same generation), as above. |

Stream states (render-side view of an Active slot):

| State | Output | Read index `R` | Exit |
| :--- | :--- | :--- | :--- |
| **Priming** | silence | Does not advance. Frames before the latest `Reset.at` are discarded. | The exit is not taken in the block that applies a `Reset` rebind (§5.5.3). Otherwise, when available frames ≥ target frames (§5.6.4) and both DLLs have a point (§5.6.2, `has_point`): Streaming, with a 2 ms fade-in, after discarding the excess above target (§5.6.3); clock loop as in §5.6.3. `EndOfStream` → discard frames before `at`, Idle; `Reset` → discard frames before `at`, rebind the format, Priming (§5.5.3). Exception, in a Priming entered by a re-buffer (§5.5.2): an `EndOfStream{at}` or same-generation `Reset{at}` with `at > R + φ` → Streaming with a 2 ms fade-in once `W ≥ at`, which plays out to `at` (§5.5.3, final segment after a re-buffer). |
| **Streaming** | ASRC output | Advances by consumption | Re-buffer → Priming (§5.5.2; tested first). Low watermark → Concealing (§5.5.1). Gap → fade around the gap and stay. `Reset`/`EndOfStream` → play out to `at`, then Priming / Idle. Output device (re)open → Priming, `R` kept (an ordinary Priming, §5.6.2). |
| **Concealing** | silence after the 2 ms fade-out | Advances virtually ("debt") | Re-buffer → Priming (§5.5.2; tested first). Then checked in this order each block (§5.5.2): debt covered → Streaming with a 2 ms fade-in; `EndOfStream` → Idle; `Reset` → Priming; debt > 50 ms of `fs_in` frames → **Stalled**. Output device (re)open → Priming, `R` kept, debt dropped (an ordinary Priming, §5.6.2). |
| **Stalled** | silence | Discards everything available | `EndOfStream` → Idle; `Reset` → Priming. On entry the render thread sets `restart_request` (§5.5.2), so a `Reset` always follows the next accepted datagram. |
| **Idle** | silence | Discards up to `EndOfStream.at` | Next `Reset` → Priming. |

A new session starts **Idle-equivalent**. Until the first `Reset` of the
session reaches the render thread, the slot renders silence and consumes
nothing.

**Data-plane stall rules.** The network thread owns stall detection. The
control thread owns the release.

* **Arming.** The ingest tracking record has an `idle` flag (§5.4). It is
  `true` for a new session, set to `false` when a datagram is accepted, and
  set to `true` again by `END_OF_STREAM`. The stall timers run only while
  `idle = false`. A fresh session therefore never stalls before its first
  datagram, and the timers re-arm when the stream leaves Idle.
* **50 ms.** On every loop pass (after each datagram, or on the 5 ms
  wake, §4.D), the network thread checks each slot. It loads `state_gen`
  (Acquire) and skips slots that are not Active. If `tracking.gen ≠` the
  slot generation, it **rebinds the tracking record first** (the full §5.4
  step 2 reset: `seq_synced = false`, `new_timeline = true` and
  `idle = true`), so a reused slot is never judged by the previous
  session's record. Then, if `idle = false` and
  `now − last_accept_time ≥ 50 ms`, it sets `new_timeline = true` (§5.4),
  so the next accepted datagram starts a new timeline with a `Reset`. It
  also stores `stalled_since = (tracking.gen << 32) | tag_ms`, where
  `tag_ms` is `last_accept_time` as monotonic ms since server start,
  truncated to u32. Accepting a datagram, or entering Idle, stores
  `stalled_since = 0`.
* **Stale writes are harmless.** A store that races with a release and
  reactivation carries the old generation. The control thread ignores any
  `stalled_since` whose tag differs from the slot's current generation,
  and the Free → Active actions zero the word before the new generation is
  published.
* **Output.** On the render side, the output fades through the low
  watermark (§5.5.1) once the buffered audio drains. Let `buffered_ms` be
  the fill when the last datagram was accepted. Output is silent no later
  than `buffered_ms + 2 ms` after that datagram. This is within
  **50 ms + 2 ms** whenever `buffered_ms ≤ 50 ms`. The target can be above
  50 ms (§5.6.4), and in that case the buffered audio plays out first. When
  the concealment debt passes 50 ms, the render thread moves to Stalled,
  abandons the timeline, and sets `restart_request` (§5.5.2). A drained
  buffer counts the break as `underrun` (§5.12). A restart that arrives
  while audio is still buffered (a fill above the gap, or a host stall
  that froze the render thread together with the sender) reaches the
  stream in Streaming: it plays out to the `Reset`'s `at`, fades out and
  re-primes, and the break counts `restarts` instead (§5.5.3).
* **3 s.** The control thread polls `stalled_since` for every Active slot
  at least every 100 ms. It loads the `stalled_since` word first, then
  samples `now_ms`, so a control thread delayed between the two steps
  cannot compare a stale `now_ms` against a newer tag. When the word is
  nonzero, its generation tag equals the slot's current generation, and
  `(now_ms.wrapping_sub(tag_ms) as i32) ≥ 3000` (u32 wrapping arithmetic
  compared as signed, valid because the interval is far below 2³¹ ms), it
  releases the slot (Active → Releasing → Free) and sends
  `goodbye timeout`.

**Render-side release:** when the render thread sees `Releasing` with
generation `g` and the slot is bound to `g`, it fades the slot out from
its current level if it was audible (the release cap, §5.5: at most
`F + 1` frames, 2 ms plus the zero frame), then **parks** the slot
(below), which stops reading the ring, and stores `render_ack = g` in
the block in which the slot parked. A silent slot parks, and is acked,
in the first block that sees `Releasing`. A `Releasing` for a generation
the render thread never bound (it saw no `Active(g)`, as after the
safety valve) also parks the slot and acks in that block: nothing of `g`
was rendered. Frames and events the old session left in the ring and
the event queue are never played: the next session's `Bind` starts the
drain filter (below), which drops them before that session's `Reset`.

**Expected generation and the drain filter.** No audio, event or fade
of one session may reach the next. The render thread therefore keeps an
*expected generation* per slot, and the slot is in one of three modes:

* **Parked** (no expected generation): the mode of a slot that was never
  bound, and the mode after gate Off, after a release and during a hold
  (below). A park sets the slot's PLC state to Idle with nothing bound,
  clears the pending list, the gap fades, a release and a held `Reset`,
  and resets the ASRC before it renders again. `R`, the ring position and
  the counters are kept. A parked slot renders silence, and every event
  it pops is dropped except a `Reset` of the live generation (the hold,
  below).
* **Draining:** `Bind(g)` parks the slot unconditionally, then expects
  `g`. Until a `Reset{g}` is popped, `Gap` and `EndOfStream` events and
  `Reset`s of other generations are dropped.
* **Synced:** `Reset{g}` was popped and handed to the PLC (§5.5.3); the
  slot follows the per-block order of §5.5.

While parked or draining, the slot is silent, and in every block it is
rendered in (gate not Off) and in every service pass the ring is skipped
to the `W` snapshot. The skip never passes `Reset{g}.at`: ingest pushes
the `Reset` before it publishes the `W` that covers its first frame
(§5.3.3), so a snapshot taken before a drain that did not see the
`Reset` is at or below its `at`. The frame at `Reset{g}.at` is
therefore still in the ring when the `Reset` reaches the PLC, and
nothing below it is ever played.

**Live-generation hold.** A popped `Reset{g′}` whose generation is not
the expected one (also while parked, and also while synced) makes the
render thread load the slot's live `state_gen` generation once, after
the pop. If it equals `g′`, the control thread has activated `g′` but
the gate, which polls `state_gen` once per block before the drain, has
not reported `Bind(g′)` yet. The `Reset` is then **held**: the slot
parks, the drain stops and pops nothing more while the event is held,
and the ring is never skipped past the held event's `at`. The next
`Bind(g′)` delivers the held `Reset` first, so the slot is synced in
that block. Otherwise the `Reset` is stale and dropped. A park for any
other reason (gate Off, a release, a `Bind` of another generation) drops
a held `Reset`. A hold while synced, like a `Bind` while bound to an
audible generation, drops the binding at once, an instant cut (§5.5,
TH-14). Both, like the other two instant cuts of §5.5 (gate Off while
bound, a `Release(g′)` while bound to another generation), need the
bound generation to end without a release seen, which happens only
after the safety valve (below), and the valve needs the device closed. With a
device open, a session always ends with a release.

**After the safety valve.** The valve can free a slot whose generation
the render thread had bound before it stopped running (no device). When
the render thread next looks at the slot, it may therefore find Free, or
Active with a newer generation, without ever having seen Releasing. On
Free (gate Off) it renders nothing, reads nothing and parks; on Active
with another generation it binds that generation as new (`Bind`: park,
then drain; strip reset to the new defaults, Idle-equivalent until the
first `Reset`). In either case it never runs the release sequence (fade,
ack) for the old generation; it drops the binding at once (the
renderer's park, an instant silent cut).

**Output device loss:** while the render thread has no device (§6.1), it
runs a 10 ms service loop. In each pass it processes acks and events,
discards all available frames in every slot, and keeps every Active slot
in Priming. Reopen attempts run every 1 s, or at once on a device
notification, alongside the loop and never pause it (§6.1). When a device is (re)opened, any slot still in Streaming
or Concealing re-primes (§5.6.2, device (re)open).

### 5.4 Stream ingest (amendment 7)

Ingest runs on the network thread. It keeps one tracking record per slot:

| Field | Meaning |
| :--- | :--- |
| `gen` | The slot generation this record is bound to |
| `epoch` | The stream epoch last seen |
| `seq_synced: bool` | `false` = the next datagram skips the seq check and sets the baseline |
| `new_timeline: bool` | `true` = the next accepted datagram starts a timeline (`Reset`) |
| `idle: bool` | `true` = stall timers disarmed (§5.3.4) |
| `expected_seq`, `next_frame` | Sequence and timeline expectations |
| `late_run` | Consecutive datagrams dropped as late or duplicate |
| bitmap | Receive bitmap of the 64 seqs before `expected_seq` |
| `last_accept_time` | Monotonic time of the last accepted datagram |

A datagram is **accepted** when it passes steps 1–4 below. An accepted
datagram counts as an arrival (steps 5 and 8) even if step 6 then drops it
for overrun or event overflow, because the stream is alive. An
**arrival-only drop** (overrun or event overflow) sets `idle = false` and
`stalled_since = 0`, updates `last_accept_time` and the burst estimator,
and publishes `W`, but pushes no event, writes no frame and adds no
`lost` or `timeline_reset` count (see step 5).

For each datagram that passes §4.B.3:

1. **Slot and session.** Read the slot through the network snapshot of
   §5.3.2. If `client_id ≥ max_clients`, or the snapshot is not Active
   (including a torn snapshot), or `session_id` differs, or the source
   IP ≠ the session peer IP: drop, and count `unknown_session` (a global
   counter).
2. **Generation.** If the slot generation ≠ `tracking.gen`, reset the
   tracking record for the new generation with `seq_synced = false`,
   `new_timeline = true` and `idle = true`.
3. **Epoch and channels.** Load the `format` word. If
   `stream_epoch ≠ format.epoch`: drop, count `wrong_epoch`. If header
   `channels ≠ format.channels`: drop, count `malformed`. If
   `tracking.epoch ≠ format.epoch`: set `tracking.epoch`, and set
   `new_timeline = true`.
4. **Sequence.** The seq check is skipped **only** when
   `seq_synced = false`, which happens on a new generation or after a
   `late_run` recovery. It is **not** skipped merely because a new timeline
   is pending (after an epoch change, `END_OF_STREAM` or a stall), because
   `seq` is continuous for the whole session. If `seq_synced`, compute
   `ds = delta(seq, expected_seq)`:
   * `ds < 0`: **drop** (an SPSC ring cannot reorder). If the bitmap shows
     `seq` as already received, count `duplicate`, otherwise count `late`.
     `late_run += 1`. If `late_run ≥ 64`, set `seq_synced = false` and
     `new_timeline = true`, which recovers from a sender whose `seq` went
     backwards. Stop here.
   * Otherwise `late_run = 0`. This applies to every datagram that passes
     this step, including the first one after a resync (so a single late
     datagram right after a resync does not resync again).

   **Resync replays one duplicate.** Because the seq check is skipped when
   `seq_synced = false`, after 64 consecutive duplicate drops
   (`late_run ≥ 64`) the next copy of the duplicated `seq` is accepted as
   the new baseline: it starts a timeline (`Reset` plus its frames), so one
   duplicate is replayed into the ring. Producing 64 consecutive
   duplicates needs an on-path replayer; this is accepted behaviour.

   The bitmap covers exactly the 64 seqs before `expected_seq`. A datagram
   with `ds = −2³¹`, or any `ds < −64`, is counted `late`. When `expected_seq`
   advances by 64 or more, the bitmap is cleared (so replays of older seqs
   are `late`).

   If not `seq_synced`, treat this datagram as the baseline: `ds = 0`.
   `seq_synced = true` is set together with `expected_seq`, on commit only
   (step 5, last paragraph). If the datagram is then dropped for overrun
   or event overflow (step 6), `seq_synced` stays `false` and the next
   datagram becomes the baseline. On a baseline datagram the bitmap
   restarts as just this `seq`.

   **Render restart request.** Every datagram that passes this step
   performs `restart_request.swap(0)`. If it returns `tracking.gen`, set
   `new_timeline = true` (§5.5.2). A value for another generation is
   discarded. The swap is also performed when the datagram already starts
   a timeline for another reason (`new_timeline` already set, or
   `RESET_STREAM`); the result is then discarded, because that timeline's
   `Reset` serves the request. One benign duplicate `Reset` remains
   possible: if the render thread sets the request after such a `Reset`
   was pushed, the next accepted datagram starts one more timeline. The
   render thread handles it like any other `Reset` (§5.5.3), normally
   while still in Priming. If the datagram that took the request is then
   dropped for overrun or event overflow (step 6), the request is kept as
   `new_timeline = true`, because the swap is destructive.
5. **Timeline.** Set `idle = false` and `stalled_since = 0`. If
   `new_timeline`, or `RESET_STREAM` is set: **start a timeline**. Push
   `Reset{at: W, gen, fs_in, channels, epoch}`, write the payload, set
   `new_timeline = false`, and add `ds` to `lost`. Otherwise compute
   `fd = delta(frame_index, next_frame)` and `G = round(fs_in × 0.050)`:

   | `ds` | `fd` | Action |
   | :--- | :--- | :--- |
   | 0 | 0 | Write the payload. |
   | ≥ 0 | > 0 | **Gap** of `fd` frames. If `fd > G`, or `fd + frame_count > free space`: start a timeline (a reset, not a zero fill; count `timeline_reset`). Otherwise push `Gap{at: W, len: fd}`, write exactly `fd` zero frames, then write the payload. Count `lost += ds`. |
   | > 0 | ≤ 0 | Inconsistent (seq advanced but frames did not): start a timeline, count `timeline_reset`. |
   | 0 | < 0 | Overlap: start a timeline, count `timeline_reset`. |

   In every case except an overrun or event overflow (step 6), set
   `seq_synced = true`, `expected_seq = seq + 1` and
   `next_frame = frame_index + frame_count` (wrapping), and mark `seq` in
   the bitmap.

   **Timeline starts and atomicity.** Before any mutation, ingest checks
   that the event queue has the free slots the action needs (up to 2: a
   `Reset` or `Gap`, plus an `EndOfStream`) and that the ring has room, so
   a datagram is written whole or not at all. The `lost` and
   `timeline_reset` counts are added only when the action is carried out,
   not when the datagram is dropped for overrun or event overflow.
   An overrun or event overflow on a **timeline-start datagram** (one
   started by a pending `new_timeline`, a `restart_request` taken in
   step 4, or `RESET_STREAM`) pushes **no** `Reset` and keeps
   `new_timeline = true`; the start stays pending, so the next accepted
   datagram yields the `Reset`, and is never spliced onto the old timeline
   as a `Gap`. When the start was forced by the table above
   (`new_timeline` was false), seq and timeline tracking are left unchanged and the next
   datagram is classified again.
6. **Write** means: sanitize each sample (§5.2), up-mix mono to `[s, s]`,
   push to the ring, and `W += frames`. If the free space is
   < `frame_count`, drop the datagram, count `overrun`, and do not update
   `expected_seq`/`next_frame`. The next datagram then shows a gap. If the
   event queue lacks the free slots the datagram needs, drop it the same
   way and count `event_overflow` (if both the queue and the ring are
   short, count `event_overflow`). `event_overflow` is an arrival like
   `overrun`, and apart from the pending start in step 5 it leaves seq
   and timeline tracking unchanged. Neither case writes a partial
   datagram.
7. **`END_OF_STREAM`:** after writing, push `EndOfStream{at: W}` and set
   `new_timeline = true`, `idle = true` and `stalled_since = 0`. A repeated
   copy of the EOS datagram has the same `seq`, so step 4 drops it as a
   `duplicate` (§4.B.4).
8. Update `last_accept_time` and the burst estimator (§5.6.4); this
   happens for an overrun- or overflow-dropped datagram too. Update the
   arrival DLL (§5.6.2) only if frames were written (`W` advanced; gap
   fill counts as written). Then publish `W`
   (Release).

Worked gap limits `G = round(fs_in × 0.050)`: 44100 → 2205; 48000 → 2400;
88200 → 4410; 96000 → 4800; 176400 → 8820; 192000 → 9600 frames.

Example: at 48 kHz stereo with m = 1, datagrams with seq 10, 11 and 12
are lost. The next datagram has `seq = 13` and `frame_index = 624 + 48×3`
where `next_frame = 624`. So `ds = 3`, `fd = 144` ≤ 2400: push
`Gap{len: 144}`, write 144 zero frames, write the 48 payload frames, and
add 3 to `lost`. The timeline is preserved exactly.

### 5.5 Concealment and fades (consumer side)

All fades are linear in amplitude, applied **after** the ASRC at `fs_out`,
and last `F = round(fs_out × 0.002)` output frames (96 at 48 kHz). The
gain step per output frame is therefore at most `1/F`. This meets TH-14.

**Per-block order.** At the start of each render block, the render thread
first adds this block's point to the render DLL (§5.6.2). Then, for each
Active slot, in this order:

1. **Snapshot:** load `W` (Acquire). This block uses the snapshot,
   loaded before the events are drained.
2. **Drain** the slot's event queue into its pending list (§5.5.3),
   through the drain filter (§5.3.4). A parked or draining slot stops
   here: the block is silent.
3. **Target:** update `target_frames` (§5.6.4). This is skipped while the
   stream is Idle.
4. **Fill:** compute `fill` at this block's instant (§5.6.2), if the
   arrival DLL has a point.
5. **Re-buffer test** (§5.5.2): the clock's request, for one of four
   causes: after the first lock, the refill request in Concealing (story
   `c11f29`) and the fill bound in Streaming or Concealing (§5.6.3,
   story `709261`); before it, the pre-lock refill in Concealing (story
   `dcf2fb`) and the pre-lock backlog bound in Streaming (§5.6.3, story
   `d0e2a9`). The PLC applies a request in Streaming or Concealing.
6. **State checks** for the current state. These are per state, not one
   ordered list; each state runs only its own checks:
   * any state: events that are due (§5.5.3);
   * Priming: the Priming exit (§5.3.4, §5.6.3), or after a re-buffer
     the final-segment exit (§5.5.3);
   * Streaming: the low watermark (§5.5.1);
   * Concealing: checks 1–4, in their order (§5.5.2);
   * Stalled: the discard.
7. **PI update** (§5.6.3), in Streaming unless the loop is frozen. The
   PI error uses the fill recomputed at the read position this block
   renders from: after the discards of step 6 (events that are due, the
   start-of-Streaming skip, and the debt discarded on a Concealing
   resume). The recomputed fill uses the same instant, DLL values and
   `ρ` as step 4. Step 4's fill, at the block-start read position, is
   the one used by the start-of-Streaming skip.
   The update gives the `δ` for the **next** block, also when the loop is
   frozen (then the held `δ`).
8. **Render:** run the ASRC and apply the fades for the block.

**One-block `δ` lag.** The lag is defined on the trim `δ`, not on `ρ`.
A block renders, and Concealing advances its read index virtually,
with

```text
ρ = ρ_nom × (1 + δ)       ρ_nom = fs_in / fs_out
```

where `δ` is the trim from the previous block's step 7, and `ρ_nom`
uses the rates in force when this block renders: the `fs_in` bound at
the start of the block (step 3; a rebind in step 6 applies from the
next block, §5.5.3) and the `fs_out` of the current device. The stream
logic needs `ρ` from step 6 on (event timing, §5.5.3), so this block's
own PI output can only take effect in the next block.

* `δ = 0` before the slot's first step 7, after a new generation is
  bound, and after an output device (re)open (§5.6.2), so `ρ = ρ_nom`
  then.
* After an `fs_in` rebind within a generation, the held `δ` (a fraction,
  independent of the rates) is combined with the new `ρ_nom`; after a
  reopen at another `fs_out`, `δ = 0` (above) and `ρ` is the new
  `ρ_nom`. A `ρ` left over from the old rates is never used: from 48 to
  96 kHz it would play at half speed, which the `ρ` guard (below) does
  not catch.
* The start-of-Streaming rules (§5.6.3) set `δ` in step 7 of the block
  that takes the Priming exit, so they take effect from the next block.
* The fill of §5.6.2 uses the `ρ` this block renders with, as defined
  here.
* Simulations of the loop (§5.11) MUST model this lag. TH-8 and TH-9 are
  judged on `δ` and the mode as step 7 leaves them in each block, not on
  the lagged `δ` that the next block applies.

**`ρ` guard.** Before it uses `ρ` (for the ASRC, or for the virtual
advance in Concealing), the consumer clamps it to `ρ_nom × [0.5, 2]`,
with `ρ_nom = fs_in / fs_out`. A non-finite or non-positive `ρ` is
replaced by `ρ_nom`. With the §5.6.3 clamps the guard never engages; it
bounds the consumer against a corrupt trim.

**Render faults.** A render fault is a block that the consumer cannot
render from valid input: no ASRC kernel for the bound conversion, an ASRC
error (a seek backwards, input shorter than the window needs), a ring
that does not hold the frames below the `W` snapshot, or a block longer
than the consumer was sized for. A fault never panics. The block's
rendered frames are output as silence at once: this is an **instant
cut**, because there is no valid input to fade from, and it is an
exception to TH-14 (§5.11; the other is the session cut after the
safety valve, below). The consumer counts `render_faults` (§5.12),
moves `(R, φ)` to where the block would have ended, and resets the ASRC
before it renders again (at `max(R, ring read index)`, since the ring
cannot go back). The next rendered frames fade in over `F` frames. A
missing kernel counts only in a block that would render ASRC output, not
while the slot is silent or unbound. In normal operation `render_faults`
stays 0; every test at renderer level or above (`SlotRenderer`, `Mixer`,
the pipeline simulation) that asserts TH-14 also asserts
`render_faults == 0`; PLC-level tests have no such counter.

**Release cap.** A release (§5.3.4, gate `Release(g)` for the bound
generation) is a cap at the renderer level, not a PLC state. If the slot
is synced, in Streaming, and the last frame it rendered had level
`L > 0` (`1 ≤ L ≤ F`), the release latches a zero frame `L` output frames
after the first frame of the block that sees it. The cap at output frame
`k` frames after that first frame is `max(L − k, 0)`, so the release
applies `L, L − 1, …, 1, 0`: a fade of `L + 1` frames including the zero
frame (at most `F + 1`). The cap is combined by minimum with the plan's
level, the gap levels and the fade-in after a render fault (§5.5.3,
combining envelopes), so the release fades from the current level by
`1/F` per frame whatever the other envelopes do (TH-14). The slot parks
(§5.3.4) at the end of the block that holds the zero frame, or earlier,
at the end of the first block whose plan leaves Streaming or whose last
frame is silent. A release when the last level is 0, the slot is not
synced, or it is not in Streaming parks at once. The render thread
stores `render_ack` once the slot is parked. A device (re)open or loss
during a release parks the slot (the device starts silent).

**Session cut after the safety valve.** Any park of an audible slot
without the release cap is an instant cut, the second exception to
TH-14: gate Off while bound (the valve freed the slot and nothing was
admitted), a `Release(g′)` while the renderer is bound to another
generation, a `Bind` while bound to an audible generation, and a
live-generation hold while synced (§5.3.4). All are reachable only after
the safety valve freed the slot, which needs the device closed
(§5.3.4); with a device open every session ends with the release cap
above. (A device (re)open or loss during a release also parks the slot,
but that is inaudible: the device is gone or starts silent.)

#### 5.5.1 Low watermark

```text
D     = (2 ms + T_block) × fs_in / 1000
      = (2·fs_out + 1000·B) × fs_in / (1000·fs_out)       (integer form)
M     = ceil(D × δ_max) + 1                               (δ margin; δ_max = 2000 ppm)
W_low = ceil(D) + M + H
```

`T_block = B / fs_out × 1000` is the render period in ms, where `B` is the
render period in output frames. `D` is 2 ms plus one render period, in
input frames at `ρ_nom`. `H` is the ASRC look-ahead in input frames
(§5.7): `H = ceil(N × max(1, fs_in / fs_out) / 2)` with `N = 64`, that is
32 for every `fs_in ≤ fs_out`, 35 for 48 kHz → 44.1 kHz, 64 for
96 kHz → 48 kHz and 128 for 192 kHz → 48 kHz. Compute `ceil(D)` and `M`
with the integer form (`M = ceil(num × 2000 / (den × 10⁶)) + 1` for
`D = num / den`), so that exact products do not round up by a frame.

**Why the `δ` margin `M`** (story `13ce22`; before it, `W_low` was
`ceil(D) + H`). A block renders at `ρ = ρ_nom × (1 + δ)` with
`|δ| ≤ δ_max`, the acquisition clamp (§5.6.3), from a phase `φ < 1`.
Suppose a block starts in Streaming with exactly `W − R = W_low`, renders
its `B` frames, and no frame arrives before the next block, which then
starts below `W_low` and fades out over `F` frames. The two blocks read
input up to `R + floor(φ + ρ·(B + F − 1)) + H`, with `R` and `φ` taken at
the start of the first. Since `F − 1 < 2 ms` of output frames, that is
below `W` whenever `W − R ≥ W_low` with the margin. So every fade-out
that starts at the low watermark (or at a re-buffer, which is tested
first in the same block, §5.5.2) is a full `F`-frame fade from frames
below `W`, at any trim the clock can apply. Without `M`, with `δ > 0`,
the last frames of such a fade could need a frame or two past `W`. The
margin is tight: at some rate pairs and block sizes the bound holds with
no frame to spare. A consumer MAY, as a defence only, read zeros from
`W` on for a shortfall of at most `H` frames instead of faulting
(§5.5, render faults); under this margin that never happens in normal
operation. Examples:

* 48 kHz input, 10 ms render period (B = 480 at 48 kHz):
  `D = 576`, `M = ceil(1.152) + 1 = 3`, `W_low = 576 + 3 + 32 = 611`
  frames.
* 48 kHz input, B = 128 at 48 kHz: `D = 96 + 128 = 224`, `M = 2`,
  `W_low = 224 + 2 + 32 = 258`.
* 44.1 kHz input, 10 ms render period: `ceil(529.2) = 530`,
  `M = ceil(1.0584) + 1 = 3`, `+ 32` gives `565`.
* 96 kHz input, B = 480 at 48 kHz: `1152 + 4 + 64 = 1220`.
* 192 kHz input, B = 480 at 48 kHz: `2304 + 6 + 128 = 2438`.
* 48 kHz input, 44.1 kHz output, B = 441: `D = 576` exactly (not 577),
  `M = 3`, `W_low = 576 + 3 + 35 = 614`.

At the start of each render block in Streaming, after the re-buffer test
(§5.5.2), if the available frames `W − R` are below `W_low`, the render
thread starts a fade-out of `F` frames and then enters **Concealing**.

**Exemption for a known end of timeline.** If an `EndOfStream{at}` or a
same-generation `Reset{at}` is at the front of the pending list and
`R < at`, the frames up to
`at` are a known final segment, and the low watermark does not apply to
them. The render thread does not enter Concealing. It plays through to
`at` with the fade-out scheduled to reach 0 at `at` (§5.5.3). Where the
ASRC look-ahead window extends past `at`, it reads zeros instead of
waiting for frames.

#### 5.5.2 Concealing

* The output is silence. For every output frame, the read index advances
  virtually by the current ratio ρ (§5.6.3). The shortfall accumulates as
  `debt` (a fractional f64).
* At each block, after the re-buffer test (below), the render thread runs
  these checks **in order**, so the tail of a late burst is never
  discarded by an end-of-timeline event:
  1. **Debt covered.** Resume if `available − debt ≥ W_low`, or if an
     `EndOfStream{at}` or same-generation `Reset{at}` at the front of the
     pending list has `at > R + φ + debt`. That is a known final segment,
     exempt from the watermark as in §5.5.1; `φ` is the ASRC fractional
     read phase. To resume: discard `debt` frames from the ring, refill the
     ASRC history from the `H` frames before the resume point (or zeros if
     they are gone), fade in over `F` frames, and return to Streaming. In
     the final-segment case, Streaming then plays through to `at`
     (§5.5.3). The timeline is preserved, so the fill is back near target
     at once.
  2. **`EndOfStream{at}`** (with `at ≤ R + φ + debt`): discard the frames
     before `at` and go Idle.
  3. **`Reset{at}`**: handled as in §5.5.3 (discard before `at`, go to
     Priming).
  4. **Debt > `round(fs_in × 0.050)`:** go to **Stalled**. Discard
     everything available, and set `restart_request = generation`
     (Release). The network thread takes the request on its next accepted
     datagram and starts a new timeline (§5.4 step 4), so the Stalled
     slot always receives a `Reset` once data flows. This covers a debt
     that grows past 50 ms while datagrams keep arriving, which the
     network thread's 50 ms inter-arrival timer would never detect.
* The clock loop is frozen (not reset) while concealing.
* **Re-buffer.** A re-buffer returns the stream to Priming when the
  buffer target is further above the fill than the trim can make up
  without concealing again, or when the fill is further from the setpoint
  than the trim should work off. Since story `c11f29` (D4) the clock
  requests one from the state, not from a target rise. At the start of
  each block the render thread computes the request before the
  low-watermark check (§5.5.1) and before Concealing check 1. The clock
  requests a re-buffer for one of four causes, never in Priming,
  Stalled or Idle. The first two apply only after the clock loop has
  locked at least once for the bound generation (§5.6.3), the other two
  only before:
  * **Refill** (story `c11f29` D4): the stream is in **Concealing** at
    the start of the block and `target_frames − setpoint_frames ≥
    round(fs_in / 1000)`: the applied target (§5.6.4) is at least 1 ms
    above the PI setpoint (§5.6.3) (*provisional*, Appendix B.1).
  * **Fill bound** (story `709261`): the stream is in **Streaming or
    Concealing** at the start of the block and the §5.6.3 fill bound
    holds: `|e_f|` has stayed above 10 ms for 0.5 s of loop updates, and
    no fill-bound re-prime was applied in the last 10 s of render time
    (*provisional*, Appendix B.1).
  * **Pre-lock refill** (story `dcf2fb`): the loop has **not** locked in
    the bound generation, the stream is in **Concealing** at the start
    of the block, the loop has updated at least once since the last
    Start of Streaming, and `target_frames − fill_last ≥
    round(PRELOCK_REFILL_MS × fs_in / 1000)` with `PRELOCK_REFILL_MS` =
    5 ms (*provisional*, Appendix B.1). `target_frames` is this block's
    applied target (§5.6.4) and `fill_last` is the fill (§5.6.2, input
    frames, at the read position the block rendered from) of the last
    block in which the PI loop updated. Before the lock the setpoint is
    the target, so the refill rule's comparison with the setpoint can
    never fire; the fill of the loop's last update is the reference
    instead. `fill_last` is cleared at every Start of Streaming, new
    generation, `fs_in` change and output device (re)open. The rule
    adds no break: the stream is already silent, and the re-buffer
    makes that break end at the target instead of at the old fill.
  * **Pre-lock backlog bound** (story `d0e2a9`): the loop has **not**
    locked in the bound generation, the stream is in **Streaming** at
    the start of the block, and the §5.6.3 fill bound's pre-lock hold
    holds: the PI error `e` has stayed above 10 ms for 0.5 s of loop
    updates while the ring itself held more than 5 ms above the target,
    with the fill bound's 10 s spacing (*provisional*, Appendix B.1).
    It is one-sided: a pre-lock deficit is never re-buffered from
    Streaming (§5.6.4).

  The request is the OR of the four; it is repeated each block until it is
  applied or its conditions end. The PLC applies a request only when no
  known final segment is pending:
  no `EndOfStream{at}` or same-generation `Reset{at}` is at the front of
  the pending list (§5.5.3). A foreign-generation `Reset` at the front
  does **not** block it; it is handled by the state checks (§5.5.3). The
  PLC's handling of a request is unchanged and is specified for both
  states (story `c11f29` D12): in Streaming, which the fill bound and
  the pre-lock backlog bound reach (stories `709261`, `d0e2a9`), it
  also runs during a low-watermark
  fade-out, because the stream is still in Streaming until the fade
  ends; it is not applied in the block that entered Streaming.

  To re-buffer, the render thread fades out over `F` output frames in
  Streaming, as on entry to Concealing (§5.5.1). In Concealing the output
  is already silent, and the debt is dropped without discarding frames.
  In both cases `R` is kept and no frames are discarded. The stream enters
  Priming and leaves it as in §5.3.4, through the aligned start of
  Streaming (§5.6.3), or, if the timeline ends first, by playing out
  its final segment (§5.5.3). The render thread counts `rebuffers` (§5.12),
  not
  `underrun`. The clock loop resumes as a same-session re-prime (§5.6.3):
  after the first lock in tracking with `δ = I` = the last locked trim,
  before it (the pre-lock refill or the pre-lock backlog bound) in
  acquisition with `δ = I` = the last trim; the setpoint is on the
  target either way.

  Why: when a target rise is seen in Streaming (a hold raised
  `observed_burst_ms`), the setpoint ramps the fill up at 0.05 ms/s and
  the ring still holds data, so there is nothing to gain from a gap: until
  story `c11f29` the Streaming test re-buffered after the late burst had
  already landed and made a guaranteed 17.7 ms gap on A's path. Only an
  underrun while the setpoint is still well below the target shows that
  the ring cannot wait for the ramp; then a re-buffer refills to the
  target at once (one gap: 37 ms below full gain, fades included, in the
  pipeline simulation of A's path), where
  Concealing alone would resume at the old fill and underrun again at the
  next hold. A burst-size increase from 480 to 1024 frames is the same
  case: its first long gap underruns, the target rises in Concealing, and
  one re-buffer refills (S4: 1229 underruns in 60 s without a re-buffer;
  with it one underrun, tracking again 0.05–0.10 s after the step in
  simulation, story `c11f29`). At the `max_target_ms` cap (§5.6.4) the
  applied target stops rising, the setpoint reaches it, and a longer
  hold underruns and resumes by the debt-covered rule (check 1, above)
  without a re-buffer.

  Before the first lock (story `dcf2fb`) the same case went unhandled:
  the setpoint is the target in every block, so a hold that underruns
  and raises the target steps the PI error by the rise, and the
  acquisition loop makes it up at its 2000 ppm clamp, 2 ms of fill per
  second, while every later hold of the same size underruns again. In
  the closed-loop simulation (48 kHz + 100 ppm, 480/480, unseeded,
  seeds 1 to 20) three 40 ms holds 0.9, 2.4 and 3.9 s after the first
  Primed block left `δ` at the clamp for 17.5 to 17.9 s, the first lock
  20.7 to 21.4 s after the first Primed block (TH-6 is 15 s) and 3
  underruns per run; on A under load the same state gave chains of up to
  179 underruns in 14 s. The pre-lock refill re-buffers once in such a
  break: the same three holds then give one underrun and one re-buffer per run
  (the first hold), the later holds are covered, `δ` is at the clamp for at
  most 0.23 s and the first lock comes at most 6.81 s after the first Primed
  block; the fill overshoots the target by at most 0.32 ms after the re-prime
  (§7 M1 item 5, "pre-lock hold run"). A deficit below 5 ms is left to the
  loop, which makes it up in under 2.5 s at the clamp.
* When a fade-in and a fade-out overlap (a final segment shorter than
  2 F output frames), the gain applied is the minimum of the two ramps, so
  the per-frame step stays ≤ `1/F` (TH-14).

#### 5.5.3 Gap, Reset and EndOfStream handling in Streaming

At each block the render thread drains the event queue into a pending
list. Events become visible at least `2 ms + T_block` before `R` reaches
their `at`, otherwise the low watermark would already have triggered
(§5.5.1). This ordering, together with the `δ` margin of `W_low`
(§5.5.1), is what guarantees a full 2 ms fade from frames below `W`.

* **Pending-list overflow.** The pending list has a fixed capacity of
  256 entries (`SLOT_EVENT_CAPACITY`, the event-queue capacity of
  §5.3.1), allocated with the slot. If an event arrives while it is
  full:
  * an `EndOfStream` is dropped;
  * a `Reset` is kept: it replaces the newest entry, so the newest
    `Reset` always survives;
  * a `Gap` is dropped. Its zero frames still play, without the fades
    around them.

  Each drop or replacement counts `pending_overflow` (§5.12).
* **Canonical position and fade latching.** Output frame `k` of a block
  has the canonical position `P_k = R + φ + ρ·k` (§5.7). "The fade-out
  reaches 0 at `at`" means that the gain is 0 at every output frame
  whose canonical position is ≥ `at`. The fade is scheduled once, when
  the event is first processed, and is then latched in output frames,
  predicted from the position and `ρ` of the block that processed it.
  Because `φ + ρ·k` is evaluated in f64 from that block's base, and a
  later block computes its `P_k` from its own base, the first zero-gain
  frame may come **one frame before** the first frame with `P_k ≥ at`.
  It is never later. `R` may therefore
  end slightly before or after `at`. After a foreign-generation `Reset`,
  or an event that leaves less notice than a full fade, `R` can pass
  `at` by up to `F·ρ` frames. Those frames belong to the next timeline
  and are consumed as zeros. The same holds for an event processed
  while an earlier fade-out (low watermark or re-buffer) is latched:
  that fade keeps its timing, and the frames from the event's `at` on
  are consumed as zeros (`R` can pass `at` by up to `F·ρ` frames, as
  above).
* **Combining envelopes.** Every fade (gap, concealment, end of
  timeline, fade-in) is an integer level `0…F`, with gain = level/F. The
  applied gain is the minimum of the active levels, divided by `F`. Gains
  are never multiplied, so the per-frame step stays ≤ `1/F` (TH-14).

* **`Gap{at, len}`:** fade out so that the gain reaches 0 by the first
  output frame whose interpolation window contains frame `at`. Output
  silence across the gap (the zeros still go through the ASRC, which keeps
  the timeline exact). Fade in from the first output frame whose window
  lies wholly at or after `at + len`. The gap envelope combines with the
  concealment and end-of-timeline envelopes by minimum (above). Output
  frame `k` at `P_k` reads input frames `floor(P_k) − H + 1 ..=
  floor(P_k) + H` (§5.7). The gap envelope is computed as follows:
  * **Fade-out latch.** Each block predicts, from its own `(R, φ, ρ)`,
    the first output frame whose window contains `at`, and schedules the
    fade-out to reach 0 **one frame before** it (a one-frame guard). The
    fade-out is latched in output frames once its scheduled start falls
    within the current block or the first 2 output frames of the next
    one. From then on a change of `ρ` does not re-time it. The guard covers
    a `ρ` change of up to 2500 ppm over the rest of the fade (`F + 2`
    frames, for `F ≤ 398`), which covers what the clock can apply
    (§5.6.3): the slew limit allows at most 800 ppm per block (20000
    ppm/s at a 40 ms block), and a lock switch can step `δ` by up to the
    bound (from the ±2000 ppm acquisition clamp to a `d̂` clamped to
    ±500 ppm).
  * **Late notice.** If the scheduled start has already passed when the
    gap is first processed, the fade-out starts from the current applied
    level and steps down by `1/F` per frame (no step above `1/F`, TH-14).
  * **Fade-in** is positional and is not latched. In each block it starts
    at the first frame whose window lies wholly at or after `at + len`,
    computed from that block's position.
  * Latches are dropped on every entry into Streaming and on every block
    that renders no ASRC frame, because Priming and Concealing keep or
    move `R` while output time runs on. The entry fade-in covers that
    block, and the gap is latched again from the new trajectory. A gap is
    pruned once its fade-in is done or, while not latched, once no window
    at or after `R` can reach it.
* **`EndOfStream{at}`:** play through to `at`, with the fade-out reaching
  0 at `at`. Then go Idle. If the event is processed while in Priming,
  Concealing (after the debt-covered check, §5.5.2) or Stalled, discard
  the frames before `at` and go Idle, except in a Priming entered by a
  re-buffer (final segment after a re-buffer, below). The Priming case is the
  normal path for a one-frame EOS-marker timeline after a stall or an earlier
  EOS (`Reset`, 1 frame, `EndOfStream`, §4.B.4).
* **`Reset{at, generation, …}`:**
  * if `generation ≠` the bound generation (a new session): if the
    output is audible, first fade out from the current level over `F`
    frames (no instant cut). Then discard all frames before `at`, bind
    the generation, load the format, reset clock and ASRC state, and go
    to Priming. In the server's render path a new generation's `Reset`
    reaches the PLC only through the drain filter, after `Bind` parked
    the slot (§5.3.4), so the output is never audible then and this
    fade is not reached;
  * if in Streaming: play through to `at` with the fade-out ending at
    `at`, then rebind the format and go to Priming. This ends the
    timeline under an audible stream and counts `restarts` once (§5.12),
    in the block in which the `Reset` takes effect. Exception: a Streaming
    entered from Concealing in that same block (check 1 of §5.5.2) whose
    fade-out ends at its first frame (`at ≤ R + φ + debt`) played nothing,
    and the `Reset` counts no `restarts`: the silence is the `underrun`
    already counted;
  * if in Priming, Concealing, Stalled or Idle: discard frames before
    `at`, rebind the format, and go to Priming. No `restarts` count (a
    break that ended in Concealing or Stalled was counted as `underrun`).
    A Priming entered by a re-buffer is the exception below.
* **Final segment after a re-buffer.** A re-buffer (§5.5.2) keeps `R`
  inside a timeline that has not ended, so the frames from `R` on are
  audio that Streaming would have played. Discarding them on an end of
  timeline would cut the end of the sound by up to the whole buffer
  (`target_frames` plus a burst; about 70 ms in the PR #45 review
  probe). Therefore, while the stream is in a Priming entered by a
  re-buffer, and an `EndOfStream{at}` or same-generation `Reset{at}` is
  at the front of the pending list with `at > R + φ`:
  * the event is not applied in Priming. In the first block in which
    `W ≥ at` (the snapshot of step 1, §5.5), the stream enters
    Streaming from `R` with a fade-in over `F` frames. There is no
    Start-of-Streaming skip (§5.6.3), and neither `target_frames` nor
    `has_point` is required. It then plays through to `at` with the
    fade-out reaching 0 at `at`, and goes Idle or rebinds and goes to
    Priming, exactly as in Streaming (above). A fade-in and the
    fade-out that overlap combine by minimum (§5.5.2). When the
    segment ends inside this first block, the block reports the
    event's cause (`EndOfStream` or `Reset`), the last change in the
    block, rather than the final-segment entry. A same-generation
    `Reset` that ends the segment counts `restarts` (§5.12), also when
    the segment ends in its entry block: the re-buffer dip counted
    `rebuffers`, and the end of the played-out tail is a second dip;
  * the clock loop stays frozen throughout, because a known final
    segment is pending (§5.6.3). `ρ` comes from the held `δ`;
  * until `W ≥ at`, the stream stays in Priming, and the ordinary
    Priming exit may still be taken first. Streaming then plays through
    to `at` as usual. This wait lasts at most one block: ingest sets
    `at = W` when it pushes the event (§5.3.3), so only a snapshot taken
    before that write can show `W < at`;
  * the exception ends when the stream leaves Priming or applies a
    `Reset`, or on an output device (re)open (§5.6.2). A foreign-generation
    `Reset`, and an event with
    `at ≤ R + φ`, are handled as in any Priming.

  This applies whether the event arrives while the re-buffer fade-out
  is still running (latched, §5.5.2) or after it has completed. A
  latched re-buffer fade still ends in Priming, so the played-out tail
  follows a dip: the 2 ms fade-out, silence to the end of that block,
  then the 2 ms fade-in at the start of a later block.
* **Late events.** An event with `at ≤ R` processed while the output is
  audible is handled the same way: fade out from the current level over
  `F` frames, then discard and move to Priming (or Idle for an
  `EndOfStream`). There is no instant cut. A same-generation `Reset`
  handled this way in Streaming counts `restarts` (§5.12), unless the
  Streaming was entered in the same block and rendered nothing (above).
* **No Priming exit in a rebind block.** The Priming exit is not taken
  in the block that applies a `Reset` rebind (same or foreign
  generation). It is tested again from the next block. The Priming-exit
  inputs (`target_frames`, `H` and the `has_point` flags of both DLLs)
  therefore belong to the new binding, and so does `ρ_nom` in the exit
  block's `ρ = ρ_nom × (1 + δ)` (§5.5, one-block `δ` lag).
* On a re-prime within the same session, the clock loop resumes as in
  §5.6.3.

#### 5.5.4 Gain ramps

The strip ramps the total per-channel gain (`lin(gain_db) × pan gain`, 0
when muted), so gain, mute and pan changes all ramp linearly over
`round(fs_out × 0.005)` output frames (5 ms; 240 at 48 kHz). If a new
target arrives mid-ramp, a new 5 ms ramp starts from the current value.
Mute is a ramp to 0.

### 5.6 Clock recovery (amendment 3)

#### 5.6.1 Principle

Each slot's ASRC consumes input at the ratio

```text
ρ = (fs_in / fs_out) × (1 + δ)       input frames per output frame
```

`δ` is the **trim**. Sign convention: **fill above target ⇒ δ > 0 ⇒
consume faster.** Clock recovery is **timestamp-based**. Using a smoothed
fill level directly as the error signal is forbidden, because it beats
against block I/O (a 480-frame loopback, a 1024-frame PipeWire quantum)
and makes the loop warble.

#### 5.6.2 Two DLLs and fill at a common instant

* **Time base.** Both DLLs take their timestamps from the clock that
  produces `BlockInfo::timestamp_ns` (§4.D), converted to seconds in f64.
  For real backends and the wall-clock mock that clock is
  `lanmixer_audio::monotonic_ns()`. For the virtual mock it is
  `mock::VirtualClock`. Arrival times and render-block timestamps MUST
  come from this one clock, so that they are directly comparable.
* **DLL form** (both DLLs). A second-order DLL tracks a line
  `X̂(t) = p + r·(t − t_p)` through (time, cumulative frames) points. For a
  point `(t, X)` that reaches the loop, with `Δt = max(0, t − t_p)`:
  `e = X − X̂(t)`, `p ← X̂(t) + k1·e`, `r ← r + k2·e`, `t_p ← t`.
  Steady-state gains are per unit time: `k1 = min(K1·Δt, 1)`,
  `k2 = K2·Δt`, with `K1 = 2ζω`, `K2 = ω²`, `ω = 2π·f3dB/κ(ζ)` and
  `κ(ζ) = √(1 + 2ζ² + √((1 + 2ζ²)² + 1))`. Values: **f3dB = 0.05 Hz,
  ζ = 0.7** (K1 = 0.2147 s⁻¹, K2 = 0.02351 s⁻²). All state is f64.
  * **Long gaps** (*provisional*, Appendix B.1). `k1` is capped at 1,
    but `k2 = K2·Δt` is not bounded. For the first point after a long gap
    between loop points, the rate moves by `Δr/r = K2·Δt·(e/r)`, where
    `e/r` is that point's error in seconds: about 7 ppm per second of gap
    for a 0.3 ms error, and 14 ppm per second for 0.6 ms (the p99 of the
    jitter budget). On the arrival side such a gap follows a shift
    across an outage (below). The review of story `a24577` estimated
    about 70–200 ppm after a 10–30 s outage. In a running server, the
    3 s stall release (§5.3.4) ends the session before a shifted outage
    can be much longer than 3 s. That gives about 20 ppm for a 0.3 ms
    error and about 45 ppm for 0.6 ms. This
    document does not bound `Δt` in `k2`: story `aa635f` probed TH-15
    with outages of up to 30 s, and the largest rate step was 25.7 ppm,
    with TH-15 recovered within 0.03 s (Appendix B.1). The rate bound
    (below) caps the rate itself, not the step.
* **Seed and start-up.** The first point seeds the DLL: `p = X`,
  `t_p = t`, `r` = the nominal rate (`fs_in` frames/s for the arrival DLL,
  `fs_out` for the render DLL), point count `n = 1`, age `T = 0`. Each
  later point that reaches the loop increments `n` and adds `Δt` to `T`.
  For it, if the least-squares gain `k1 = 2(2n − 1)/(n(n + 1))` exceeds
  `K1·Δt` and `T > 0` (after adding this point's `Δt`), the DLL uses the
  least-squares gains `k1` and `k2 = 6/(n(n + 1)·T̄)`, where
  `T̄ = T/(n − 1)` is the mean spacing of the points that reached the
  loop. Otherwise it uses the steady-state gains. With `T = 0` (coincident
  timestamps), `T̄` would be 0 and `k2` undefined. The hand-over happens
  by itself at an age of about `4/K1` (18.6 s).
* **Rate bound** (both DLLs; human decision 2026-12-03, story `139eac`;
  *provisional*, Appendix B.1). After every loop step (the `r ← r + k2·e`
  update, with either set of gains), `r` is clamped to
  `nominal × (1 ± 1000 ppm)`, with the nominal rate of the seed bullet.
  The seed is a single, unfiltered point (it is never a window
  candidate), and the first window's best point can be the very next
  point, one spacing later. The first loop step (`n = 2`: `k1 = 1`,
  `k2 = 1/T`) then moves `r` by the seed's extra delay divided by that
  spacing: a seed 0.6 ms late (the p99 of the jitter budget) followed by
  an on-time point 2.67 ms later moves it by about 22 %. Without the
  bound, `Ŵ(t)` (or `Ŷ(t)`) then runs milliseconds off the true
  timeline until the next window closes; when `Ŵ` runs ahead, the
  Priming exit (§5.3.4, the aligned skip of §5.6.3) skips real frames
  and the slot underruns in its first seconds. With the bound, the rate
  error is at most 1000 ppm plus the true offset, about 0.1 ms of `Ŵ`
  over a 0.1 s window. 1000 ppm is twice the tracking clamp (TH-9) for
  each DLL, so the ratio of the two still spans the ±2000 ppm
  acquisition clamp. In the simulation at ±100 ppm the bound acts only
  in the first 0.72 s of a run (Appendix B.1). Clock offsets beyond
  ±1000 ppm against the server clock are unsupported: the DLL rate is
  pinned at the bound and the fill estimate carries a constant bias
  (measured on the arrival DLL at 48 kHz with 10 ms points: 0.23–0.27 ms
  at +1050 ppm, 0.92–0.97 ms at ±1200 ppm, 4.7 ms at +2000 ppm). Such
  offsets are also outside the ±500 ppm tracking clamp (TH-9).
* **Burst merge** (arrival only). Measurements less than 0.5 ms after the
  previous measurement belong to the same burst. Only the burst's last
  measurement (the write index after the burst) becomes a point. It is
  emitted when the next burst starts.
* **Min-delay prefilter** (both DLLs). Points are offered in time order:
  burst points on the arrival side, one point per render block on the
  render side.
  * The *mean point spacing* `S` is an exponential average of the
    intervals between offered points. The first interval sets `S`, and
    each later interval `d` updates it as `S ← S + 0.05·(d − S)`.
  * The first offered point seeds the DLL (above) and opens the first
    window at its time (`win_start = t`). It is not a window candidate.
  * For each later point, after updating `S`, let
    `win = min(16·S, 0.1 s)`. If `t − win_start ≥ win`, the window
    closes: its best point, if it has one, reaches the loop, and the
    closing point opens the next window (`win_start = t`). The point then
    becomes the current window's best if the window has none, or if its
    `X − r·t` (with the current `r`) is larger than the best's. That is
    the earliest arrival or wake relative to the current rate.

  The window is 16 ms for 1 ms bursts and 0.1 s for bursts of 6.25 ms or
  more. The filter relies on the delays being one-sided above a stable
  floor: they can make a point late, never early. If the floor itself
  steps, the DLL follows it as a phase step within its bandwidth
  (§6.5 gives the size of the resulting trim transient). If the delays
  are in fact symmetric, the filter gains nothing but adds no rate bias.
  A render block that is late by more than a whole window (a stall of the
  render thread) is not such a delay: the render DLL handles it by the
  render-gap rule below, not through this filter.
* **Rate and lock statistic.** Each DLL publishes `r` and
  `σ_r = σ_e·√(12/(n·T²)) / r`, which is infinite while `n < 3` or
  `T = 0`. `σ_e²` is an exponential average of `e²` over the points that
  reach the loop: `σ_e² ← σ_e² + min(Δt/2 s, 1)·(e² − σ_e²)`, starting
  from 0 at the seed. `d̂ = (r_W / fs_in) / (r_Y / fs_out) − 1` estimates
  the drift. `√(σ_r,W² + σ_r,Y²)` is the lock statistic of §5.6.3. With
  min-delay points this is a calibrated statistic, not a strict standard
  error.
* **Has a point.** A DLL *has a point* from its seed (or, after a
  re-phase, from its provisional phase, below) until it is re-initialised
  or re-phased. Until then `Ŵ(t)` or `Ŷ(t)` is undefined, and so is `fill`.
* **Arrival DLL** (network thread), over `(t_k, W_k)`. `t_k` is the
  datagram arrival time, taken right after the receive returns (§4.D).
  `W_k` is the write index after the write. A measurement is made only
  when frames were written (§5.4 step 8).
  * **Timeline starts.** When an accepted datagram starts a new timeline,
    the DLL is updated in one of three ways (*provisional*, Appendix B.1).
    "Idle" here means that the ingest tracking record had `idle = true`
    when the datagram arrived (§5.4). A new session, epoch or format, and
    a resync baseline, always re-initialise, whatever else holds.
  * **Causes are remembered until applied.** The update happens at a
    timeline start that is carried out, that is, at an accepted datagram
    whose `Reset` is pushed (§5.4 step 5). A cause seen earlier is kept
    until then:
    * a new session, epoch or `fs_in`, seen on any accepted datagram,
      makes the next carried-out start a re-initialisation;
    * a `RESET_STREAM` datagram, or a datagram that arrived while Idle,
      that starts a timeline but is dropped (overrun or event overflow,
      §5.4) makes the next carried-out start a re-phase (unless it
      re-initialises). Ingest keeps such a start pending but clears
      `idle`, and the next datagram may not carry `RESET_STREAM`.
      Without this memory the resume would be judged as a shift and
      would usually re-initialise.
  * **Shift**, when the frame-index jump is known and plausible:
    * the datagram has no `RESET_STREAM`;
    * the session and epoch are the same;
    * the stream was not Idle;
    * the datagram is not a resync baseline (§5.4 step 4,
      `seq_synced = false` after `late_run ≥ 64`);
    * the DLL has a point.

    Compute `fd = delta(frame_index, next_frame)` with `next_frame` from
    the tracking record (§5.4 step 5). It is computed even when the
    timeline start was already pending. Let `t_last` be the time of the
    DLL's last measurement and `fd_exp = r·(t_k − t_last) − frame_count`:
    the jump expected if the sender kept capturing in real time. The jump
    is plausible if `fd ≥ 0` and
    `|fd − fd_exp| ≤ r·(observed_burst_ms + 10 ms)/1000` (§5.6.4; since
    story `efd07a` `observed_burst_ms` includes carried lateness, so the
    tolerance does too, with no change to the rule), with
    `observed_burst_ms` as it was before this datagram's own interval is
    recorded (the timeline start is handled before the burst estimator
    sees the datagram). The DLL is then shifted by `−fd` (`p`, the pending
    burst point and the window's best point), and it keeps its rate,
    gains, age, `S`, `σ_e²` and window state. This is what the S4
    simulation does for a network loss, and it passes TH-15.
  * **Re-phase with a provisional phase** (human decision 2026-12-01;
    *provisional*, Appendix B.1). This applies to a `RESET_STREAM`
    datagram or a timeline start while Idle (the first timeline after a
    pause), where the jump is unknown but the clock pair is the same.
    * The DLL keeps `r`, `n`, `T`, `σ_e²` and `S`. It drops the pending
      burst point and the window's best point, and it has no point until
      the next offered point.
    * That first offered point sets a *provisional phase*: `p = X` and
      `t_p = t`, with no loop step and no change to `n` or `T`. The DLL
      has a point from then on. The point also opens a window
      (`win_start = t`) and is its first candidate. The interval to it
      does not update `S`.
    * When that first window closes, its best point overwrites the phase
      (`p = X`, `t_p = t`, again with no loop step) instead of stepping
      the loop. Later windows step the loop as usual.

    Cost: the provisional phase comes from a single point, so it is late
    by that point's delay. The overwrite at the first window close is a
    one-off phase correction of about that size. At the jitter budget
    (§5.11) the delay is below 0.6 ms with probability 0.99; 0.6 ms is
    the p99 of the budget, not a hard maximum. The median is about
    0.09 ms, and about one point in 1000 is later than 0.9 ms. The
    correction enters the loop, which resumes in tracking (§5.6.3), as a
    step in the fill. The tracking PI answers it at the 8 ppm/s slew
    limit, in both directions, so the transient is a slewed overshoot,
    not a fast step response. A deterministic model of the §5.6.3
    tracking loop (no jitter, the same for every `T_block` from 2.7 to
    21.3 ms) gives:

    | Fill step | Peak `δ − d` | Undershoot | Within ±8 ppm of `d` from | Filtered error `e_f` within ±0.5 ms from (TH-10) | Raw fill trough |
    | :--- | :--- | :--- | :--- | :--- | :--- |
    | 0.09 ms (median) | +23 ppm at 2.9 s | −0.6 ppm | 6.3 s | at once | −0.01 ms |
    | 0.45 ms | +70 ppm at 8.8 s | −38 ppm at 22 s | 26 s | at once | −0.17 ms |
    | 0.6 ms (p99) | +84 ppm at 10.4 s | −52 ppm at 27 s | 39 s | 5.8 s | −0.27 ms |
    | 0.9 ms (p99.9) | +106 ppm at 13.2 s | −74 ppm at 36 s | 55 s | 10.9 s | −0.49 ms |

    Just above 0.9 ms, the `e_f` trough crosses −0.5 ms, and TH-10
    recovery jumps to about 28 s.

    The model starts locked (`I = δ = d`, zero error), steps the fill
    and runs the §5.6.3 update with the plant `d(fill_ms)/dt =
    1000·(d − δ)`; story `68b97d` records it.

    A step of the render line (a USB DAC that slips one 1 ms packet,
    §6.1, story `66ca91`) is not such a fill step. It enters through the
    render DLL, whose 0.05 Hz loop pulls `Ŷ` onto the new line over about
    24 s and swings its rate by about 70 ppm on the way, so the fill the
    loop sees moves over seconds and then overshoots. In the `clock_sim`
    render-step runs (story `66ca91`) a 1.0 ms step gives a fill trough
    of −0.80 ms at 7.5 s, an overshoot of +0.92 ms at 32 s, trim swings
    of −122, +106, −76 and +44 ppm, and about 93 s to ±8 ppm, as measured
    on the Mesh Card (§6.1). A second step 12 to 24 s after the first,
    about half the loop's ringing period, can land on the trough or the
    overshoot and add to it (up to 2.16 ms and 164 ppm, settled 148 s
    after it, in a 20-point sweep). Hardware soaks judge TH-10 outside a
    window around a step and report steps closer together than the window
    (§5.11, "Render-line-step window").

    The review's estimate of "about 70 ppm for 15–20 s" matches a
    0.45 ms step in peak, but the slewed overshoot makes the transient
    longer: about 40 s at the p99 step. `δ` never changes faster than
    8 ppm/s (TH-8) and stays far inside the ±500 ppm clamp (TH-9). It
    breaks TH-7 (±8 ppm) and, for steps above 0.5 ms, TH-10, so both
    exclude a post-re-phase window (§5.11, *provisional*). Because the
    DLL has a point one burst after the timeline starts, the Priming
    exit is not delayed, and no audio is clipped at the onset. The
    simulation's "re-seeded instead of shifted" variant
    kept its single-point phase and failed TH-15 (never back within
    ±0.5 ms, 303 ppm). Here the single-point phase lasts only until the
    first window closes.
  * **Re-initialise** for a new session, epoch or format and for a resync
    baseline. Otherwise, re-initialise when a jump that should shift is
    negative or implausible, or when it cannot be computed because the
    DLL has no point. A DLL that is still waiting for its first point
    after a re-phase is re-phased again instead, keeping its rate.
    Conversely, a re-phase of a DLL that has been re-initialised but not
    yet seeded leaves it re-initialised: the next point seeds it. That
    re-phase also drops the DLL's pending burst point, which belongs to
    the old timeline, so the seed comes from the new timeline.

    Re-initialising clears all DLL state: the point, `r`, `n`, `T`,
    `σ_e²`, the pending burst point, the window and its best point, and
    `S` (the next interval sets it again). The next point seeds the DLL.
  * The DLL is published to the render thread lock-free, as a seqlock or
    a triple buffer of atomics. The published tuple is `has_point`, `p`,
    `r`, `t_p` and `σ_r`, written together. The burst word (§5.6.4) is a
    separate atomic outside the tuple; it is consistent on its own. The
    network thread publishes only while it processes an accepted
    datagram (at a timeline start, below, and before `W`, §5.4 step 8).
  * **Reader bound.** The render thread reads the tuple once per block,
    after the `W` snapshot and the drain (§5.5), and never waits. A
    seqlock reader makes at most 5 attempts (one plus four retries). If
    every attempt overlaps a write, it keeps the tuple it read in the
    previous block. A tuple whose `p` or `r` is not finite, or whose `r`
    is not positive, counts as "no point".
  * **Publish order at a timeline start.** The DLL's new state is
    published (Release) before that datagram's `Reset` is pushed (§5.4
    step 5). That state is the shifted `p`, or `has_point = false` after
    a re-phase or re-initialisation. A render thread that sees the
    `Reset` therefore sees the shifted or cleared DLL, never the old
    phase.
* **Render DLL** (render thread), over `(t_j, Y_j)`. `t_j` is the
  render-block timestamp (`BlockInfo::timestamp_ns`, §4.D). `Y_j` is the
  cumulative count of output frames before block `j`. It uses the same
  parameters, with no burst merge. It has a point from the first block
  after it is (re)initialised. It depends only on the output device,
  so one instance MAY serve every slot.
  * **Device (re)open** (*provisional*, Appendix B.1). When the output
    device is (re)opened, `fs_out` may differ from before (§6.1). The
    render DLL is re-initialised with the new `fs_out` as its nominal
    rate. Every slot's `ρ_nom`, `T_block`, `render_period_ms` and `W_low`
    use the new `fs_out` from the first block on the new device, and
    `δ = 0` (§5.5, one-block `δ` lag), so that block renders at the new
    `ρ_nom`.
  * **Streaming slots re-prime.** A slot in Streaming or Concealing at
    the (re)open enters Priming, with `R` kept and any debt dropped, but
    without counting `rebuffers`. This is an ordinary Priming, not one
    entered by a re-buffer: the final-segment exit of §5.3.4 and §5.5.3
    does not apply, so a pending `EndOfStream` or `Reset` discards as in
    Priming, and the stale tail before it is dropped. A slot already in a
    Priming entered by a re-buffer also becomes an ordinary Priming: its
    held tail is stale after the reopen. A fade-out latched at the reopen
    (low watermark, re-buffer or end of timeline) is abandoned, without a
    `rebuffers`, `underrun` or `restarts` count: the device discontinuity
    has already cut the output, and the new device starts silent. The slot
    does not restart its loop in place. Frames that arrived while no device ran
    are a stale backlog above target. The restarted loop is in
    acquisition, so it could burn the backlog off only at the 2000 ppm
    clamp, about 25 s per 50 ms, with an audible pitch offset all that
    time, no lock within TH-6, and the backlog pressing on the ring. The
    aligned priming exit (§5.3.4, §5.6.3) skips that backlog instead. Slots in
    Priming, Stalled or Idle keep their state; the no-device service
    loop (§5.3.4) has normally put every slot in Priming already.
  * **Loop restart.** Every slot's loop restarts: acquisition,
    `I = δ = 0`, and the slot counts as not yet locked (§5.6.3). Its
    next Start of Streaming is a first one, whatever state the slot was
    in. `target_frames` is not cleared. Because the slot is not yet
    locked, the target follows the pre-lock rule (§5.6.4) and so tracks
    the new `fs_out` from the next block.
  * **Render gap** (*provisional*, Appendix B.1; story `a00397`). A
    render block whose timestamp is `RENDER_GAP` = 100 ms or more after
    the previous block's is a *render gap*. 100 ms is the largest
    min-delay window, so a whole window had no point; §6.1 rejects
    periods above 40 ms. After a stall the render side either fires the
    overdue blocks back to back, each stamped with its wake time (the
    wall-clock WAV sink, §3.6), so the early ones are late by up to the
    stall, or it writes one buffer and carries on with the period, so the
    device line has moved by the stalled frames (a WASAPI loop). A single
    point after the gap is late by the whole stall in the first case, so
    no provisional phase is taken.
    * At a render gap the DLL keeps `r`, `n`, `T`, `σ_e²` and `S`, drops
      the window's best point and **has no point**: the PI loop is frozen,
      no Priming exit is taken and the telemetry fill is absent (§5.6.3,
      §5.3.4, §5.12). If it has fewer than two points (`S` undefined), it
      re-initialises instead and the gap block seeds it.
    * *Catch-up.* From the gap block on, points are collected without a
      loop step and without updating `S`. The catch-up counts as over at
      the first point that follows its predecessor by `S/2` or more (the
      device looks back on its period). That point opens a window of
      `min(16·S, 0.1 s)`, and the best point collected so far (that
      point included) becomes the window's *reference*.
    * *Restart* (story `9d75c4`). A pause in the catch-up, or overdue
      blocks `S/2` or more apart, also passes that test while the
      backlog is still draining. While the window is open, a point that
      is half a period less late than the reference
      (`X − X_ref − r·(t − t_ref) ≥ r·S/2`,
      `CATCH_UP_RESTART_SPACINGS` = 0.5) shows that it is: the window
      restarts at that point, which becomes the reference. The
      comparison is with a reference frozen at the window's (re)start, so
      a slow catch-up adds up (overdue blocks 9 ms apart at a 10 ms
      period gain 1 ms each and restart the window every fifth block).
      A device back on its period gains only wake jitter; a device that
      delivers its callbacks in pairs, a frames-lost gap (one block, then
      the period) and a rate error at the bound (`DLL_RATE_BOUND`,
      0.1 ms per 0.1 s window) gain less than half a period, so they end
      as without the restart. Each restart needs half a period less
      lateness and the lateness is bounded by the stall, so the catch-up
      ends. One stored point, O(1) per block.
    * *Pause* (story `87c19f`). A point that follows its predecessor by
      `pause_len = max(CATCH_UP_PAUSE_WINDOWS·W, CATCH_UP_PAUSE_SPACINGS·S)`
      or more, with `W = min(16·S, 0.1 s)` the window length,
      `CATCH_UP_PAUSE_WINDOWS` = 0.5 and `CATCH_UP_PAUSE_SPACINGS` = 4.5
      (both *provisional*), is a *pause point*: 21.3 ms at 128 frames,
      42.7 ms at 256, 50 ms at 480 (48 kHz). It is about the pause more
      late than its predecessor, so a reference from before it (the best
      point so far, or the point of the window's last start) would leave
      the blocks after it to win back the whole pause within one window,
      and the window would close on a point late by the backlog left. A
      pause point that opens the window is the reference itself (not the
      best point so far); in the open window, unless it is draining, it
      restarts the window and becomes the reference. It never closes the
      window, and the best point since the gap is still the one that sets
      the phase. A device that delivers its callbacks in bursts has the
      same shape (an interval of `n·S`, then points `S` less late), so
      the rule has two guards. The threshold: bursts of up to 4 callbacks
      stay below `pause_len` (`4.5·S`; `S` is frozen at the gap and can
      sit below the period on a burst device, about 0.85 of it for bursts
      of 7, so the margin for bursts of 4 is a few per cent), and at
      periods of 22.2 ms or more `pause_len` is `RENDER_GAP` or more, so
      the rule is off there. The gain test: a pause point re-bases only
      if the best point collected has gained half a period
      (`r·CATCH_UP_RESTART_SPACINGS·S` in `X − r·t`) on the best point at
      the last pause re-base (the first pause re-base always may). A
      draining catch-up gains; a burst ends where the burst before it
      did, so on a burst device the first pause re-bases once and the
      next ones do not. Termination: a pause re-base needs half a period
      of gain in the best point, which the backlog bounds, and between
      two of them the draining restarts (half a period each against the
      last reference) can only win back the pause and the backlog; so on
      any periodic pattern the restarts stop and the window closes `W`
      after the last one (uniform bursts of 5 to 32 callbacks at 64 to
      1024 frames: a point again 0.03 to 0.30 s after the gap block,
      against 0.03 to 0.27 s with the rule before `87c19f`; mixed sizes,
      e.g. alternating 5 and 8 at 480 frames, 0.31 s). Cost: a pause of
      `pause_len` or more on a device back on its period, inside the
      window, costs one more window (60 ms at a 10 ms period: a point
      again 0.19 s after the true end instead of 0.10 to 0.11 s).
      *Credit* (story `7e8817`). A pause point that the gain test refuses
      still re-bases, exactly as above, if its predecessor (the point
      offered just before it since the gap) is
      `CATCH_UP_PAUSE_CREDIT_SPACINGS·S` or more off, either way in
      `X − r·t`, the best point at the last pause re-base the gain test
      allowed (`CATCH_UP_PAUSE_CREDIT_SPACINGS` = 0.05), at most
      `CATCH_UP_PAUSE_CREDIT` = 1 times between two such re-bases (both
      *provisional*). A re-base on credit leaves the gain measured from
      the last re-base the gain test allowed; in the open window a
      draining point restarts as before and uses no credit. At the second
      pause point a catch-up with a second pause before the first is won
      back and a burst device are the same sequence ("ten overdue blocks
      300 µs apart, then a 50 ms pause" is "a burst of ten, then a 50 ms
      interval"); only later does the catch-up pass its best point while
      the burst device never does. So the benefit of the doubt is given
      once and renewed only when the best point gains. The predecessor
      test keeps the credit off uniform bursts: each burst ends on the
      best point of the last re-base, within its jitter. Why one credit:
      it is enough for a second pause, and each credit costs a device with
      bursts of mixed size (a short burst ends off that point, like a
      pause not yet won back) one more re-base. Termination: a re-base the
      gain test allows needs half a period of gain in the best point,
      which is bounded on any device back on its period; between two of
      them there are at most `CATCH_UP_PAUSE_CREDIT` re-bases on credit;
      and between re-bases the reference moves up only by half a period
      per draining restart, bounded by the best point. So the restarts
      stop and the window closes `W` after the last one. `RenderDll` alone
      (unit test), a point again after a frames-lost gap: mixed bursts
      ([5, 8], [6, 9] at 480 frames, [8, 12], [7, 16, 9], [8, 1, 1, 1] at
      128, [4, 8], [9, 2] at 256, [6, 1, 1] at 480; burst start jitter 0,
      0.3 and 3 ms) 0.056 to 0.31 s after the gap block, as before
      `7e8817`, the largest change +0.13 s ([7, 16, 9] at 128 with 3 ms
      jitter; since `3c5627`, the drop re-base below, [8, 1, 1, 1] at 128
      takes 0.115 to 0.116 s instead of 0.056 s, and [6, 1, 1] at 480
      0.300 s instead of 0.220 s at 0 and 0.3 ms jitter); uniform bursts whose
      start jitter exceeds `0.05·S` end off the best point, use the credit and
      lose up to one pattern (5 to 32 callbacks at 64 to 960 frames, start
      jitter up to 3 ms: 0.064 to 0.36 s, +0.02 to +0.09 s). Start jitter
      above half a period lets the best point gain, which renews the credit,
      so the cost can be several patterns: in a Gate 2 probe of about 3,800
      random burst patterns (1 to 4 bursts of 1 to 24 callbacks, 64 to 960
      frames, jitter 0 to 20 ms) every pattern got a point again, the latest
      0.634 s after the gap block at jitter up to 5 ms (`[21, 7, 16, 17]` at
      128 frames and 5 ms, the same 0.634 s before `7e8817`, so over the 0.6 s
      of the unit table `mixed_bursts_leave_the_catch_up`, which holds for its
      40 rows only) and the largest slowdown there +0.33 s (`[19, 5, 22, 4]`
      at 128 frames and 5 ms, 0.20 s before and 0.524 s after; the second
      margin row, `[16, 13, 8]` at 256 frames and 5 ms, went from 0.27 s to
      0.594 s); above 5 ms the latest 0.73 s (at 20 ms) and the largest
      slowdown +0.42 s (at 12 ms); none was faster than before `7e8817`. Both
      5 ms patterns are printed as margin rows of that test (2dab45), not
      asserted; the drop re-base (`3c5627`) leaves them as they were (0.5939 s
      and 0.6335 s). *Drop* (story `3c5627`). A *drop point* is a point
      offered in the catch-up that follows its predecessor by
      `CATCH_UP_DROP_SPACINGS·S` or more (`CATCH_UP_DROP_SPACINGS` = 1.5,
      *provisional*; no upper bound, so a pause point that the gain test and
      the credit refuse is one too) and is kept without a re-base: it neither
      restarts nor re-bases nor closes the window (the fall-through of the
      open window, or the point that opens the window when it is not a pause
      point). In the open window, a point that follows a drop point by `S/2`
      or more and by less than `CATCH_UP_DROP_SPACINGS·S`, and is neither
      draining nor a pause re-base, re-bases exactly as a pause point does
      (the *drop re-base*): by the gain test if the best point has gained half
      a period since the last gain-test re-base (always the first time),
      otherwise on the credit it shares with the pause rule; there is no
      predecessor test on this path. Order in the open window: draining or
      pause re-base, then the drop re-base, then the close test; a window that
      is due closes at the drop point itself. Why the next point: the pause
      point of a short pause (shorter than `pause_len`) and the first callback
      of a burst look the same, but a burst's next callback comes back to
      back, while in a slow catch-up the next block comes about a spacing
      later. A short pause in a catch-up that gains little per block is
      neither a pause point nor won back within one window, so without the
      re-base the window closed on a point late by the backlog left.
      Termination is the credit's: a drop re-base needs a gain of half a
      period in the best point or one of the `CATCH_UP_PAUSE_CREDIT` credits.
      Cost on burst devices: a burst followed by single callbacks has the drop
      shape (the first callback after the burst gap, then one a period later),
      so it pays one more re-base. `RenderDll` alone (unit test, frames-lost
      gap): five rows of
      `mixed_bursts_leave_the_catch_up` move, [8, 1, 1, 1] at 128 frames
      from 0.056 s to 0.115 to 0.116 s and [6, 1, 1] at 480 from 0.220 s
      to 0.300 s (0 and 0.3 ms jitter; 3 ms unchanged), all 40 rows still
      within 0.6 s; of 1369 random patterns (1 to 4 bursts of 1 to 24
      callbacks, the Gate 2 generator of `7e8817`) 23 change, the latest
      stays 0.5939 s and the largest slowdown is +0.20 s; of 1903 patterns
      with small bursts (3 or 4 bursts of 1 to 6 callbacks) 482 change (469
      later), the latest 0.56 s (`[3, 4, 1]` at 960 frames, 0.24 s before;
      the latest before was 0.5405 s), the largest slowdown +0.32 s, and
      every pattern still gets a point again. Changed rows of the other
      unit tables: a second pause of `pause_len` or more on the block where
      the first is won back exactly now passes at 480 frames (8000 and
      9000 µs: the refused pause point is a drop point and the next block
      re-bases on credit); bursts of 4 at 128, 480 and 960 frames and
      paired callbacks still never restart the open window (their next
      callback is back to back). With the rule, `RenderDll` alone (2 s
      stall, exact 48 kHz line): 480-frame blocks at 9 ms with a 20, 30 or
      45 ms pause after 100 overdue blocks, at 8 ms with 30 or 45 ms, and
      128-frame blocks at 1500 µs with 10 or 20 ms after 300 get a point
      again 0.040 to 0.110 s after the true end with `|Ŷ − Y|` ≤ 0.034 ms
      (before: −399.9, −402.0, −403.0, −734.3, −746.4 and −1058.1 ms 1 s
      after the true end; the 10 ms row passed); the pause one to four
      blocks later (480 at 9 ms, 30 ms after 101 to 104) +0.060 to
      +0.090 s, 0.044 ms; two short pauses (480 at 9 ms, 30 ms after 100
      and 110; 128 at 1500 µs, 20 ms after 300 and 310) and a short and a
      70 ms pause in both orders +0.043 to +0.080 s, ≤ 0.033 ms.
      Three stored points, a count and a flag, O(1).
    * When the window closes (`min(16·S, 0.1 s)` after its last start),
      the best point of all points collected since the gap (the largest
      `X − r·t`, as in the min-delay filter) sets the phase: `p = X`,
      `t_p = t`, with no loop step, and `n` and `T` unchanged. The DLL
      has a point again from that block, the closing point opens the
      next ordinary window, and `S` updates again. A new gap during the
      catch-up or the window starts over; a re-phase, a re-initialisation
      and the device (re)open clear the window and its reference.
    * Without a render gap nothing changes. The device (re)open still
      re-initialises. The cost is at most one window after the true end
      of the catch-up (the first block not held back by the backlog;
      0.1 s at a 10 ms period) without a fill, plus one window per half
      period of wake jitter in the reference (a lone first block after a
      frames-lost gap on a paired-callback device can cost one more); the
      gain is that `Ŷ` stays on the device line (`clock_sim` "render
      stall" run, §7 M1 item 5), also when the catch-up pauses once or is
      slow or pauses for `pause_len` or more (twice before the first is
      won back, or for less than `pause_len` in a slow catch-up), within
      the three limits below. Without the rule
      a 2 s stall left `Ŷ` 300 to 530 ms behind the output count,
      decaying at the DLL bandwidth, and the aligned Priming exit
      restarted the stream tens of ms under the setpoint; with a
      WASAPI-style loop the DLL followed the moved line at `K1` (about
      12 s to cross zero). Without the restart, a 6 ms pause half-way
      through a 2 s catch-up at 1 ms per block, or overdue blocks 5 ms
      apart, left `Ŷ` 170 to 1270 ms behind 1 s after the catch-up.
    * *Limit.* A catch-up that gains less than half a period in one
      window `W`, with overdue blocks more than `W·S/(W + S/2)` apart
      (9.5 ms at a 10 ms period, 95 % of real time; a 2 s backlog then
      takes over 40 s to drain), is not seen: its window closes on late
      points and `Ŷ` starts behind the device line by the backlog left,
      decaying at the DLL bandwidth, as before the rule.
    * *Limit (short pause in a slow catch-up).* What the drop re-base
      (`3c5627`) leaves. G1: a pause shorter than `CATCH_UP_DROP_SPACINGS·S`
      in a catch-up slower than about 0.91 of the period per block (480
      frames: 9100 µs or more; 128 and 256: 0.94 of the period or more) is
      not a drop point; faster catch-ups win such a pause back by
      draining. G2: near the slowest catch-up the window can see (0.92 to
      0.95 of the period at 480 frames, 0.95 and 0.96 at 128 and 256) the
      window is due at the drop point itself and closes there. G3: a third
      short pause before the best point has gained half a period on the
      best point at the first is refused (the credit is spent), as in the
      third-pause limit below. `RenderDll` alone (unit test, exact 48 kHz
      line), `Ŷ − Y` 1 s after the true end: G1, after a 400 ms stall, 480
      at 9300 µs with a 14 ms pause after 30 overdue blocks −186 ms (at
      9100 µs −204 ms; every position of 20 fails); G2, after a 400 ms
      stall, 480 at 9400 µs with a 45 ms pause after 26 −171 ms (6 of 20
      positions fail; at 9300 µs after 24 −183 ms); G3, after a 2 s stall,
      480 at 9000 µs with 20 ms pauses after 100, 102 and 104 −397 ms.
      Cost in `clock_sim` (48 kHz +100 ppm, 20 seeds): each fails bound (a)
      in every seed it hits and costs underruns for the rest of the
      catch-up and fill-bound re-primes: G1 480 at 9300 µs, 14 ms after 30,
      0.4 s stall: 20 of 20 seeds fail, 75 to 107 underruns, 1 to 2
      re-primes; at 9100 µs, 14 ms after 100, 2 s stall: 1 of 20 seeds
      fails (214 underruns, no re-prime); G2 480 at 9400 µs, 45 ms after
      26, 0.4 s stall: 20 of 20, 78 to 139 underruns, 1 to 3 re-primes;
      G2 at 9300 µs, 45 ms after 24: 20 of 20 seeds fail, 79 to 145 underruns,
      1 to 3 re-primes. A case outside the failing ones: 480 at 9000 µs with
      30 ms pauses after 100 and 110 (2 s stall) keeps `Ŷ` on the line in 20
      of 20 seeds (0.015 ms), but one seed (16) misses bound (b) after the 18
      s catch-up: `|e_f|` 0.60 ms against 0.5 ms from +5 s, back within 0.5 ms
      after 8.57 s, 1 underrun. That is the loop's recovery after a long
      catch-up, not the DLL. The case is not in CI (figures from story
      `3c5627`, not re-run).
      Not a regression (the rule before `3c5627` fails these too).
    * *Limit (third pause).* A third pause of `pause_len` or more before
      the best point has gained half a period on the best point at the
      first is refused the re-base (the credit is spent), and it is not
      draining, so it closes the window on a point late by the backlog
      left; so is a second pause whose predecessor is within
      `0.05·S` of that best point, which happens only at the block where
      the backlog of the first pause is won back exactly (the same points
      as a uniform burst), when the block after it comes closer than
      `S/2` (otherwise the refused pause point is a drop point and that
      block re-bases on credit, `3c5627`). `RenderDll` alone (unit test,
      2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end: 128-frame blocks at
      300 µs with 50 ms pauses after 200, 205 and 210 overdue blocks
      −1116 ms; 480 at 9000 µs, 70 ms after 100, 120 and 140, −404 ms;
      the second pause on the won-back block, 128 at 300 µs after 200
      and 221 −1115 ms (one block in each row of 40 to 90 positions of
      the second pause at 128 and 256 frames and at 480 frames and
      5000 µs; with the predecessor test at half a period behind the best
      point, 1 to 11 blocks). At 480 frames and 8000 or 9000 µs the next
      block comes a spacing later and no position fails since `3c5627`
      (480 at 9000 µs after 100 and 161 was −406 ms, now a point again
      0.070 s after the true end). Not a regression (the rule before `7e8817`
      fails these too). Before `7e8817` every second pause before the first
      was won back failed (128 at 300 µs, 50 ms after 200 and 210, −1108 ms;
      256 at 300 µs, 90 ms after 100 and 110, −1107 ms; 480 at 5000 µs, 60 ms
      after 50 and 55, −1176 ms; 480 at 9000 µs, 70 ms after 100 and 130, −400
      ms); now they get a point again 0.043 to 0.110 s after the true end with
      `|Ŷ − Y|` ≤ 0.025 ms.
  * **Timestamp source (OI-3).** `t_j` is the wake-up time: the
    monotonic clock (`monotonic_ns()`, §4.D) read when the render thread wakes
    for the block, as before S1. OS-reported device positions are not
    mixed in. S1 closed OI-3 with this source (`f69926` on hw:win-a,
    `9ccfe2` on hw:win-c, no load): the wake-up residual against a
    linear fit was 115.3 µs rms (`B` = 336) and 124.5 µs (`B` = 480) on
    A, and 48.6 µs on C (`B` = 480), with p99 0.35–0.40 ms on A and
    0.16–0.18 ms on C, within S4's ≤ 1 ms p99 (below).
    `IAudioClock::GetPosition` with its QPC stamp had lower residuals
    (41.0 and 82.3 µs on A, 22.3 µs on C) and is an option story `9e27ae`
    may evaluate, but feeding it into the fill removes the first-order
    cancellation of render-wake jitter (fill, below), so it would need a
    separate design.
  * S4 found that a wake-up timestamp is acceptable while its jitter stays
    well below the render period: ≤ 1 ms p99 is recommended. Jitter above
    the render period makes the render DLL lose the device timeline. In
    the simulation, 5 ms p99 with a 2.67 ms period gave 1113 underruns.
* **Fill** at the render block's instant `t = t_j`, before the block is
  processed, defined only while both DLLs have a point: `fill(t) = Ŵ(t) − (R + φ + ρ·(Ŷ(t) − Y_j))`, in input frames.
  `φ` is the ASRC fractional read phase (§5.7) and `ρ` the ratio this
  block renders with: `ρ_nom × (1 + δ)` with the current rates and the `δ`
  from the previous block's PI update (§5.5, one-block `δ` lag). `R` and
  `φ` are those at the start of the block; the PI error recomputes the
  fill at the position the block renders from (§5.5 step 7). Both DLLs are
  evaluated at the **same instant `t`**, so render-wake jitter cancels to
  first order. Fill is converted to ms with
  `/ fs_in × 1000`. Because `Ŵ` follows the earliest burst points (the
  write index after a burst), the fill is the ring's fill just after an
  on-time burst (story `efd07a`): before the next burst it holds one
  burst period less, and less again by that burst's lateness against the
  line, while the low watermark (§5.5.1) is tested on the raw `W − R`.
  So the margin before an underrun is `fill − period − W_low` of burst
  lateness, not `fill − interval`; the burst estimator records that
  lateness (§5.6.4, carried lateness).

#### 5.6.3 PI controller

* **Plant and gains.** For a client clock drift `d`,
  `d(fill_ms)/dt = 1000·(d − δ)`. The error is `e = fill_ms − setpoint_ms`,
  where the *setpoint* (below) equals `target_ms` (§5.6.4) before the
  first lock and follows it at a bounded rate after it, and `e_f` is `e`
  passed through the mode's error low-pass:
  `e_f ← e_f + (e − e_f)·T_block/(τ + T_block)`, or `e_f = e` when the
  mode has none. Each block, with `T_block` in s:

  ```text
  I'    = I + Ki·e_f·T_block
  δ_raw = Kp·e_f + I'
  δ     = clamp(clamp(δ_raw, −δ_max, +δ_max), δ_prev − slew·T_block, δ_prev + slew·T_block)
  I     = I'   only if δ = δ_raw       (anti-windup)
  ```

  `Kp = 2ζω/1000` (per ms of error), `Ki = ω²/1000` and
  `ω = 2π·f3dB/κ(ζ)` (§5.6.2).

  | Mode | f3dB | ζ (design) | Kp (ppm/ms) | Ki (ppm/(ms·s)) | Error low-pass | Clamp δ_max | Slew |
  | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
  | Acquisition | 1.0 Hz | 0.8 | 4603 | 8277 | none | 2000 ppm | 20000 ppm/s |
  | Tracking | 0.065 Hz | 1.2 | 349.0 | 21.15 | first order, τ = 1.0 s | 500 ppm | 8 ppm/s |

  With the low-pass, the tracking loop measures f3dB = 0.085 Hz with a
  15 % step overshoot, which is that of a pure PI loop with ζ = 0.91. This
  meets TH-5.
* **Anti-windup:** `I` does not accumulate in a block where `δ` is at the
  clamp or at the slew limit (the last line above).
* **Lock criterion** (acquisition → tracking). All of these must hold
  continuously for 0.5 s (the *hold*):
  * at least 0.5 s in acquisition since the loop last entered it;
  * the error averaged over 0.5 s within ±0.01 ms, where the average is
    of `e` (not `e_f`) and is updated by
    `ē ← ē + min(T_block/0.5 s, 1)·(e − ē)`;
  * the DLL lock statistic (§5.6.2) ≤ 2.5 ppm, and `d̂` is finite.

  A change of `target_frames` (§5.6.4) restarts the hold, and the error
  average restarts from the `e` of the first loop update after the
  change: the same block's `e` when the loop updates in that block
  (the restart is applied before the update). It does not restart the
  0.5 s minimum while the loop is already in acquisition. Only an entry
  into acquisition restarts that minimum. After the first lock the
  criterion no longer applies: the loop stays in tracking (below).
* **Lock switch.** When the criterion is met, `δ = I = d̂` (§5.6.2,
  clamped to ±500 ppm), the tracking gains, clamp and slew apply at once,
  and the tracking error low-pass starts from 0. The loop is **locked**
  from that block (TH-6 to TH-10). TH-8 is measured from the next block.
  The jump in `δ` is a ratio step at a block boundary, which the ASRC
  passes without a click (§5.7). There is no gain blend: in S4 a 3 s
  blend carried acquisition noise into tracking and cost 21 of 96 TH-6
  scenarios.
* **Last locked trim.** The value of `I` at the end of the last block the
  loop spent in tracking. The lock block counts: it ends in tracking.
* **Acquisition wobble.** Before lock, the 1 Hz loop chases the early DLL
  estimates and the pre-lock target (§5.6.4). The trim wobbles by up to
  ±3.5 cents (the clamp), concentrated in the first ~2 s. After that it
  stays at ≲ 0.3 cents (≈ 150 ppm rms) until lock (median ≈ 4.2 s over
  the loss-free matrix, Appendix B.1 "TH-6 lock time").
  Since story `c11f29` there is no re-acquire after the first lock, so
  this happens only before it (in each generation, and after an output
  device (re)open). Since story `dcf2fb` a hold before the lock that
  underruns and raises the target no longer adds seconds at the clamp:
  the pre-lock refill (§5.5.2) re-buffers to the new target. This is
  accepted and is
  TH-9-compliant. Heard as noise rather than pitch, the steady tones
  (997 Hz and 440 Hz) of the end-to-end skeleton test, recorded while
  the loop was still in acquisition, measured roughly −65 to −80 dB
  THD+N (stories `9e8f77`, `9d54f9`; a measurement, not a threshold),
  against −100 dB or better in that test's locked runs; the loop-driven
  TH-1/TH-2 limits apply only after lock (§5.11).
* **First lock.** The first lock is counted per bound generation. A new
  generation, or an output device (re)open (§5.6.2), starts the slot
  "not yet locked" again. §5.5.2 (re-buffer: the pre-lock refill and the
  pre-lock backlog bound before it, the refill and the fill bound after
  it), §5.6.4 (hysteresis) and
  the setpoint (below) depend on it.
* **Target changes before the first lock** restart the hold and the
  error average (above), whatever the stream state. A rise seen in
  Concealing that leaves the target 5 ms or more above the fill of the
  loop's last update re-buffers (the pre-lock refill, §5.5.2; story
  `dcf2fb`), so the break ends with the fill on the new target. A rise
  seen in Streaming with no underrun is followed by the loop at the
  acquisition clamp (2 ms of fill per second), as before; so is a
  smaller deficit after an underrun.
* **Render stalls before the first lock** need no rule of their own: the
  render-gap rule (§5.6.2) and the lock criterion above recover from a
  catch-up stall of 20 ms to 0.5 s with the first lock still within TH-6
  and the target unchanged (story `9a7ea3`; §7 M1 item 5, "pre-lock
  render-stall run"). A stall between two render blocks while the slot
  is still in Priming (render loop started before the first datagram) is
  covered by the same run (story `045908`). The frames-lost pattern (the
  stalled frames stay in the ring as a backlog) is re-primed before the
  lock by the pre-lock backlog bound (below; story `d0e2a9`): a 115 to
  500 ms stall costs one re-buffer 0.55 to 0.64 s after it ends (about
  12 ms below full gain) and the first lock comes 5.0 to 6.2 s (median)
  after the first Primed block, where the backlog used to be worked off
  at the acquisition clamp for 54 to 58 s. A stall that leaves under
  about 15 ms of backlog (20 ms in `clock_sim`) is still worked off at
  the clamp (Limits 3a). A short stall (20 to 99 ms) delays the first
  lock, for a cause not yet known (story `259949`): 20 and 50 ms lock at
  about 22.7 and 26.1 s (median) with or without the rule, 99 ms at
  28.1 s with it (50.1 s without).
* **Setpoint.** The PI error is taken against a setpoint
  `setpoint_frames` (f64, input frames; `setpoint_ms` is it in ms of
  `fs_in`). Before the first lock it equals `target_frames` (the applied
  target, §5.6.4) in every block. After the first lock, in every block in
  which the loop updates (Streaming, not frozen), it first moves towards
  `target_frames` by at most `fs_in × 5·10⁻⁵ × T_block` frames (0.05 ms of
  fill per second of such blocks; *provisional*, Appendix B.1), then the
  error `e = fill_ms − setpoint_ms` is computed and the loop updates. At
  every Start of Streaming (below) it is set to `target_frames`. A frozen
  block (below) holds it. After an `fs_in` change within a generation it
  is set to the rebuilt target (that block is in Priming, §5.6.4).
* **Target changes after the first lock** (story `c11f29` D5). A change
  of `target_frames` (§5.6.4), a rise or a fall, has no effect on the
  loop's mode, gains or state: the loop stays in tracking from the first
  lock to the end of the generation (an output device (re)open excepted,
  which restarts it as "not yet locked"). Only the setpoint moves, at the
  rate above, so the fill follows the target with a trim about 50 ppm
  away from the drift while it ramps (peaks of 60-64 ppm in simulation;
  the §5.11 ramp window allows ±80 ppm) (`d(fill_ms)/dt = 0.05` ms/s ⇔
  `δ − d = 50 ppm`), well inside the tracking clamp. A rise that the ring cannot
  wait for (an underrun while the setpoint is still well below the
  target) re-buffers from Concealing (§5.5.2). There is no re-acquire and
  no pending re-acquire: until story `c11f29` a change after the first
  lock returned the loop to acquisition (`±2000 ppm` for 2–4 s, an
  audible pitch excursion on A's path every 30 s). The `reacquires`
  counter (§5.12) stays published and is 0.
* **Target changes in Priming, Stalled or Idle** have no effect on the
  loop either. Every exit from these states into a timeline that
  continues goes through the aligned priming exit, which uses the
  current target and sets the setpoint to it. The one other exit, the
  final segment after a re-buffer (§5.5.3), plays out with the loop
  frozen and ends in Idle or Priming. While Idle, `target_frames` is not
  updated at all (§5.6.4).
* **Fill bound** (story `709261`; *provisional*, Appendix B.1). After the
  first lock a true fill error of `D` ms is answered by the tracking loop
  alone, slew-limited at 8 ppm/s and clamped at ±500 ppm, so a large one
  takes minutes. Model of the tracking loop (10 ms blocks, drift
  +100 ppm, a step of `D` in the fill, one-block `δ` lag):

  | D (ms) | first zero crossing (s) | overshoot (ms) | last `|e_f|` > 0.5 ms (s) | peak `|δ − d|` (ppm) | at the clamp (s) |
  | :--- | :--- | :--- | :--- | :--- | :--- |
  | 0.93 | 15.5 | 0.52 | 29.5 | 108 | 0 |
  | 2 | 22.6 | 1.4 | 85 | 164 | 0 |
  | 5 | 35.5 | 4.0 | 295 | 268 | 0 |
  | 10 | 50.1 | 8.6 | 630 | 385 | 0 |
  | 20 | 75 | 9.3 | 695 | 400 | 23 |
  | 300 | 775 | 9.3 | 1395 | 400 | 723 |

  The rule chooses by size (human decision, story `a00397` Q1): an error
  up to the bound is left to the loop with no break; a larger one costs
  one short break, a re-prime, after which the fill is on the target at
  once. With `FILL_BOUND_MS` = 10 ms, `FILL_BOUND_HOLD_S` = 0.5 s and
  `FILL_REPRIME_SPACING_S` = 10 s:
  * **Hold.** In every block in which the loop updates after the first
    lock, after the update: if `|e_f| > FILL_BOUND_MS`, the slot's hold
    time `over` grows by `T_block`; otherwise `over = 0`. A frozen block
    (below) leaves `over` unchanged. `over = 0` at every Start of
    Streaming, on a new generation and on an output device (re)open.
  * **Request.** The clock requests a re-buffer (§5.5 step 5, §5.5.2)
    when all of these hold: the loop has locked in the bound generation;
    the stream is in Streaming or Concealing at the start of the block;
    `over ≥ FILL_BOUND_HOLD_S`; and at least `FILL_REPRIME_SPACING_S` of
    render time (every block counts, `T_block` each) has passed since the
    last block that applied a request made by this rule in the
    generation (no limit before the first one); an output device (re)open
    sets `over` to 0 but does not restart the spacing, which is per
    generation. The request is repeated
    each block until it is applied or the conditions end; it is OR-ed
    with the refill request of §5.5.2.
  * **Re-prime.** The PLC applies it as any re-buffer (§5.5.2): in
    Streaming a fade-out over `F` frames and Priming with `R` kept, in
    Concealing the debt dropped; not while a known final segment is
    pending. The ordinary Priming exit follows, with the skip (below):
    a backlog is skipped down to the target in the next block, a deficit
    waits in Priming until the ring holds the target. The loop resumes in
    tracking with `δ = I` = the last locked trim, the setpoint on the
    target and `e_f` from 0. It counts `rebuffers`, not `underrun`
    (§5.12). Measured (Appendix B.1 "Fill bound"): a frames-lost render
    stall of 0.15 to 1 s is re-primed 0.58 to 0.68 s after it ends, with
    the output below full gain for about 12 ms (574 frames at 48 kHz,
    fades included), and the fill is within ±0.01 ms of the target 5 s
    after the stall instead of 140 to 1000 ms above it.
  * **Why 10 ms.** It is ten times the largest step the design allows
    without a rule (0.93 ms after a re-phase, §5.11) and twenty times
    TH-10, so no designed transient reaches it; and it is the largest
    step the loop takes without reaching the clamp (peak `|δ − d|`
    385 ppm, so the clamp stays free for `|d|` ≤ 115 ppm). The hold is
    on `e_f`, which already has the 1 s low-pass, so one bad block of
    `X` ms moves it by about `X/100`.
  * **Limits.** (1) Between 10 and 12 ms the rule may or may not fire:
    the loop pulls `e_f` back while the hold runs (model: 12 ms fires
    2.29 s after the step, 11 ms 2.9 s, 10 ms never; 20 ms 1.18 s, 50 ms
    0.71 s, 300 ms 0.5 s). An error that stays below the bound is worked
    off by the loop as in the table (630 s for 10 ms). (2) The rule
    trusts the DLL fill. An estimator error above the bound that lasts
    longer than the hold (the residual render-gap limits of §5.6.2:
    `Ŷ` up to hundreds of ms behind, decaying by 0.81 per second, about
    17 s above 10 ms from 400 ms) costs a re-prime that the skip cannot
    complete (it is limited by `W_low`), and one more per 10 s while it
    lasts: about three for that case, the last a refill once the
    estimate is right (measured on the short-pause cases before story
    `3c5627`; of its gaps, G1 and G2 were measured in `clock_sim` at 1 to
    3 re-primes per seed, none in the one failing 9100 µs seed, and G3
    was not run in the sim).
    A single stale reading does not fire the rule: a Primed block that is
    followed at once by a `Reset` to Priming updates the loop once with a fill
    0.82 to 7.5 s old; in the five slow catch-up cases of `clock_sim` (a 2 s
    stall caught up at 4900, 5000 and 8000 µs, the last also with one and two
    70 ms pauses) that gave a one-block `|e_f|` peak of 8.2 to 74.4 ms, `over`
    reached at most 0.01 s against the 0.5 s hold, and `(d) rebuffers == 0` is
    asserted on those cases. The figures are from the Gate 2 probe of story
    `709261`, taken before story `3c5627`, and the sim does not print them.
    Measured cost (story `10ae96`, `clock_sim`
    "re-buffer chain", G2 at capture 48 and render 480, 20 seeds). The
    slow catch-up itself drains the ring: 63 to 67 underruns, each a
    Concealing whose debt is not covered, so it runs into the debt limit
    (Stalled, a restart, and a Primed block whose skip is clipped to
    `W_low` on the wrong reading). The ring is therefore at `W_low`
    before the fill bound re-primes. After the catch-up, the breaks
    mostly resume (Concealing → Streaming); a minority (2 to 29 before
    the first fill-bound re-prime after the catch-up, 1 to 28 from it on)
    end in debt-limit restarts with a clipped skip. That re-prime comes
    3.6 to 8.7 s after the catch-up, reads 29 to 98 ms above the ring,
    and its skip is clipped to `W_low` in 20 of 20 seeds. 74 to 143
    underruns follow the catch-up, 4.3 to 7.4 a second; the last
    clipped Primed block is 7.0 to 14.3 s after it and the last underrun
    14.2 to 22.6 s after it, so resumed breaks go on for up to 13.7 s
    (4.9 s or more in 19 seeds) after the last clipped skip. By the last
    underrun the reading is within −1.4 to +6.5 ms of the ring and `e_f`
    is negative; what ends the breaks is not determined. With the target
    raised to about 40 ms first (a 16 ms network hold, as in the loaded
    records): 47 or 48 underruns in the catch-up, all debt-limit
    restarts; 50 to 104 after it at 4.7 to 8.8 a second, the last 9.1 to
    14.1 s after it. The runs are bimodal: in 8 seeds every break after
    the fill-bound re-prime (one resume aside) is a debt-limit restart,
    and the chain ends 0.2 s after the last clipped skip, at a restart
    whose skip is no longer clipped (the room above `W_low` is about
    28 ms against a reading error of about 26 ms); in the other 12 the
    breaks after the catch-up mostly resume and go on for 1.4 to 8.8 s
    after the last clipped skip. The loaded tone-test records with this chain
    (story
    `a71b96`, runs 2 and 124) show about 25 underruns a second for 10 s,
    ending at the second fill-bound re-prime; the sim does not reproduce
    that rate or that end. No render-stall or hold pattern of the records
    produced the wrong reading in the sim (story `10ae96` R1); its origin
    is open. (3) Before the first lock only the one-sided
    rule below applies: (3a) a backlog between 10 ms and about 15 ms
    plus the arrival sawtooth may not fire and is worked off at the
    acquisition clamp (2 ms/s, so in under 8 s); (3b) a fill reading
    above the ring while the ring also holds more than 5 ms above the
    target can still be skipped past the target, because the skip is
    `prime_skip`'s, limited only by `W_low`: the reading error itself is
    story `21ec31`, the skip after a wrong reading story `10ae96`; (3c) a
    deficit before the lock is not bounded (a pre-lock target rise in a
    playing stream, §5.6.4; human decision, story `d0e2a9` Q1); (3d) a
    stall of 50 to 99 ms, under `RENDER_GAP_NS` (100 ms), leaves the
    render DLL uncorrected, so the fill reads low and the re-prime skips
    less than the backlog: at 99 ms the skip is about 76.5 to 76.8 ms of
    a backlog of about 89 ms, the true fill error 5 s after the stall is
    10.6 to 11.2 ms and `δ` is at the clamp for 10.8 to 11.2 s, which
    works off the rest. It is safe (a surplus remains; 0 underruns and 0
    Concealing entries in 20 seeds) and still better than without the
    rule (46.3 to 46.5 s at the clamp).
  * **Before the first lock** (story `d0e2a9`; *provisional*, Appendix
    B.1 "Pre-lock backlog bound"). The setpoint is the target in every
    block, so the rule above cannot tell a backlog from a target rise;
    the pre-lock form is one-sided and needs the ring to confirm the
    surplus. In every block in which the loop updates before the first
    lock, after the update, with `e` that update's PI error (acquisition
    has no low-pass, so the unfiltered error) and `ring_excess = W − (R
    + φ) − target_frames` at the position the block rendered from (`W`
    the step 1 snapshot; input frames, in ms of `fs_in`): if `e >
    FILL_BOUND_MS` **and** `ring_excess > PRELOCK_RING_EXCESS_MS` = 5 ms,
    `over` grows by `T_block`; otherwise `over = 0`. A frozen block leaves
    it unchanged; it is 0 at every Start of Streaming, new generation and
    output device (re)open, and in the block in which the loop locks (the
    rule above then holds on `e_f` from 0). The clock requests a
    re-buffer when the stream is in **Streaming** at the start of the
    block (not Concealing), `over ≥ FILL_BOUND_HOLD_S` and the spacing
    allows it; the spacing is the same per-generation timer as above, so
    a re-prime by either rule starts it for both. The re-prime, the skip
    and the resume are unchanged: the ordinary Priming exit skips the
    backlog down to the target and the loop resumes in acquisition with
    `δ = I` = the last trim (here the +2000 ppm clamp), the setpoint on
    the target. Measured (`clock_sim`, 20 seeds per case, eight
    frames-lost cases of 115 to 500 ms before the lock; Appendix B.1):
    one re-buffer 0.55 to 0.64 s after the stall ends, the first lock
    at most 7.26 s after the first Primed block, `δ` at the clamp at most
    0.56 s longer than without the stall, the true fill error 5 s after
    the stall at most 0.039 ms; nothing outside the frames-lost rows
    re-primes by this rule. Why one-sided: a frames-lost backlog is a surplus,
    and every pre-lock target rise is a deficit (the setpoint follows the
    target), so the sign keeps the rule off target rises, whose answer (no
    break) is §5.6.4's. Why the ring: a fill reading above the ring (story
    `21ec31`; story `a71b96` runs 7 and 21, a reading 10 ms or more above the
    target for about 3 s with no audible break) would otherwise re-prime; a
    real backlog is in the ring. 5 ms is half the bound, because the raw ring
    sits below the smoothed fill by the arrival sawtooth (0 to one packet,
    plus jitter).

* **Start of Streaming.** On Priming → Streaming, the render thread
  advances the read position by

  ```text
  skip = max(0, min(fill − target_frames − m, (W − R') − W_low))
  m    = (R' + φ') − (R₀ + φ₀)
  ```

  frames. `fill` is step 4's fill (§5.5) at the block's instant and at
  the block-start position `(R₀, φ₀)`. `(R', φ')` is the position after
  the discards of step 6 in the same block (events that are due), so `m`
  is the part of the excess those discards already removed. It is
  nonzero only when a discard to a `Reset.at` that lay past the `W`
  snapshot of the block that applied the `Reset` completes in the exit
  block.
  `W` is the step 1 snapshot. The integer part of `skip` is
  discarded from the ring and the fraction goes into `φ`. There is
  **no skip** when `fill` is not finite, on a resume from Concealing
  (§5.5.2), on the final-segment exit after a re-buffer (§5.5.3), or on
  a Priming exit whose block already has a known final segment pending
  (an `EndOfStream{at}` or same-generation `Reset{at}` at the front of
  the pending list, so its fade-out is latched from the pre-skip
  position). The rules below
  are applied at step 7 of that block (§5.5), before its PI update, and
  that update computes its error at the read position after the skip.
  The setpoint is set to `target_frames` first (above), so the loop
  starts with zero error whenever the skip is not
  limited by `0` or by `(W − R') − W_low`. The first Streaming of a session
  (and the first after an output device (re)open, §5.6.2) starts in
  acquisition with `I = δ = 0`. A re-prime within the same session,
  including after a re-buffer, resumes in tracking with `δ = I` = the last
  locked trim if the loop has locked in this generation. Otherwise it
  resumes in acquisition with `δ = I` = the last trim; in normal
  operation this is the re-buffer of the pre-lock refill or of the
  pre-lock backlog bound (§5.5.2, stories `dcf2fb`, `d0e2a9`). In both cases
  the error low-pass, the error average and the hold start from 0, and TH-8 is
  measured from the next block. Resuming in tracking applies even when the
  arrival DLL was re-initialised or re-phased during the session (§5.6.2)
  (*provisional*, Appendix B.1). The final-segment exit after a re-buffer
  (§5.5.3) is not a Start of Streaming: it has no skip, no mode change and no
  reset of loop state, and `ρ` comes from the held
  `δ`. An ordinary Priming exit in a Priming entered by a re-buffer can
  find a final segment already pending (§5.5.3). It is still a Start of
  Streaming for the mode rules, but it has no skip, and the loop stays
  frozen until the stream leaves Streaming, so the mode it starts in
  has no effect on that segment.
* **Frozen.** The loop is frozen (no update) in Priming, Concealing,
  Stalled and Idle. In Streaming it is also frozen while a known final
  segment is pending (an `EndOfStream{at}` or same-generation `Reset{at}`
  at the front of the pending list, §5.5.3), and while either DLL has no point
  (§5.6.2), because `fill` is then undefined or spans two timelines.
  Frozen means that `I`, `δ`, `e_f`, `ē`, the hold, the mode, the time
  in acquisition and the setpoint keep their values. `ρ` is computed from
  the held `δ`.
  Concealing keeps advancing the read index virtually with that `ρ`
  (§5.5.2).
* **Non-finite fill.** If the fill of a block is not finite (for example
  from a corrupt `φ`), the loop does not update in that block, and `ρ`
  comes from the held `δ`. If `ρ` itself is not finite or not positive,
  `ρ_nom` is used (§5.5, `ρ` guard).
* Each block's PI update gives the `δ` for the next block. That block
  computes `ρ = ρ_nom × (1 + δ)` in f64 from the rates then in force and
  hands it to the ASRC (§5.5, one-block `δ` lag).

#### 5.6.4 Adaptive buffer target (amendment 1)

```text
plan_ms         = max(target_latency_ms (if configured), observed_burst_ms + render_period_ms + 2.0)
plan_frames     = ceil(min(plan_ms, 100) × fs_in / 1000)
burst_frames    = ceil(observed_burst_ms × fs_in / 1000)
floor_frames    = burst_frames + W_low + round(fs_in / 1000)        (W_low from §5.5.1)
required_frames = max(plan_frames, floor_frames)
```

`plan_ms` is the PLAN §6 formula. `floor_frames` is an additional `max`
over it, with no other change to it. **Why a floor is needed:** the
arrival DLL tracks the write index after each write, so just before a
burst arrives the raw fill is about `target − burst`. With the PLAN term
alone, that is `render_period + 2 ms`. But
`W_low = render_period + 2 ms + M + H`, which counts the same 2 ms again
and adds the `δ` margin `M` and `H` on top. A locked stream would then dip
below the low watermark before every burst and conceal for no reason. The
floor keeps the pre-burst fill at least `W_low` plus 1 ms of `fs_in` frames.

* `observed_burst_ms` is the largest interval between consecutive accepted
  datagrams **plus the lateness carried into it** (below; story `efd07a`)
  in the trailing **600 s** of active time (story `c11f29`,
  human decision 2026-12-06; it was 10 s). The window is a fixed array of
  100 buckets of 6 s, each holding the largest interval recorded while
  the window's active time was in it; a bucket leaves the window when the
  active time passes its end by 594 s, so an interval leaves between
  594 s and 600 s after it was recorded. There is no allocation.
  Intervals that span a `Gap`, `Reset` or stall are excluded, and every
  recorded value is capped at 50 ms, so the value is at most 50 ms.
  Before 10 s of active time exist, it is
  `max(window so far, hint_ms)`, with
  `hint_ms = min(capture_block_frames / fs_in × 1000, 50)`, rounded to
  the nearest ns (the published word holds whole ns, below). The cap
  keeps the 50 ms bound for any hint. `capture_block_frames` comes from
  the session's `client_hello` (§4.A.3). The network thread applies it
  before it processes the first datagram of the generation, and the hint
  follows the current `fs_in`. `format_update` carries no block size, so
  after a format change the hint is still the hello's
  `capture_block_frames`, read at the new `fs_in` (story `fc1f21` D8).
* **Carried lateness** (story `efd07a`; *provisional*, Appendix B.1).
  The estimator keeps `late`, how far the write index after the last
  accepted datagram is behind the earliest recent arrivals, in ns. For an
  accepted datagram with a valid interval `iv` whose tracking record was
  not Idle before it, with `audio = frames_written × 10⁹ / fs_in` the
  audio time it wrote (gap fill included, §5.4):

  ```text
  carry  = max(0, late − CARRY_DEADBAND)              CARRY_DEADBAND = 2 ms
  record min(iv + carry, 50 ms) in the window         (the median keeps iv)
  late   = min(50 ms, max(0, late + iv − audio − iv × LATE_LEAK))
                                                      LATE_LEAK = 1000 ppm
  ```

  `late` is 0 at the first datagram, when the window is cleared, after an
  interval that is not valid (it spans a `Gap`, `Reset` or stall) and
  after a datagram whose record was Idle (that datagram's interval is
  recorded raw). Integer ns on fixed-size state, on the network thread:
  no allocation, lock or blocking call. **Why:** the fill is drained by a
  burst's lateness against the line of on-time bursts, not by one
  interval, and lateness adds up over consecutive long intervals (each
  adds `interval − period`). On the C → A path on 2026-12-14 three
  intervals of 15.25, 21.13 and 14.37 ms put a burst 20.8 ms late
  while the largest single interval, 21.56 ms, set a target whose margin
  was 16.2 ms: the stream underran and, with `observed_burst_ms`
  unchanged, the target did not rise, so the same episode underran again
  each time. With the carry, that burst records 14.37 + 14.38 ≈ 28.7 ms
  (the lateness past the dead-band). The dead-band keeps the raw
  interval for lateness that the 2 ms minimum head already covers, so a
  stream whose bursts stay within 2 ms of the line records exactly its
  raw intervals; the leak is the DLL rate bound (§5.6.2), so a sender
  clock up to 1000 ppm slow does not accumulate lateness. A hold released
  at once (one long interval, then the backlog back to back) records its
  interval exactly: the backlog drains `late` before the next burst.
* **Window lifetime.** A new generation clears the window (and the
  period intervals, below) at its first accepted datagram. An epoch or
  `fs_in` change within the generation keeps them: the intervals are in
  ns, not frames.
* **Burst seed** (story `c11f29` D9). At admission the server passes the
  session's *burst seed* (the value the burst memory holds for its
  `client_name`, §5.6.5; 0 when it holds none) to the network thread with
  the hint, the same way (before the slot is admitted, §5.6.5). The
  network thread records a nonzero seed as one interval in the window it
  has just cleared for the new generation, at active time 0, before the
  generation's first datagram is processed. So the session starts with
  `observed_burst_ms ≥ seed` from its first published word, and the
  pre-lock target and head follow from it by the unchanged rules below.
  The seed leaves the window after 600 s of active time like any
  interval. It is never applied to the period median (below): it is not
  one of the `n` intervals.
* **Pause freeze** (*provisional*, Appendix B.1). The window ages only
  while the ingest tracking record has `idle = false` (§5.4): each
  accepted datagram advances the window's time by its interval to the
  previous accepted datagram, unless the record was Idle when it arrived.
  Time spent Idle is not counted, neither for the 600 s window nor for
  "10 s of active time exist", so a stream that resumes after a pause has the
  same
  `observed_burst_ms` and `period_ms` as when it paused. The interval
  across the pause spans a `Reset` and is excluded as above. Together with
  the skipped target update while Idle (below), a resume after a
  pause neither changes the target nor re-acquires.
* **Publication.** The burst estimator runs on the network thread (§5.4
  step 8). After each update it publishes `observed_burst_ms` and
  `period_ms` (below) together, lock-free:
  * both are packed as u32 nanoseconds into one `AtomicU64`: bits 63–32
    hold `observed_burst_ms`, bits 31–0 hold `period_ms`. Both are at
    most 50 ms, so they fit;
  * the word is stored with Release before `W` is published;
  * the render thread loads it with Acquire once per block, at step 3 of
    the per-block order (§5.5), and computes everything in this section
    from those two values.
* `render_period_ms` is `B / fs_out × 1000`, where `B` is the output device
  period in frames (the WASAPI engine period, or `block_frames` for the
  WAV sink).
* The 100 ms cap applies to `plan_ms`. The floor wins over the cap. For
  a render period up to 40 ms, the floor's largest value (a 50 ms burst,
  plus `W_low` and 1 ms) plus the largest head (10 ms, below) is at most
  103 ms of `fs_in` frames plus the `δ` margin `M` and `H` (§5.5.1).
  That is 19,934 frames at 192 kHz in and 44.1 kHz out (`M` = 18,
  `H` = 140). With one more 50 ms burst in flight it is 29,534 frames,
  which still fits the 57,600-frame ring (§5.3.1) in Streaming, with a
  margin of 28,066 frames. These fits use the largest head, which the
  2 ms minimum head (below) does not change, and the uncapped target: the
  `max_target_ms` cap (below) only lowers it. (Before story `c11f29` the
  largest head was 25 ms: 22,814 frames, margin 25,186.)
* **Priming occupancy.** The Priming exit waits for `target_frames` and
  for both DLLs to have a point. After a re-phase the arrival DLL has one
  a burst after the timeline starts (§5.6.2). Occupancy before the exit
  is therefore at most `target_frames` + 2 bursts + one render period:
  * up to a burst beyond target is buffered when the rebind applies;
  * the exit is not taken in the rebind block, during which up to one
    render period plus a burst more arrives.

  This fits the 57,600-frame ring (§5.3.1) at every rate and for every
  render period up to 40 ms. The worst case is 192 kHz in, 44.1 kHz out and
  50 ms bursts:

  | Render period | Worst occupancy (frames) | Margin to 57,600 |
  | :--- | :--- | :--- |
  | 10 ms | 35,282 | 22,318 |
  | 20 ms | 39,126 | 18,474 |
  | 40 ms | 46,814 | 10,786 |

  For `fs_in ≤ 96 kHz` the worst case at 40 ms is 23,408 frames. These
  figures include the `δ` margin `M` of `W_low` (§5.5.1, story
  `13ce22`), which added 6 to 18 frames to each of them, and the 10 ms
  largest head (story `c11f29`; with the former 25 ms head they were
  38,162, 42,006 and 49,694, and 24,848).

Worked examples (`H = 32`, §5.5.1), computed exactly (integer or rational
arithmetic). `W_low` includes its `δ` margin (§5.5.1: `M` = 3 at
B = 480, 2 at B = 336 and B = 128). They give `required_frames`.
`target_frames` adds the head (below). With a steady burst size,
`observed_burst_ms = period_ms`, so `excess_ms = 0` and the head is the
2 ms minimum. The last column is then the target before the first lock,
`required_frames + fresh`:

| Case | `plan_ms` → `plan_frames` | `burst_frames` + `W_low` + 1 ms | `required_frames` | + 2 ms head → `target_frames` |
| :--- | :--- | :--- | :--- | :--- |
| 44.1 kHz in, 48 kHz out, 10 ms bursts, B = 480 (10 ms) | 10 + 10 + 2 = 22 ms → ceil(970.2) = 971 | 441 + 565 + 44 = 1050 | **1050** (23.81 ms) | ceil(88.2) = 89 → **1139** (25.83 ms) |
| 48 kHz in and out, 10 ms bursts, B = 480 | 22 ms → 1056 | 480 + 611 + 48 = 1139 | **1139** (23.73 ms) | 96 → **1235** (25.73 ms) |
| 48 kHz in and out, 128-frame bursts (2.667 ms), B = 128 | 2.667 + 2.667 + 2 = 7.33 ms → 352 | 128 + 258 + 48 = 434 | **434** (9.04 ms) | 96 → **530** (11.04 ms) |
| Same, with `target_latency_ms = 10.0` | max(10, 7.33) = 10 ms → 480 | 434 | **max(480, 434) = 480** | 96 → **576** (12.00 ms) |
| 48 kHz in and out, 10 ms bursts, B = 336 (7 ms) | 10 + 7 + 2 = 19 ms → 912 | 480 + 466 + 48 = 994 | **994** (20.71 ms) | 96 → **1090** (22.71 ms) |

The third row uses the exact burst of 128/48000 s. The implementation
works from the published word in whole ns (above). There the hint for
128 frames at 48 kHz is 2,666,667 ns (rounded to the nearest ns), which
gives `plan_frames = ceil(352.00002) = 353`, `burst_frames =
ceil(128.00002) = 129` and `required_frames = 129 + 258 + 48 =` **435**
(9.06 ms), so `target_frames` is 435 + 96 = **531** (11.06 ms). A
measured window maximum of 2,666,666 ns gives 434 and 530. Both are
correct; tests compare against the integer-ns values. The fourth row is
480 and 576 in both cases.

**Target with hysteresis.** Priming (§5.3.4) and the PI (§5.6.3) use
`target_frames`, and

```text
target_ms = target_frames / fs_in × 1000
```

`target_frames` follows `required_frames` with hysteresis. The render
thread updates it at the start of every render block of a bound
generation, before the state checks of §5.5 (step 3 of the per-block
order). It skips the update while the stream is Idle, so `target_frames`,
`held` and the fall timer keep their values across a pause:

* **Burst period.** `period_ms` is the median of the last 32 (or fewer)
  intervals of at least 0.5 ms between consecutive accepted datagrams.
  These are the intervals that feed `observed_burst_ms`, with the same
  exclusions, but raw: the carried lateness (above) is not added. Sort the `n` intervals in ascending order and take element
  `floor(n/2)`, counting from 0. While `n < 8`,
  `period_ms = hint_ms` (above, rounded to the nearest ns;
  `capture_block_frames ≥ 1`, §4.A.3).
* **Fresh head.** `excess_ms = max(0, observed_burst_ms − period_ms)`.
  `head_ms = ceil(4 × min(max(2.0, 1.5 × excess_ms), 10.0)) / 4`, that
  is the excess plus half, at least 2 ms and at most 10 ms, rounded up to
  a multiple of 0.25 ms. `fresh = ceil(head_ms × fs_in / 1000)` frames.
  **Head bound:** `2 ms ≤ head_ms ≤ 10 ms` for every pair of values
  (story `c11f29` D2; it was up to 25 ms). The 10 ms cap covers the
  largest interval seen on A's path after any first hold (29 ms against
  a 10 ms period, story `c11f29`): one such hold sets the head to the cap,
  so a later, longer hold up to 10 ms more stays inside the head. It adds
  at most about 5 ms of latency over the uncapped formula while holds
  recur, and `max_target_ms` (below) bounds the whole target.
* **No burst-size-change rule** (story `c11f29` D1). Until `c11f29` one
  interval above 1.5 periods (and more than 5 ms above the period) was
  read as a burst-size change and gave the 2 ms head with no margin for
  jitter. A single late interval is jitter (a network hold), not a size
  change: on A's path it set a head that the next hold overran. A real
  size change moves the median `period_ms` within 16 intervals, and the
  rules below then give it the head of its new excess (normally 2 ms)
  after the fall hold.
* **Why the minimum head is 2 ms** (story `64caf1`, human decision
  2026-12-01; it was 1 ms). After the first lock, the target rises only
  when `required_frames > target_frames`, and a rise re-adds a head (and,
  until story `c11f29`, re-acquired, §5.6.3). With a 1 ms minimum and little
  jitter, the head left only about 1 ms between `required_frames` and the
  target. One late arrival interval after lock then raised
  `observed_burst_ms`, and with it `required_frames`, just above the
  target. The rise added a fresh head on top and stepped the target by
  about 3 ms, forcing a re-acquire: about 14 % per stream-hour in
  simulation, each with the ±3.5-cent acquisition wobble for about 2 s
  (§5.6.3). With a 2 ms minimum, the late interval stays inside the
  head. In simulation (32,000 runs of 60 s and 800 runs of 600 s) there
  were then no re-acquires.
* **State.** `target_frames` (before the cap, below), a held head `held`
  (frames) and a fall timer. Binding a new generation clears all three
  (`held = 0`).
* **`fs_in` change within a generation** (a format rebind at a new
  epoch, §5.5.3). `target_frames` and `held` are in frames of the old
  `fs_in`, so at the first target update with the new `fs_in` all three
  are cleared, as for a new generation. Whether the loop has locked in
  this generation (§5.6.3) is kept. If the slot has locked, the target
  is rebuilt by the after-lock rise rule (`required_frames` + `fresh`);
  if not, by the pre-lock rule (`required_frames` + `held`, with
  `held = fresh`). That block is in
  Priming, because the rebind leaves the stream in Priming and the
  Priming exit is not taken in the rebind block (§5.3.4). So the rise
  neither re-buffers nor affects the loop (§5.6.3), and the next Start
  of Streaming is a same-session re-prime. An epoch change that keeps
  `fs_in` keeps the target state.
* **Before the first lock** (§5.6.3), every block:
  `held = max(held, fresh)` and `target_frames = required_frames + held`.
  The fall timer stays 0. A change of `target_frames` restarts the lock
  hold (§5.6.3). The setpoint is the target, so a rise steps the PI
  error by its size. A rise that comes with an underrun (a hold that
  drained the ring) re-buffers when the target is 5 ms or more above the
  fill of the loop's last update (the pre-lock refill, §5.5.2; story
  `dcf2fb`); a rise in Streaming is made up by the acquisition loop at
  its clamp (§5.6.3). **Residual, by decision** (story `d0e2a9` Q1,
  human answer "no break"): a rise in a playing stream is not
  re-buffered. After one pre-lock re-buffer the target covers the hold
  that caused it, and a later, longer hold that raises the target again
  without draining the ring is followed at the clamp, about 3.5 cents
  flat for a few seconds instead of a break of about the deficit plus
  the fades. The pre-lock backlog bound (§5.6.3) is one-sided and never
  fires on it. The alternative put to the human (one break when the
  deficit is over 10 ms, or over 20 ms) would be a follow-up story. In the
  pre-lock hold run (§7 M1 item 5) H3 (holds of 20, 30 and 40 ms) does this in
  6 of 20 seeds: `δ` at the clamp for about 5.95 s (5 seeds, lock 11.05 s) and
  9.50 s (1 seed, lock 14.28 s), against about 17.9 s and 21 s without the
  rule.
* **After the first lock**, every block, in this order:
  * **Rise (immediate).** If `required_frames > target_frames`: the head
    is `max(held, fresh)`. Then `target_frames = required_frames + head`,
    `held = head`, and the fall timer is 0.
  * **Fall (bounded).** Otherwise, if
    `target_frames − required_frames > 2 × fresh` (story `c11f29` D3; it
    was `2 × max(held, fresh)`), the fall timer grows by `T_block`. It
    counts output frames (`B` per block), so 20 s is exactly
    `20 × fs_out` frames. When it reaches 20 s,
    `target_frames = required_frames + fresh`, `held = fresh`, and the
    timer is 0. If the condition does not hold, the timer is 0. With the
    600 s window, a target raised by a long interval therefore falls
    620 s after the last such interval (594 to 600 s for it to leave the
    window, then the 20 s hold).
  * The effects of a change on the loop are in §5.6.3 (target changes
    after the first lock): none on the mode; the PI setpoint follows the
    target at 0.05 ms/s.
* **`max_target_ms` cap** (story `c11f29` D7, human decision
  2026-12-06). The rise and fall rules above run uncapped. The *applied*
  target is

  ```text
  period_floor   = required_frames(observed_burst_ms = period_ms) + ceil(2 ms × fs_in / 1000)
  target_frames  = min(uncapped, max(floor(max_target_ms × fs_in / 1000), period_floor))
  ```

  when `server.max_target_ms` (§3.3) is set, and the uncapped target
  otherwise. `period_floor` is what the typical burst period needs with
  the minimum head, so the cap never starves a steady stream whose period
  alone needs more. The cap uses a *held* period floor (story `c11f29`,
  Gate 2): it follows `period_floor` up at once, but down only when
  `period_floor` falls more than `round(fs_in / 1000)` frames (1 ms) below
  it, and it restarts from `period_floor` on a new generation and on an
  `fs_in` change; otherwise a cap below the floor would make the applied
  target follow the jitter of the median period, changing it many times a
  second and restarting the lock hold (§5.6.3). The applied `target_frames` is
  what Priming (§5.3.4), the PI setpoint (§5.6.3), the re-buffer test (§5.5.2)
  and telemetry (`target_ms`, §5.12) use; `target_capped` (§5.12) is true
  exactly when the applied target is below the uncapped one. At the cap, a
  hold longer than the cap covers underruns and resumes by the ordinary
  debt-covered rule (§5.5.2); it does not re-buffer, because the applied
  target did not rise.
* **Behaviour.** Small burst-size steps (±1 ms at 48 kHz/480) stay inside
  the hysteresis. A brief network hold (one long interval, story
  `c11f29`) raises the target at once by its excess plus a head of up to
  10 ms; on A's path (B = 336, 10 ms bursts) a first interval of 23.5 ms
  gives `required_frames` 1642 (34.21 ms) and a 10 ms head, a target of
  2122 frames (44.21 ms), against 1090 (22.71 ms) without holds. While
  holds recur within 600 s the target stays; a later hold up to the
  target's head longer than the first raises nothing. Before the first
  lock on an unseeded session (no burst seed, §5.6.5) the first such
  hold drains the ring: the stream underruns, the target rises in
  Concealing, and the pre-lock refill (§5.5.2) re-buffers once, so the
  stream resumes at the raised target and the next hold of the same size
  is covered (story `dcf2fb`). Consecutive long intervals (story
  `efd07a`) record their depth, the period plus the carried lateness: on
  the C → A episode above (L1, 2026-12-14) the third burst records
  about 28.7 ms, so `required_frames` becomes 1379 + 466 + 48 = 1893 and
  with the 10 ms head the target is 2373 frames (49.44 ms), against
  35.94 ms from its largest single interval; the episode's allowance
  (fill − period − `W_low`) rises from 16.2 to 29.7 ms and covers its
  20.8 ms of lateness. The first episode of a new depth still underruns
  when a block start falls inside its dip below `W_low` (about two in
  three at `B` = 336) and then re-buffers by the refill rule (§5.5.2); a
  recurrence is covered, and the burst memory (§5.6.5) carries the value
  to the next session. In simulation (§7 M1 "consecutive holds", 40
  runs) the target was 49.44–49.90 ms after the first episode. A burst decrease,
  or the end of the holds, lowers the target 600 s + 20 s after the last
  long interval, and the setpoint then ramps down at 0.05 ms/s
  (§5.6.3): about 7 min for 21 ms. A real burst-size increase (480 →
  1024 frames at 48 kHz) first raises the target by the head of its
  excess over the old period (10 ms), then, once the median has moved,
  falls by the difference to the 2 ms head 20 s later (simulation,
  story `c11f29`: 26.3–26.9 ms before the step, 44.8–45.7 ms after it,
  37.6–38.0 ms after the fall).
* **Latency cost** (accepted 2026-12-01; window and head revised
  2026-12-06, story `c11f29`). Whenever the target is set (every block
  before the first lock, a rise, a fall) it is at least 2 ms above
  `required_frames`. After lock, `required_frames` can then creep up
  inside the head while the target stays put, so the gap can shrink
  towards 0 (the case the 2 ms minimum is there for, above). If
  `required_frames` falls instead, a gap of up to twice the fresh head
  (`2 × fresh`) stands indefinitely, because the fall timer does not run;
  a larger gap, as after a burst decrease, lasts until the window and the
  timer's 20 s expire. The standing gap is at most about 4.0 ms at arrival
  jitter 0.6 ms p99 (twice the 2 ms head; S4, run with the former 1 ms
  minimum, measured 3.9 ms) and at most about 5.0 ms at 1.0 ms p99
  (twice a 2.5 ms head, which the minimum does not change). The 2 ms
  minimum raised the mean target by about 0.48 ms over the 1 ms minimum
  in simulation, and start-up underruns roughly halved. The 600 s window
  keeps the largest jitter interval of 10 minutes rather than of 10 s, so
  the steady target is a little higher: in simulation (§7 M1 "holds then
  quiet", B = 336) the target 10 minutes after the last hold was
  23.8–25.1 ms, against 22.71 ms with a 2 ms head on a 10 ms maximum.
* TH-10 and TH-15 are measured against the PI setpoint (§5.6.3), which
  equals this `target_ms` except while it ramps after a change.

#### 5.6.5 Burst memory (story `c11f29`)

The server remembers the last `observed_burst_ms` of each client name, so
a client that reconnects starts with the target its path needed (human
decision 2026-12-06: remembered across sessions). The table is saved to a
state file and restored at startup (story `9c2f1b`), so it also outlives
a server restart.

* **Table.** A fixed table of 64 entries, allocated at startup and only
  on the control thread. Each entry holds a `client_name` (validated by
  the client-name rule of §3.3 at admission; names are compared as
  case-sensitive strings and never used to build a path or any other
  identifier) and that name's last `observed_burst_ms`, in whole ns, at
  most 50 ms.
* **Update.** A non-real-time thread (the control thread) updates the
  entry of each live session from the slot's telemetry (`burst_ms`,
  §5.12) about once a second, and once more when the session ends (any
  end: goodbye, close, timeout, stall or replacement), before the slot is
  released. A reading counts only once the session's render part has
  been in Streaming or Concealing in that generation: before the first
  datagram of a generation the burst word can still hold the previous
  session's value. An update overwrites the entry (the last value, not
  the largest). A name not in the table takes a free entry; when the
  table is full it replaces the least recently updated entry whose name
  has no live session. With at most 16 sessions (§3.3) there is always
  one; if there were none the update would be dropped.
* **Lifetime.** Entries have no time expiry. The table is saved to the
  state file while the server runs and restored when it starts (below),
  so a restart keeps every entry; deleting the state file, or
  `state_dir = "none"`, clears it, and the first hold after that may cost
  one dropout. An entry falls only
  through a session of that name that outlasts the window: the burst seed
  counts in `observed_burst_ms` for the session's first 600 s of active
  time (§5.6.4), so a shorter session writes back at least its own seed,
  and a name whose sessions are all shorter keeps its value (at most
  50 ms, and, when `max_target_ms` is set, the applied target is capped
  as in §5.6.4). Once a
  session has 600 s of active time without an interval that long, the
  entry follows the lower value within about a second. This follows from
  "no time expiry" (D8) and the seed (D9) and is accepted (story
  `ac9c71`); deleting the state file, or `state_dir = "none"`, clears it.
* **State file** (story `9c2f1b`). `<server.state_dir>/burst-memory.toml`
  (§3.1 "State directory"), TOML in UTF-8:

  ```toml
  version = 1

  [[entry]]
  name = "win-c"
  burst_ns = 23500000
  ```

  `version` is required and is 1; `entry` is optional (absent: an empty
  table), at most 64 items; `name` follows the client-name rule (§3.3)
  and is unique in the file; `burst_ns` is an integer in
  0..=50 000 000. Unknown keys are errors. Entries are written least
  recently updated first, and loading keeps that order as the recency
  order, so replacement after a restart picks the same entry as before.
  * *Load*, once at startup, before the control thread starts. A missing
    file is an empty table, without a warning. The path must be a regular
    file (a symbolic link to one is followed). On Unix the file is opened
    without blocking (`O_NONBLOCK`), so a FIFO or device at the path,
    also one put there after the first check, is ignored as not a regular
    file instead of hanging the startup. On Windows a FIFO cannot exist
    in a directory; a link to a pipe or device is not checked beyond the
    regular-file test (accepted). At most 16 KiB (`BURST_STATE_MAX_BYTES`, provisional, Appendix
    B.1) is read, counted on the bytes read; a longer file is ignored. Any
    I/O error, invalid UTF-8 or TOML, unknown or missing key, wrong
    `version`, more than 64 entries, invalid or duplicate name, or
    `burst_ns` out of range ignores **the whole file**: values are
    rejected, never clamped, and nothing is loaded partly. An ignored file
    gives one warning naming the path and the reason, and an empty table;
    it is never a startup error or a nonzero exit code. The reason is at
    most 200 bytes (`BURST_STATE_REASON_MAX`), escaped to printable
    ASCII, and does not include the file's source line (a key or name it
    quotes is cut to 48 characters, and the TOML parser's message to 96).
    The ignored file is left in place; the next successful save replaces
    it. A save happens only once the
    table is not empty, and it fails (with the save warning) while the
    path cannot be replaced, for example while it is a directory. A load
    logs the path and the entry count.
  * *Save*, on the control thread only: from the 1 Hz summary, when the
    table's encoding differs from the file's (the loaded one, or the last
    saved), at most once per 10 s (`BURST_STATE_SAVE_PERIOD`, provisional,
    Appendix B.1), and once at the end of the stop sequence, after every
    session has ended, ignoring the period. With no file at startup and an
    empty table nothing is created. The text is written to
    `burst-memory.toml.tmp` in the same directory, which is then renamed
    over the file (the rename replaces a link at the file's path itself,
    never writing through it). Whatever is at the temporary name is
    removed first and the name is then created exclusively (`create_new`:
    `O_CREAT | O_EXCL` on Unix; `CREATE_NEW` with
    `FILE_FLAG_OPEN_REPARSE_POINT` on Windows, a flag Rust's `create_new`
    also adds by itself), so a symbolic or hard link there is never
    written through or chmod-ed. Measured on the `windows-latest` CI
    runner, that open of a dangling file symbolic link fails with
    `AlreadyExists` and creates no target (`CREATE_NEW` without the flag
    was not measured). The Windows-only test
    `open_tmp_does_not_follow_a_file_symlink` asserts this; it needs the
    symbolic-link privilege, and the `check (windows-latest)` CI step fails
    unless it ran and passed. If the name cannot be created (a directory,
    a Windows junction or read-only file that cannot be removed, or a link
    put back in between) the save fails as any other. There is no
    `fsync` (the file is advisory, and a torn
    file after a power loss is ignored at the next load). A missing
    directory is created; on Unix created directories get mode 0700 and
    the file 0600; on Windows the file inherits the directory's ACL. A
    failed save logs one warning when saving starts to fail, is retried
    at the next period, and never stops the server or changes its exit
    code.
  * A server killed without a clean stop loses at most the last 10 s of
    updates. Two servers that share a state directory overwrite each
    other's file (the last writer wins; the file stays well formed).
    Both are accepted.
  * `state_dir` should be on a local disk. Saves run on the control
    thread, and the stop waits for the last one without a limit. On a
    file system that hangs, a save stalls the control thread (no control
    traffic, so connected clients time out), and the stop, the device
    stop and the WAV finalize wait behind it. Accepted (story `2d474c`).
* **Use at admission** (§4.A.5 step 3). The burst seed of §5.6.4 is the
  entry of the hello's `client_name`, or 0 when there is none. It is
  stored with the hint word (Release) before the slot is admitted, and
  the network thread loads both (Acquire) when its snapshot shows the
  new generation, before that generation's first datagram.
* **Real-time rules** (§5.1). The table is read and written only on the
  control thread. The network thread receives the seed as one `u32` word
  per slot, as it receives the hint; the render thread is not involved.
  The state file is read only before the control thread starts and
  written only by the control thread (in the 1 Hz summary and at the end
  of the stop sequence, never in the 5 ms tick).
* **Trust** (§1.3). On the trusted LAN a peer that uses a free name (or
  the name of a client that is not connected) can change only that name's
  entry. It can raise that name's next starting target, by at most 50 ms
  of `observed_burst_ms` and never above `max_target_ms` when it is set,
  or lower the entry, which costs that client at most one dropout at its
  next first hold. A peer that streams under 64 or more new names can
  push out the entries of names with no live session, at the same cost.
  It cannot evict the entry of a name with a live session, grow the table
  or reach the real-time threads. The state file adds no power: a peer
  still changes only table entries, and a local user who can write the
  file can do at most what such a peer can, because the load rejects
  anything a table could not hold.

### 5.7 ASRC (amendment 6)

* **Custom polyphase windowed-sinc** interpolation, with a continuous
  ratio driven by `ρ` per block. Spike S4 chose it over `rubato`, which
  does not expose the fractional phase `φ` that §5.6.2 needs, has no
  Kaiser window, and fails TH-3 at 64 taps. Naive sample dropping or
  duplication, and low-order polynomial interpolators, are rejected.
* **Prototype:** `h(t) = 2fc·sinc(2fc·t)·I0(β√(1 − (2t/N)²))/I0(β)` for
  `|t| < N/2` samples at `fs_ref = min(fs_in, fs_out)`, with **N = 64**.
  It is normalised to unit mean DC gain over phases.
* **Design rule:** `f_pass = 20 kHz`, `f_stop = fs_ref − 20 kHz`, and
  `A = 8 + 14.36·N·(f_stop − f_pass)/fs_ref`. If `A > 140 dB`, set
  `A = 140 dB` and `f_stop = f_pass + (A − 8)·fs_ref/(14.36·N)`. Then
  `β = 0.1102·(A − 8.7)` and `fc = (f_pass + f_stop)/2`.
  * 48 kHz reference: A 140 dB, β 14.469, fc 23 447 Hz, transition
    20–26.9 kHz.
  * 44.1 kHz reference: A 93.4 dB, β 9.339, fc 22 050 Hz, transition
    20–24.1 kHz.
* **Phases:** **L = 256** tabulated phases: (L + 1) × 2H f32 coefficients
  (`2H` taps per row, `H` below): 64.25 KiB for `fs_in ≤ fs_out`, up to
  281 KiB for 192 → 44.1 kHz, shared read-only per conversion. The two
  phases around `φ·L` are interpolated linearly.
* **Cutoff scaling:** when `fs_out < fs_in` (downsampling), the kernel is
  stretched by `fs_in/fs_out`. Tap `j` of the output at read position `P`
  gets `(fs_out/fs_in)·h((j − P)·fs_out/fs_in)`. That scales the cutoff by
  `fs_out/fs_in`, so content above the output Nyquist is attenuated
  before decimation (TH-4), and uses `2·ceil(N·fs_in/(2·fs_out))` taps.
  With `s = min(1, fs_out/fs_in)`, row `q` of the table holds
  `s·h((j + 1 − H − q/L)·s)` for `j = 0 … 2H − 1`, the table
  renormalised to unit mean DC gain over the `L` phases.
* **Unsupported conversions:** a rate of 0, `min(fs_in, fs_out) ≤ 40 kHz`,
  or `fs_in/fs_out > 192/44.1` gives no kernel (a render fault if
  rendered, §5.5).
* **Look-ahead:** an output frame at read position `P = R + φ` reads input
  frames `R − H + 1 … R + H`, with
  `H = ceil(N·max(1, fs_in/fs_out)/2)` (§5.5.1).
* **Interface and numerics:** stereo f32 frames in and out, f32
  coefficients and accumulation, and an f64 read position and ratio.
  Within a block `P_k = P_0 + ρ·k`, so no rounding accumulates. `R` and
  `φ` are observable. `ρ` is constant within a block and changes only at
  block boundaries. `ρ` is guarded inside the processing call (§5.5, `ρ`
  guard). A seek only moves forward, and the next expected input index
  may jump forward. The processing call MUST NOT allocate: all buffers
  are sized at slot allocation for the largest ratio and block. It MUST
  NOT index without checks (§5.1).
* The ASRC input is always sanitized (§5.2). Changes of `ρ` between
  blocks MUST NOT produce clicks. Story `0b18ec` runs the step test; spike
  S4 measured no residual above the −129 dBFS floor for ±2000 ppm steps.
* **Non-normative option (TH-4).** N = 80 with `f_stop = fs_out/2`, used
  only when `fs_in > fs_out`, would also meet the literal 0–24 kHz reading
  of TH-4 (−110.6 dB). It costs +0.17 ms of look-ahead and 25 % more
  MACs. It is not required in v1.
* **Measurement** (TH-1 to TH-4, `lanmixer-testkit::analysis`): f64 FFT of
  length `N_fft` with a periodic 7-term Blackman-Harris window. THD+N
  notches the fundamental at ±12 bins around the peak, which is
  `±12·fs/N_fft` Hz, and integrates the rest over 20 Hz–20 kHz. `fs` is
  the rate of the analysed signal. A product within the window's main
  lobe (±7 bins) of the notch edge is partly removed with it, so the
  **blind zone** is `±19·fs/N_fft` Hz. Any product closer to `f0` than
  that is not counted.

  | `N_fft` | Bin at 48 kHz | Notch | Blind zone |
  | :--- | :--- | :--- | :--- |
  | 2^16 | 0.73 Hz | ±8.8 Hz | ±13.9 Hz |
  | 2^18 | 0.18 Hz | ±2.2 Hz | ±3.5 Hz |
  | 2^20 | 0.046 Hz | ±0.55 Hz | ±0.87 Hz |

  `N_fft` MUST put every expected product outside the blind zone. For a
  ratio within 0.1 % of an integer ratio, the ASRC's fractional phase
  cycles slowly. At 48 kHz + 100 ppm → 48 kHz it cycles at
  100 ppm × 48 kHz = 4.8 Hz, so products sit at `f0 ± k·4.8 Hz`. Minimum
  `N_fft` per row (S4 measured every row at 2^20):

  | Row | Measurement | Minimum `N_fft` |
  | :--- | :--- | :--- |
  | TH-1, TH-2: 48 kHz + 100 ppm → 48 kHz, fixed ratio | THD+N, ±12-bin notch | 2^18 (2^20 recommended) |
  | TH-1, TH-2: 44.1 kHz → 48 kHz, fixed ratio | THD+N, ±12-bin notch | 2^16 (the phase pattern repeats every 160 output frames, so products are 300 Hz apart) |
  | TH-1, TH-2: `ρ` driven by the locked loop (§5.11) | THD+N with a ±2 Hz notch, plus the close-in level | 2^20 |
  | TH-3 | Gain of 1/3-octave tones by least-squares sine fit | no FFT |
  | TH-4: 96 kHz → 48 kHz | Alias level per input tone, 20 Hz–20 kHz and 20–24 kHz reported separately. The test adds an in-band pilot (3 kHz, −20 dBFS) that is excluded from the alias search; a test tone's alias `fs_out − f_tone` must not coincide with the pilot | 2^16 (an exact 2:1 ratio has no phase products) |

  The **close-in level** is the power between the ±12-bin notch edge and
  the ±2 Hz notch edge, on both sides of `f0`, relative to the tone
  (dBc). At 2^20 that is the 0.55–2 Hz band. Band and notch arguments are
  validated: an empty or invalid band, a band above Nyquist, or `f0`
  outside 20 Hz–20 kHz is an error, never −∞ dB.

### 5.8 Channel strip

Per slot, at `fs_out`, after the ASRC and the fades:

* **Gain:** `gain_db` from −60 to +12 dB, converted to linear amplitude
  and ramped (§5.5.4).
* **Mute:** a ramp to 0 (§5.5.4).
* **Pan / balance law** (*Ruled (Q2)*). For `p ∈ [−1, 1]`:
  `gL = min(1, 1 − p)` and `gR = min(1, 1 + p)`. At the center both are
  unity, so a mono source (already `L = R`) reaches both outputs at
  unity. At `p = −1`, the right channel is 0. Pan changes are ramped
  (§5.5.4).
* **Meters**, post-strip and per channel: `peak` = max |x| and `rms` =
  sqrt(Σx² / n) over the reading window (Σx² in `f64`, §5.2). A meter
  skips non-finite samples (NaN or ±Inf) in `observe`: such a sample
  contributes nothing to `peak` or Σx², but the frame still counts in `n`
  (as silence, so it lowers `rms`). Reading
  uses request/ack semantics. The first read only arms a request. The
  render thread publishes at a block end when a request is pending. A
  reading spans from the previous answered request to that block end.
  There is no hold or decay; an empty window reads 0. Meter windows are
  not generation-tagged, so a window can span a rebind; §5.12 says how
  readers handle that.
* **Strip defaults.** Defaults saved in the config are in range by
  construction (§3.2: out-of-range values fail config load). Admission
  re-validates them like any strip command (finite, −60…+12 dB, −1…1)
  before it publishes them; strip commands are validated, never clamped
  by the caller (the cell's own clamp, §5.3.2, is only a safety net).

### 5.9 Master bus and limiter (amendment 10)

1. Sum all slots in f32 into a stereo bus. Bound each bus sample: NaN
   becomes 0, and any other value is clamped to ±32768 (defence in depth
   beyond §5.2; this bounds ±Inf and overflowed sums). Then apply
   `master_gain_db`. The master gain is fixed at start, with no ramp.
2. **Limiter:** sample-peak, stereo-linked, zero look-ahead, instant
   attack, release time constant 100 ms. For each frame:
   * `x_dB = 20·log10(max(|L|, |R|))`. Let `C = limiter_ceiling_db` and
     the knee width `K = 4 dB`.
   * Static curve: `y = x` for `x < C − K/2` (so `g_t = 0 dB`);
     `y = x − (x − C + K/2)² / (2K)` for `C − K/2 ≤ x ≤ C + K/2`; and
     `y = C` for `x > C + K/2`. The curve is continuous and monotonic, and
     its maximum is `C`.
   * The target gain is `g_t = 0 dB` for `x < C − K/2`, **including
     silence**: a zero peak gives `x = −∞`, where the knee formula would
     produce NaN, and `f32::clamp` passes NaN through. Implementations MUST
     take the `x < C − K/2` branch for a zero peak (compare the linear
     peak against `10^((C − K/2)/20)` before taking a logarithm).
     Otherwise `g_t = y − x` (≤ 0 dB). If `g_t < g`, set
     `g = g_t` at once (attack). Otherwise
     `g = g_t + (g − g_t)·exp(−1 / (0.1 · fs_out))` (release; `fs_out`
     per §4.C). During release, when `g_t = 0 dB` and `g > −1e-6 dB`,
     `g` snaps to exactly 0 dB. Apply the same `g` to both channels.
   * An equivalent linear-domain implementation is acceptable if it
     matches this curve within 0.01 dB.
3. **Final hard clamp** of every sample to `±10^(C/20)`.

Consequences, tested in story `29b102`: for any finite input,
|out| ≤ ceiling; signals at or below −6 dBFS pass within 0.01 dB (the knee
starts at C − 2 dB = −2.3 dBFS with the default ceiling). The −6 dBFS
claim holds only for C > −4 dB, a master gain of 0 dB and a limiter at
rest. Gain-reduction telemetry (§5.12) is the maximum reduction since the
last read: the render thread folds each processed block's maximum
reduction into a running maximum, and the reader takes it and resets it
to 0 in one atomic step.

### 5.10 Output mapping

The render thread renders in the **device mix format** (§6.1):

* The bus is stereo. Mono client streams are already L = R (§5.3.1), so
  **mono → L+R** and **stereo → front L/R**.
* Device channels: bus L goes to the channel whose mask bit is
  `SPEAKER_FRONT_LEFT` and bus R to `SPEAKER_FRONT_RIGHT`. If the format
  has no channel mask, channels 0 and 1 are used. **All other device
  channels get silence.** On a 1-channel device, output `(L + R) / 2`.
* Sample conversion: none. The device mix format is 32-bit float
  (§6.1), and f32 is written as is. Integer PCM mix formats are not
  supported in v1.

### 5.11 Numeric thresholds (PLAN §6)

Each threshold is a testable requirement. The test scenarios are in §7 (M1).
"After lock" means in Streaming, in tracking, after the lock criterion of
§5.6.3 is met. Three intervals are excluded:

* from a re-acquire (§5.6.3) until the block in which the loop locks
  again, which is measured. Since story `c11f29` the clock never
  re-acquires after the first lock (§5.6.3), so this exclusion is
  unreachable; it is kept so that a `reacquires` count above 0 would
  still be judged correctly;
* from a re-buffer (§5.5.2) until the first Streaming block in tracking
  after the resume, which is measured;
* from an injected loss onward, for which TH-15 applies. A render stall
  (a render gap, §5.6.2, in the §7 M1 "render stall" run) is judged like
  a loss: TH-15 applies from the first Streaming block after the
  catch-up. A frames-lost render stall shorter than the ring (the
  backlog it leaves is re-primed by the fill bound, §5.6.3, story
  `709261`) is judged the same way: TH-15 from the first Streaming
  block after the stall, which the re-prime precedes by at most 1.5 s in
  simulation, so the fill is back within ±0.5 ms of the setpoint 5 s
  after the stall. The post-refill recovery window (TH-7, below) applies
  from the re-prime's resume as for any re-buffer.

**Post-re-phase window** (TH-7 and TH-10 only; *provisional*,
Appendix B.1, validated by story `aa635f`, the closed-loop
simulation). The overwrite of a
provisional phase (§5.6.2) steps the fill once, and the tracking loop
works the step off at its slew limit for tens of seconds (§5.6.2, cost).
TH-7 and TH-10 therefore also exclude this window:

* **Start:** the accepted datagram whose timeline start re-phases the
  arrival DLL (§5.6.2: `RESET_STREAM`, or the first timeline after Idle).
* **End:** once the PI has updated (§5.6.3) for 60 s of render time,
  counted as the sum of `T_block` over the blocks with a PI update, from
  the first render block that reads the arrival DLL state published by
  the overwrite (§5.6.2). That block may still be in Priming, if the
  first window closes before the Priming exit. Blocks in which the loop
  is frozen (a pause, Concealing) do not count, because the loop then
  holds the transient.
* A new re-phase starts a new window, which replaces any open one. A
  shift (§5.6.2) keeps the DLL's window state and does not end the
  window: it stays open until the overwrite's 60 s have elapsed. It
  ends early only if the arrival DLL is re-initialised (§5.6.2). A
  window whose provisional phase is never overwritten has not started
  its 60 s, and stays open until a re-phase replaces it or a
  re-initialisation ends it.
* **Why 60 s:** in the §5.6.2 model a 0.6 ms step (p99 of the jitter
  budget) is back within ±8 ppm after 39 s, and a 0.9 ms step (p99.9)
  after 55 s. 60 s covers steps up to about 0.93 ms. TH-10, measured on
  the filtered fill error `e_f` (§5.6.3), recovers sooner: 5.8 s at
  0.6 ms and 10.9 s at 0.9 ms. Just above 0.9 ms the `e_f` trough
  crosses −0.5 ms, and the recovery jumps to about 28 s.
* **Report and stop.** If, in any seed of the §7 M1 pause/resume run,
  `δ` is still outside ±8 ppm of the drift or `e_f` outside ±0.5 ms at
  the end of the window, the validating story reports the step size,
  the peak `δ − d` and the settle time, and stops for a human decision.
  It does not lengthen the window or retune the loop on its own.
* The window does not exempt anything else. TH-8, TH-9 and TH-11 to
  TH-14 apply throughout it. The `reacquires` and `rebuffers` counts,
  and `underrun`, are asserted over the whole run, window included. The
  step cannot trigger either: `target_frames` does not depend on `fill`
  (§5.6.4), a re-buffer needs Concealing (§5.5.2), and the fill
  trough (−0.27 ms at the p99 step, −0.49 ms at the p99.9 step) stays
  inside the 1 ms margin of `floor_frames` above `W_low`.

**Post-lock settle window** (TH-7 only; story `64caf1`, human decision
2026-12-01; Appendix B.1). At a lock switch (§5.6.3) `δ = I = d̂`, so
`δ − d` starts at the error of the DLL rate estimate. In simulation that
error had a standard deviation of 1.6 ppm with tails to 9.8 ppm, and the
largest TH-7 excursion after a switch was 11.6 ppm. The tracking loop
works it off: every excursion was back within ±8 ppm after at most
2.1 s. TH-7 is therefore judged from 5 s after each lock switch:

* **Lock switch.** A block in which the lock criterion (§5.6.3) moves
  the loop from acquisition to tracking. Every lock switch opens a
  window: the first lock of a generation (including the first lock after
  an output device (re)open, which starts the slot "not yet locked"
  again), each re-lock after a re-acquire (none since story `c11f29`),
  and a lock after an
  arrival-DLL re-initialisation (§5.6.2) that starts in acquisition (a
  new session) or after any other entry into acquisition. A Start of
  Streaming that resumes in tracking (§5.6.3) is not a lock switch,
  because `δ` keeps the last locked trim, and it opens no window. So an
  in-session re-initialisation, which resumes in tracking once the loop
  has locked in the generation, opens no window.
* **Extent.** A window opened by lock-switch block `j` holds the block
  `j` and each later block `i` for which the render time from the start
  of block `j` to the start of block `i` is less than 5 s. Render time
  is counted in output frames: the sum of `B` over the blocks `j` to
  `i − 1` is less than `5 × fs_out`. Every block counts, whatever its
  stream state and whether or not the loop updates. A block is in the
  settle window if it is in any window, so a lock switch inside an open
  window opens a new window that ends 5 s after it. Unlike the
  post-re-phase window, which counts only blocks with a PI update, the
  settle window deliberately counts frozen blocks too, so it stays a
  fixed span of render time. That is covered: a pause ends in a re-phase,
  whose window takes over (rule 2, below); a loss is excluded from then
  on (rule 1); and the Priming of a re-buffer lasts tens of ms, so it
  shortens the settle time by no more than that.
* **Post-refill recovery window** (*provisional*, Appendix B.1; human
  decision 2026-12-01, story `aa635f`). A re-buffer (§5.5.2) is not a
  lock switch, but the loop needs longer to work off the trim excursion
  that follows it: in simulation `δ − d` peaked at 10.4–12.6 ppm about
  5.7 s after the resume and was back within ±8 ppm 8.2–9.7 s after
  the burst step. So a separate window of 15 s starts at the first
  Streaming block in tracking after a re-buffer, and only there. It is
  counted like the settle window: it holds that block and each later
  block while the sum of `B` from it is less than `15 × fs_out`, every
  block counting. A re-buffer inside an open recovery window starts a
  new one at its own resume.
* **Setpoint-ramp window** (*provisional*, Appendix B.1; story
  `c11f29`). While the PI setpoint differs from `target_frames` (it ramps
  at 0.05 ms/s after a target change, §5.6.3), the loop holds `δ` about
  50 ppm off the drift by design, and it needs a few seconds to settle
  after the ramp ends. The window holds every block in which
  `setpoint_frames ≠ target_frames`, and each later block while the
  render time since the last such block is less than 30 s (counted in
  output frames, every block counting, like the settle window). Inside
  it `δ` stays within ±80 ppm of the true drift (peak); its blocks are
  not part of the TH-7 rms. TH-8 to TH-12 are unchanged inside it.
* **Bounds.** Inside the settle window or the post-refill recovery
  window, `δ` stays within ±16 ppm of the true drift (peak), for a
  constant drift and a ramp alike. Blocks inside either are not part of
  the TH-7 rms. Outside these and the setpoint-ramp window, TH-7 applies
  unchanged: ±8 ppm peak and 3 ppm rms, or ±10 ppm peak while the drift
  ramps.
* **Combination with the exclusions.** For TH-7, each block is judged by
  the first of these rules that applies:
  1. It is not "after lock", or it is in one of the three exclusions
     above: TH-7 does not apply.
  2. It is in the post-re-phase window: TH-7 does not apply, neither
     the ±16 ppm bound nor the steady-state limits.
  3. It is in the setpoint-ramp window: the ±80 ppm peak bound only.
  4. It is in the settle window or the post-refill recovery window:
     the ±16 ppm peak bound only.
  5. Otherwise: the steady-state TH-7 limits (peak and rms).

  The re-acquire exclusion ends at the block in which the loop locks
  again, which is a lock switch, so its settle window starts in that
  same block. The re-buffer exclusion ends at the first Streaming block
  in tracking after the resume, where the post-refill recovery window
  starts, so that block falls under rule 4 (or rule 3 if a ramp is
  open). A loss or a post-re-phase
  window that overlaps a settle or recovery window does not pause or
  extend it, and a re-buffer only starts its own recovery window: blocks
  that leave those exclusions before the window ends fall under rule 4.
* The settle, post-refill recovery and setpoint-ramp windows apply to
  TH-7 only. TH-6, TH-8 (measured from the block after a lock switch,
  §5.6.3), TH-9 to TH-12 and the `reacquires`, `rebuffers` and `underrun`
  counts are not changed by them. A simulation's floor of steady TH-7
  samples (at least half the eligible blocks from 5 s after the first
  lock) does not count blocks in the setpoint-ramp window as eligible,
  because a fall's ramp can outlast a 60 s run.

* **TH-6 after a pre-lock re-buffer** (stories `dcf2fb`, `d0e2a9`).
  Either pre-lock cause of §5.5.2, the pre-lock refill in Concealing or
  the pre-lock backlog bound in Streaming, ends with a same-session
  re-prime in acquisition
  (§5.6.3); TH-6 stays "within 15 s of the start of Streaming" and is
  judged from the first Primed block of the session, as for every other
  run. The simulations also print the lock time from the last Start of
  Streaming before the lock.

**Render-line-step window** (hardware soaks; TH-10, and the trim report;
known limit, story `66ca91`, human decision 2026-12-13; *provisional*,
Appendix B.1). Some USB DACs step the render line by one USB packet
(1 ms at 48 kHz): the Mesh Card on A did so every 12 to 15 min (§6.1).
The tracking loop answers each step over about 90 s with a fill
excursion of up to about 1 ms (§5.6.2). Until story `677d6e` fixes the
response, the hardware soaks of §7 M2 and M4 judge TH-10 outside a
window around each identified step:

* **Wake log.** The server runs with `LANMIXER_WAKE_LOG` (§6.1), so that
  a step is identified from the render timing alone and not from the
  fill it excuses. A stream of fewer than 1000 wakes is not examined.
* **Identification.** An *off-period wake* is a wake whose interval from
  the previous wake is 0.5 ms or more off the render period. A *group*
  is a run of off-period wakes, each within 10 s of the one before: it
  ends at the last one before the phase holds, with no off-period wake,
  for 10 s (one wake for a clean step, about 23 s of them for a toggling
  one). The render line *phase* is the cumulative frames written minus
  the stream's least-squares rate times the wake time, in ms. A group is
  an *identified step* if the median phase over the 5 s after its last
  off-period wake differs from the median over the 5 s before its first
  by 0.5 ms or more. The whole-stream rate is slightly off the local
  rate between steps, which biases a long group's size a little: the two
  toggling steps of story `3e2d19` read 0.966 ms, the clean ones 0.98 to
  1.00 ms. A group is **not** a step, and is judged as before, if any of
  these holds: from 10 s before its first off-period wake to 10 s after
  its last there is a late wake of 1.5 periods or more, a wait timeout, a
  wake that wrote other than one period, or padding 0; the group lasts
  longer than 60 s; or either 5 s median has fewer than 100 wakes (the
  start or end of a stream).
* **Window.** From 2 s before the group's first off-period wake to
  100 s after its last.
* **Inside the window.** TH-10 does not apply. Instead
  `|fill_ms − setpoint_ms|` stays at or below 1.2 ms, and the trim stays
  within 150 ppm of its median over the 60 s before the window (the
  *trim deviation*).
* **Never excused.** Underruns, overruns, re-buffers, re-acquires,
  render faults and restarts stay at zero over the whole soak, windows
  included, and the soak's other criteria are unchanged.
* **Limits** (human decision 2026-12-13). Each of these is reported with
  its figures and not excused, and the soak stops for a human decision;
  it does not pass: a step whose window starts at or before the end of
  the previous step's window (steps closer together than the window);
  more than 8 identified steps in any 60 min span of the soak; a step of
  more than 1.5 ms.
* **Report.** Every window with its step time (first and last off-period
  wake), size, peak fill error, peak trim deviation and settle time (the
  last time the trim deviation is above 8 ppm), every limit hit, and the
  excluded total. On the Mesh Card expect about 5 windows and about 9 min
  excluded per hour (11.1 min in the 75 min of story `3e2d19`'s R1).
* **Basis.** The `clock_sim` render-step runs of story `66ca91` (20 seeds
  each) assert this window and these bounds for every case whose
  off-period wakes form one group: one step of ±1 ms at render 336 and
  480 and drifts of ±100 ppm, the two measured toggling steps replayed,
  and the steps that go back and return within 10 s. Their worst case is
  a peak fill error of 0.93 ms, a peak trim deviation of 125 ppm and
  the trim deviation last above 8 ppm 94.4 s after the last off-period
  wake. A clean step measured 0.94 ms and 124 ppm, settled in 86 to
  96 s, and simulates within 3 % of that. A return 12 to 24 s after the
  step is two or three groups, so it is a limit, not a window: the
  sweep's corner P(24, 24) (back after 24 s, again after 24 s more, near
  the loop's ringing half-period of about 25 s) gives 2.16 ms and 164 ppm,
  settled 148 s after the last wake. That corner is not a worst case of
  anything measured; story `677d6e` keeps those figures. Applied offline
  to the wake logs of story `3e2d19`, the identification found exactly
  the seven measured steps (0.97 to 1.00 ms) and no other group above
  0.072 ms; on the 75 min Realtek run of story `c59652` it found none.
* **Scope.** The window is for hardware soaks only. No other simulation
  run uses it; the `clock_sim` render-step runs mask it to check the
  bounds. TH-7 is not judged on hardware, because the true drift is not
  known there; the soak reports the trim deviation, in and outside the
  windows, instead.

Loss-free runs nevertheless allow no re-acquire and no re-buffer at all
(§7 M1). They contain no re-phase, so the window never applies to them.
Their settle window is the one after the first lock.
Warm-up is the first 10 s of a scenario. TH-12 does not count underruns
in it, but the §7 M1 loss-free runs allow none there either: zero
underruns from the first Primed block on (human decision 2026-12-03,
story `139eac`).

**Slow lock and settle at 44.1 kHz on 1 ms-frame USB DACs** (hardware;
TH-6 and the hardware stories' settle rule; known limit, story `20b6ac`,
human decision 2026-12-14; *provisional*, Appendix B.1). Measured on A
(Mesh Card, 2026-12-14). At 44.1 kHz the 309-frame period (7.0068 ms)
wraps by 1 ms on the 1 ms USB frames every 147 periods, so there is
one wake interval about 1 ms longer (8.0 ms) every 1.02 s (seen in the
§6.1 wake log). The cases below are measured; their cause is not yet
established (story `d33276`, and `d488bf` for the capture re-prime):

* **Acquisition** (cold starts on the render and capture paths) locks
  25 to 26 s after the start of Streaming, not within TH-6's 15 s.
  At 48 kHz it locks in 6 to 9 s.
* **A capture rate change to 44.1 kHz** resumes in tracking (§5.6.3)
  with the fill 0.50 to 0.63 ms above the target. The slew-limited loop
  settles at +22.5 and +24.0 s after "format_update accepted", against
  the 15 s of the settle rule.
* **A 48 kHz start hit by render-line steps** (§5.11 "Render-line-step
  window") during acquisition locks after about 24 to 30 s (inferred from
  the trim slew) and settles at +93.2 s. This is one run.
* No counter moves after the first Streaming line; each capture rate
  change itself counts 1 underrun (and up to 8 wrong_epoch/lost and 2
  duplicate datagrams) at the re-prime.

This is a known limit until stories `d33276` (the acquisition lock
criterion under a periodic 1 ms wake) and `d488bf` (the capture
re-prime fill offset) land. The simulation thresholds are unchanged.

**Clock-loop thresholds are simulation thresholds.** In CI, TH-6 to TH-12,
TH-15 and the loop-driven parts of TH-1 and TH-2 are judged in simulation,
at the **jitter budget**: arrival-timestamp jitter ≤ 0.6 ms p99 and
render-timestamp jitter ≤ 0.1 ms p99. The delays are one-sided
(exponential) and drawn i.i.d. per capture block and per render block.

* A threshold holds only if every scenario passes for every seed in a run of
  at least 20 seeds over the §7 M1 scenario matrix. One seed is not
  enough.
* **Validation scope.** S4 validated these values only for render blocks
  B ∈ {128, 480}, with no 96 kHz input, one seed per scenario, and drift
  ramps at 1 ppm/s. The full §7 M1 matrix is wider. If story `aa635f`
  finds TH-6 or TH-7 failures on it, it reports the measured worst cases
  and stops for a human decision. It does not retune the loop or relax a
  threshold on its own.
* CI runs a committed, fixed seed set that such a run has shown to pass.
* Correlated or bursty jitter is a known limitation. Under it, continuity
  holds (TH-9, TH-11 to TH-14), but TH-7 may not. The hardware soaks (§7
  M2, M4) log the DLL residuals, `σ_r`, re-locks, re-buffers and
  `target_ms` changes. Brief network holds (story `c11f29`: one interval
  of 14–26 ms in bursts of five every 30 s) are simulated by the §7 M1
  hold runs: after the first hold the target covers them, and TH-7 to
  TH-12 hold with the windows above; at the `max_target_ms` cap a longer
  hold underruns and TH-15 applies from its resume.

| ID | Requirement |
| :--- | :--- |
| TH-1 | ASRC: a 997 Hz tone at −1 dBFS has THD+N ≤ −100 dB, measured over 20 Hz–20 kHz, for both 48 kHz + 100 ppm → 48 kHz and 44.1 kHz → 48 kHz. With `ρ` driven by the locked clock loop, THD+N ≤ −100 dB at `N_fft` = 2^20 with a ±2 Hz notch, and the close-in level ≤ −80 dBc (§5.7). |
| TH-2 | ASRC: a 19 kHz tone at −1 dBFS has THD+N ≤ −90 dB for the same two conversions. With `ρ` driven by the locked clock loop, THD+N ≤ −85 dB at `N_fft` = 2^20 with a ±2 Hz notch, and the close-in level ≤ −54 dBc (§5.7); the fixed-ratio limit stays −90 dB (Appendix B.1). |
| TH-3 | ASRC: passband ripple ≤ 0.1 dB from 20 Hz to 20 kHz. |
| TH-4 | ASRC 96 kHz → 48 kHz: alias products of input tones above 24 kHz that land in 20 Hz–20 kHz are ≤ −90 dB relative to the input tone level. The level of products that land in 20–24 kHz is reported, not asserted. |
| TH-5 | Clock loop design: about 1 Hz bandwidth in acquisition and 0.05–0.1 Hz in tracking, with ζ ≈ 0.7–1.0. This is shown by the S4 simulation and design note. |
| TH-6 | The clock loop locks within 15 s of the start of Streaming, at the jitter budget. |
| TH-7 | After lock, at the jitter budget: for a constant drift, `δ` stays within ±8 ppm of the true drift (peak) and within 3 ppm rms. While the drift ramps at ≤ 0.3 ppm/s, `δ` stays within ±10 ppm of the true drift. These limits apply from 5 s after each lock switch and from 15 s after the resume of each re-buffer; inside the post-lock settle window and the post-refill recovery window (above), `δ` stays within ±16 ppm of the true drift. |
| TH-8 | After lock, \|dδ/dt\| ≤ 10 ppm/s. |
| TH-9 | `δ` never exceeds ±2000 ppm in acquisition or ±500 ppm in tracking. |
| TH-10 | After lock, the filtered fill stays within ±0.5 ms of the PI setpoint `setpoint_ms` (§5.6.3), which equals `target_ms` except while it ramps after a target change. |
| TH-11 | Raw fill never drops below one render block's worth of input frames and never reaches ring capacity. |
| TH-12 | Zero underruns and zero overruns after the 10 s warm-up. |
| TH-13 | Under loss and NaN/Inf/1e30 injection, the output stays finite and \|out\| ≤ the limiter ceiling. |
| TH-14 | Concealment edges are no steeper than a 2 ms linear ramp of the signal peak: the per-frame change of the concealment gain is ≤ 1/`round(fs_out × 0.002)`. Exceptions: a render fault (§5.5) cuts to silence at once, because there is no valid input to fade; the fade-in after it obeys TH-14. A session cut after the safety valve (§5.5: any park of an audible slot without the release cap: gate Off while bound, a `Release(g′)` while bound to another generation, a `Bind` while bound to an audible generation, or a live-generation hold while synced, §5.3.4) drops the binding at once; it is reachable only after the valve freed the slot, which needs the device closed. Every test at renderer level or above (`SlotRenderer`, `Mixer`, the pipeline simulation) that asserts TH-14 also asserts `render_faults == 0`; PLC-level tests have no such counter. |
| TH-15 | After a loss event, the fill returns to within ±0.5 ms of the PI setpoint (`setpoint_ms`, §5.6.3) within 5 s, without `δ` reaching its clamp. |
| TH-16 | Test durations: CI simulates 60 s per scenario, except the §7 M1 pause/resume run, which simulates at least 120 s so that its post-re-phase window (§5.11) ends inside the run, and the §7 M1 hold runs (story `c11f29`), which simulate 600 s ("holds then quiet": 1300 s; "reconnect": 125 s and 300 s; "consecutive holds", story `efd07a`: 300 s, three episodes 60 s apart after the two holds) so that the 600 s burst window and the fall that follows it are inside the run. A nightly or `#[ignore]` test simulates 1 h. Hardware soaks are 1 h for M2 and 4 h for M4. |

### 5.12 Telemetry counters

Per slot, lock-free, readable off the real-time threads: `malformed`
(global), `unknown_session` (global), `wrong_epoch`, `lost`, `late`,
`duplicate`, `timeline_reset`, `overrun`, `event_overflow`,
`pending_overflow` (pending-list drops, §5.5.3), `underrun`
(entries into Concealing), `rebuffers` (re-buffers, §5.5.2, for any of
four causes: after the first lock the refill request in Concealing or
the fill bound of §5.6.3 in Streaming or Concealing, before it the
pre-lock refill in Concealing (story `dcf2fb`) or the pre-lock backlog
bound of §5.6.3 in Streaming (story `d0e2a9`); not counted as
`underrun`. A re-buffer with no `underrun` before it is a fill-bound
re-prime of either kind (the fill bound after the first lock, the
backlog bound before it), since both refill requests need Concealing),
`restarts` (same-generation `Reset`s that take effect while the stream is in
Streaming, §5.5.3: a timeline that ended under an audible stream; story
`2161ad`), `reacquires` (returns of the clock loop from tracking to
acquisition after the first lock, §5.6.3; a re-buffer is not one; since story
`c11f29` the clock never re-acquires, and the counter stays published and is
0), filtered fill (`fill_ms`; the DLL fill of §5.6.2 at the read position the
block renders from, as used by the PI error, §5.5 step 7: the fill just after
an on-time burst, so the margin before an underrun is `fill_ms − period −
W_low` of burst lateness, story `efd07a`), target (`target_ms`: the
applied `target_frames` of §5.6.4, after the `max_target_ms` cap),
`δ` (ppm), stream state, meters (§5.8) and limiter gain reduction (dB, on
the bus), and `render_faults` (render faults, §5.5; 0 in normal
operation). Story `c11f29` (D11) adds three per-slot gauges, published by
the render thread with the others in every block:

* `setpoint_ms`: the PI setpoint (§5.6.3), ms of `fs_in`;
* `burst_ms`: the `observed_burst_ms` the render thread loaded from the
  burst word in that block (§5.6.4), ms; since story `efd07a` it
  includes carried lateness (the largest interval plus the lateness past
  the 2 ms dead-band). The burst memory (§5.6.5) reads it;
* `target_capped`: a flag, true when the applied target is below the
  uncapped one (§5.6.4).

A non-real-time thread logs a periodic summary (1 Hz), which prints every
counter and gauge above under its name.

* **Breaks.** The render thread counts every unplanned loss of an
  audible stream inside a session, as one of three counts: `underrun` (the
  stream left Streaming for Concealing), `rebuffers` (it left Streaming or
  Concealing for Priming on the re-buffer input) or `restarts` (a
  same-generation `Reset` ended, in Streaming, a Streaming run that played
  something: the block started in Streaming or rendered frames). A
  `Reset` applied in Priming, Concealing, Stalled or Idle, a
  foreign-generation `Reset` and every `EndOfStream` count none of them,
  and neither does a `Reset` that ends a Streaming entered from
  Concealing in the same block before any frame was rendered (a `Reset`
  with `at ≤ R + φ + debt` that arrives with audio covering the debt):
  that silence is the one `underrun` counted. Counts by silence:
  * one silence, one count: the usual case for each of the three;
  * one silence, two counts: an underrun followed by a re-buffer from
    Concealing (`underrun`, then `rebuffers`);
  * two dips, two counts: the final segment after a re-buffer (§5.5.3)
    counts `rebuffers` and then `restarts`; a final segment resumed from
    Concealing (check 1 of §5.5.2 with a same-generation `Reset` at
    `at > R + φ + debt`) counts `underrun` and then `restarts`.

  Designed exits that count none of them: an output device (re)open
  (§5.6.2, the device discontinuity), an `EndOfStream` (the sender ended
  the stream) and a release (§5.3.4, the session ends; a release fade can
  still meet the low watermark and count `underrun` in the old session).
  `timeline_reset` is different in kind: an ingest count of a cause (a
  forced timeline start, §5.4 step 5). A forced start that reaches a slot
  in Streaming counts `timeline_reset` on the network thread and
  `restarts` on the render thread, one each; an unforced start (the 50 ms
  rule, `RESET_STREAM`, an epoch change, a late-run resync or a restart
  request) counts no ingest counter.

* **Per session and global.** Every per-slot counter counts from 0 for
  each session (generation). `malformed`, `unknown_session` and the
  limiter gain reduction are global: the two counters are cumulative
  since server start. Counters are u64 and wrap; differences use
  wrapping subtraction. The reset is made by the publisher, not by the
  sources: it keeps the raw source values of its previous publish, and
  when the generation it publishes for changes, those become the
  baseline that later publishes subtract. Gauges (fill, target, `δ`,
  state, `setpoint_ms`, `burst_ms`, `target_capped`) are not baselined.
* **Publish contract** (normative). Per-session counts are exact only if
  each publisher publishes after every update of its source:
  * the network thread publishes a slot's ingest counters after every
    datagram processed for that slot, whatever the outcome (accepted,
    dropped or counted; `SlotIngest::on_datagram`), and after every
    per-slot pass of its stall check (§5.3.4; `SlotIngest::poll`),
    including the one that rebinds the tracking record;
  * the render thread publishes a slot's render counters and gauges on
    every render block, including blocks in which the slot is silent,
    unbound (gate Off) or being released (gate Release).

  A count made after the last publish for the old session (for example
  by the datagram or block that rebinds) is attributed to the new
  session.
* **Tags and absent parts.** Each published part carries the generation
  it belongs to (§5.3.2). A reader returns a part only when its tag
  equals the slot's current generation and a consistent read succeeds
  within the retry bound. The telemetry reader is not a real-time thread,
  so its retry bound is its own, separate from the render thread's clock
  reader bound (§5.6.2, one plus four retries): large enough that a read
  overlapping a burst of publishes (the network thread publishes after
  every datagram) still succeeds, spin only (no sleep, no lock) and
  bounded (`TELEMETRY_READ_RETRIES` in
  `lanmixer-dsp/src/telemetry.rs`). A part can therefore be
  absent: never published for this generation, a tag mismatch, or the
  retries ran out (a writer preempted mid-publish can outlast any spin).
  An absent part is legal in any one reading. Readers MUST treat an
  absent part as "no data", never as zero counts, and a check on a part
  waits for a reading that has it. The
  filtered fill is absent while either DLL has no point, and the state
  is absent while the render thread has the slot unbound.
* **Gate Off and a release with no bind.** The render part of a gate
  Off block is published with `gate_off = true` (no stream state),
  tagged with the gate's bound generation. So is the part of a
  `Release(g)` block for a generation the gate never bound (a release
  with no bind, §5.3.4): it carries the tag of the generation the gate
  bound last, an older one (or 0, no generation), so a reader of `g`
  never sees it, and `g`'s render part stays absent.
* **Meters.** Meter windows (§5.8) are not generation-tagged. A meter
  reading is reported only together with a render part of the current
  generation. A reading lags its request by one read, so the first two
  meter windows after a rebind can contain the previous session's audio;
  the reader discards the first two meter readings after the slot's
  generation changes.
* **Limiter gain reduction** is the maximum reduction since the last
  read (§5.9). Reading resets it, so there MUST be a single reader (the
  control thread); any further consumers (the M5 API, the log summary)
  get the value from that reader.
* **Receive error 997.** The server also counts `recv_io_pending`
  (global, cumulative since server start): receives that failed with
  Windows error 997 (`WSA_IO_PENDING`), each of which may have lost a
  datagram; 0 in normal operation. It is not part of the 1 Hz summary;
  the server warns once at shutdown if it is nonzero.
* **History.** A telemetry snapshot holds current values only. Figures
  over time, such as the observed min–max fill and the trim range in
  `docs/hw-report-template.md`, are kept by whoever samples the
  snapshots (the soak runner tracks them from the 1 Hz samples).

---

## 6. OS-Specific Audio Backend Requirements

### 6.1 Windows server (A): WASAPI shared-mode render

* `IAudioClient3::InitializeSharedAudioStream`, event-driven, at the
  **minimum** period from `GetSharedModeEnginePeriod`. If it fails with
  `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` (another stream holds the engine
  at a different period), initialize at the period from
  `GetCurrentSharedModeEnginePeriod` instead. This follows the documented
  API behaviour and is not measured by S1. If `IAudioClient3` is
  unavailable, fall back to `IAudioClient::Initialize`, shared,
  event-driven, at the default period. Exclusive mode is not used.
* **Consumption check at open** (story `e96666`). Some endpoints take
  frames faster than their nominal rate at their advertised minimum
  period (Sonic Studio on A, below). So a render stream initialized
  below the engine's default period (from `GetSharedModeEnginePeriod`;
  the minimum and the locked-period cases above) is measured on the
  render thread before it is handed over: it is started and runs the
  ordinary wake (bounded wait, `GetCurrentPadding`, top the buffer up to
  full) writing silence. The first wake is the reference: its time is
  `t_0` and its frames are not counted. The frames written at every
  later wake are counted, until the first wake at or after `t_0 +`
  `PERIOD_CHECK_WINDOW` (200 ms, **PROVISIONAL**, Appendix B.1). The
  stream **runs fast** when `frames > (1 + PERIOD_CHECK_FAST) × fs ×
  (t_last − t_0)`, with `PERIOD_CHECK_FAST` = 0.10 (**PROVISIONAL**).
  Only the fast side is judged: a late wake lets the buffer run dry and
  can only lower the count.
  * Pass: the stream is stopped, reset and prefilled with silence again,
    and opened as without the check.
  * Fast: it is released and a stream is initialized at the default
    period (`IAudioClient::Initialize`, shared, event-driven) and
    measured the same way. If that one passes it is used; the open
    line's `init` names the default period, the refused period and the
    measured rate (for example `IAudioClient at the default period (480;
    minimum 128 refused: it consumed 64000 frames/s at 48000 Hz)`), and
    the server logs one `warn` after the open line naming the device,
    the refused period, the measured rate and the period in use. If the
    default period runs fast too, the open fails with an error naming
    the endpoint, both periods and both rates, and the host stays
    without a device and retries as below.
  * A failed call during the check is an open error. Every open measures
    again; nothing about a refused period is remembered.
  * Limits: a stream at the default period or above is never checked
    (there is no shorter alternative, and the open is not delayed on
    such endpoints), and the check runs only at open: an endpoint that
    starts running fast later is not detected by it. The open takes
    about 0.2 s longer on an endpoint whose minimum is below its
    default, and about 0.4 s when the fallback is taken.
* Render in the **device mix format** from `GetMixFormat`. It may have
  more than 2 channels and may be `WAVEFORMATEXTENSIBLE`, but it MUST be
  32-bit float, with no channel mask or a mask that has front left and
  front right. Map it as in §5.10. An integer PCM mix format is refused
  at open like a rate outside §4.C: the open reports an error, and on a
  reopen the host stays without a device and retries. (In shared mode
  the mix format is the audio engine's, 32-bit float on every endpoint
  measured.)
* `output_device = "default"` selects the default console render
  endpoint. Only `E_NOTFOUND` from `GetDefaultAudioEndpoint` means there
  is none (a device-not-found error that lists the active endpoints); any
  other failure of that call is reported as an OS error naming it.
* The render thread uses MMCSS "Pro Audio" (§5.1), sets FTZ/DAZ (§5.2),
  and waits on its event with a bounded timeout (2 × period).
* A device period above `floor(0.040 × fs_out)` frames (40 ms) is
  rejected at open: the host stays without a device (the service loop,
  §5.3.4). This keeps the ring fits of §5.6.4 (Appendix B.1).
* `AUDCLNT_E_DEVICE_INVALIDATED` (unplug, power cycle, or a format change
  in Sound settings), or any other failed call in the render loop:
  release the device, enter the no-device service loop (§5.3.4), and
  attempt a reopen every 1 s, the first 1 s after the loss. An attempt
  does not pause the 10 ms service loop: the open is begun on its own
  thread and polled once per pass, at most one attempt is pending, and an
  attempt that has not finished in 10 s fails. Client sessions stay
  connected. When the device is back, `fs_out` and the ASRC ratios are
  recomputed and the slots re-prime. A failed attempt is logged when its
  error differs from the previous attempt's, else at most once per 60 s,
  and at most 5 such lines in any 60 s window, with the number of
  attempts since the last line; the reopen line gives the failed
  attempts and how long the device was away.
* Device notifications (story `e89c32`). With `output_backend = "wasapi"`
  the server registers an `IMMNotificationClient` at start-up (after the
  startup open) on its own device watch thread, which reads the default
  console render endpoint's ID after every wake by a callback (device
  added, removed, state changed, default changed; not property changes).
  If the watch cannot start, the server warns once and reopens by the 1 s
  poll only; the `server listening` line says `device_watch=ok`,
  `unsupported`, `failed` or `off` (the WAV backend). While no device is
  open, a notification begins the next reopen attempt at once instead of
  at the poll, if none is pending and at least 100 ms (`NOTIFY_REOPEN_GAP`, **PROVISIONAL**,
  Appendix B.1) has passed since the previous attempt began; one that
  arrives during a pending attempt or inside the gap begins the attempt
  once the pending one has failed and the gap has passed. The 1 s poll
  stays as the fallback and restarts at each attempt begun.
* Following the default endpoint (`e89c32`), only with
  `output_device = "default"`. While a device is open, whenever the
  default console render endpoint changes, and once after every completed
  (re)open, a default whose ID differs from the open stream's closes the
  stream through the device-loss path (slots re-prime, sessions stay),
  logs `default output device changed; reopening` at info, and begins a
  reopen at once. No default endpoint, or the same ID, keeps the open
  device playing; a reopen that does not land on the default it was begun
  for is not left again for that same default. If the open on the new
  default fails, the ordinary no-device state follows (1 s poll and
  notifications). A named `output_device` never follows the default.
  The reopen line gives `trigger=notification|poll|default`.
* **Wake log** (diagnostic, story `c59652` (Investigate common-mode
  fill excursions on WASAPI output (both slots at once))). Off by
  default; not a config key (§3.3 is unchanged).
  * Switch: the environment variable `LANMIXER_WAKE_LOG=<file path>`
    (`lanmixer::server::runtime::WAKE_LOG_ENV`), read once at server start on the
    host thread. Unset or empty: no file, no ring, no writer thread, and
    the render loop does what it does without it (one branch per wake).
    With `output_backend = "wav"` it is ignored with one `debug` line. A
    file that cannot be created is one `warn`, and the server runs
    without the log. The file is truncated at start
    (`lanmixer_audio::wake_log::WakeLog::create`) and every stream open
    (startup and each reopen) appends to it
    (`WasapiPlayback::begin_open_with_log`; `OpenInfo::wake_log` says
    whether that stream's writer runs; when it does not, the server warns
    once and the stream runs without the log).
  * Record, one per wake that returned without a device error:
    `t_wake_ns` (the `monotonic_ns()` value that becomes the block's
    `BlockInfo::timestamp_ns`), `t_done_ns` (`monotonic_ns()` after the
    write was released, or after the padding read when no frame was
    written), `padding` (frames, `GetCurrentPadding`), `frames` (frames
    written), `timed_out`.
  * Real-time bounds (§5.1): the ring is a fixed-capacity SPSC queue of
    8192 records, allocated by the thread that begins the open, before
    `IAudioClient::Start`. On the render thread, per wake: one extra
    `monotonic_ns()` and one wait-free push; a full ring drops the record
    and adds 1 to an atomic drop count. No allocation, lock, system call,
    formatting or logging. The writer thread `lanmixer-wake-log` (§5.1)
    drains, formats and writes every 100 ms and flushes at least every
    0.5 s, so a killed server loses at most about 0.6 s of records.
  * Format (text): at every stream open one line `# open unix_ns=<wall
    clock> monotonic_ns=<same instant> device="<name>" fs=<Hz>
    period_frames=<n> buffer_frames=<n>`; then one line per record
    `t_wake_ns,t_done_ns,padding,frames,timed_out(0|1)`; whenever the
    writer sees the stream's drop count grow, a line `# dropped
    total=<n>`.
  * Trust (§1.3): the path comes from the environment of the user who
    starts the server and is written with that user's rights, like
    `server.wav.path`. Nothing received from the network reaches the
    log.
* Every COM HRESULT is checked. COM objects and MMCSS registration are
  released in `Drop`.
* **Measured engine periods** (S1: `f69926` on hw:win-a, `9ccfe2` on
  hw:win-c). These are per-device measurements, not guarantees. All
  endpoints ran at 48 kHz, f32 stereo. The latency they give is in §1.2.

  | Measurement | A: USB DAC (`f69926`) | C: default endpoint (`9ccfe2`) |
  | :--- | :--- | :--- |
  | Shared engine period, frames (default / fundamental / min / max) | 480 / 1 / 336 / 480 | 480 / 480 / 480 / 480 on every endpoint, so `IAudioClient3` gives no shorter period |
  | Render buffer (`GetBufferSize`) | 738 frames at 336; 1056 at 480 | 1056 frames at 480 |
  | `GetStreamLatency` | 0 | 0 |
  | Render wake interval p99 / max | 7298.5 / 7985.0 µs at 336; 10330.9 / 11339.5 µs at 480 | 10165.4 / 10855.4 µs at 480 |
  | Bounded wait (2 × period) timeouts in 60 s | 0 | 0 |

  * `GetStreamLatency` returns 0 in shared mode on both machines, so
    latency accounting MUST NOT use it.
  * After a minimum-period stream closes, the engine keeps that period
    for about 10 s (A).
  * Padding at wake (a note for `9e27ae` and the latency tool, not a
    requirement): the probe kept the buffer full, and at each wake 402
    frames (8.4 ms) were still queued at 336 (A) and 576 frames (12 ms)
    at 480 (A and C).
  * Sonic Studio Virtual Mixer on A (story `e96666`, a virtual
    endpoint; a per-device measurement, not a guarantee): engine period
    minimum 128, default 480 frames, render buffer 280 frames at 128. At
    128 frames (`InitializeSharedAudioStream`) it woke every 2.000 ms
    (nominal 2.667 ms) and took exactly 128 frames at every wake, so it
    consumed 64,000 frames/s at 48 kHz (+33.3 %) while
    `IAudioClock::GetPosition` advanced at 48 kHz; at its default period
    of 480 frames (`IAudioClient::Initialize`, buffer 1056) it consumed
    at −1 ppm. The engine was back at 480 as soon as the 128-frame stream
    closed (unlike A's USB DAC above). Before the consumption check the
    server opened it at 128 frames and counted about 14 underruns per
    second. With the check the open refuses 128 (measured 63,783 to
    63,928 frames/s in six opens) and uses 480: in a 62 s run with one
    mock client, no underrun, rebuffer, reacquire or render fault,
    `|fill_ms − target_ms|` ≤ 0.03 ms from 15 s, `delta_ppm` 92 to 109
    for a +100 ppm client. The open, from process start to the open line,
    took 0.48 s on it (0.06 to 0.08 s on Realtek, which is not checked).
    The loopback keepalive on this endpoint uses the same check (§6.2).
  * Speakers (Mesh Card) on A (story `afeb67`, A's USB DAC and default
    endpoint, release build; a per-device measurement, not a
    guarantee). The consumption check passes at the minimum period: in
    three server opens the open line had `period_frames=336`, buffer 738
    frames and `init=IAudioClient3 at the minimum period (336)`, with no
    fallback and no WARN. The open, from process start to the open
    line, took 0.264, 0.258 and 0.256 s (about 0.19 s more than the
    0.06 to 0.08 s on Realtek, which is not checked). In a 64 s run with
    one mock client the wake log (9,097 records, none dropped) gave
    48,000.6 frames/s (least squares; the frames written over the time
    from the first wake give 48,001.5, because the first interval after
    the prefill was 5.84 ms and adds about 56 frames over 64 s), wake
    interval p50 / p99 / max 7.00 / 7.06 / 7.42 ms, no timeout, 336
    frames at every wake after the first, and 402 frames queued at every
    wake after the first (as in the S1 probe); no underrun, rebuffer,
    reacquire or render fault, `|fill_ms − target_ms|` ≤ 0.01 ms from
    15 s, `delta_ppm` 86 to 92 for a +100 ppm client.
  * Speakers (Realtek(R) Audio) on A (story `c59652`, the wake log of a
    75 min run, release build; a per-device measurement, not a
    guarantee). Engine period 480 only (default = minimum = maximum),
    `IAudioClient3` at 480, buffer 1056 frames, 48 kHz f32 stereo, two
    mock clients at about −120 dBFS, 450,350 wakes, no record dropped.
    Per segment: Q (35 min, nothing else running), A (30 min, a second
    lanmixer server opening and closing the same endpoint every 30 s, 60
    opens and closes), L (10 min, one busy loop per logical processor,
    100 % CPU):

    | Segment | Wake interval p50 / p99 / max (µs) | Late wakes (≥ 15 ms) | Timeouts | Wake to write released p99 / max (µs) | Padding at wake |
    | :--- | :--- | :--- | :--- | :--- | :--- |
    | Q | 9999.7 / 10058.9 / 10440.8 | 0 | 0 | 80.5 / 474.5 | 576 frames at every wake |
    | A | 9999.8 / 10077.6 / 10829.3 | 0 | 0 | 91.4 / 266.4 | 576 frames at every wake |
    | L | 9999.8 / 10022.9 / 11763.8 | 0 | 0 | 92.8 / 116.6 | 576 frames at every wake |

    Every wake wrote exactly 480 frames, and the buffer never ran dry.
    The render line (cumulative frames against wake time, rate 48000.41
    frames/s on `monotonic_ns`) had an envelope range of 0.17 ms over
    the whole run and no step of 0.15 ms or more, so another stream
    starting or stopping on the endpoint did not move it, and neither
    did a fully loaded host (the render thread runs under MMCSS "Pro
    Audio").
  * Speakers (Mesh Card) on A (story `3e2d19`, the wake log of a 75 min
    run, release build; a per-device measurement, not a guarantee). A's
    USB DAC, `IAudioClient3` at its minimum period of 336 frames, buffer
    738 frames, 48 kHz f32 stereo, two mock clients at about −120 dBFS,
    643,311 wakes, no record dropped. Segments as for Realtek above (the
    30 second-stream opens all got 336 too):

    | Segment | Wake interval p50 / p99 / max (µs) | Late wakes (≥ 10.5 ms) | Timeouts | Wake to write released p99 / max (µs) | Padding at wake |
    | :--- | :--- | :--- | :--- | :--- | :--- |
    | Q | 6999.7 / 7070.5 / 8605.2 | 0 | 0 | 60.5 / 2202.0 | 402 frames at every wake |
    | A | 6999.3 / 7121.2 / 9516.7 | 0 | 0 | 61.0 / 251.2 | 402 frames at every wake |
    | L | 6999.9 / 7129.5 / 9258.4 | 0 | 0 | 69.8 / 207.3 | 402 frames at every wake |

    Every wake after the first wrote exactly 336 frames, and the buffer
    never ran dry. Unlike Realtek, the render line is not smooth: between
    steps it ran at 48,000.58 to 48,000.59 frames/s on `monotonic_ns`
    (+12.2 ppm) in Q and A (48,000.54 in the last 7 min, under full
    load), and it stepped by +1 ms (48 frames, the size of one USB
    packet) six times in R1, plus once in the 5 min pilot, 12.3 to
    15.5 min apart, in every segment and joined to no second stream,
    late wake or load. What was measured at a step: one wake 1.00 ms
    early (an interval of 5.96 to 6.01 ms instead of 7.00) with the
    padding unchanged at 402 frames. Every step lasted (the pilot's
    too): in R1 the phase against a 48,000.588 frames/s line rose 7.1,
    8.1, 9.1, 10.1, 11.1, 12.1, 13.1 ms. Two of them (15:02 and 15:14 UTC) toggled first: for about 20 s the
    line moved between the old and the new phase, with about 45 to 58
    pairs of 6 ms and 8 ms wake intervals, before it stayed 1 ms up.
    Over the run the line's least-squares rate was 48,000.648 frames/s
    and its envelope range 1.3 ms. Each step moved both slots' fill by
    about 1 ms, and the tracking loop (§5.6.3) answered at its slew
    limit: fill about −0.8 then +0.9 ms against the setpoint, trim
    about −120 ppm, then swings of about +106, −75 and +45 ppm, within
    ±8 ppm of its old value 86 to 96 s after the step; no underrun or
    other counter moved. At the two toggling steps the response was
    smaller (−0.48 and −0.56 ms, about −105 ppm, about 37 s), as the
    step arriving twice partly cancelled the ringing. These steps are the likely cause
    of the common-mode event first seen on this DAC on 2026-12-05.
    They are a known limit in 0.2.1 (story `66ca91`, human decision
    2026-12-13): the hardware soaks judge TH-10 outside a
    render-line-step window around each step (§5.11), and story `677d6e`
    is to fix the response.

### 6.2 Windows client (C): WASAPI loopback

* Loopback capture (`AUDCLNT_STREAMFLAGS_LOOPBACK`) on the render endpoint
  selected by `capture_device`. Virtual endpoints such as VB-Cable are
  supported for speakerless use.
* **Silent render keepalive (mandatory):** an `IAudioClient3` render
  stream on the same endpoint, always writing silence. It removes the
  WASAPI loopback silence stall. It opens with the §6.1 period chain and
  consumption check (story `36d3c4`): the minimum period; the default
  period when the minimum (or the locked current period) runs fast; when
  the default period runs fast too, the capture open fails
  (`DeviceRate`, with the keepalive prefix) and is retried as a capture
  open error (capture re-init below). The check runs on the keepalive
  thread (MMCSS registered first) before the loopback is initialized.
  Loopback packets are one engine period long; with the keepalive
  running they follow the period the keepalive ends at, which the client
  sends as `capture_block_frames`. On A's DAC it is 336 frames, before the
  check and with it (480 without the keepalive; with the check, story
  `afeb67`: keepalive at 336 with no period refused, and all 2,858
  packets of a 20 s capture 336 frames long); on C it is 480, where the engine
  period is fixed and the keepalive changes nothing (§6.1). When the
  fallback is taken the client logs, after its `capture opened` line, one
  WARN with the refused period and its measured rate, at every open
  (re-opens included). Cost: the open takes about 0.2 s longer on an
  endpoint whose minimum is below its default (A's DAC, 336: the
  loopback open with the keepalive check took 0.22 s there in total,
  story `afeb67`) and about 0.4 s when the fallback is taken
  (measured on Sonic Studio, about 0.44 s); re-opens and default-endpoint follows
  included.
* **Limits of the keepalive check:** it judges the keepalive's own render
  stream, not the captured rate; it runs only at open; another
  application's stream holding the engine at a fast period is not cured
  by it (the default-period keepalive may then measure fast, and the open
  fails and is retried, or may not).
* **Measured loopback behaviour** (S1: `f69926` on hw:win-a, `9ccfe2` on
  hw:win-c; per-device measurements, not guarantees):
  * Silence stall: without the keepalive, an endpoint with nothing
    playing delivered 0 packets and 0 events in 20 s (C's default
    endpoint, and A's idle Realtek endpoint). With it, both delivered
    steady 480-frame packets, one every 10 ms.
  * The keepalive's silence arrives as ordinary packets (digital silence
    on C, about −195 dBFS on A's Realtek endpoint), not flagged
    `AUDCLNT_BUFFERFLAGS_SILENT`.
  * The first packet of a stream carries
    `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY`.
  * Event-driven loopback capture worked on Windows build 26300 (A and
    C).
  * On C with the keepalive, the host-side interval between packets (QPC
    at `GetBuffer`) was at most 10.816 ms. The server-side burst interval
    was not measured.
  * `client_hello.capture_block_frames` (§4.A.3) is the keepalive-on
    packet size: 480 on C.
  * Sonic Studio Virtual Mixer on A (story `36d3c4`; its render side is in
    §6.1). Before the keepalive check, the keepalive opened at the
    minimum period of 128 frames and the loopback delivered one 128-frame
    packet every 2 ms: 1,280,128 frames in 20 s, 64,006 frames/s on a
    48 kHz stream (+33.3 %). A client streaming it (story `95f520`, H1)
    drove the server's fill to 912 ms in 5 s and counted `lost` 4858 in
    25.7 s, with rebuffers 0 to 3 and restarts 0 to 5. After: the keepalive
    refuses 128 (measured 63,627 to 63,983 frames/s in five logged opens) and runs
    at 480, and the loopback delivers one 480-frame packet every 10 ms:
    960,480 frames in 20 s (+0.05 %, one period over). In a 60 s run (WAV
    server, one client on this endpoint, 1 ms packets) from 15 s after
    the open: `state=streaming`, `lost`, `late`, `overrun`, `underrun`,
    `rebuffers`, `restarts` and `timeline_reset` all 0,
    `|fill_ms − target_ms|` ≤ 0.04 ms, `delta_ppm` −6.2 to +5.2; the
    client sent 999.8 datagrams/s. From process start to the client's
    `capture opened` line: 0.48 s (three runs; the open itself about
    0.44 s).
* **Endpoint volume and mute.** On C (one endpoint), the loopback RMS
  stayed at −43.0 dBFS through a −16.94 dB endpoint volume change and
  through mute, so loopback there is captured before endpoint volume and
  mute. This may be device-dependent. lanmixer does not follow the
  client's endpoint volume or mute: the stream level is controlled on the
  server's channel strip (§5.8).
* **No timer-clocked fallback** is ever added. Audio datagrams are sent
  only for captured frames.
* **Capture re-init (story `fc1f21`).** A format or rate change in Sound
  settings, an unplug and a keepalive failure all end in a capture fault
  (`AUDCLNT_E_DEVICE_INVALIDATED` or another failed call). The client
  polls for a fault at most 50 ms apart. On a fault it stops the capture
  (logging the error at WARN with the `client.capture_device` key path)
  and ends the sender's timeline as §4.B.4 case 3 (the remaining frames
  with `END_OF_STREAM` on the last datagram, then the EOS marker; nothing
  if the session sent no datagram yet). The control session stays up:
  pings continue, no `goodbye`, no reconnect. It then re-opens the
  capture: at once, 1 s after the first failure, then every 5 s, retrying
  every error (a format that cannot be streamed counts as a failure); a
  failed attempt is logged at WARN when its text differs from the
  previous attempt's, else at most once per 60 s, and at most 5 such
  lines in any 60 s window, with the number of attempts. On success it
  allocates a new capture ring for the new format (never in the
  callback), rebuilds its `client_hello` for later sessions
  and, with a live session, follows the §4.B.5 order (`END_OF_STREAM`,
  `format_update`, new epoch). A re-init always sends `format_update`,
  even when the format is unchanged. A re-init with no session (connecting
  or in backoff) sends nothing; the next `client_hello` carries the new
  format at epoch 0. A re-open with `capture_device = "default"` picks
  the default endpoint of that moment. A capture error at a requested stop
  (a fault that raced the request) is logged at WARN and does not change
  the exit code.
* Device notifications (story `95f520`). With the loopback backend the
  client starts the device watch of §6.1 (an `IMMNotificationClient` on
  its own thread, reading the default console render endpoint's ID after
  every wake) before the first capture open, and keeps it until the
  client has stopped. If the watch cannot start, the client warns once
  and runs without it: a default endpoint change is then followed only
  after a capture fault, and re-opens wait for the timed schedule only.
  An INFO line at start says `device_watch=ok`, `unsupported`, `failed`
  or `off` (the mock backend, which starts none). While the capture is
  away, a notification (for a named `capture_device` too) ends the wait
  before the next re-open attempt early, once at least 100 ms
  (`NOTIFY_REOPEN_GAP`, **PROVISIONAL**, Appendix B.1) has passed since
  the previous attempt began; one that arrives during an attempt or
  inside the gap begins the next attempt once that one has failed and the
  gap has passed. The timed schedule (at once, 1 s, then every 5 s) stays
  the fallback.
* Following the default endpoint (`95f520`), only with
  `capture_device = "default"`. While a capture runs, at each fault poll
  where the default console render endpoint has changed, and once after
  every completed open, a default whose ID differs from the open
  capture's leaves the capture as a re-init does: the capture is stopped,
  the client logs `default capture device changed; reopening` at INFO
  (the old endpoint's name and the new default's ID), the sender's
  timeline ends with `END_OF_STREAM` and the EOS marker, the control
  session stays, and the capture re-opens at once (on the new default)
  and is announced with `format_update` like any re-init. A stop error
  here is a WARN and does not count as a fault. No default endpoint, or
  the same ID, keeps the capture; an open that does not land on the
  default it was begun for is not left again for that same default, and
  a later change is followed. On the client this guard is cleared only by
  an open that lands on the default; on the server (§6.1) it is also
  cleared by any completed reopen that a default change did not begin. A
  fault seen in the same poll wins: the fault path runs alone and the
  default is checked after the re-open. A named `capture_device` never
  follows the default. The `capture
  reopened` line gives `trigger=default|notification|poll` (an attempt
  begun by a default change, one begun early by a notification, any
  other, the at-once attempt after a fault included).
* The capture event loop pushes into the SPSC capture ring. The sender
  thread packetizes and sends (§6.5).
* DSCP: best effort only (§4.D).

### 6.3 Linux client (D): PipeWire virtual sink

* `pipewire-rs` creates a node with `media.class = "Audio/Sink"`,
  `node.name` = `capture_device` (`"default"` means `"lanmixer"`), F32LE,
  2 channels (FL, FR), and requests `node.latency = "128/<rate>"`. No root
  and no physical sound card are needed.
* A hardware-less sink is **timer-clocked at the graph quantum (1024 by
  default)**. The quantum actually delivered with the `node.latency`
  request, the graph rate the sink gets, and the suspend behavior when
  nothing plays are `TBD (spike S3)`. If the node is suspended, the client
  sends `END_OF_STREAM` (§4.B.4, case 3).
* PipeWire daemon restart: detect the core disconnect, retry the
  connection every 1 s, and on success follow the §4.B.5 order.
* The process callback only pushes into the SPSC ring (§5.1).
* Releases link `libpipewire-0.3` **dynamically**.

### 6.4 macOS client (B): CoreAudio Process Tap

* `AudioHardwareCreateProcessTap` (macOS 14.2+) as a global stereo tap
  that excludes lanmixer's own process, plus an aggregate device. Use
  `CATapMuteBehavior.mutedWhenTapped` when `mute_local_output = true`.
* The Objective-C/CoreAudio FFI is isolated in `macos_capture.rs`, with a
  documented safety contract on each `unsafe` block.
* **Permission:** `NSAudioCaptureUsageDescription` MUST be present,
  through an embedded `__info_plist` section or a `.app` bundle, and the
  binary MUST be at least ad-hoc signed. Packaging (single binary or
  bundle), TCC behavior when launched from Terminal versus `launchd`, and
  the tap stream format are `TBD (spike S2)`.
* **TCC denial produces silent zeros, so it MUST be detected.** The
  detection method is `TBD (spike S2)`. Required behavior (*provisional*
  until S2; Q4): log an error that names the permission and how to grant
  it, send **one EOS marker (3 copies)**, the case-3 marker of §4.B.4,
  without repeating it on each recheck, keep the control session up, and
  re-check every 5 s.
* The IOProc only pushes into the SPSC ring (§5.1).

### 6.5 Client pipeline (all OSes)

* The capture callback or event loop writes frames into an SPSC capture
  ring (capacity 100 ms at `fs_in`, allocated at capture init and never in
  the callback), then wakes the sender without blocking.
* If the ring is full, the callback drops frames and adds the count to an
  atomic. The sender applies the §4.B.4 discontinuity rules.
* The **sender thread** runs at elevated priority (Windows: MMCSS "Pro
  Audio" through `lanmixer_audio::thread_priority`, set once per session
  before the loop; other OSes unsupported until 907c1a and 7fcbfa). It
  hands the outcome to the session thread, which logs it on the
  `session started` line (`sender_priority=ok|unsupported|failed`; `failed`
  also stands for a thread that did not report in time, which the
  statistics keep as "no outcome"), followed by
  `capture_priority=ok|unsupported|failed|none` (the outcome of the mock
  capture driver of `capture_mode = "mock"`, the capture started last
  and not cleared when the capture is lost, so a session with
  `sender_priority=none (no capture)` still shows the previous
  capture's value; `none` for a capture with no outcome, such as the
  loopback, whose MMCSS result is `mmcss=` on `capture opened`); a
  failure is a `warn` once per process and is not fatal. It drains all
  available frames as one block, applies the packetizer (§4.B.6), and
  sends with `sendto` to `<server control IP>:udp_port`.
* **Wake on capture.** The sender MUST be woken by the capture path (the
  non-blocking wake above) and send as soon as it wakes. A bounded wait
  with a timeout is allowed as a safety net. Timed polling is not enough,
  even at a period of 1 ms or less. The poll phase adds a sawtooth of up
  to one poll period to every arrival time. That raises and moves the
  delay floor that the server's min-delay prefilter relies on (§5.6.2),
  and it degrades the rate estimate.
* **Delay-floor steps.** The server follows a persistent step in the
  arrival-delay floor (a new queue, a different scheduling regime) as a
  phase step within the arrival DLL's 0.05 Hz bandwidth. That is graceful
  but not free. A +0.5 ms step gives a trim transient of about 81 ppm,
  which exceeds TH-7 while it decays.

---

## 7. Phased Implementation Milestones

Each milestone compiles cleanly (`cargo fmt --check`,
`cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`) on the PR-check OSes, Windows and Linux, and passes
its exit gate. macOS is built and tested by the nightly workflow and becomes a
gate again at M4 (PLAN §4).
Exit gates are judged at Gate 3 (PLAN §3).

### Milestone 0: Project and spikes

* SPEC v1 (this document), repository hygiene, workspace skeleton (§2),
  CI, release workflow, branch protection.
* Spikes S1 and S4 reported in M0 and updated this document. S3 reports in M3
  (0.3.0) and S2 in M4 (0.4.0), each before the capture stories of its
  milestone pass Gate 1; their Appendix B items (OI-8, OI-7) stay `TBD` until
  then.

### Milestone 1: Foundation, protocol and deterministic DSP

* **Scope:** the codec and packetizer (§4.B), control framing (§4.A),
  config and CLI (§3), audio traits and mock (§3.6), the test kit, the
  ring, ingest, PLC, clock recovery, ASRC, strip, bus and limiter, slot
  lifecycle (§5), telemetry, and the walking skeleton (mock client →
  localhost UDP → server → WAV sink).
* **Mandatory automated tests:**
  1. Codec: round-trip property test; every §4.B.3 rejection; decode never
     panics on arbitrary bytes; wrapping deltas across `u32::MAX → 0` and
     at ±2³¹; every packetizer output ≤ 1400 B for every rate, channel
     count and `m` in §4.C/§4.B.6; 192 kHz stereo at 1 ms gives 2 × 96.
  2. Control: incremental decoding byte by byte and of coalesced frames;
     `N > 4096` and `N = 0` rejected before allocating; unknown `type` and
     version mismatch give typed errors; malformed JSON and invalid UTF-8
     never panic; a round trip of every message.
  3. Config: both §3.4/§3.5 examples parse; unknown keys, role mismatch,
     out-of-range values and invalid IPs each fail and name the key. This
     includes `network.server_addr` with `0.0.0.0`, multicast or
     `255.255.255.255`; `127.0.0.1:5` is accepted.
  4. Ingest: a gap of N frames fills exactly N; late and duplicate
     datagrams are dropped and counted; a gap > 50 ms resets; NaN, Inf and
     1e30 never reach the ring unsanitized; triple EOS-marker copies are
     dropped as duplicates; a slot reused after a session that ended
     without EOS is not released by stale stall state (§5.3.4); a render
     `restart_request` leads to a `Reset` on the next accepted datagram.
  5. **Integration scenarios** (`crates/lanmixer-dsp/tests/`: `clock_sim`,
     the closed-loop simulation with a modelled ASRC, and `pipeline_sim`,
     the real ingest and `Mixer` path; deterministic by seed, at the
     §5.11 jitter budget with the committed seed set): +100 ppm, −100 ppm, a drift ramp of −30 ppm + 0.3 ppm/s
     (48 kHz → 48 kHz), 44.1 kHz → 48 kHz and 96 kHz → 48 kHz. Each runs
     with capture/render block I/O of 48, 128, 480 and 1024 frames.
     * **Loss-free runs** assert **TH-6 to TH-12**, `rebuffers == 0`,
       `reacquires == 0` (§5.12) and no underrun at all, the warm-up
       included: zero Concealing entries from the first Primed block on
       (§5.11, story `139eac`).
     * **Burst-step run:** 48 kHz → 48 kHz at +100 ppm, render block 480.
       The capture block steps from 480 to 1024 frames at t = 30 s. It
       asserts exactly one re-buffer (`rebuffers == 1`), TH-9 and TH-7
       with the 15 s post-refill recovery window (§5.11). The `clock_sim`
       run models the ASRC and has no TH-14 check; TH-14 across a
       re-buffer is asserted at renderer level, in
       `crates/lanmixer-dsp/tests/render_continuity.rs`. The `clock_sim`
       run also asserts (*provisional*, Appendix B.1) at most one
       underrun (the first gap after the step, before any estimator can
       see the new size) and tracking again within 15 s of the step.
       Since story `c11f29` the re-buffer comes from Concealing (§5.5.2),
       and the target falls 20 s after the period median has moved, so
       the run ends inside the setpoint-ramp window (§5.11).
     * **Hold runs** (story `c11f29`; 48 kHz in and out, capture block
       480 sent as 10 back-to-back datagrams of 48 frames, render block
       336, the jitter budget, drift +21 ppm and −21 ppm, both run). A
       *hold* delays every datagram that would arrive inside it to its
       end, in order; it starts at the last datagram before a burst. A
       *cluster* starts every 30 s from t = 30 s and lasts 0.5 s: its
       first hold makes one interval between accepted datagrams exactly
       the cluster's gap `G`, and four more holds, 0.1 s apart, make
       intervals drawn uniformly between 14 ms and `G` (from their own
       RNG stream). One seed of each run is in the default test set, 20
       in the full set. The runs and their asserts (TH-16 durations):
       * **"A trace"** (600 s, 19 clusters, `G` in ms = 23.5, 19.8, 26.3,
         18.8, 18.3, 23.0, 20.0, 20.0, 21.4, 20.0, 20.0, 20.0, 19.0, 20.0,
         24.6, 24.8, 20.0, 18.7, 21.3: inverted from A's log of
         2026-12-06). Up to t = 35 s at most one underrun and at most one
         re-buffer, both in the first cluster. From t = 35 s to the end:
         no underrun, re-buffer or re-acquire; every block Streaming in
         tracking; `target_frames` constant, `target_ms` within 43.5 to
         45.5 ms and `target_capped` false; `|δ − d| ≤ 16 ppm`
         (*provisional*); TH-8, TH-9, TH-10 (against the setpoint), TH-11
         and TH-12. `reacquires == 0` over the whole run.
       * **"holds then quiet"** (1300 s; the first 3 clusters, then
         none): the same asserts up to t = 95 s; exactly one later change
         of `target_frames`, a fall between 700 s and 715 s (the last
         cluster leaves the window 594 to 600 s after it, then the 20 s
         hold); no block leaves tracking and no underrun or re-buffer;
         during the ramp and 30 s after it `|δ − d| ≤ 80 ppm` and
         `|e_f| ≤ 0.5 ms` against the setpoint; at the end
         `setpoint = target`, `target_ms ≤ 25.5 ms`, and the last 60 s
         meet the steady TH-7 limits.
       * **"random holds"** (600 s, `G` uniform in 18 to 26 ms per
         cluster, seeded): the "A trace" asserts with `target_ms` within
         38.5 to 49.5 ms.
       * **"reconnect"**: session 1 has the first 4 clusters (125 s);
         session 2 is a new generation whose burst seed (§5.6.4) is
         session 1's last published `observed_burst_ms`, 300 s with a
         cluster 5 s after its start (before the first lock) and every
         30 s after (`G` = 26.3, 24.6, 23.0, then 20.0 ms). In session 2,
         from its first Primed block: no underrun, re-buffer or
         re-acquire; `target_ms` within 46.5 to 47.5 ms from its first
         block; the lock within 30 s (*provisional*; TH-6's 15 s is
         reported); after the lock the "A trace" bounds. Session 2
         without the seed has an underrun (asserted). The simulation runs
         session 2 as a fresh run with the seed, which is the state a new
         generation starts from except for the render DLL.
       * **"capped"** (the "A trace" with `max_target_ms = 30.0`): the
         applied `target_ms ≤ 30.0` in every block and `target_capped`
         from the first cluster on; no re-acquire; at most one
         re-buffer, in the first cluster; no cluster with `G ≤ 19.0 ms`
         has an underrun; every underrun is in a cluster with
         `G > setpoint_ms − W_low_ms − 0.5 ms`, resumes (after the first
         cluster) by the debt-covered rule and meets TH-15; TH-9.
       * **"capped below the floor"** (the "A trace" with
         `max_target_ms = 20.0`, below the 22.71 ms period floor): the
         lock within TH-6's 15 s, and at most 5 changes of the applied
         `target_frames` from the first Primed block (the held period
         floor, §5.6.4).
       * **"no output gap"** (`pipeline_sim`, a 997 Hz tone, the "A
         trace" at +21 ppm, one seed): from t = 35 s no output frame has
         a concealment gain below 1 and the tone has no run of zeros of
         1 ms or more; before that at most one gap, shorter than 100 ms
         (*provisional*); `render_faults == 0`; TH-14 over the whole run.
       * **"consecutive holds"** (story `efd07a`; 300 s, unseeded): one
         hold of 15.96 ms at t = 30 s and one of 21.56 ms at t = 60 s (as
         in the C → A session of 2026-12-14), then at t = 90, 150 and
         210 s the *episode* of that session: from the first burst at or
         after the time, burst `i` is delivered whole `intervals[i]`
         after the last datagram before it, with intervals of 15.25,
         21.13, 14.37, 1.25, 0.06, 13.34, 4.64, 12.04 and 7.87 ms (each
         waits for its own interval; the third burst is 20.8 ms late).
         Up to t = 65 s at most two underruns and two re-buffers; none
         from 65 s to 90 s; from 90 s to the end at most two underruns
         and one re-buffer in total, all within 5 s after the start of
         one episode (the first, or a later one while the setpoint still
         ramps to the raised target), and no underrun after that
         re-buffer; `reacquires == 0`; from t = 95 s `target_frames`
         constant, `target_ms` within 48.5 to 50.5 ms and
         `target_capped` false, and every block Streaming in tracking
         except in that 5 s window; TH-8, TH-9, TH-10, TH-11 and TH-12.
         The report adds, per episode, the lowest raw fill above `W_low`
         just before a datagram arrives (the read position of the last
         block start carried forward at the nominal rate). On the
         estimator without carried lateness (20 seeds × 2 drifts) that
         fill was below `W_low` at 120 of 120 episodes (−4.35 to
         −10.13 ms), 40 and 42 of 60 episodes underran, and no run raised
         the target at or after 65 s (`observed_burst_ms` 21.56 ms). With
         it (§5.6.4): all 40 runs pass, the target 49.44–49.90 ms from
         95 s, `observed_burst_ms` 28.71–29.43 ms; from 90 s, 9 runs
         have no underrun or re-buffer, 29 have one underrun (two in 5)
         and one re-buffer at the first episode, and 2 (+21 ppm, seeds 15
         and 19, with the setpoint still ramping) at the second.
       * **"consecutive no output gap"** (`pipeline_sim`, a 997 Hz tone,
         "consecutive holds" at +21 ppm, seed 1): from t = 95 s no output
         frame has a concealment gain below 1 and no run of zeros of
         1 ms or more; `render_faults == 0`; TH-14 over the whole run.

       Each hold run reports the underruns and re-buffers with their
       times, the target changes with their times, the largest
       `|δ − d|` and `|e_f|`, and the lowest raw fill above `W_low`.
     * **Pause/resume run:** 48 kHz → 48 kHz at +100 ppm, capture and
       render blocks 480. After lock, the client ends the timeline with
       `END_OF_STREAM` at t = 25 s and resumes at t = 30 s; a second
       variant resumes with a `RESET_STREAM` datagram instead of a pause.
       It lasts at least 120 s (the TH-16 exception). It asserts
       `reacquires == 0`, `rebuffers == 0`, no underrun, and TH-8
       across the resume. TH-7 and TH-10 are asserted before the resume
       and from the end of the post-re-phase window (§5.11) to the end
       of the run; the §5.11 report-and-stop rule tests `δ` and `e_f` at
       the window's end. It also bounds the *resume delay*, from the
       arrival time `t_k` (§5.6.2) of the first datagram of the new
       timeline (the first after the EOS, or the `RESET_STREAM` datagram
       itself) to the output time of the first audible frame of the new timeline.
       That frame is the first output frame `k` of a block `j` whose
       canonical position is at or after the new `Reset.at` (§5.5.3)
       and whose gain is nonzero; its output time is `t_j + k/fs_out`,
       with `t_j` the block's timestamp (§5.6.2). The bound is at most
       `target_ms` plus **two** render periods,
       in both variants. Derivation, with `T` the render period, `P` the
       capture-burst period and `t0` the first arrival:
       * the Priming exit (§5.3.4) is taken in the first block after
         the rebind block in which the available frames of the new
         timeline reach `target_frames` (both DLLs have a point a burst
         after `t0`, which is earlier);
       * the rebind block is the first block after `t0` in the EOS
         variant. In the `RESET_STREAM` variant it is the block in which
         the old timeline's buffered frames run out (§5.5.3), and those
         were about `target_ms − P` at `t0`. Either way the next block
         is at most about `t0 + target_ms + T − P`;
       * the burst that completes `target_frames` arrives at
         `t0 + (ceil(target_frames / C) − 1)·P` plus its extra delay
         over the first, where `C` is the burst size in frames. That is
         before `t0 + target_ms` plus that extra delay;
       * so the delay is below `target_ms + T` plus the extra arrival
         delay. With zero jitter the supremum is exactly `target_ms + T`
         (when `target_frames` is just above a multiple of `C`), so a
         one-period bound has no margin. A harness driving the merged
         PLC core (`plc.rs`) over C ∈ {128, 480, 1024}, B ∈ {128, 480},
         50 block phases and 20 seeds at the budget measured at most
         `target_ms + 1.16·T`. For 480/480 it measured at most
         `target_ms + 0.56·T` at this run's expected targets of 1184 to
         1283 frames (measured with the former 1 ms minimum head,
         §5.6.4; with the 2 ms head the low end is 48 frames higher,
         1232, and the top end, where the head already exceeded 1 ms,
         moves by less), but `target_ms + 1.04·T` at a target of 1921
         frames, so the margin depends on the target.
     * **Loss and injection runs** repeat each scenario with 2 % random
       loss, a 20 ms burst loss, and NaN/Inf/1e30 injection. The burst
       drops every datagram whose first frame is sampled in a 20 ms window;
       it enters Concealing only when the arrival gap exceeds the fill above
       `W_low`, so underrun counts are reported, not asserted. These runs
       assert **TH-9 and TH-13 to TH-15** (for a burst, TH-15 when it caused
       an underrun), plus "no underruns other than those caused by the
       injected loss". Under random loss, TH-15 is judged from the first
       accepted datagram after the last loss. Every entry into
       Concealing must be attributable to an injected loss event: it
       starts no earlier than that event and no later than
       `target_ms + T_block` after it. The impairments start
       after the §5.11 10 s warm-up, so the warm-up allows no entry, as in
       the loss-free runs (story `139eac`).
     * **TH-14 in `pipeline_sim`** (story `0af2c8`): every run (control,
       loss, injection, tone, render stall, "no output gap") asserts TH-14
       on the applied concealment level, read per frame from the `Mixer`
       (a step of at most 1 of `F` per frame, across block boundaries),
       together with `render_faults == 0`. In the loss and render-stall
       runs (DC), a frame whose ASRC window touches zeroed history (below
       an ASRC reset, or past `zero_from`) is bounded by its own applied
       level: `|out| ≤ DC · (level/F) · 1.15` (the kernel's step overshoot
       times the level), so output louder than the recorded level fails.
       A missing fade-in after a reset or a missing fade before
       `zero_from` changes the level itself and fails the level step.
       In the same runs, clean frames at a partial level satisfy
       `|out − DC·level/F| ≤ DC·(2·dev + 1e-6)`, where `dev` is the
       largest deviation of a kernel phase's DC gain from 1. This pins
       the frame alignment of the level probe and the output (a
       one-frame shift gives about `DC/F`).
     * **Render-stall run** (story `a00397`; 48 kHz → 48 kHz at
       +100 ppm, capture and render blocks 480, 60 s). After the first
       lock the render side stops at t = 30 s for 0.15, 0.5, 1, 2 or 3 s.
       In the *catch-up* pattern (the wall-clock WAV sink, §3.6) every
       overdue block then fires 20, 100 or 300 µs apart (also 1000 µs for
       2 s), stamped with its wake time, with `Y` continuous; the 2 s /
       100 µs case also runs at 44.1 kHz → 48 kHz and with render blocks
       128 and 1024. These runs assert: (a) the render DLL has a point
       again at most 0.25 s after the catch-up ends (§5.6.2, render gap),
       and `|Ŷ − Y|` ≤ 0.25 ms of output frames from then on; (b)
       `|e_f|` ≤ 0.5 ms in Streaming from 5 s after the first Streaming
       block that follows the catch-up to the end of the run (TH-15,
       §5.11); (c) `δ` never at a clamp from the stall on, and
       `|δ − d|` ≤ 16 ppm from 15 s after that block; (d)
       `rebuffers == 0`, `reacquires == 0`; (e) no entry into Concealing
       later than 1 s after the catch-up ends; TH-9 over the whole run,
       and TH-11 over the whole run, or, when the stall overran the ring
       (2 and 3 s: the stall itself fills it, and the catch-up may
       underrun, which (e) allows), from 1 s after the catch-up ends. In
       the *frames-lost* pattern (a WASAPI-style loop: one block at the
       end of the stall, then the period; 0.15, 0.3, 0.5, 1 and 2 s, and
       0.3 s at 44.1 kHz → 48 kHz and with render blocks 128 and 1024)
       a stall shorter than the ring leaves a backlog of about its length,
       which the fill bound re-primes (§5.6.3, story `709261`): these runs
       assert (a) against the moved device line, (b) to (e) as above with
       `rebuffers == 1` in place of 0, TH-9 and TH-11 over the whole run,
       and (f) the one re-buffer applied at most 1.5 s after the catch-up
       ends, with no underrun. The 2 s stall (overruns the ring, a
       timeline restart) asserts (a) and `rebuffers == 0` and reports the
       rest. Seed 1 of the 2 s / 100 µs case and of the 0.3 s frames-lost
       case (`render_stall_300ms_frames_lost`) is in the default set, 20
       seeds of every case in the full set. `pipeline_sim` runs the 2 s /
       100 µs case and the 0.3 s frames-lost case on the real ingest and
       `Mixer` path (seeds 1 to 3 each) and asserts the same bounds,
       TH-13, TH-14 and `render_faults == 0` there; for the frames-lost
       case also `rebuffers == 1` and the output below full gain after the
       stall for at most 2 render blocks plus 2 `F` frames. *Irregular
       catch-ups* (story `9d75c4`; same setup): a 2 s stall with overdue
       blocks 1000 or 2000 µs apart and a 3 s stall at 1000 µs, each with
       one 6 ms pause after half of the blocks that were overdue at the
       end of the stall; 2 s uniform at 5000 µs (`S/2`) and 4900 µs; 2 s
       at 300 µs with a 6 ms pause; 2 s at 1000 µs with a 30 ms pause; and
       2 s uniform at 8000 µs; and (story `87c19f`) two catch-ups with a
       pause of `pause_len` or more: render blocks 128 at 300 µs with a
       5 ms pause after 200 overdue blocks and a 50 ms pause after 400,
       and render blocks 480 at 8000 µs with one 70 ms pause after 100;
       and (story `7e8817`) two with a second such pause before the first
       is won back: render blocks 128 at 300 µs with 50 ms pauses after
       200 and 210 overdue blocks, and render blocks 480 at 8000 µs with
       70 ms pauses after 100 and 120; and (story `3c5627`) two with a
       pause shorter than `pause_len` in a slow catch-up (the drop
       re-base): render blocks 480 at 8000 µs with a 30 ms pause after 100
       overdue blocks, and render blocks 128 at 1500 µs with a 20 ms pause
       after 300 (the next block comes 0.56·S after the drop point). They
       assert (a) to (e), TH-9 and
       TH-11 as
       above, with "the catch-up ends" read as its true end: the first
       block not held back by the backlog, which the sim records (the
       first interval of half a period marks the pause instead). TH-11's
       ring occupancy is the peak over the whole seconds after the one
       that holds the instant 1 s after that end, or the ring's capacity
       if a write at or after that instant left the ring full (a slow
       catch-up keeps the ring full until it ends); the report labels it
       so. Seed 1 of the 2 s / 1000 µs / 6 ms case is in the default set
       (`render_stall_2s_irregular_catch_up`), 20 seeds of all fourteen
       cases (280 runs) in the full set (`full_render_stall_irregular`).
     * **Pre-lock render-stall run** (story `9a7ea3`; 60 s, overdue
       blocks 100 µs apart, capture blocks 480). The render stalls of the
       run above, placed before the first lock: each case's stalls start
       at fixed offsets from the first Primed block of the same seed's
       run without a stall (the loss-free matrix cell; a stall changes no
       RNG draw). A run whose run without a stall has locked before the
       (first) stall starts is reported, not judged. The asserted set
       (48 kHz → 48 kHz at +100 ppm, render blocks 480 unless named): one
       stall of 20, 50, 99, 115, 150 or 500 ms at 0.3, 1.0 or 2.5 s; three
       115 ms stalls at 1.0, 2.5 and 4.0 s; the 115 ms stall at 1.0 s also
       at −100 ppm, at 44.1 kHz → 48 kHz and with render blocks 128 and
       1024, and the four Priming cases below (27 cases). Judged runs assert
       (a) the first lock at most 15 s after the first Primed block (TH-6);
       (b) TH-9 over the whole run; (c) `rebuffers == 0` and `reacquires ==
       0`; (d) `target_ms` at the end within 0.25 ms of the run without a
       stall. Every run of an asserted case must be judged (the full test
       fails otherwise, naming the case and the seeds). **Priming cases**
       (story
       `045908`; render start 0.0 s, so the render loop runs before the
       first datagram): one stall of 50, 115 or 500 ms at render 480 and
       of 115 ms at render 128, beginning half a render period before the
       first Primed block of the run without a stall, so that the block
       that would have been the Primed one is the first one held. The
       check "stall in Priming" (asserted with the bounds) requires at
       least one render block before the stall's gap and none of them
       Primed; the slot is in Priming after the last block before the
       gap in all 20 seeds of every case (never Idle). **Measured** (20
       seeds per case, 540 runs of the asserted set, all judged, all
       pass; figures of the earlier 23 cases first): the first lock 4.73 to
       5.29 s (median per case) and at most 7.05 s; at most 1.46 s later
       than without the stall (500 ms at 2.5 s; three 115 ms stalls
       1.37 s; every stall of 150 ms or less at most 0.31 s); `δ` at the
       acquisition clamp for at most 0.98 s (500 ms at 0.3 s; at most
       0.23 s in the same cell without a stall); no entry into Concealing
       and no underrun; the end target at most 0.042 ms from the run
       without a stall; `|Ŷ − Y|` ≤ 0.088 ms from the stall on; after the
       lock TH-7 settle peaks ≤ 6.56 ppm, steady peaks ≤ 2.75 ppm and
       `|e_f|` ≤ 0.017 ms from 5 s after it. The Priming cases: the first lock
       (median / worst) 5.16 / 6.80 s (50 ms), 4.78 / 6.53 s (115 ms),
       4.38 / 6.13 s (500 ms) and 4.60 / 6.88 s (115 ms, render 128),
       counted from the stall run's own first Primed block, which the
       stall delays by 45 ms (50 ms), 220 to 230 ms (115 ms), 620 ms
       (500 ms) and 165 ms (render 128); the end target equal to that of
       the run without a stall; no entry into Concealing and no underrun;
       `δ` at the acquisition clamp for at most 0.22 s (0.04 to 0.13 s in
       the others); `|Ŷ − Y|` ≤ 0.201 ms (50 ms; ≤ 0.024 ms in the
       others) from the stall on; TH-7 settle peaks ≤ 3.81 ppm, steady
       peaks ≤ 2.93 ppm and `|e_f|` ≤ 0.015 ms. Printed only: the frames-lost
       pattern (the stalled frames stay in the ring as a backlog) is
       asserted since story `d0e2a9` as its own set (below); a 2 s catch-up
       stall at 1.0 s (overruns the ring) locks at most 14.87 s after the
       first Primed block (8.88 s later) and ends outside bound (d) in 1 of
       the 20 seeds (largest
       `|Δtarget|` 0.417 ms); and the same holds as the PR #74 pattern
       below without its stalls. The **PR #74 pattern**, three 115 ms
       stalls each 0.1 s after a 40 ms network hold on an unseeded
       session, locked 20.8 to 21.5 s after the first Primed block with
       the target raised to 63.7 ms and 3 underruns before story
       `dcf2fb`, as the same holds without the stalls did (20.7 to
       21.4 s): that is the arrival side, not the render stall. Since
       `dcf2fb` it is asserted with the bounds of the pre-lock hold case
       H2 (below) instead of (a) to (d), because its holds now re-buffer;
       bound (c) `rebuffers == 0` stays for the stall-only cases.
       Measured: with the rule, 1 underrun and 1 re-buffer per run, the first
       lock 5.12 s (median) and at most 6.81 s after the first Primed block,
       `δ` at the acquisition clamp for at most 0.23 s, the target 63.73 ms as
       before; 20 of 20 pass. Seed 1 of the 115 ms stall at 1.0 s is in the
       default set, 20 seeds of every case, the Priming cases included, in the
       full set (`full_prelock_render_stall`). *Frames lost before the lock*
       (story `d0e2a9`; same setup, the stall frames-lost). Asserted, 20 seeds
       each: 115 and 500 ms at 1.0 s, 115 ms at 0.3 and 2.5 s, and 300 ms at
       1.0 s at −100 ppm, at 44.1 kHz and with render blocks 128 and 1024 (160
       runs, all judged), with bounds (a) the first lock at most 15 s after
       the session's first Primed block; (b) TH-9; (c) exactly one re-buffer,
       by the pre-lock backlog bound, at most 0.75 s after the stall ends, no
       re-acquire; (d) the re-prime does not change the target (the target
       after the Primed block equals the requesting block's, exactly); (e) `δ`
       at the clamp at most 2.0 s longer than without the stall; (f) no
       underrun and no Concealing entry; (g) the skip not limited by `W_low`
       and the true fill error within ±1.0 ms 5 s after the stall. Measured,
       all 160 pass: the re-buffer 0.549 to 0.640 s after the stall ends; the
       first lock 4.98 to 6.24 s (median per case), at most 7.26 s; at the
       clamp at most 0.56 s longer; the target step across the re-prime 0.000
       ms; the skip the one the fill asked for in every run; the true fill
       error 5 s after at most 0.039 ms; TH-9 1.000. The end target against
       the run without a stall is printed only (at most +0.5 ms: a later first
       lock takes a pre-lock head rise that the no-stall run, already locked,
       does not; §5.6.4). Without the rule: `δ` at the clamp for 54.7 to 58.7
       s of the 60 s, the first lock (median) 57.8 s or later after the first
       Primed block, or none within 60 s, the true fill error 5 s after 96 to
       481 ms. Printed only: 20, 50 and 99 ms at 1.0 s, none meeting every
       bound: 20 ms is not re-primed (the backlog is under the bound) and is
       at the clamp for about 5.3 s; 50 and 99 ms re-prime 0.60 to 0.62 s
       after the stall (99 ms on a low reading, Limits 3d). The first lock
       after the first Primed block (median / worst): 20 ms 22.65 / 23.35 s
       and 50 ms 26.05 / 26.39 s with or without the rule; 99 ms 28.11 / 29.37
       s with it and 50.13 / 50.70 s without (story `259949`). Seed 1 of 115
       ms at 1.0 s is in the default set (`prelock_frames_lost_115ms`);
       `pipeline_sim` runs 300 ms at 1.0 s on the real ingest and `Mixer` path
       (`release_set_prelock_render_stall_frames_lost`, seeds 1 to 3): one
       re-buffer by the rule 0.61 s after the stall, 574 frames (11.96 ms)
       below full gain, no underrun or re-acquire, the first lock 4.94 to 5.72
       s after the first Primed block, TH-13, TH-14 and
       `render_faults == 0`.
     * **Pre-lock hold run** (story `dcf2fb`; 60 s, 48 kHz +100 ppm,
       capture and render blocks 480 unless named, unseeded). Network
       holds placed as the pre-lock render-stall run places its stalls
       (from the first Primed block of the same seed's run without
       holds); every case runs with and without the pre-lock refill
       (§5.5.2), and the report prints both. Cases: (H1) one 40 ms hold
       at 1.0 s; (H2) 40 ms holds at 0.9, 2.4 and 3.9 s; (H3) holds of
       20, 30 and 40 ms at 0.9, 2.4 and 3.9 s; (H4) H2 at −100 ppm, at
       44.1 kHz → 48 kHz and with render blocks 128 and 1024; (H5) one
       15 ms hold at 1.0 s, printed and asserted only for TH-9 and
       `rebuffers ≤ underrun`. H1 to H4 assert on judged runs (every run
       must be judged): `rebuffers ≥ 1` and `rebuffers ≤ underrun`; no
       underrun later than 1 s after the last rise of the applied target;
       the first lock at most 15 s after the first Primed block (TH-6);
       `δ` at the acquisition clamp for at most 2.0 s more than the run
       without holds; `reacquires == 0`; TH-9; `target_ms` at the end
       within 0.25 ms of the run without the rule. **Measured** (20 seeds
       per case): with the rule (without it in brackets): H1 and H2 one
       underrun (H2: 3) and one re-buffer per run, the first lock at most 6.81
       s (21.46 and 21.39 s), at the clamp at most 0.23 s (17.92 s); H4 the
       same, the first lock at most 5.80, 6.33, 6.15 and 6.57 s (−100 ppm,
       44.1 kHz, render 128, render 1024; 19.6 to 23.1 s without) and at the
       clamp at most 0.23 s; in every H1, H2 and H4 run no underrun after the
       last rise of the target, and the end target equal to the run without
       the rule. H3: one or two re-buffers, the first lock at most 14.28 s
       (21.35 s); 14 of 20 seeds at most 1.45 s at the clamp, and 6 seeds (10,
       13, 14, 17, 18, 19) over the 2.0 s allowance, 5.95 to 5.96 s with the
       lock at 11.05 s and 9.50 s with the lock at 14.28 s (seed 13): the
       residual of §5.6.4, a rise in Streaming after the last re-prime with no
       underrun, which H3 asserts as the cause of any seed over the allowance
       (orchestrator decision; story `d0e2a9`) and bounds: the time at the
       clamp over the run without holds is at most 2.0 s plus the rises of
       the target in Streaming after the last re-prime at 2 ms of fill per
       second (story `64c5e5`). H5: 3 of 20 seeds underrun and
       re-buffer once; the other 17 do not underrun and keep `δ` at the clamp
       for 4.5 to 4.7 s, with or without the rule. Fill overshoot after a
       pre-lock re-prime at most 0.32 ms; lock from the last Start of
       Streaming at most 5.85 s (H1, H2, H4). Seed 1 of H2 is in the default
       set (`prelock_hold_40ms_x3`), 20 seeds of H1 to H5 in the full set
       (`full_prelock_hold`).
     * **Re-buffer chain run** (story `10ae96`; 60 s, 48 kHz +100 ppm,
       capture blocks 48 as the tone sender's 1 ms datagrams, render
       blocks 480 as the WAV sink; the first disturbance at 30 s, after
       the first lock in every seed). It asks whether short render stalls
       caught up 100 µs apart, with network holds, leave the DLL fill
       reading above the ring when the fill bound (§5.6.3) re-primes. 29
       cells: one 50 ms stall with no hold or a 16 ms hold 0.2 s before,
       at or 0.3 s after its start; stalls of 30, 60, 99, 100 and 115 ms
       (across `RENDER_GAP`) with the hold at the start; the delay
       patterns of two loaded tone-test records (44 ms, then 49 ms 82 ms
       after it; 37 ms, then 0.74 s later 57 ms with a 27 ms pause after
       one overdue block, with holds of 12, 16, 12 and 12 ms 0.2 s
       apart); and stalls of 100 and 115 ms with one pause of 27, 45 or
       49 ms after 1, 2 or 5 overdue blocks. Per run: underruns before
       and in the 10 s after the first re-buffer from 30 s, each
       re-buffer's cause (fill bound or refill), `|Ŷ − Y|` from 0.25 s
       after the last catch-up, the reading error (DLL fill minus
       `W − (R + φ)`, the minimum over each 0.1 s of Streaming blocks),
       and at each Primed block after a re-buffer the skip's inputs and
       the ring above `W_low` after it. Asserted on every cell: locked at
       30 s, at most 2 underruns in that window, `|Ŷ − Y|` ≤ 0.25 ms, no
       fill-bound re-prime, and the reading error within ±1 ms of the
       run's own mean over 10 to 30 s (that mean is +0.44 to +0.50 ms:
       the arrival sawtooth's minimum at 1 ms datagrams). **Measured**
       (20 seeds, 580 runs, all pass): no fill-bound re-prime, 0 underruns
       in the window, `|Ŷ − Y|` ≤ 0.012 ms, the reading error within
       0.68 ms of its mean; one refill per run, not clipped, in the cell
       with the hold 0.3 s after the stall and in the 37/57 ms pattern.
       Two printed-only cases measure the consequence of a known
       estimator error, the limit G2 of §5.6.2 (see §5.6.3 "Fill bound",
       Limits (2)). Seed 1 of the 50 ms stall with the hold at its start
       is in the default set (`rebuffer_chain_50ms_stall_16ms_hold`), 20
       seeds of every case in the full set (`full_rebuffer_chain`).
     * **Pre-lock chain on the real path** (story `dcf2fb`,
       `pipeline_sim` `prelock_chain_is_bounded`, default set): the
       48 kHz +100 ppm cell with capture blocks 128 and render blocks
       480, unseeded, 30 s; the sender held in 17 ms naps (each nap's
       datagrams arrive as one burst) with a pause of 30 to 45 ms every
       100 to 300 ms from the first datagram, its backlog sent at once;
       seeds 1 to 3. Asserted with the pre-lock refill: no underrun later
       than 1 s after the last rise of the applied target, `rebuffers ≤
       underrun`, TH-13, TH-14 and `render_faults == 0`. Measured:
       without the rule 12, 13 and 16 underruns in seeds 1 to 3 (10 to 15 of
       them while `δ` was at the clamp), no re-buffer, `δ` at the clamp for
       12.9 to 13.0 s and the first lock 15.6 to 16.2 s after the first Primed
       block; with it one underrun and one re-buffer per seed, none after, at
       the clamp 1.7 to 2.7 s, the first lock 11.9 to 15.6 s (not asserted
       here; seed 2's 15.57 s is over TH-6's 15 s because the sender keeps
       pausing and target rises in Streaming restart the hold, the residual
       regime of story `d0e2a9`), the longest silence 40 to 50 ms in 10 ms
       windows (20 ms without the rule, between more breaks), TH-13, TH-14 and
       `render_faults == 0`. A second cadence, pauses of 30 to 70 ms, is
       printed with every Priming entry and its cause: every entry has one of
       three causes and none is unexplained: per seed 1 or 2 re-buffers (0
       without the rule), 16 to 26 `Reset`s taking effect in Concealing (the
       50 ms inter-arrival timer ended the timeline while the stream was
       silent; each counts one `underrun` and nothing else, and the fill is on
       the target 1 s later) and 29 to 44 restarts in Streaming; no Stalled
       restart. This is the counted-as-`underrun`-only re-prime that SPEC
       §5.5.3 and §5.12 define (story `d89766`).
     * Durations follow **TH-16**.
  6. ASRC: TH-1 to TH-4, measured with `lanmixer-testkit::analysis` at
     the FFT lengths of §5.7. The loop-driven parts of TH-1/TH-2 apply the
     `ρ` sequence of a locked loop-driven scenario from item 5. They are
     measured at the `Mixer` output of the pipeline simulation, with the
     strip at −6 dB.
  7. No-alloc harness on every hot path in §5.1.
* **Exit gate:** review of protocol, config, DSP math and real-time
  safety.

### Milestone 2: Windows server (A) and Windows client (C)

* **Scope:** §6.1, §6.2, `--list-devices`, server control sessions and UDP
  demux, render integration, the client runtime with reconnect,
  `format_update` handling, and a latency measurement tool (repeatability
  ±0.5 ms of run medians).
* **Latency tool** (story `1a0079`): `crates/lanmixer/examples/latency.rs`,
  built with `cargo build --release -p lanmixer --example latency`, with
  its arithmetic in `lanmixer-testkit` (`latency.rs`). It measures
  `L_mix` (§1.2) with no extra hardware. `latency probe` plays a train
  of band-limited pulses (2 ms, no energy above 0.4 × 44.1 kHz, default
  peak −20 dBFS, 500 ms apart with a seeded offset of up to ±50 ms) into
  the endpoint the client captures and detects each in its own loopback
  of that endpoint; `latency listen` detects them in a loopback of the
  server's output endpoint; `latency local` runs both in one process on
  one clock. Detection is a matched filter with sub-frame location. Each
  tap's frames go on a line of local time (slope from a least-squares
  fit to the points nearest the lower envelope of block wake times,
  intercept from that envelope). Across machines, the clock offset is a
  line fitted through the lowest-round-trip samples of 20 time requests
  per second over UDP (the socket rules are in §1.3). A run is invalid
  when the lowest point of any tenth of a time line lies more than 0.1 ms
  above the whole-run line (a step of the line even when the fitted slope
  partly absorbed it, but only a whole tenth on the step's higher side
  counts: in simulation a step of ±0.3 ms or more between 10 % and 90 %
  of the run is always caught; ±0.15 and ±0.2 ms are caught from 20 % to
  80 %, while a -0.15 or -0.2 ms step exactly at 10 % (17.8 % of runs) or
  a +0.15 or +0.2 ms step exactly at 90 % (18.2 %) is missed and the
  opposite signs are caught (a boundary effect: 0 % misses at 10.2 % and
  89.8 %); in the first or last tenth a step is caught only when the
  short end is the lower side, so a negative step early or a positive
  step late escapes (100 % of runs at 2 to 8 % and 92 to 98 %; at 9.5 %, a
  -0.3 ms step is missed in 36 %); a bowed line is flagged too: a rate
  that drifts by about 1.4 ppm (rising) to 2.1 ppm (falling) over 600 s,
  or about 28 to 42 ppm over 30 s, makes the run invalid, so long runs
  need a steady clock), a capture
  reports a discontinuity or a ring overflow, half the lowest round trip
  is above 0.25 ms, fewer than 20 pulses or under 90 % match, or a tap
  was not quiet before the first pulse. **Repeatability** applies to run
  medians: five 30 s runs in one locked session, each median within
  ±0.5 ms of the median of the five; single pulses are not bounded
  (the stream's own delay moves by the TH-10 fill error). The tool's own
  error is bounded separately at 0.1 ms, in simulation (100 seeded runs)
  and by null checks on A (the same endpoint on both sides, true value
  0). With no physical link, the C → A figure assumes a loopback block
  is delivered at the same point of the engine pass on both machines;
  that constant is argued, not measured.
* **Verification:** C → A over 10 GbE. Added latency over local playback
  ≤ N ms (N = 40 ms, a computed bound, §1.2), measured as `L_mix` with
  the latency tool (story `0d662d`), which confirms, tightens or revises
  N. A **1 h soak**
  (TH-16) with zero underruns or overruns after warm-up and the fill within
  TH-10 outside render-line-step windows (§5.11). The server runs with
  `LANMIXER_WAKE_LOG` (§6.1) in the soak, for that rule. No stall when
  nothing plays on C. USB DAC unplug/replug and a
  Sound-settings rate change recover without a restart.
* **Exit gate:** review of the WASAPI/COM `unsafe` code, thread safety,
  socket options and error recovery.

### Milestone 3: Linux client (D) and multi-client mixing

* **Scope:** §6.3. C and D stream into A at the same time with mismatched
  rates (for example 44.1 kHz and 48 kHz into a 96 kHz DAC).
* **Verification:** per-client gain and mute; the limiter holds two
  summed 0 dBFS signals at or below the ceiling; client sleep or
  disconnect fades out cleanly (§5.3.4).
* **Exit gate:** review of the PipeWire FFI and lifecycle, and multi-slot
  concurrency.

### Milestone 4: macOS client (B) and four-machine soak

* **Scope:** §6.4. Documentation of permission setup, plus service
  templates for `launchd`, `systemd --user` and Windows Task Scheduler.
* **Verification:** B, C and D stream at the same time while A plays local
  audio, in a **4 h soak** (TH-16), with zero underruns or overruns after
  warm-up and the fill within TH-10 outside render-line-step windows
  (§5.11).
* **Exit gate:** review of the CoreAudio/ObjC FFI, memory safety and
  format hot-switching.

### Milestone 5: Discovery, control API and UI

* **Scope:** NIC-pinned mDNS (`server_addr = "auto"`), a local HTTP/WS
  control and telemetry API, and a Windows tray mixer UI.
* The HTTP API binds only to `api_bind` (loopback), checks `Host` and
  `Origin`, and accepts only `application/json` bodies. The API schema
  (story `15cc70`) and the mDNS record format (story `e3cfe2`) are
  *placeholders*, not specified in v1.
* **Exit gate:** final security, resource use (idle CPU and RAM) and UX
  review.

---

## 8. Adversarial Review Protocol & Checklist

Every submission is checked against these **automatic rejection
criteria**. PLAN §5 adds the process rules.

| Category | Automatic rejection / red flags |
| :--- | :--- |
| **Real-time safety** | Allocation, locks, or unbounded blocking on an audio thread (§5.1): `Mutex`, `RwLock`, `Condvar`, `Vec` growth, `String`/`format!`, logging, file I/O, or waits not bounded by the audio API contract. `sendto` or any work beyond the SPSC push and a non-blocking wake inside a CoreAudio or PipeWire callback. A hot path not covered by the no-alloc harness. The network receive thread not at elevated priority, or allocating per datagram. |
| **DSP & clock sync** | Sample drop/duplication or a non-windowed-sinc interpolator instead of the §5.7 ASRC. Clock recovery driven by smoothed fill instead of the §5.6 timestamp DLLs. Trim outside ±500/±2000 ppm or the wrong sign convention. Gain jumps without the 5 ms ramp. Missing or misplaced sanitization (NaN/Inf → 0, clamp ±4.0, on the network thread before the ASRC). FTZ/DAZ not set on DSP threads. Concealment steeper than TH-14. Any TH threshold failed or not tested. |
| **Networking** | Datagrams over 1400 B. Non-wrapping `seq`/`frame_index` comparison. Control frames read without the 4 KiB cap, or allocation before the length check. Sockets not bound to `bind_ip`. A missing `session_id`, source-IP or `stream_epoch` check. Nonzero reserved or flag bits accepted. Reordering, or zero-filling across a gap > 50 ms instead of a reset. |
| **Rust & `unsafe` FFI** | Unchecked COM/CoreAudio/PipeWire error codes. Dangling pointers across callbacks. Missing `Drop` cleanup for OS handles or MMCSS. `unwrap()`/`expect()` on network, config or device input. A panic that can unwind across an FFI callback. An `unsafe` block without a safety comment. |
| **Operational resilience** | Server crash or hang when the output device disappears. A client that hangs permanently after a server restart. A WASAPI loopback stall on silence, or a timer-clocked fallback added. Slots not freed after the 3 s stall or heartbeat loss. Allocation on format change or reconnect. |
| **Security (trust model §1.3)** | Predictable or zero `session_id`. Unbounded pre-hello connections. A missing read deadline. An HTTP API reachable off-host or missing the Host/Origin checks. |

---

## 9. Recommended Crates (starting point)

* **CLI and config:** `clap` (derive), `serde`, `toml`; `ctrlc` for the Ctrl-C handler.
* **State file:** `libc`, Unix only, for the `O_NONBLOCK` constant of the
  state file's open (§5.6.5); no `unsafe`.
* **Control plane:** `serde_json`; `uuid` (v4); `getrandom` for
  `session_id`.
* **Networking:** `std::net` and `socket2` (DSCP, buffer sizes, bind).
  Blocking threads are used on the UDP hot path. `tokio` is allowed only
  for the TCP control plane and the M5 HTTP API.
* **Lock-free queues:** `rtrb` (preferred) or `ringbuf`.
* **Resampling:** a custom polyphase windowed-sinc resampler (§5.7). Spike
  S4 rejected `rubato`.
* **Logging:** `tracing` and `tracing-subscriber`, never on audio threads.
* **OS audio:** Windows: `windows`. Linux: `pipewire` (`pipewire-rs`),
  linked dynamically. macOS: `objc2` / `coreaudio-sys`, or a minimal C or
  Swift shim, per spike S2.
* **Discovery (M5):** `mdns-sd`.
* **Testing:** seeded in-test PRNG loops (SplitMix64; no property-test
  dependency), `cargo-fuzz`, `loom` (slot state machine).

---

## Appendix A. Amendment traceability (PLAN §6)

| # | Amendment | Implemented in |
| :--- | :--- | :--- |
| 1 | Latency headline "adds ≤ N ms" with N from S1 (N = 40 ms, computed; confirmed, tightened or revised by the M2 latency tool); adaptive target; no fixed default | §1.2 goal 2; §3.3 `target_latency_ms`; §5.6.4; §7 M2 |
| 2 | Lossless uncompressed transport, exact on the wire only | §1.2 goal 1 |
| 3 | Timestamp-based clock recovery: two DLLs, common instant, ±500/±2000 ppm, slew, sign | §5.6; TH-5 to TH-9 |
| 4 | Header `frame_index` and `stream_epoch` instead of `sample_rate`; even split | §4.B.1, §4.B.4, §4.B.5, §4.B.6 |
| 5 | No silence gate or silence heartbeats; render keepalive only; no timer fallback | §3.3 (no `silence_gate_db`); §4.B.2; §4.B.4; §6.2 |
| 6 | Polyphase windowed-sinc, Kaiser, ~64 taps, cutoff scaling; rubato vs custom decided by S4 (custom) | §5.5.1 (`H`); §5.7; §9 |
| 7 | Stream ingest component; PLC in the consumer at a low watermark; 50 ms stall fade, 3 s slot free | §5.3.4; §5.4; §5.5 |
| 8 | Pre-allocated slots at max rate × channels; generation state machine | §4.C; §5.3 |
| 9 | Sanitize at ingest on the network thread (NaN/Inf → 0, clamp ±4.0); FTZ/DAZ | §5.2; §5.4 step 6 |
| 10 | Sample-peak, stereo-linked, zero look-ahead limiter with ~100 ms release and a hard clamp | §5.9 |
| 11 | RT wording: no allocation, no locks, no unbounded blocking; callbacks push only; elevated network thread | §5.1; §8 |
| 12 | Windows output in the device mix format; FormatUpdate on device changes; DSCP best effort | §4.D; §5.10; §6.1; §6.2 |
| 13 | PipeWire `node.latency` ≈ 128/rate; timer-clocked 1024 quantum; dynamic libpipewire | §6.3 |
| 14 | macOS usage string, `__info_plist` or bundle, ad-hoc signing, TCC-zeros detection, S2 decides | §1.2 goal 5; §6.4 |
| 15 | Trusted-LAN threat model, random `session_id`, `client_id` bounds, source IP, 4 KiB cap, timeouts, pre-hello cap, HTTP Host/Origin, PSK post-1.0 | §1.3; §4.A.4; §4.A.6; §5.4 step 1; §7 M5 |
| 16 | Integration tests in `crates/lanmixer/tests/` | §2; §7 M1 |

Numeric thresholds: §5.11 (TH-1 to TH-16), used in §7.

## Appendix B. Open items

| ID | Item | Decided by |
| :--- | :--- | :--- |
| OI-1 | Latency headline N (§1.2, §7 M2) | Decided (computed, 40 ms; human decision 2026-12-04, story `29fca1`) from S1 (`f69926` on hw:win-a, `9ccfe2` on hw:win-c) with the §5.5.1 and §5.6.4 formulas; derivation and assumptions in §1.2. The M2 latency tool (`1a0079`) and the soak (`7793e1`) confirm, tighten or revise it |
| OI-2 | WASAPI engine periods of A's DAC and C's endpoint; loopback chunk size with and without the keepalive; volume/mute effect; callback jitter (§6.1, §6.2) | Closed: measured on A (`f69926`) and C (`9ccfe2`); values are per-device, not guarantees. A's DAC: engine period min 336, default 480 frames; C: fixed at 480. Loopback packets follow the keepalive-on minimum period (336 on A, 480 on C); without the keepalive an idle endpoint stalls. Loopback on C is captured before endpoint volume and mute (one endpoint, possibly device-dependent). Wake jitter and timeouts in §6.1. The render minimum period is used only when the endpoint consumes at its nominal rate there (the consumption check of §6.1, story `e96666`) |
| OI-3 | Render timestamp source for the render DLL (§5.6.2) | Decided by S1 (`f69926` on hw:win-a, `9ccfe2` on hw:win-c; human decision 2026-12-04, revised after Gate 2 of `29fca1`): the render timestamp is the wake-up time; OS-reported device positions are not mixed in (§5.6.2, §4.D). Wake-up residual rms A 115.3 / 124.5 µs (B = 336 / 480), C 48.6 µs; p99 0.35–0.40 ms on A and 0.16–0.18 ms on C, unloaded, within S4's ≤ 1 ms p99. `IAudioClock::GetPosition` (A 41.0 / 82.3 µs, C 22.3 µs) is an option for `9e27ae` that would need a separate design, because feeding it into the fill removes the first-order cancellation of render-wake jitter. S4 (`f5826f`) finding: render-timestamp jitter must stay below the render period; ≤ 1 ms p99 costs little |
| OI-4 | DLL bandwidths and coefficients (§5.6.2) | Decided by S4 (`f5826f`): 0.05 Hz, ζ 0.7, least-squares start-up, 0.5 ms burst merge, min-delay prefilter (min(16 bursts, 0.1 s)) on both DLLs |
| OI-5 | PI gains, lock criterion, acquisition → tracking switch, slew-limit values (§5.6.3) | Decided by S4 (`f5826f`): acquisition 1 Hz / ζ 0.8; tracking design 0.065 Hz / ζ 1.2 with a 1 s error low-pass (measured 0.085 Hz, ζ 0.91); slew 20000 / 8 ppm/s; lock on \|e\| ≤ 0.01 ms and DLL rate s.e. ≤ 2.5 ppm; direct switch to the DLL rate ratio at lock |
| OI-6 | `rubato` vs custom; phases, Kaiser β, transition band, tap count, look-ahead `H` (§5.5.1, §5.7) | Decided by S4 (`f5826f`): custom; N = 64, L = 256, β and cutoff per §5.7 (β 14.47 at 48 kHz, 9.34 at 44.1 kHz), H = ceil(N·max(1, fs_in/fs_out)/2) = 32 for fs_in ≤ fs_out |
| OI-7 | macOS packaging (single binary with `__info_plist` vs `.app`), signing, TCC behavior, denial detection, tap format (§6.4) | `TBD (spike S2)` |
| OI-8 | PipeWire delivered quantum with `node.latency`, graph rate, suspend behavior, restart behavior (§6.3) | `TBD (spike S3)` |
| OI-9 | mDNS record format | Placeholder (story `e3cfe2`, M5) |
| OI-10 | HTTP/WS API schema | Placeholder (story `15cc70`, M5) |
| OI-11 | PSK/HMAC authentication | Placeholder (story `fe8f85`, post-1.0) |

### B.1 Provisional values

These are *provisional*: chosen by this document, not by PLAN or Gate 1,
and not yet raised as questions. Each one can change only through a SPEC
update.

| Item | Value | Section |
| :--- | :--- | :--- |
| Adaptive target cap on `plan_ms` | 100 ms | §5.6.4 |
| Connections in AwaitHello at once | 4 | §4.A.6 |
| Closing connections kept at once | 64 | §4.A.6 |
| Limiter knee width | 4 dB | §5.9 |
| Limiter release snap threshold | 1e-6 dB | §5.9 |
| Bus sample bound before master gain | ±32768 | §5.9 |
| Strip command quantisation | gain 0.01 dB; pan 1/32767 | §5.3.2 |
| Slot ring capacity | 57,600 frames (300 ms at 192 kHz, about 461 KB per slot) | §5.3.1 |
| Slot event queue capacity | 256 entries | §5.3.1 |
| `client_hello.capture_block_frames` (the hint of the burst estimate) | u32, ≥ 1 (the human ruled on 2026-12-01 that 0 is rejected with `bad_format`); the hint is capped at 50 ms in §5.6.4 | §4.A.3, §4.A.5, §5.6.4 |
| `ping.last_rtt_us` | optional u64 | §4.A.3 |
| macOS TCC-denial behavior | log, single EOS, keep session, recheck every 5 s | §6.4 (pending S2) |
| Client capture re-init schedule and log rule (story `fc1f21` D9) | fault poll ≤ 50 ms; re-open at once, 1 s after the first failure, then every 5 s, every error retried, the session kept; a failed attempt is logged when its text differs from the previous attempt's, else at most once per 60 s, and at most 5 such lines in any 60 s window (`REOPEN_LOG_BURST`, story `e28dc3`), with the attempts since the last line (the `06af49` rule, which the server's output device follows too); the 1 s retry covers a re-open that races the engine's reconfiguration after `AUDCLNT_E_DEVICE_INVALIDATED` | §6.2, §4.C |
| Re-buffer request (**PROVISIONAL**; story `c11f29` D4, replacing the predicate `aa635f` validated; second cause story `709261`; third cause story `dcf2fb`; fourth cause story `d0e2a9`) | The clock requests a re-buffer after the first lock for either of two causes: the *refill* request, only in Concealing, when `target_frames − setpoint_frames ≥ round(fs_in / 1000)` (the 1 ms *refill threshold*); and the *fill bound* (row below), in Streaming or Concealing. Before the first lock, for either of two: the *pre-lock refill* (row "Pre-lock refill" below), only in Concealing; and the *pre-lock backlog bound* (row "Pre-lock backlog bound" below; fourth cause, story `d0e2a9`), only in Streaming. Never in Priming, Stalled or Idle. The PLC applies it when no final segment is pending, and its handling in both states is unchanged (D12). Before `c11f29`: after the first lock, on a target rise, in Streaming if and only if `fill − burst_frames < W_low`, in Concealing on every rise. **`c11f29` (20 seeds, both drifts):** loss-free matrix 0 re-buffers and 0 re-acquires (1600 runs); burst-step exactly one re-buffer (from Concealing) in 20 of 20; "A trace" and "random holds" one re-buffer each, in the first cluster, and none after it (80 runs); "capped" at most one, in the first cluster (40 runs) | §5.5.2 |
| Fill bound (**PROVISIONAL**; story `709261`) | After the first lock, `|e_f| > FILL_BOUND_MS` = 10 ms held for `FILL_BOUND_HOLD_S` = 0.5 s of loop updates requests a re-buffer (a re-prime) in Streaming or Concealing, at most one per `FILL_REPRIME_SPACING_S` = 10 s of render time per generation (§5.6.3). Basis: the human's answer "by size" (`a00397` Q1) and a model of the tracking loop (§5.6.3 table). **`709261`, unit (closed-loop rig, +100 ppm):** first request 2.30 s after a ±12 ms step, 1.19 s (±20 ms), 0.72 s (+50 ms), 0.56 s (±150 ms), 0.53 s (±300 ms), 0.51 s (+1000 ms); none in 60 s after ±0.93, ±5 or ±9 ms; second request 10.01 s after the block that applied the first with the error held. **`clock_sim` (20 seeds):** frames-lost stalls of 0.15, 0.3, 0.5 and 1 s at 48 kHz +100 ppm 480/480 and 0.3 s at 44.1 kHz and render 128 and 1024 (140 runs, all pass): exactly one re-buffer, 0.58 to 0.68 s after the stall ends; `e_f` within ±0.5 ms 0.58 to 0.69 s after it and ≤ 0.0059 ms from 5 s on; the true fill error 5 s after the stall within ±0.01 ms (before the rule +140 to +1000 ms, still +137 to +997 ms at the end of the run, `|δ|` up to 339 ppm); largest `|δ|` 105.2 ppm, never at a clamp; `|δ − d|` ≤ 2.00 ppm from 15 s on; no underrun, re-acquire or late Concealing entry. The 2 s frames-lost stall (overruns the ring) stays at 0 re-buffers. Every other `clock_sim` table, the default sets and the `pipeline_sim` release set are identical to the base. Largest `|e_f|` after the first lock in the base, over every asserted run outside the frames-lost rows: 0.61 ms (pause/resume `RESET_STREAM`), except four irregular slow catch-ups (2 s uniform at 4900 and 5000 µs: 8.2 and 8.9 ms; at 8000 µs with or without 70 ms pauses: 68 to 74 ms), where it is one block long (0.01 s above 5 ms; the ring overrun restarts the timeline in the next block), so the 0.5 s hold never fills. **`pipeline_sim` (0.3 s frames lost, seeds 1 to 3):** one re-buffer 0.63 to 0.64 s after the stall, output below full gain for 574 frames (11.96 ms: fade-out, Priming block, fade-in) in each seed, TH-13, TH-14, `render_faults == 0`. **Machine A** (WASAPI, Realtek speakers, one local mock client; only the `lanmixer-wasapi-render` thread suspended, 3 runs × 0.30–0.31 s and 1.00–1.02 s): every suspension `rebuffers` +1, first seen in the 1 Hz telemetry 0.7 to 1.3 s after the resume, no `underrun`, `restarts`, `reacquires` or `render_faults`, fill − setpoint back in the band of the 30 s before (±0.15 ms) from 5 s after, `|δ|` ≤ 60 ppm. Without the rule (1 run each): a backlog of +288 ms and +978 ms, still +273 and +963 ms 60 s later with `δ` slewing to 488 ppm | §5.6.3, §5.5.2 |
| Pre-lock refill (**PROVISIONAL**; story `dcf2fb`) | Before the first lock, in Concealing, the clock requests a re-buffer when the loop has updated since the last Start of Streaming and `target_frames − fill_last ≥ round(PRELOCK_REFILL_MS × fs_in / 1000)`, `PRELOCK_REFILL_MS` = 5 ms, with `fill_last` the fill of the loop's last update (§5.5.2). Basis (Gate 1): with a steady period a hold with an excess of `x` ms over the period raises the pre-lock target by `x` plus the head's growth (`max(2, 1.5·x) − 2`) and underruns when `x` exceeds about 3 ms, so every hold that underruns raises the target by more than 5 ms (5.5 ms at `x` = 3), and a deficit below 5 ms is made up by the loop at its clamp in under 2.5 s. **Base (before the rule, R1):** over the full `clock_sim` set and the `pipeline_sim` release set, no run outside the hold cases has a Concealing entry before the first lock: 0 in the 1600 loss-free matrix runs, the event runs, the c11f29 hold runs, every render-stall run and the whole release set. The holds-only and PR #74 rows had 60 entries per 20 runs, all with a deficit of at least 5 ms (largest 37.70 ms), and the reconnect run's unseeded session 2 had 2 to 5 underruns in 15 of 40 runs (with the rule 1 underrun and 1 re-buffer). **`clock_sim` pre-lock hold run (20 seeds per case, before / after):** H1, H2, H4: `δ` at the clamp 17.4 to 19.6 s / at most 0.23 s, the first lock 20.9 to 23.1 s / at most 6.81 s, underruns 1 to 3 / 1; H3: 17.9 s / at most 9.50 s (the §5.6.4 residual in 6 seeds, bounded by 2.0 s plus the rises in Streaming after the last re-prime at 2 ms/s), lock 21.35 / 14.28 s; the end target unchanged. The rule-off runs of the simulation use `SlotClock::with_prelock_refill(false)`, a test seam that the server never calls. **`pipeline_sim` pre-lock chain (seeds 1 to 3, pauses 30 to 45 ms, before / after):** underruns 12 to 16 / 1, re-buffers 0 / 1, `δ` at the clamp 12.9 to 13.0 s / 1.7 to 2.7 s, the first lock 15.6 to 16.2 s / 11.9 to 15.6 s | §5.5.2, §5.6.3 |
| Pre-lock backlog bound (**PROVISIONAL**; story `d0e2a9`) | Before the first lock, in every block in which the loop updates, `over` grows by `T_block` while the PI error `e > FILL_BOUND_MS` (10 ms) **and** `ring_excess = W − (R + φ) − target_frames > PRELOCK_RING_EXCESS_MS` = 5 ms, else it is 0; it is 0 at the lock block. The clock requests a re-buffer in Streaming when `over ≥ FILL_BOUND_HOLD_S` (0.5 s) and the shared `FILL_REPRIME_SPACING_S` allows it (§5.6.3). Basis (Gate 1): one-sided because a frames-lost backlog is a surplus and every pre-lock target rise a deficit; the ring must confirm the surplus so a fill reading above the ring (story `21ec31`) cannot re-prime; 5 ms is half the bound, for the arrival sawtooth. **Base (rule off, R2):** outside the frames-lost rows (155 scenarios, 37,411 runs: the full and default `clock_sim` sets, the 400-seed start-up set, the `pipeline_sim` release and default sets) no run held pre-lock `e > 10 ms` for 0.5 s, the rule's own hold never rose above 0, and the largest pre-lock fall of the target in one block was 0.000 ms. In the frames-lost rows every seed held, `e` up to 104 ms (115 ms), 289 to 297 ms (300 ms) and 489 ms (500 ms) with the ring excess within 4 ms of it. **`clock_sim` (8 asserted cases × 20 seeds, before / after):** `δ` at the clamp 54.7 to 58.7 s / at most 0.79 s (at most 0.56 s more than the no-stall run); the first lock 57.8 s or later (median) or none within 60 s / 4.98 to 6.24 s median, at most 7.26 s; re-buffers 0 / exactly 1, 0.549 to 0.640 s after the stall; the true fill error 5 s after the stall 96 to 481 ms / at most 0.039 ms; no underrun or Concealing entry either way; the target unchanged across the re-prime. Every other `clock_sim` table, the start-up set and the `pipeline_sim` release set are identical to the base. **`pipeline_sim` (300 ms at 1.0 s, seeds 1 to 3):** one re-buffer 0.61 s after the stall, 574 frames (11.96 ms) below full gain, no underrun, the first lock 4.94 to 5.72 s, TH-13, TH-14, `render_faults == 0`. Limits: a backlog under about 15 ms plus the sawtooth is worked off at the clamp (20 ms stall: about 5.3 s); a 50 to 99 ms stall re-primes on a low reading and keeps a surplus (99 ms: true fill error 10.6 to 11.2 ms 5 s after, 10.8 to 11.2 s at the clamp, against 46.3 to 46.5 s without the rule; Limits 3d); a short stall locks late (20 and 50 ms at 22.65 and 26.05 s median with or without the rule, 99 ms 28.11 s with it and 50.13 s without; story `259949`) | §5.6.3, §5.5.2 |
| Arrival DLL at a timeline start (validated by `aa635f`) | Shift by `−fd` only when the jump is known and plausible: `fd ≥ 0` and `\|fd − fd_exp\| ≤ r·(observed_burst_ms + 10 ms)/1000`. After `RESET_STREAM` or Idle, re-phase with a provisional phase (human decision 2026-12-01): the rate is kept, the phase comes from the first offered point and is overwritten by the first min-delay window's best point. This causes a one-off phase correction of about one point's delay (below 0.6 ms with probability 0.99 at the budget; not a hard maximum), worked off at the 8 ppm/s slew: model peak about +84 ppm and back within ±8 ppm after about 39 s at 0.6 ms (§5.6.2), with no onset clipping. Validated by `aa635f` with the §7 M1 pause/resume run. Re-initialise on a new session, epoch or format, a seq resync, or an implausible jump. Only the shift is simulated by S4; its single-point re-seed variant failed TH-15 (design note §6.7). **`aa635f` (closed loop, 20 seeds):** validated. 200 ms dropout: `Shift(9600)` in 20 of 20, TH-15 recovery ≤ 0.03 s, 0 re-acquires. Implausible jump (`frame_index += fs_in`): re-initialised in 20 of 20, TH-15 recovery ≤ 2.82 s, `|δ|` ≤ 0.35 of the clamp. `RESET_STREAM` and the resume after EOS: re-phased in 40 of 40; largest overwrite step 0.658 ms (peak `δ − d` +87.5 ppm, back within ±8 ppm after 41.6 s) | §5.6.2 |
| Post-re-phase window for TH-7 and TH-10 (**PROVISIONAL**, validated by story `aa635f`) | from the datagram that re-phases the arrival DLL until 60 s of PI updates after the first block that reads the DLL published by the overwrite; ends early only on an arrival-DLL re-initialisation, replaced by a new re-phase. TH-8, TH-9, TH-11 to TH-14 and the `reacquires`/`rebuffers`/`underrun` counts are not exempt. Derived from a deterministic model of the tracking loop (0.6 ms step: 39 s; 0.9 ms: 55 s), not from S4. Accepted for 0.1.0 by the human on 2026-12-01 (transient +84/−52 ppm for about 40 s at p99, about 106 ppm for 55 s at p99.9); a post-M1 story will hide the phase correction from the loop. `aa635f` asserts TH-7/TH-10 after the window in the ≥ 120 s pause/resume run (TH-16) and reports and stops if any seed is still outside at the window's end. **`aa635f` (40 pause/resume runs, 20 seeds per variant):** validated. The window ends at 85.1 s (`RESET_STREAM`) and 90.1 s (EOS); at its end `|δ − d|` ≤ 0.93 ppm and `|e_f|` ≤ 0.0031 ms; no TH-7 or TH-10 miss before the cut or after the window. Largest step 0.658 ms: +87.5 ppm, back within ±8 ppm after 41.6 s, `e_f` within ±0.5 ms after 7.0 s | §5.11, §7 M1, TH-16 |
| Render-line-step window for TH-10 in hardware soaks (**PROVISIONAL**; story `66ca91`, human decisions 2026-12-13, option (b); known limit until story `677d6e`) | A render line step is identified from the wake log alone (off-period wakes 0.5 ms or more off the period, grouped while each is within 10 s of the last; a phase move of 0.5 ms or more between the 5 s medians before and after; not a step with a late wake of 1.5 periods, a timeout, a wake of other than one period or padding 0 from 10 s before to 10 s after the group, a group longer than 60 s, or under 100 wakes in a median). Window from 2 s before the first off-period wake to 100 s after the last; inside it `|fill_ms − setpoint_ms|` ≤ 1.2 ms and the trim within 150 ppm of its median over the 60 s before the window; counters never excused. Reported and not excused, the soak stopping for a human decision: steps closer together than the window, more than 8 steps in any 60 min, a step above 1.5 ms. **Measured (`3e2d19`, Mesh Card, 336 frames):** 7 steps of +1 ms in 80 min, 12.3 to 15.5 min apart; clean step −0.76 to −0.83 / +0.89 to +0.94 ms, trim −120 to −124 / +103 to +108 / −72 to −78 / +40 to +51 ppm, within ±8 ppm 86 to 96 s after it; toggling steps −0.48 / −0.56 ms. **Simulated (`66ca91`, `clock_sim`, 20 seeds per case):** 1.0 ms step −0.80 / +0.92 ms, −122 / +106 / −76 / +44 ppm, 93 s; replays of the toggling steps −0.45 / −0.56 ms; worst over the one-group cases 0.93 ms, 125 ppm, 94.4 s after the last off-period wake (asserted with the window); steps 12 to 24 s apart, outside the rule, up to 2.16 ms, 164 ppm and 148 s (printed for `677d6e`). Offline check of the identification: exactly the seven measured steps on the `3e2d19` logs (11.1 min excluded in 75 min), none on the `c59652` Realtek log | §5.11, §5.6.2, §6.1, §7 M2, §7 M4 |
| Slow lock and settle at 44.1 kHz on 1 ms-frame USB DACs (**PROVISIONAL**; story `20b6ac`, human decision 2026-12-14; known limit until stories `d33276` and `d488bf`) | Known limit, not a threshold: TH-6 and the hardware settle rule (settle within 15 s) are not met at 44.1 kHz on a USB DAC whose 309-frame period wraps by 1 ms on 1 ms frames every 147 periods (one wake interval about 1 ms longer, 8.0 ms, every 1.02 s); cause not yet established (`d33276`, `d488bf`). **Measured (`20b6ac` rerun, A, Mesh Card, 2026-12-14):** acquisition at 44.1 kHz locks 25.0 to 26.0 s after first Streaming (render n#1, n#2 25.0 s, settle +24.2 / +21.2 s; capture L2, L3 26.0 s, settle +26.7 s), against 6.0 to 9.0 s at 48 kHz (b1, b3, L0); the last pre-lock target rise on the capture runs is at +5.7 / +7.7 s, so the criterion holds the lock about 19 to 21 s. Capture rate change 48 → 44.1 kHz from a clean pre-window: re-prime fill +0.50 / +0.63 ms above target, worked off at 8.00 ppm per 1 s line, settle +22.5 / +24.0 s (44.1 → 48 kHz: +0.04 ms, settle +0.8 s). A 48 kHz cold start with render-line steps during acquisition (one run, b2): lock about 24 to 30 s (inferred from the slew), settle +93.2 s. No counter moves after the first Streaming line; each capture rate change itself counts 1 underrun (and 0 to 8 wrong_epoch/lost and 2 duplicate datagrams) at the re-prime | §5.11, §5.6.3, §6.1 |
| Post-lock settle window for TH-7 (human decision 2026-12-01, story `64caf1`; validated by `aa635f`) | TH-7 peak and rms are judged from 5 s of render time after each lock switch (first lock, re-lock after a re-acquire, lock after a re-initialisation that starts in acquisition, that is a new session; an in-session re-initialisation resumes in tracking and opens none; a re-buffer is covered by the post-refill recovery window instead); inside, the peak bound is ±16 ppm. Cause: at the switch `δ = I = d̂`, so the error is that of the DLL rate estimate (sd 1.6 ppm, tails to 9.8 ppm, observed worst 11.6 ppm), back within ±8 ppm after at most 2.1 s. Fable analysis with the 5 s window: 0 of 32,000 runs fail; worst peak 5.89 ppm, ramp worst 8.46 ppm. Steady-state limits unchanged. **`aa635f` (1600 loss-free runs, 2 ms head):** validated. Worst settle-window peak 8.25 ppm (48 kHz +100 ppm, 1024/1024, seed 17); steady-state worst peak 5.39 ppm (ramp 4.66 ppm) and rms 1.71 ppm | §5.11, §5.6.3 |
| Resume in tracking after an arrival-DLL re-initialisation or re-phase within the session (validated by `aa635f`) | the last locked trim is kept, as for any re-prime; not simulated by S4. **`aa635f`:** validated. Resumes in tracking in all 40 pause/resume runs and all 20 jump (re-initialisation) runs, with 0 re-acquires and TH-8 holding across the resume | §5.6.3 |
| Carried-lateness dead-band `CARRY_DEADBAND_NS` (story `efd07a`) | 2 ms: lateness of the write index up to this adds nothing to a recorded interval; the 2 ms minimum head covers it, and a stream whose bursts stay within 2 ms of the line records its raw intervals exactly. **`efd07a`:** on-time 10 × 48-frame bursts and 128-frame datagrams record exactly their largest raw interval, a 23.5 ms hold released at once exactly 23.5 ms (unit tests); the C → A episode (intervals 15.25, 21.13, 14.37 ms; 20.8 ms late) records 28.75 ms after 10 s of on-time bursts; "consecutive holds" (40 runs) `observed_burst_ms` 28.71–29.43 ms, target 49.44–49.90 ms, no underrun after the first covered episode | §5.6.4 |
| Carried-lateness leak `LATE_LEAK` (`LATE_LEAK_PPM`, story `efd07a`) | 1000 ppm of each interval (the DLL rate bound): a sender clock up to 1000 ppm slow does not accumulate lateness. **`efd07a`:** a sender 900 ppm slow for 600 s of active time records at most its largest raw interval plus 0.05 ms (unit test) | §5.6.4 |
| Pause freeze (validated by `aa635f`) | while Idle, the `observed_burst_ms` window does not age and `target_frames`, `held` and the fall timer are not updated; not simulated by S4. **`aa635f`:** validated in 20 of 20 EOS runs: `target_frames`, and the burst word published by the EOS datagram and by the resume datagram, are identical. The word a render block loads can already include the next resumed burst's valid interval, which is not a pause | §5.6.4 |
| Burst-step run extras | at most one underrun, and tracking again within 15 s of the step (S4: one underrun, 3.5 s). `rebuffers == 1` and TH-9 are asserted in the `clock_sim` run, which models the ASRC and has no TH-14 check; TH-14 is normative, and is asserted across a re-buffer at renderer level (`crates/lanmixer-dsp/tests/render_continuity.rs`). **`aa635f` (20 seeds):** validated. At most one underrun after the step (16 seeds one, 4 seeds none), back in tracking 0.05–0.06 s after the step (the re-buffer resumes in tracking). TH-7 is asserted with the post-refill recovery window: inside it `δ − d` peaks at 10.39–12.58 ppm (bound ±16 ppm) and is back within ±8 ppm 8.2–9.7 s after the step (8.1–9.7 s into the window; worst-case margin to the window's 15 s is 5.3 s); after it the steady peak is ≤ 3.18 ppm and the rms ≤ 1.49 ppm. **`c11f29` (20 seeds):** one underrun after the step in 20 of 20 (the first long gap; it re-buffers from Concealing), exactly one re-buffer, back in tracking 0.05–0.10 s after the step, 0 re-acquires. The target rises from 26.3–26.9 ms to 44.8–45.7 ms (a 10 ms head on the 11.3 ms excess), then falls 20 s after the median has moved, to 37.6–38.0 ms; the run ends inside the setpoint-ramp window (`δ − d` 60.1–63.8 ppm, bound ±80 ppm). Settle peak ≤ 5.17 ppm, steady peak ≤ 1.74 ppm, rms ≤ 0.91 ppm | §7 M1 |
| Post-refill recovery window for TH-7 (**PROVISIONAL**, human decision 2026-12-01; validated by `aa635f`) | 15 s of render time from the first Streaming block in tracking after a re-buffer, and only then: ±16 ppm peak inside, not in the TH-7 rms; steady limits after it. The 5 s settle window for lock switches is unchanged. Measured (burst-step, 20 seeds): peak 10.39–12.58 ppm, back within ±8 ppm 8.1–9.7 s into the window, worst-case margin to 15 s 5.3 s | §5.11, §7 M1 |
| Loop-driven TH-2 (human decision 2026-12-02; story `2bacdb`) | With `ρ` driven by the locked clock loop, the 19 kHz THD+N limit (`thd_n_db_notch`, ±2 Hz) is −85 dB; the fixed-ratio ASRC limit stays −90 dB, and TH-1 and both close-in limits are unchanged. Measured (pipeline simulation, 20 seeds, 480/480): worst −89.12 dB at 44.1 kHz + 100 ppm → 48 kHz, seed 10. The run's `ρ` sequence equals `clock_sim`'s bit for bit; the ASRC driven alone with that `ρ` reproduces the analysis window bit for bit; the same ASRC at a fixed `ρ` gives −107.61 dB. The loss is the ASRC's response to the loop's δ wander (phase modulation) | §5.11 TH-2, §7 M1 |
| Render period bound for the ring fit | resolved by the 57,600-frame ring: the Streaming and Priming ring fits (§5.6.4) hold at every rate for a render period ≤ 40 ms (worst Priming occupancy 49,694 frames, margin 7,906). **Closed** (story `c2fa21`): the WAV sink enforces 40 ms (§3.3), and the render host rejects a device period above `floor(0.040 × fs_out)` frames at open and stays without a device (§6.1, story `5380bb`). The mixer also splits any callback into sub-blocks of at most `MIXER_MAX_BLOCK = 7680` frames (40 ms at 192 kHz), so a longer callback never makes a render fault | §5.6.4, §6.1 |
| Consumption check window (**PROVISIONAL**; stories `e96666`, `36d3c4`) | 200 ms (`PERIOD_CHECK_WINDOW`): the check ends at the first wake at or after the reference wake plus this. It adds about 0.2 s to the open of an endpoint whose minimum period is below its default, about 0.4 s when the fallback is taken. It applies to the server's render stream and to the client's loopback keepalive (story `36d3c4`) | §6.1, §6.2 |
| Consumption check bound (**PROVISIONAL**; stories `e96666`, `36d3c4`) | +10 % (`PERIOD_CHECK_FAST`): a stream that consumed more than 1.10 × `fs` × the measured span runs fast. Basis: the measured fault is +33.3 %. Over the 200 ms window the bound allows 20 ms of audio above `fs` × span. The count is quantized to ±1 period: the frames written equal what the device took between the reference wake and the last wake, which a device that takes whole packets, refilled only at wakes, can put up to one period (10 ms at 480 frames, 2.7 ms at 128) away from `fs` × span. So a false "fast" needs the device to take at least 20 ms minus one period (10 ms at 480, 17.3 ms at 128) more than its nominal rate explains, and costs only the longer period. A stale event signal at the reference wake would add one more period, so the event is cleared before each check and after its `Stop`; a missed fault needs the last wake about 40 ms late, and is found at the next open. It applies to the loopback keepalive too (story `36d3c4`) | §6.1, §6.2 |
| Notification reopen gap (**PROVISIONAL**; stories `e89c32`, `95f520`) | 100 ms (`NOTIFY_REOPEN_GAP`): the least time from the begin of one reopen attempt to the begin of one a device notification starts early, for the server's output device and the client's capture | §6.1, §6.2 |
| Output device (re)open | render DLL re-initialised at the new `fs_out`, which may differ; slots in Streaming or Concealing re-prime (an ordinary Priming, not one entered by a re-buffer: `R` kept, debt dropped, not counted as a re-buffer) so the aligned priming exit drops the stale backlog; every slot's loop restarts as for a session's first Streaming and counts as not yet locked; `target_frames` is kept and follows the pre-lock rule; not simulated by S4 | §5.6.2, §5.6.3 |
| DLL gain `k2 = K2·Δt` after a long gap (decided after story `aa635f`: no bound) | not bounded. One point after a gap of `Δt` moves the rate by `K2·Δt·(e/r)`: about 7 ppm per second of gap for a 0.3 ms error (70–200 ppm after a 10–30 s outage, review of `a24577`) and 14 ppm per second for 0.6 ms; at the 3 s stall release, about 20 ppm for a 0.3 ms error and 45 ppm for 0.6 ms. `aa635f` probed TH-15 with long outages, and none needs a bound on `Δt` in `k2` (largest rate step 25.7 ppm, TH-15 recovered within 0.03 s). **`aa635f` probe (20 seeds, no slot release):** after a shifted outage of 2.9, 10, 20 and 30 s the largest rate step was 2.1, 3.4, 11.4 and 25.7 ppm, the peak `|δ − d|` 4.7, 4.2, 9.3 and 16.2 ppm, and TH-15 recovered within 0.03 s (the stall re-primes through the aligned exit). A 30 s EOS pause re-phases instead, so it has no long-`Δt` step (peak 79 ppm from the phase overwrite, TH-15 within 3.0 s). Only the 2.9 s case is reachable with the 3 s stall release | §5.6.2, TH-15 |
| Render gap (**PROVISIONAL**; story `a00397`) | A render block 100 ms (`RENDER_GAP`) or more after the previous one: the render DLL keeps `r`, `n`, `T`, `σ_e²` and `S`, has no point, collects the catch-up without a loop step, ends it at the first point `S/2` or more after its predecessor, which opens a window of `min(16·S, 0.1 s)` with the best point so far as its reference; a point half a period less late than the reference (`CATCH_UP_RESTART_SPACINGS` = 0.5, story `9d75c4`) restarts the window and becomes the reference; a point `pause_len = max(0.5·W, 4.5·S)` or more after its predecessor (`CATCH_UP_PAUSE_WINDOWS` = 0.5, `CATCH_UP_PAUSE_SPACINGS` = 4.5, both **PROVISIONAL**, story `87c19f`) is the reference itself when it opens the window and restarts the open window as the reference, never closing it, but only if the best point has gained half a period since the last pause re-base (so a device that delivers its callbacks in bursts re-bases once, and any periodic pattern ends: uniform bursts of 5 to 32 at 64 to 1024 frames get a point again 0.03 to 0.30 s after the gap block, alternating 5 and 8 at 480 frames 0.31 s); a pause point the gain test refuses re-bases on credit if its predecessor is `0.05·S` or more off the best point at the last re-base the gain test allowed, at most once between two such re-bases (`CATCH_UP_PAUSE_CREDIT` = 1, `CATCH_UP_PAUSE_CREDIT_SPACINGS` = 0.05, both **PROVISIONAL**, story `7e8817`), so a second pause before the first is won back keeps the device line; a *drop point* (a point `1.5·S` or more after its predecessor, kept without a re-base; `CATCH_UP_DROP_SPACINGS` = 1.5, **PROVISIONAL**, story `3c5627`) followed by a point `S/2` to `1.5·S` later re-bases the open window as a pause point does, by the gain test or on the same credit, so a pause shorter than `pause_len` in a slow catch-up keeps the device line while a burst's back-to-back next callback does not re-base; a third such pause, or a second on the block where the first is won back exactly when the next block comes closer than `S/2`, closes the window on a late point; when the window closes, the best point since the gap sets the phase (no step); fewer than two points re-initialise. Limit: a catch-up with overdue blocks more than `W·S/(W + S/2)` apart (9.5 ms at a 10 ms period) is not seen. A second limit (story `3c5627`): a pause below `1.5·S` in a catch-up slower than about 0.91 of the period per block, a short pause near the slowest catch-up the window sees (the window is due at the drop point), and a third short pause before the best point has gained, close the window on a late point (`RenderDll` alone, `Ŷ − Y` 1 s after the true end −171 to −397 ms; in `clock_sim` 75 to 214 underruns and up to 3 fill-bound re-primes per failing run). **`3c5627` (drop re-base):** `RenderDll` alone, a pause shorter than `pause_len` in a slow catch-up went from −400 to −1058 ms 1 s after the true end (480-frame blocks at 9 ms with a 20 to 45 ms pause −400 to −403 ms, at 8 ms −734 and −746 ms, 128 at 1500 µs with a 20 ms pause −1058 ms) to a point again 0.040 to 0.110 s after it with `|Ŷ − Y|` ≤ 0.044 ms; burst devices pay up to +0.32 s (latest 0.56 s in a 1903-pattern probe of small bursts). `clock_sim` adds render 480 at 8000 µs with a 30 ms pause after 100 overdue blocks and render 128 at 1500 µs with a 20 ms pause after 300 (14 irregular cases × 20 seeds, 280 runs, all pass): before the rule 0 of 20 and 13 of 20 seeds passed (149 to 210 and up to 2315 underruns, up to 2 fill-bound re-primes), with it a point again 0.040 to 0.130 s after the true end, `|Ŷ − Y|` ≤ 0.0061 ms, largest `|e_f|` from 5 s on 0.110 ms, 0 re-buffers; every other `clock_sim` table and the `pipeline_sim` release-set log are unchanged. **`7e8817` (credit):** `RenderDll` alone, a second pause before the first is won back went from −400 to −1176 ms 1 s after the true end to a point again 0.043 to 0.110 s after it with `|Ŷ − Y|` ≤ 0.025 ms, and bursts of mixed size still get a point again 0.056 to 0.31 s after the gap block (uniform bursts with start jitter above `0.05·S` up to one pattern later, at most 0.36 s). `clock_sim` adds render 128 at 300 µs with 50 ms pauses after 200 and 210 overdue blocks and render 480 at 8000 µs with 70 ms pauses after 100 and 120 (12 irregular cases × 20 seeds, 240 runs, all pass): a point again 0.040 to 0.110 s after the true end, `|Ŷ − Y|` ≤ 0.0112 ms, largest `|e_f|` from 5 s on 0.079 ms; every other `clock_sim` table and the `pipeline_sim` log are unchanged. **`87c19f` (pauses of `pause_len` or more):** `RenderDll` alone (2 s stall), the Gate 2 probe rows of PR #118 and two predicted rows went from −407 to −1068 ms 1 s after the true end to a point again 0.043 to 0.100 s after it with `|Ŷ − Y|` ≤ 0.053 ms; `clock_sim` adds render 128 at 300 µs with 5 and 50 ms pauses and render 480 at 8000 µs with a 70 ms pause (10 irregular cases × 20 seeds, 200 runs, all pass), which before the rule failed 20 of 20 seeds each (`Ŷ` up to 795 and 750 ms behind) and after it get a point again 0.040 to 0.110 s after the true end with `|Ŷ − Y|` ≤ 0.0076 ms and largest `|e_f|` from 5 s on 0.058 ms. Every other `clock_sim` table and the `pipeline_sim` log are unchanged. **`a00397` (`clock_sim` "render stall", 20 seeds; 19 catch-up cases, 380 runs):** a point again 0.04 to 0.11 s after the catch-up ends; `|Ŷ − Y|` ≤ 0.015 ms from then on (0.007 ms before the stall; bound 0.25 ms); `e_f` within ±0.5 ms from the first Streaming block after the catch-up in every run (largest `|e_f|` from 5 s on 0.036 ms); `δ` never at a clamp (largest `|δ|` 115.4 ppm at +100 ppm drift), `|δ − d|` ≤ 4.32 ppm from 15 s on; 0 re-buffers, re-acquires and late Concealing entries (one underrun inside the catch-up in 37 runs of the 2 and 3 s stalls, which overrun the ring). Before the rule, a 2 s stall at 100 µs left `Ŷ` 333 to 351 ms behind 1 s after the catch-up and failed in 20 of 20 seeds. Frames lost (0.5 and 2 s): `|Ŷ − Y|` ≤ 0.005 ms against the moved line; the backlog of a 0.5 s stall stayed (+487 to +496 ms after 30 s); since story `709261` the fill bound re-primes it once. `pipeline_sim` (seeds 1 to 3): passes with TH-13, TH-14 and no render fault. **`9d75c4` (irregular catch-ups, the first 8 cases × 20 seeds, 160 runs):** all pass (a) to (e), TH-9 and TH-11 from the true end of the catch-up: a point again 0.08 to 0.11 s after it; `|Ŷ − Y|` ≤ 0.016 ms from then on; largest `|e_f|` from 5 s on 0.163 ms (2 s at 8000 µs; 0.037 ms in the other cases); `δ` never at a clamp (largest `|δ|` 147.1 ppm), `|δ − d|` ≤ 10.13 ppm from 15 s on; 0 re-buffers, re-acquires and late Concealing entries (one underrun inside the 8000 µs catch-up in one run); every existing `clock_sim` and `pipeline_sim` table is unchanged (`full_render_stall` 420 of 420). Before the restart (end test of `ddaf13b`), `Ŷ − Y` 1 s after the true end was −165 to −176 ms (2 s, 1000 µs + 6 ms pause), −629 to −641 ms (2 s, 2000 µs + 6 ms), −591 to −606 ms (3 s, 1000 µs + 6 ms) and down to −1268 ms (2 s uniform at 5000 µs, 13 of 20 seeds; the others had `S` just above 10 ms), and the 30 ms pause and 8000 µs cases failed too (−182 to −195 ms, −756 to −768 ms); the 4900 µs and 300 µs + 6 ms controls passed. `RenderDll` alone (unit test, 10 ms blocks at 48 kHz): −176, −637, −597 and −1263 ms in the four probe rows before, `|Ŷ − Y|` ≤ 0.055 ms after. Skeleton: one injected 2 s WAV-driver stall costs no gate (`two_clients_recover_after_a_render_stall`, 17 s from the stall to the gate on A) | §5.6.2, §7 M1 |
| DLL rate bound (human decision 2026-12-03; story `139eac`) | ±1000 ppm around the nominal rate, on both DLLs, applied after every loop step. Without it, the first least-squares step (`n = 2`, `k2 = 1/T`) between the unfiltered seed and a window best one spacing later moved the arrival rate by up to +1,240,964 ppm and the render rate by up to 262,306 ppm (loss-free matrix, seeds 1–400). In 118 of those 32,000 runs (117 at capture block 128) `Ŵ` ran ahead, the Priming exit skipped real fill and the slot entered Concealing in its first 1.75 s (2525 entries, all inside the warm-up; thinnest TH-11 margin +0.023 ms). A render-start sweep (offsets 0, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5 s × 80 cells × seeds 1–100) found 135 such runs at every capture size, and 6 TH-11 failures (worst −3.32 ms). **With the bound (`clock_sim_startup`):** 0 underruns, re-buffers, re-acquires and failing checks in the 32,000 runs and the 56,000 sweep runs; thinnest TH-11 margin 4.116 ms (sweep 4.227 ms). TH-6 worst 11.68 s (14.33 s before), TH-7 steady peak 8.46 ppm (ramp, unchanged), settle-window peak 8.85 ppm (11.62 ppm before). Over both runs a rate is last at the bound at most 0.38 s (arrival) and 0.72 s (render) after the start. Bounds of 300, 3000 and 10,000 ppm give the same zero-underrun result on 32,000 runs (10,000 ppm also on the sweep), so the value is set by the clock offsets it must pass, not by the simulation (which barely discriminates: the render-start sweep's TH-11 minimum falls to 3.556 ms at 10,000 ppm against 4.227 ms at 1000 ppm, weak evidence for the smaller bound): twice the tracking clamp per DLL, the acquisition clamp for their ratio | §5.6.2 |
| TH-6 lock time (measured; story `1b66e7`) | **Loss-free matrix, seeds 1–2000 (160,000 runs, `clock_sim_startup` `manual_lock_time_tail`, run on the tree of commit 8ef354c before its de-duplication of the probe list, which changes no number):** every run locks; median 4.224 s, p99 7.701 s, p99.9 8.792 s, worst 11.680 s (48k −30 ppm + 0.3 ppm/s, C1024 B480, seed 352, the same run as the 400-seed worst). 9 runs over 10 s, none over 12 s, 13.5 s or 15 s; 0 failing checks. The median grows with the capture block (about 3.1–3.7 s at C48 and C128, 3.9–4.9 s at C480, 4.7–6.4 s at C1024), and 8 of the 9 runs over 10 s are at C1024. **Cause (lock-criterion probe of the 10 slowest runs):** the lock statistic is in bounds by 9.0 s at the latest over all 160,000 runs (median 3.2 s over all runs; 7.0 s for the 9 runs over 10 s) and is not what delays these runs, except in part one run (44.1k, C1024 B1024, seed 423), where it was out until 9.0 s and the late rises at 8.77 and 8.83 s add only about the last 1.6 s. Each is held back by a late pre-lock rise of `target_frames` (a new maximum of the burst estimate, the last one 0.05–0.98 ms, between 7.8 and 10.0 s): the rise restarts the hold and the error average (§5.6.3), and `|ē|` then needs 1.0–2.3 s from the last rise to settle within 0.01 ms and hold there for 0.5 s (0 to 4 hold restarts per run; in one run (48k −100 ppm, C1024 B128, seed 175) the last restart is `|ē|` leaving the bound 1.0 s after a rise). No restart had a cause §5.6.3 does not give. The tail is the chance of a burst-estimate record late in acquisition, so a longer run is not expected to approach 15 s, but this is a measurement, not a bound | §5.6.3, §5.11 |
| Burst window (**PROVISIONAL**; human decision 2026-12-06, story `c11f29` D3) | 600 s of active time, 100 buckets of 6 s (an interval leaves 594 to 600 s after it was recorded); the hint still applies only until 10 s of active time exist. **`c11f29` "holds then quiet" (40 runs):** the target falls at 710.01–710.02 s for a last long interval at 90 s; target 10 min after the last hold 23.83–25.10 ms (bound 25.5 ms, a Gate 1 correction by the human on 2026-12-06: it was 25.0 ms, which −21 ppm seed 3 missed) | §5.6.4 |
| Largest head (**PROVISIONAL**; story `c11f29` D2) | 10 ms: `head_ms = ceil to 0.25 ms of min(max(2, 1.5 × excess_ms), 10)`; no burst-size-change rule (D1). **`c11f29`:** "A trace" target 44.21 ms in 40 of 40 runs, no underrun after the first cluster; lowest raw fill above `W_low` after 35 s 8.22 ms ("A trace") and 5.65 ms ("random holds", `G` up to 26 ms) | §5.6.4 |
| Fall condition (story `c11f29` D3) | `target_frames − required_frames > 2 × fresh` (was `2 × max(held, fresh)`), then the 20 s hold (unchanged) | §5.6.4 |
| Setpoint rate (**PROVISIONAL**; story `c11f29` D5) | The PI setpoint moves towards the target by at most 0.05 ms/s (`fs_in × 5·10⁻⁵` frames per second of blocks with a PI update); the loop never re-acquires after the first lock. **`c11f29` "holds then quiet" (40 runs):** a 20.4 ms fall ramps in 382–408 s, `δ − d` peaks at 59.6–62.2 ppm (bound ±80 ppm), `|e_f|` ≤ 0.172 ms against the setpoint (bound 0.5 ms), TH-8 at the 8 ppm/s slew limit (bound 10 ppm/s); the last 60 s meet the steady TH-7 limits | §5.6.3 |
| Setpoint-ramp window for TH-7 (**PROVISIONAL**; story `c11f29`) | while `setpoint_frames ≠ target_frames` and 30 s of render time after: `|δ − d| ≤ 80 ppm`, not in the TH-7 rms; TH-8 to TH-12 unchanged. Measured as in the setpoint-rate row; the burst-step run 60.1–63.8 ppm | §5.11 |
| `max_target_ms` (human decision 2026-12-06; story `c11f29` D7) | optional, 10.0–120.0 ms, not below `target_latency_ms`; the applied target is `min(uncapped, max(cap, period floor))`. **`c11f29` "capped" (30 ms, 40 runs):** applied target ≤ 30.00 ms in every block; underruns only in clusters with `G` ≥ 20.0 ms, each after the first cluster resumed by the debt-covered rule with TH-15 recovery ≤ 0.01 s and `|δ − d|` ≤ 1.5 ppm in the 30 s after it; one re-buffer (or none) per run, in the first cluster | §3.3, §5.6.4 |
| Burst memory (human decisions 2026-12-06; story `c11f29` D8, D9) | a fixed 64-entry table keyed by `client_name`, the last `observed_burst_ms` (≤ 50 ms) per name, updated about once a second and at session end, least recently updated entry without a live session replaced, no time expiry (an entry falls only through a session of that name with 600 s of active time, so shorter sessions keep at least their seed: accepted, story `ac9c71`), saved to the state file `burst-memory.toml` (at most 16 KiB read, saved at most every 10 s and at shutdown; story `9c2f1b`); applied at admission as the burst seed (one interval in the cleared window). **`c11f29` "reconnect" (40 runs):** with the seed (26.3 ms) session 2 has no underrun, re-buffer or re-acquire, locks in 3.0–5.6 s; without it 1 to 5 underruns. The seeded pre-lock target is 47.02 ms (`required_frames` 1777 + the 10 ms head), inside the run's band of 46.5–47.5 ms (a Gate 1 correction by the human on 2026-12-06: the earlier 43.5–45.5 ms band was the A trace's, while 47.02 ms is the D9 arithmetic for the 26.3 ms seed) | §5.6.5 |
| "No output gap" run (**PROVISIONAL** bound; story `c11f29`) | at most one concealment gap before t = 35 s, shorter than 100 ms. **`c11f29` (seed 1, +21 ppm):** one gap of 36.96 ms at 30.01 s (the first hold's underrun and the re-buffer), none after; TH-14 level step ≤ 1/F; `render_faults == 0` | §7 M1 |
| Held period floor of the cap (**PROVISIONAL**; story `c11f29` Gate 2) | the `max_target_ms` cap uses a period floor that rises at once and falls only past `round(fs_in / 1000)` frames (1 ms), reset on a new generation or `fs_in` change. **`c11f29` "capped 20 ms (below the floor)" (A trace, `max_target_ms = 20`, ±21 ppm, 20 seeds):** applied target 22.71–22.79 ms (the held floor), 1 to 3 target changes after the first Primed block, lock 3.13–5.77 s in 40 of 40 (TH-6: 15 s) | §5.6.4 |
| Downmix of speakers outside the Q4 ruling (**PROVISIONAL**; story `04d651`, fc1f21 D7) | FLC, TFL, TBL at 0.7071 to the left; FRC, TFR, TBR at 0.7071 to the right; BC, TC, TFC, TBC at 0.5 to both sides; LFE and speakers above `SPEAKER_TOP_BACK_RIGHT` discarded; no normalization. Largest per-side gain sum: 7.1 (the ruled formula) 1 + 3k = 3.12 (+9.9 dB), 7.1.4 1 + 5k = 4.54 (+13.1 dB), every speaker of the formula 1 + 6k + 4·0.5 = 7.24 (+17.2 dB), with k = 0.7071; above 7.1, in-phase near-full-scale content can pass the server's ±4.0 ingest clamp. Open question Q1 of `04d651` | §4.C |

### B.2 Rulings on questions Q1–Q4 (`d28b0b`)

| Q | Ruling | Sections |
| :--- | :--- | :--- |
| Q1 | Packetizer splits each drained block into `ceil(n/P)` near-equal datagrams with no hold-back: accepted as written. | §4.B.6 |
| Q2 | Accepted: the `wav`/`mock` test backends and keys; `master_gain_db`; per-client `pan` with the unity-center balance law; IPv4 only; loopback-only `api_bind`. Also: `block_frames / sample_rate ≤ 40 ms`; OS support is a separate platform check, so the examples parse on every OS; the WAV sink finalizes its header on clean shutdown. | §3.2, §3.3, §3.6, §5.8 |
| Q3 | Accepted with changes: a session starts Idle-equivalent; stall timers arm on the first accepted datagram and re-arm on leaving Idle; `idle` is in the ingest tracking record; the network thread publishes `stalled_since` and the control thread performs the 3 s release (polling at ≤ 100 ms); no EOS marker at session start; the case-3 EOS marker is sent 3 times with the same `seq`; the "silent by 50 ms + 2 ms" claim is conditional; the low watermark does not apply to a known final segment. Goodbye reasons `name_in_use`, `protocol_error`, `replaced` and `shutdown` are accepted. | §4.A.3, §4.B.4, §5.3.4, §5.4, §5.5.1 |
| Q4 | Accepted: client downmix of >2 channels (side and back at 0.7071 each, no normalization), a 5 s retry for an unsupported rate. TCC behavior stays provisional pending S2, with one marker (3 copies) sent and the session kept up. | §4.C, §6.4 |
