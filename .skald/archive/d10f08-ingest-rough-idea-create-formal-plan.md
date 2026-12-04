---
title: "Ingest Rough Idea, Create Formal Plan"
status: "done"
rank: 10
tags: ["epic:m0-project", "release:0.1.0"]
blocked_by: []
assignee: "claude"
released: "0.1.0"
created_at: "2026-12-01T14:45:46Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

Ingest this rough idea, and create a plan to work this as a formal open source project hosted on GitHub. Refine the plan with Fable. For workers go ahead and spawn Opus and Sonnet agents. Adversarial review all merges to dev or release branch merges to main with Fable. Also review each feature with Fable prior to kicking off the work.

---

# `lanmixer` — Preliminary Project Plan & Implementation Specification

> **Purpose of this document:** Master architectural plan and technical contract for building `lanmixer` in Rust. Designed to be handed directly to an implementing AI tool milestone-by-milestone, with objective acceptance criteria and an adversarial review rubric for verifying every deliverable.

---

## 1. System Overview

`lanmixer` is a **single unified Rust executable** whose runtime behavior (`server` or `client`) is determined by a TOML configuration file (`lanmixer.toml`). It streams uncompressed, ultra-low-latency audio over a **10 GbE Ethernet LAN** from multiple heterogeneous machines into a single central Windows host connected to a USB DAC.

### Target Topology
| Node | OS | Role | Audio Subsystem |
| :--- | :--- | :--- | :--- |
| **Computer A** | Windows | **Server** (Always-on hub + mixer) | WASAPI Shared Mode (`IAudioClient3`) → **USB DAC → Speakers** |
| **Computer B** | macOS | **Client** | CoreAudio Process Tap (`AudioHardwareCreateProcessTap`, macOS 14.2+) |
| **Computer C** | Windows | **Client** | WASAPI Loopback Capture (`AUDCLNT_STREAMFLAGS_LOOPBACK`) |
| **Computer D** | Linux | **Client** | PipeWire Native Virtual Sink (`libpipewire`) |

### Core Engineering Goals
1. **Bit-perfect uncompressed transport:** Raw interleaved 32-bit float PCM (`f32` LE) over UDP—zero codec latency, zero lossy compression.
2. **Sub-10 ms end-to-end target latency** over 10 GbE (configurable via jitter buffer target).
3. **Glitch-free multi-clock operation:** Computer A's USB DAC is the sole master clock. Every client stream gets an independent lock-free jitter buffer and continuous Asynchronous Sample Rate Converter (ASRC) to absorb hardware crystal drift (±10–100 ppm) and sample-rate mismatches without audible clicks or pitch artifacts.
4. **Strict real-time safety:** Zero allocations, zero blocking locks, zero syscalls/logging on any real-time audio callback thread.
5. **Single binary simplicity:** One `lanmixer` binary built per OS, configured via `lanmixer.toml`, with CLI helpers (`--config`, `--list-devices`, `--validate-config`).

---

## 2. Cargo Workspace Architecture

```text
lanmixer/
├── Cargo.toml                         # Workspace manifest (Rust stable, edition 2024)
├── config/
│   ├── server.example.toml            # Annotated Computer A config template
│   └── client.example.toml            # Annotated Computer B/C/D config template
├── crates/
│   ├── lanmixer-protocol/             # Wire protocol (UDP header, TCP control msgs, mDNS)
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── packet.rs              # Zero-alloc UDP header encode/decode + seq math
│   │       ├── control.rs             # Length-prefixed JSON control plane messages
│   │       └── discovery.rs           # NIC-pinned mDNS advertise/browse
│   ├── lanmixer-dsp/                  # Pure, deterministic, no-I/O audio DSP & sync
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── ringbuf.rs             # Lock-free SPSC audio frame buffer wrapper
│   │       ├── clock.rs               # Filtered fill-level estimator + PI controller
│   │       ├── asrc.rs                # Continuous-ratio cubic Hermite / windowed-sinc resampler
│   │       ├── plc.rs                 # Packet loss concealment (short fade-out/in)
│   │       ├── channel.rs             # Per-client strip: smoothed gain, mute, pan, peak/RMS meter
│   │       └── limiter.rs             # Master bus summing + soft-knee true-peak limiter
│   ├── lanmixer-audio/                # Platform traits + OS backends + deterministic mock
│   │   └── src/
│   │       ├── lib.rs                 # AudioCapture / AudioPlayback / DeviceInfo traits
│   │       ├── mock.rs                # Synthetic oscillator / drift injector for tests
│   │       ├── win_playback.rs        # #[cfg(target_os = "windows")] WASAPI IAudioClient3 output
│   │       ├── win_capture.rs         # #[cfg(target_os = "windows")] WASAPI Loopback + keepalive
│   │       ├── macos_capture.rs       # #[cfg(target_os = "macos")] CoreAudio Process Tap
│   │       └── linux_capture.rs       # #[cfg(target_os = "linux")] PipeWire virtual sink
│   └── lanmixer/                      # Unified binary crate (server + client roles)
│       └── src/
│           ├── main.rs                # CLI parsing (clap), logging init, role dispatch
│           ├── config.rs              # TOML schema + validation (serde + toml)
│           ├── server/
│           │   ├── mod.rs             # Server orchestrator (control listener, UDP demux, DAC loop)
│           │   ├── mixer_state.rs     # Lock-free atomic commands/telemetry between threads
│           │   └── control_api.rs     # Local HTTP/WebSocket API + Windows tray UI (Milestone 5)
│           └── client/
│               └── mod.rs             # Client orchestrator (connect/reconnect, capture → UDP)
└── tests/
    └── integration_drift.rs           # End-to-end loopback + clock drift + packet loss tests
```

---

## 3. Unified Configuration Schema (`lanmixer.toml`)

The executable reads `--config <path>` (defaulting to `./lanmixer.toml` or OS config dir). Invalid or contradictory role fields must fail fast at startup with a clear error message.

### Server Example (Computer A — Windows + USB DAC)
```toml
role = "server"

[network]
bind_ip = "10.0.10.1"           # Pin strictly to the 10 GbE NIC IP (avoid 0.0.0.0 if multi-homed)
control_port = 55101            # TCP control channel
audio_port = 55100              # UDP audio ingestion port
mdns_enabled = true
dscp_ef = true                  # Mark outgoing control/audio sockets where supported

[server]
output_device = "USB DAC"       # Substring/exact match or "default"
target_latency_ms = 6.0         # Target jitter buffer fill per client (range: 2.0 - 50.0)
max_clients = 8
limiter_ceiling_db = -0.3       # Soft limiter ceiling before hitting Windows WASAPI mixer
api_bind = "127.0.0.1:55102"    # Local control API / tray UI backend

# Optional per-client saved defaults (matched by client_name)
[server.clients."mac-b"]
gain_db = 0.0
muted = false

[server.clients."win-c"]
gain_db = 0.0
muted = false

[server.clients."linux-d"]
gain_db = -3.0
muted = false
```

### Client Example (Computers B, C, D)
```toml
role = "client"

[network]
bind_ip = "10.0.10.2"           # Pin strictly to the 10 GbE NIC IP
server_addr = "10.0.10.1:55101" # Static IP:port OR "auto" for mDNS discovery
dscp_ef = true

[client]
name = "mac-b"                  # Human-readable stable identifier
packet_duration_ms = 1.0        # Target audio duration per UDP packet (1.0 or 2.0 ms)
capture_mode = "auto"           # "auto" | "process_tap" (mac) | "loopback" (win) | "pipewire_sink" (linux)
capture_device = "default"      # Device match (Windows loopback) or virtual sink name (Linux PipeWire)
mute_local_output = true        # macOS Process Tap: CATapMuteBehavior.mutedWhenTapped
silence_gate_db = -90.0         # Below threshold for >500ms sends lightweight SILENCE heartbeats
reconnect_backoff_ms = 500      # Exponential backoff cap: 5000ms
```

---

## 4. Network & Wire Protocol Specification

### A. Control Plane (TCP)
* **Framing:** `[u32 big-endian payload length][UTF-8 JSON payload]` (max message size capped at 64 KiB to prevent OOM DoS).
* **Message Types:**
  * `ClientHello`: `{ protocol_version: 1, client_uuid, client_name, os, sample_rate, channels, sample_format: "f32le", packet_frames }`
  * `ServerWelcome`: `{ protocol_version: 1, client_id: u16, session_id: u32, udp_port: u16, server_sample_rate: u32, heartbeat_interval_ms: u32 }`
  * `FormatUpdate`: `{ session_id: u32, sample_rate: u32, channels: u8, stream_epoch: u32 }`
  * `Ping` / `Pong`: `{ seq: u32, client_monotonic_us: u64 }` (every 1000 ms; 3 missed pongs triggers clean standby/disconnect).
  * `Goodbye`: `{ session_id: u32, reason: String }`

### B. Audio Data Plane (UDP)
* **Fixed 24-Byte Binary Header (Little-Endian, zero-allocation encode/decode):**

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | 2 B | `magic` | ASCII `"LM"` (`[0x4C, 0x4D]`) |
| `2` | 1 B | `version` | Protocol version (`1`) |
| `3` | 1 B | `flags` | Bit 0: `SILENCE`, Bit 1: `RESET_STREAM`, Bit 2: `END_OF_STREAM` |
| `4` | 2 B | `client_id` | Server-assigned active slot ID |
| `6` | 1 B | `channels` | Channel count (v1 supports `1` or `2`; reject invalid) |
| `7` | 1 B | `sample_format` | `0 = F32LE` (reject unknown formats) |
| `8` | 4 B | `session_id` | Rejects stale packets from prior sessions |
| `12` | 4 B | `seq` | Wrapping monotonic `u32` packet sequence number |
| `16` | 4 B | `sample_rate` | Stream sample rate in Hz (e.g., `48000`, `96000`) |
| `20` | 2 B | `frame_count` | Number of interleaved audio frames in payload |
| `22` | 2 B | `reserved` | Must be `0` |

* **Payload:** `frame_count * channels * 4` bytes of interleaved IEEE-754 `f32` LE PCM (for `SILENCE` flag, `frame_count` may be `0` with empty payload).
* **Strict MTU Invariant:** Total UDP datagram size (`24 + payload_bytes`) **MUST NOT exceed 1,400 bytes** so IP fragmentation never occurs on standard 1,500-byte Ethernet links.
  * *Math check:* At 48 kHz stereo `f32`, 1 ms = 48 frames = 384 B payload (408 B total). At 96 kHz stereo `f32`, 1 ms = 96 frames = 768 B payload (792 B total). At 192 kHz stereo `f32`, cap `frame_count` at `160` frames (1,280 B payload, 1,304 B total) and split larger capture callbacks into multiple packets.
* **Sequence Wraparound:** All sequence comparisons **must** use wrapping signed delta (`(incoming_seq.wrapping_sub(expected_seq)) as i32`), never raw `<` or `>`.

---

## 5. Real-Time Audio & DSP Invariants

These are **hard requirements** enforced during adversarial review:

1. **Audio Thread Purity (Server & Clients):**
   * **Forbidden inside audio callbacks:** Heap allocation (`Vec::push` growing capacity, `String`, `Box`, `format!`), blocking locks (`std::sync::Mutex`, `RwLock`), file/network I/O, `println!`/logging macros, or panicking index operations.
   * **Allowed:** Pre-allocated slices, lock-free SPSC ring buffers (`rtrb` or `ringbuf`), atomic loads/stores (`Ordering::Relaxed`/`Acquire`/`Release`), and bounded math.
   * Elevate audio threads via OS real-time APIs (Windows: MMCSS `AvSetMmThreadCharacteristicsW("Pro Audio")`).
2. **Independent Per-Client ASRC & PI Clock Controller:**
   * Each active client slot owns its own lock-free SPSC ring buffer and ASRC state.
   * Nominal resample ratio: `r_nom = client_sample_rate as f64 / dac_sample_rate as f64`.
   * Smoothed buffer fill level (EMA with ~0.5–1.0 s time constant to ignore sub-ms Ethernet jitter) drives a PI controller producing a drift trim `delta` clamped to `±0.005` (±5,000 ppm), yielding `r_eff = r_nom * (1.0 + delta)`.
   * Use continuous-ratio **4-point cubic Hermite (Catmull-Rom)** or **polyphase windowed-sinc** interpolation. Naive sample dropping/duplication is **rejected**.
   * Handle non-finite inputs: sanitize `NaN`/`Inf` samples from the wire to `0.0` before entering the summing bus so a single bad packet can never poison the IIR/limiter state!
3. **Click-Free Transitions & PLC:**
   * Volume and mute changes must ramp linearly over `5 ms` (no zipper noise).
   * Underrun / missing packet: ramp output to `0.0` over `2 ms` (PLC fade-out); on stream resumption, ramp back in over `2 ms`.
4. **Master Bus Soft Limiter:**
   * Sum all active clients in `f32`, apply master gain, then apply a transparent soft-knee limiter/saturator capped at `limiter_ceiling_db` (default `-0.3 dBFS`).

---

## 6. OS-Specific Audio Backend Requirements

| Platform & Role | Required Implementation Details & Edge Cases |
| :--- | :--- |
| **Windows Server (A)** | Use `IAudioClient3::InitializeSharedAudioStream` (event-driven, minimum/default low-latency period) with fallback to `IAudioClient`. Handle `AUDCLNT_E_DEVICE_INVALIDATED` (USB DAC unplugged/power-cycled or sample-rate changed in Windows Sound Settings) by draining clients silently and auto-reopening the DAC on a reconnect loop. |
| **Windows Client (C)** | Use WASAPI Loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`). **Must handle the WASAPI silence-stall quirk:** when no audio plays on C, loopback stops emitting packets; either run a silent `IAudioRenderClient` keepalive on the endpoint or emit periodic `SILENCE` UDP packets from a fallback timer so the server distinguishes silence from disconnect. Support selecting a virtual audio endpoint (e.g., VB-Cable) for speakerless operation. |
| **Linux Client (D)** | Use `pipewire-rs` to create a native **PipeWire Virtual Audio Sink** (default name `"lanmixer"`), requiring zero root privileges and no physical sound card. Handle PipeWire daemon restarts cleanly. |
| **macOS Client (B)** | Use **CoreAudio Process Tap API** (`AudioHardwareCreateProcessTap` + aggregate device, macOS 14.2+) with `CATapMuteBehavior.mutedWhenTapped` when `mute_local_output = true`. Isolate Objective-C/CoreAudio FFI into a tightly bounded, well-documented module. Document required `"System Audio Recording Only"` permission and `.app` bundle / signing considerations. |

---

## 7. Phased Implementation Milestones

Each milestone must compile cleanly (`cargo clippy -- -D warnings`, `cargo test`) and pass **Adversarial Review** before advancing to the next milestone.

### Milestone 1: Foundation, Protocol & Deterministic DSP Proof
* **Scope:**
  * Cargo workspace setup (`lanmixer-protocol`, `lanmixer-dsp`, `lanmixer-audio` traits + mock, `lanmixer` CLI + TOML config validation).
  * Complete UDP binary codec + TCP control message framing.
  * Complete DSP pipeline: lock-free ring buffer, PI-controlled ASRC, PLC, smoothed channel strip, master summing bus + limiter.
* **Mandatory Automated Tests:**
  * Packet encode/decode round-trips, fuzz/malformed-header rejection, `u32` sequence wraparound (`u32::MAX -> 0`), MTU cap enforcement.
  * **Synthetic Clock Drift Test:** Feed a 1 kHz sine wave at `48000 * 1.0001` Hz (+100 ppm drift) and `44100` Hz into a `48000` Hz sink for 60 simulated seconds; assert zero underruns/overruns after warm-up, stable buffer fill within ±15% of target, and THD+N / spectral cleanliness.
  * **Packet Loss & NaN Poisoning Test:** Drop 2% random packets and inject `f32::NAN` / `f32::INFINITY`; assert output remains finite and bounded within `[-1.0, 1.0]`.
* **Exit Gate:** Adversarial review of protocol, config, and DSP math/RT-safety.

### Milestone 2: Windows Server (A) + Windows Client (C) End-to-End
* **Scope:**
  * Implement `win_playback.rs` (WASAPI `IAudioClient3` event-driven output to USB DAC + `AUDCLNT_E_DEVICE_INVALIDATED` recovery + MMCSS Pro Audio priority).
  * Implement `win_capture.rs` (WASAPI Loopback + silence-stall mitigation).
  * Implement `--list-devices`, server runtime loop (TCP control + UDP demux + mixer slots), and client runtime loop (TCP handshake + UDP sender + auto-reconnect).
* **Verification:** Stream live audio from Computer C → Computer A over 10 GbE; verify audible quality, < 10 ms buffer stability over 1 hour, silence handling, and USB DAC unplug/replug recovery.
* **Exit Gate:** Adversarial review of Windows COM/WASAPI `unsafe` code, thread safety, socket options, and error recovery.

### Milestone 3: Linux Client (D) + Multi-Client Concurrent Mixing
* **Scope:**
  * Implement `linux_capture.rs` (PipeWire native virtual sink).
  * Validate concurrent streaming from **Computer C (Windows) + Computer D (Linux)** into Computer A simultaneously with mismatched sample rates (e.g., 44.1 kHz + 48 kHz → 96 kHz DAC).
  * Verify per-client gain/mute config, limiter activation when summing two 0 dBFS signals, and graceful client sleep/disconnect fade-out.
* **Exit Gate:** Adversarial review of PipeWire FFI/lifecycle and multi-slot concurrency on the server.

### Milestone 4: macOS Client (B) + Full 4-Machine Soak
* **Scope:**
  * Implement `macos_capture.rs` (CoreAudio Process Tap API with `mute_local_output`).
  * Document macOS permission setup & minimal launch agent (`launchd`), alongside `systemd --user` (Linux) and Windows Startup/Task Scheduler templates.
* **Verification:** All 3 clients (B + C + D) streaming simultaneously into Computer A + Computer A playing local Windows audio for an extended soak test (4+ hours) with zero buffer drift or audio glitches.
* **Exit Gate:** Adversarial review of macOS CoreAudio/ObjC FFI, memory safety, and sample-rate hot-switching.

### Milestone 5: Discovery, Control API & Daily-Driver UI
* **Scope:**
  * NIC-pinned mDNS discovery (`server_addr = "auto"`).
  * Local HTTP/WebSocket control & telemetry API on Computer A (`GET /status`, live peak meters, drift ppm, RTT, `POST /clients/{name}` for gain/mute, `POST /config/save`).
  * Lightweight Windows system tray icon + compact mixer UI (or embedded web dashboard) for real-time volume/mute/telemetry control.
* **Exit Gate:** Final security, resource-usage (idle CPU/RAM), and UX polish review.

---

## 8. Adversarial Review Protocol & Checklist

After the implementing AI finishes each milestone, share the diff/files (or workspace path) for adversarial review. Every submission will be audited against these **automatic rejection criteria**:

| Category | Automatic Rejection / Red Flags |
| :--- | :--- |
| **Real-Time Safety** | Any `Mutex`, `RwLock`, `Vec` reallocation, `String`/`format!`, logging, or syscall inside an audio callback thread. |
| **DSP & Clock Sync** | Dropping/duplicating samples instead of ASRC; unsmoothed gain jumps; missing `NaN`/`Inf` sanitization; PI controller oscillating or saturating; buffer fill drifting unbounded over time. |
| **Networking** | UDP packets exceeding 1,400 bytes; non-wrapping sequence number comparisons; unbounded TCP frame reads (OOM vector); failing to bind to configured `bind_ip` (leaking onto Wi-Fi); ignoring `session_id` on UDP packets. |
| **Rust & `unsafe` FFI** | Unchecked COM/CoreAudio/PipeWire error codes; dangling pointers across audio callbacks; missing `Drop` cleanup for OS handles/MMCSS; `unwrap()`/`expect()` on untrusted network or audio device inputs. |
| **Operational Resilience** | Server crashing when USB DAC disconnects; client hanging permanently if server restarts; WASAPI loopback stalling on silence and triggering reconnect loops. |

---

## 9. Recommended Crates (Starting Point)

* **CLI & Config:** `clap` (derive), `serde`, `toml`
* **Networking:** `std::net` + `socket2` (preferred over heavy async runtimes on the UDP audio hot path; `tokio` optional only for the TCP control plane & HTTP API)
* **Lock-Free Queues:** `rtrb` (or `ringbuf`)
* **Logging:** `tracing` + `tracing-subscriber` (strictly off the audio callback thread)
* **OS Audio:**
  * Windows: `windows` (official Microsoft Win32/WASAPI/MMCSS bindings)
  * Linux: `pipewire` (`pipewire-rs`)
  * macOS: `coreaudio-sys` / `objc2` (or minimal Swift/C static shim linked via `build.rs` for `CATapDescription`)
* **Discovery (M5):** `mdns-sd`

## [claude] 2026-12-01 14:57 UTC
Drafted docs/PLAN.md (branching, Skald facets, agent roles, 3 Fable review gates, spec amendments, work breakdown M0-M5). Fable adversarial refinement in progress.

## [claude] 2026-12-01 14:57 UTC · question
License: plan assumes MIT OR Apache-2.0 (Rust convention). Confirm or name another.

## [claude] 2026-12-01 14:57 UTC · question
After a clean Fable Gate-2 review + green CI, may the orchestrator merge PRs into dev itself, or does a human merge every PR? (release/* -> main assumed human-only.)

## [claude] 2026-12-01 14:57 UTC · question
Kickoff: once the plan is approved, should I immediately run Gate-1 Fable reviews on M0 stories and start workers, or wait for you to move stories to Ready?

## [claude] 2026-12-01 15:03 UTC · question
Approve the [D] spec amendments in docs/PLAN.md §6? (1) latency headline becomes 'adds <= N ms over local playback' with N from spike S1, adaptive buffer target; (4) UDP header swaps per-packet sample_rate for frame_index:u32 + stream_epoch:u8; (5) drop silence gate/SILENCE heartbeats in v1, WASAPI keepalive only; (6) polyphase windowed-sinc only, no Catmull-Rom. Story d28b0b (SPEC.md v1) waits on this.

## [claude] 2026-12-01 15:03 UTC · handoff
Plan v1 complete. docs/PLAN.md defines branching (merge-commits only, chore/skald grooming branches), Skald facets (epic/release/model/hw/lane), agent roles (Opus orchestrator+hard workers, Sonnet well-specified workers, Fable reviewer) and three Fable gates (pre-kickoff, every merge to dev, release->main). Fable adversarially reviewed the draft; its findings are folded into PLAN §6 (16 spec amendments + numeric thresholds) and the backlog: 46 stories across epics m0-project, spikes (S1-S4), m1-foundation (detailed acceptance criteria), m2..m5 (coarse, must split + pass Gate 1), post-1.0, all in Backlog with dependencies. skald check ok. Next: human answers Q1-Q4; then SPEC.md v1 (d28b0b) and repo hygiene (47cbe8) go through Gate 1.

## [steven] 2026-12-01 15:06 UTC · decision
Answers Q1 [claude] 2026-12-01 14:57 UTC · License: plan assumes MIT OR Apache-2.0 (Rust convention). Confirm or name another.
MIT license.

## [steven] 2026-12-01 15:06 UTC · decision
Answers Q2 [claude] 2026-12-01 14:57 UTC · After a clean Fable Gate-2 review + green CI, may the orchestrator merge PRs into dev itself, or does a human merge every PR? (release/* -> main assumed human-only.)
Orchestrator may merge PRs into dev and move stories to Done itself.

## [steven] 2026-12-01 15:06 UTC · decision
Answers Q3 [claude] 2026-12-01 14:57 UTC · Kickoff: once the plan is approved, should I immediately run Gate-1 Fable reviews on M0 stories and start workers, or wait for you to move stories to Ready?
Move all stories to Ready now.

## [steven] 2026-12-01 15:06 UTC · decision
Answers Q4 [claude] 2026-12-01 15:03 UTC · Approve the [D] spec amendments in docs/PLAN.md §6? (1) latency headline becomes 'adds <= N ms over local playback' with N from spike S1, adaptive buffer target; (4) UDP header swaps per-packet sample_rate for frame_index:u32 + stream_epoch:u8; (5) drop silence gate/SILENCE heartbeats in v1, WASAPI keepalive only; (6) polyphase windowed-sinc only, no Catmull-Rom. Story d28b0b (SPEC.md v1) waits on this.
All four [D] spec amendments approved.

## [claude] 2026-12-01 15:07 UTC
Per human: MIT LICENSE and .gitignore added; PLAN.md updated with decisions (orchestrator merges to dev and moves to Done; Gate 1 at claim time); all 46 stories moved to Ready.

## [claude] 2026-12-01 15:10 UTC
Gate 2 round 1 (Fable): CHANGES REQUIRED. Fixed B1 (stale pre-decision wording in PLAN.md and 16 coarse stories, 3c3e92 conditional) and B2 (added 2c441c deps to 8edbf8/f504a9/842a4d; 749c91 +7793e1). Also fixed non-blocking 1,4-12 (scoped *.wav, fuzz seeds, slew after lock, v0.1 release exclusion, 24cc33 deps, 6dedfe hw tags, d28b0b epoch/SILENCE reconciliation, PLAN wording). Accepted as-is: pre-plan commits lacking trailers and branch name feature/1 (predate plan).

## [fable] 2026-12-01 15:11 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Merging PR #1 into dev.
