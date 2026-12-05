---
title: "WASAPI loopback capture with IAudioClient3 keepalive"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-05T14:07:45Z"
---
## Requirements

Fast-path 0.2.0 scope (human decision 2026-12-04): the smallest client change that sends C's system audio. Absorbs c2320d (client wiring).

`client.capture_mode = "loopback"` captures the endpoint named by `client.capture_device` ("default" or a friendly-name substring) with event-driven WASAPI loopback, plus the mandatory silent IAudioClient3 render keepalive (SPEC §6.2: without it loopback stalls when nothing plays). Float mix format only, 1 or 2 channels at a rate the server accepts; refuse anything else with a clear error naming the format. The SPEC §4.C downmix of more than 2 channels and the 5 s retry on an unsupported rate are 0.2.1 (fc1f21). The callback pushes to the existing SPSC capture ring and wakes the sender, exactly like the mock source; hello carries the keepalive-on packet size as `capture_block_frames`. `capture_mode = "auto"` (the default, SPEC §3.3) resolves to loopback on Windows. CLI `capture_mode = "loopback"` runs end to end against the existing client runtime (handshake, sender, reconnect with backoff).

Out of scope (0.2.1): default-device change, capture re-init and FormatUpdate (SPEC §6.2; fc1f21), virtual-endpoint conveniences beyond name matching, `--list-devices`.

Inputs: SPEC §6.2 and the C report on 9ccfe2 (archived) and the context notes on this story from 29fca1. Computer C's pre-merge smoke is run by the human (as for S1).

## Acceptance

Design (Gate 1 decisions D1-D4, D7-D10, accepted by the human 2026-12-04; record any deviation as a decision note)
- [ ] `win_capture.rs` reuses 9e27ae's `win_common` and `wasapi_core` (COM guard, event, MMCSS, format parsing, endpoint selection, shared-render init, fault flag); no second copy of them; no new dependency or `windows` feature beyond what loopback needs; `cargo deny check` passes
- [ ] Every `unsafe` block has a `// SAFETY:` comment (packet pointer validity until `ReleaseBuffer`, length = frames x block align, alignment check before forming `&[f32]`); no `unsafe impl Send/Sync`; dsp and protocol untouched
- [ ] Capture thread and keepalive thread each do their own `CoInitializeEx(MTA)` / `CoUninitialize`, register MMCSS "Pro Audio" and revert it before exit, check every HRESULT, and carry an abort-on-panic guard
- [ ] Open: render endpoint by `client.capture_device` (same matching rule and listing error as `server.output_device`); loopback is shared mode, event-driven (`LOOPBACK | EVENTCALLBACK`), mix format, float32 only with a clear error otherwise; a rate outside SPEC §4.C is an error (exit 1; the 5 s retry is 0.2.1)
- [ ] Keepalive: a silent render stream on the same endpoint (IAudioClient3 minimum period, PERIODICITY_LOCKED and IAudioClient fallbacks as in 9e27ae), buffer kept full with `AUDCLNT_BUFFERFLAGS_SILENT`, running before the capture starts and stopped after the capture stops; if it fails at open the capture open fails; if it fails later the fault flag is set
- [ ] `format()` is the device rate with 1 or 2 channels; a mix format with more than 2 channels is downmixed per SPEC §4.C (mask-driven, LFE dropped, no normalization) into a scratch buffer allocated at open; `period_frames()` is the engine's current shared-mode period read after the keepalive is running (fallback: default device period in frames), and is what hello sends as `capture_block_frames`
- [ ] Capture loop: bounded wait; at each wake drain packets until `GetNextPacketSize` is 0, one callback per packet, timestamp `monotonic_ns()` at wake; a SILENT-flagged packet is delivered as zeros without reading the data pointer; DATA_DISCONTINUITY is counted only and never creates a gap or reset; a timeout sends nothing (no timer-clocked fallback); the callback is never called with an empty slice
- [ ] Audio-thread code does not allocate, lock, log or index with a possible panic; an error leaves the loop, stores the fault flag and is returned through `stop()`
- [ ] `stop()` and `Drop`: stop flag plus join for both threads (capture first, then keepalive), `IAudioClient::Stop` on both streams, MMCSS revert, handles closed, COM released; callback dropped on the caller's thread; idempotent
- [ ] Client wiring: `capture_mode = "loopback"`, and `"auto"` on Windows, build the WASAPI capture and run the existing client runtime; off Windows `"auto"`, `"process_tap"` and `"pipewire_sink"` keep the "not implemented" exit 1; a capture fault makes `run_role` stop the client, print an error naming `client.capture_device`, and exit 1

Tests in CI (windows-latest and ubuntu-latest; no audio endpoints)
- [ ] Unit tests for the downmix (stereo pass-through, mono, 5.1 back, 5.1 side, 7.1, no mask) and for packet handling (SILENT gives zeros, DISCONTINUITY gives no gap, short and long packets), with the per-packet path inside `assert_no_alloc`
- [ ] The capture-loop body runs against a fake device behind the trait: steady packets, several packets in one wake, timeout (no callback), device error (fault flag, loop exits, callback handed back), stop flag
- [ ] Windows only: opening a capture device name that cannot exist returns an error promptly; `client_role_without_a_capture_backend_exits_1` is replaced by per-OS tests that cannot start a real stream (Windows: a config with a nonexistent `capture_device` exits 1 naming `client.capture_device`; Linux: the example still exits 1 naming `client.capture_mode`)
- [ ] Existing client tests and the skeleton pass
- [ ] `cargo fmt --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked`; `cargo test --workspace --release --locked`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`; `cargo deny check`; all green locally on Windows and in CI on both OSes

Hardware
- [ ] On A first (orchestrator, cheap pre-check): the `#[ignore]` loopback tests pass (`cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw`): with nothing playing, packets keep arriving for 20 s (no stall), `period_frames` matches the packet size, `stop` returns, a second open succeeds
- [ ] On C (hw:win-c, human), step 1, local only: server on C with `output_backend = "wav"` and client with `capture_mode = "loopback"`, both on 127.0.0.1; play music 1 minute, pause 30 s, play again; the WAV contains the music, a silent stretch and the music again; client stats show `dropped_frames = 0` and no stream reset
- [ ] On C, step 2, against A's server (9e27ae build): music from C is heard on A's DAC for 10 minutes without dropouts or clicks; pausing and resuming on C needs no restart; server telemetry for C's slot after warm-up shows underrun, rebuffers, reacquires, render_faults, lost and late all 0; the hello shows `capture_block_frames = 480`; restarting the server, the client reconnects within the backoff cap; Ctrl-C on C exits 0
- [ ] Report pasted as a note with the docs/hw-report-template.md header (hw:win-c)

Handoff
- [ ] Story has a `## Changelog` section (user wording, with the limits: no default-device or format change handling, a capture error ends the client, C's own speakers keep playing unless muted)
- [ ] Handoff note: files changed, SAFETY inventory, deviations from SPEC §4.C / §6.2 (rate retry, device change), discovered work filed as stories; c2320d is closed in this story's Done commit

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

## [claude] 2026-12-05 14:07 UTC · decision
Gate 1 (Fable), decisions accepted by the human 2026-12-04 (AskUserQuestion in the orchestrator session: "accept all"; channels: "downmix now"; errors: "accept"):
- D1-D4 as in 9e27ae: `windows = "=0.101.0"`; FFI in lanmixer-audio (`win_capture.rs` beside `win_common.rs`), pure logic in `wasapi_core.rs` with no unsafe; one thread per stream does all its COM work; a fault flag ends the stream (on the client: exit 1 naming `client.capture_device`).
- D7: float32 mix format only; a mix format with more than 2 channels is downmixed per SPEC §4.C now (mask-driven, LFE dropped, no normalization).
- D8: the keepalive is a separate silent render stream on the same endpoint with its own thread, running before the capture starts and stopped after it (mandatory, SPEC §6.2).
- D9: packet handling: drain to GetNextPacketSize 0 at each wake, one callback per packet; SILENT gives zeros; DATA_DISCONTINUITY is counted only; a timeout sends nothing.
- D10: a device rate outside SPEC §4.C is an error (exit 1); the 5 s retry is 0.2.1.
Acceptance rewritten above. Stacked on feature/9e27ae/wasapi-playback (2d26bd8) while PR #88 merges; rebase or merge dev once it lands. c2320d closes in this story's Done commit.
