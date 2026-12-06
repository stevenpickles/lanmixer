---
title: "WASAPI loopback capture with IAudioClient3 keepalive"
status: "done"
rank: 30
tags: ["epic:m2-windows", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
assignee: "opus-worker"
released: "0.2.0"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T18:28:00Z"
---
## Requirements

Fast-path 0.2.0 scope (human decision 2026-12-04): the smallest client change that sends C's system audio. Absorbs c2320d (client wiring).

`client.capture_mode = "loopback"` captures the endpoint named by `client.capture_device` ("default" or a friendly-name substring) with event-driven WASAPI loopback, plus the mandatory silent IAudioClient3 render keepalive (SPEC §6.2: without it loopback stalls when nothing plays). Float mix format only, 1 or 2 channels at a rate the server accepts; refuse anything else with a clear error naming the format. The SPEC §4.C downmix of more than 2 channels and the 5 s retry on an unsupported rate are 0.2.1 (fc1f21). The callback pushes to the existing SPSC capture ring and wakes the sender, exactly like the mock source; hello carries the keepalive-on packet size as `capture_block_frames`. `capture_mode = "auto"` (the default, SPEC §3.3) resolves to loopback on Windows. CLI `capture_mode = "loopback"` runs end to end against the existing client runtime (handshake, sender, reconnect with backoff).

Out of scope (0.2.1): default-device change, capture re-init and FormatUpdate (SPEC §6.2; fc1f21), virtual-endpoint conveniences beyond name matching, `--list-devices`.

Inputs: SPEC §6.2 and the C report on 9ccfe2 (archived) and the context notes on this story from 29fca1. Computer C's pre-merge smoke is run by the human (as for S1).

## Acceptance

Design (Gate 1 decisions D1-D4, D7-D10, accepted by the human 2026-12-04; record any deviation as a decision note)
- [x] `win_capture.rs` reuses 9e27ae's `win_common` and `wasapi_core` (COM guard, event, MMCSS, format parsing, endpoint selection, shared-render init, fault flag); no second copy of them; no new dependency or `windows` feature beyond what loopback needs; `cargo deny check` passes
- [x] Every `unsafe` block has a `// SAFETY:` comment (packet pointer validity until `ReleaseBuffer`, length = frames x block align, alignment check before forming `&[f32]`); no `unsafe impl Send/Sync`; dsp and protocol untouched
- [x] Capture thread and keepalive thread each do their own `CoInitializeEx(MTA)` / `CoUninitialize`, register MMCSS "Pro Audio" and revert it before exit, check every HRESULT, and carry an abort-on-panic guard
- [x] Open: render endpoint by `client.capture_device` (same matching rule and listing error as `server.output_device`); loopback is shared mode, event-driven (`LOOPBACK | EVENTCALLBACK`), mix format, float32 only with a clear error otherwise; a rate outside SPEC §4.C is an error (exit 1; the 5 s retry is 0.2.1)
- [x] Keepalive: a silent render stream on the same endpoint (IAudioClient3 minimum period, PERIODICITY_LOCKED and IAudioClient fallbacks as in 9e27ae), buffer kept full with `AUDCLNT_BUFFERFLAGS_SILENT`, running before the capture starts and stopped after the capture stops; if it fails at open the capture open fails; if it fails later the fault flag is set
- [x] `format()` is the device rate with 1 or 2 channels; a mix format with more than 2 channels is downmixed per SPEC §4.C (mask-driven, LFE dropped, no normalization) into a scratch buffer allocated at open; `period_frames()` is the engine's current shared-mode period read after the keepalive is running (fallback: default device period in frames), and is what hello sends as `capture_block_frames`
- [x] Capture loop: bounded wait; at each wake drain packets until `GetNextPacketSize` is 0, one callback per packet, timestamp `monotonic_ns()` at wake; a SILENT-flagged packet is delivered as zeros without reading the data pointer; DATA_DISCONTINUITY is counted only and never creates a gap or reset; a timeout sends nothing (no timer-clocked fallback); the callback is never called with an empty slice
- [x] Audio-thread code does not allocate, lock, log or index with a possible panic; an error leaves the loop, stores the fault flag and is returned through `stop()`
- [x] `stop()` and `Drop`: stop flag plus join for both threads (capture first, then keepalive), `IAudioClient::Stop` on both streams, MMCSS revert, handles closed, COM released; callback dropped on the caller's thread; idempotent
- [x] Client wiring: `capture_mode = "loopback"`, and `"auto"` on Windows, build the WASAPI capture and run the existing client runtime; off Windows `"auto"`, `"process_tap"` and `"pipewire_sink"` keep the "not implemented" exit 1; a capture fault makes `run_role` stop the client, print an error naming `client.capture_device`, and exit 1

Tests in CI (windows-latest and ubuntu-latest; no audio endpoints)
- [x] Unit tests for the downmix (stereo pass-through, mono, 5.1 back, 5.1 side, 7.1, no mask) and for packet handling (SILENT gives zeros, DISCONTINUITY gives no gap, short and long packets), with the per-packet path inside `assert_no_alloc`
- [x] The capture-loop body runs against a fake device behind the trait: steady packets, several packets in one wake, timeout (no callback), device error (fault flag, loop exits, callback handed back), stop flag
- [x] Windows only: opening a capture device name that cannot exist returns an error promptly; `client_role_without_a_capture_backend_exits_1` is replaced by per-OS tests that cannot start a real stream (Windows: a config with a nonexistent `capture_device` exits 1 naming `client.capture_device`; Linux: the example still exits 1 naming `client.capture_mode`)
- [x] Existing client tests and the skeleton pass
- [x] `cargo fmt --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked`; `cargo test --workspace --release --locked`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`; `cargo deny check`; all green locally on Windows and in CI on both OSes

Hardware
- [x] On A first (orchestrator, cheap pre-check): the `#[ignore]` loopback tests pass (`cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw`): with nothing playing, packets keep arriving for 20 s (no stall), `period_frames` matches the packet size, `stop` returns, a second open succeeds
- [x] On C (hw:win-c, human), step 1, local only: server on C with `output_backend = "wav"` and client with `capture_mode = "loopback"`, both on 127.0.0.1; play music 1 minute, pause 30 s, play again; the WAV contains the music, a silent stretch and the music again; client stats show `dropped_frames = 0` and no stream reset (met by step 1b, agent-driven tone; see the decision note of 2026-12-06)
- [x] Moved to 0db8ac (human decision 2026-12-06). On C, step 2, against A's server (9e27ae build): music from C is heard on A's DAC for 10 minutes without dropouts or clicks; pausing and resuming on C needs no restart; server telemetry for C's slot after warm-up shows underrun, rebuffers, reacquires, render_faults, lost and late all 0; the hello shows `capture_block_frames = 480`; restarting the server, the client reconnects within the backoff cap; Ctrl-C on C exits 0
- [x] Report pasted as a note with the docs/hw-report-template.md header (hw:win-c)

Handoff
- [x] Story has a `## Changelog` section (user wording, with the limits: no default-device or format change handling, a capture error ends the client, C's own speakers keep playing unless muted)
- [x] Handoff note: files changed, SAFETY inventory, deviations from SPEC §4.C / §6.2 (rate retry, device change), discovered work filed as stories; c2320d is closed in this story's Done commit

## Changelog

Windows clients can now send their system audio: `capture_mode = "loopback"` (and `"auto"`, the default, on Windows) captures what plays on the render endpoint named by `capture_device` (`"default"` or part of its name), with a silent keepalive stream so capture never stalls when nothing plays. Limits in this release: the endpoint must use a 32-bit float format at a supported rate (more than two channels are downmixed to stereo); a change of default device or of the endpoint's format is not followed; a capture error ends the client with exit code 1; and the local speakers keep playing unless you mute them.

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

## [opus-worker] 2026-12-05 14:30 UTC · decision
Worker decisions where the acceptance and D1-D10 left a detail open (the reviewer may revisit):
- Downmix with more than 2 channels and no channel mask (mask 0): channels 0 and 1 are taken as front left and right and the rest are dropped, matching the render side's output mapping (9e27ae: "no mask" means FL/FR are channels 0 and 1). A mask with fewer bits than channels drops the extra channels. Speakers outside the SPEC §4.C formula (FLC, FRC, BC, the top speakers) are dropped like LFE. A 2-channel mix format is passed through whatever its mask.
- The coefficient is `std::f32::consts::FRAC_1_SQRT_2` (0.70710677) for SPEC's 0.7071 (clippy refuses the literal approximation).
- Each wake drains at most 256 packets (`MAX_PACKETS_PER_WAKE`), a safety bound against a device that never reports an empty queue; any rest is drained at the next wake. At 10 ms packets a wake drains 1 or 2.
- The loopback is initialized with a 100 ms buffer (`hnsBufferDuration` = 1 000 000), as the S1 probe measured on A and C (4800 frames on A).
- The mix format is read and checked on a probe client before the keepalive starts, and read again on the loopback client; if the two differ the open fails (UnsupportedFormat).
- A keepalive that cannot open is reported as `AudioError::Io` with the text "the silent keepalive render stream (SPEC §6.2) failed to open: <cause>", so the client's error names the keepalive.
- `run_role`'s run loop is factored into a private `run_client(params, capture, stop_flag, err)` so a unit test can drive it with a faulting capture.

## [opus-worker] 2026-12-05 14:30 UTC · handoff
Code and CI-level work done on feature/534d97/wasapi-loopback (stacked on 9e27ae, 2d26bd8). Story left in_progress.

Files changed
- `crates/lanmixer-audio/src/win_capture.rs` (was a stub): `WasapiCapture` (`open`, `open_info`, `discontinuities`, `AudioCapture` incl. `is_faulted`), `OpenInfo`, `KeepaliveInfo`, `OPEN_TIMEOUT`; capture thread `lanmixer-wasapi-loopback`, keepalive thread `lanmixer-wasapi-keepalive`; `LoopbackDevice` (CaptureDevice) and `KeepaliveDevice` (RenderDevice); one CI test and three `#[ignore]` hardware tests (`wasapi_hw_loopback_*`).
- `crates/lanmixer-audio/src/wasapi_core.rs` (no unsafe): `STREAM_RATES`, `classify_capture_format` (+ `CaptureFormatError`), `Downmix` (SPEC §4.C), `Packet`, `CaptureDevice`, `Converter` (scratch allocated at open), `capture_wake`, `run_capture_loop`, `MAX_PACKETS_PER_WAKE`; `capture_tests` (12 tests).
- `crates/lanmixer-audio/src/win_common.rs`: `endpoint_by_id` (new, 1 unsafe block), `activate` and `current_engine_period` made `pub(crate)`.
- `crates/lanmixer-audio/src/lib.rs`: `AudioCapture::is_faulted` (default false), stop() docs, unsafe-location wording.
- `crates/lanmixer/src/client/mod.rs`: `Backend`/`capture_backend` (mock; loopback for "loopback" and, on Windows, "auto"; otherwise "not implemented" exit 1), `open_loopback` (logs device, formats, capture_block_frames, keepalive init, MMCSS), `Client::capture_faulted`, private `run_client`; a capture fault prints `error: client.capture_device: capture failed: <error>` and exits 1.
- `crates/lanmixer/src/client/tests.rs`: `capture_mode_selects_the_backend_per_os`, `a_capture_fault_stops_the_client_with_exit_1_naming_the_device_key`.
- `crates/lanmixer/tests/config_cli.rs`: `client_role_without_a_capture_backend_exits_1` is now cfg(not(windows)); new cfg(windows) `client_loopback_unknown_device_exits_1_naming_the_key` ("loopback" and "auto").
- `docs/SPEC.md` §2 (file tree, unsafe location), `docs/PLAN.md` §6 item 17.
- No new dependency and no new `windows` feature (IAudioCaptureClient and the loopback flags are in Win32_Media_Audio; HSTRING/PCWSTR in windows::core).

SAFETY inventory (23 new blocks outside tests; clippy `undocumented_unsafe_blocks` is deny and passes)
win_common.rs (1): `IMMDeviceEnumerator::GetDevice` with an HSTRING that outlives the call.
win_capture.rs keepalive (10): `SetEventHandle` (event declared before `shared`; struct drops `shared` first), `GetService(IAudioRenderClient)`, `GetBufferSize`, prefill `GetBuffer`/`ReleaseBuffer(SILENT)` on the unstarted stream, `Start`, `Stop`, per wake `GetCurrentPadding`, `GetBuffer(frames)` (pointer unused), `ReleaseBuffer(frames, SILENT)`.
win_capture.rs loopback (12): `IAudioClient::Initialize(SHARED, LOOPBACK|EVENTCALLBACK, 100 ms, 0, mix format)`, `SetEventHandle` (event declared before the client; struct drops the client first), `GetService(IAudioCaptureClient)`, `GetBufferSize`, `GetDevicePeriod` (fallback only), `Start`, `Stop`, per wake `GetNextPacketSize`, `GetBuffer` (out pointers are live locals, positions not requested), the silent `ReleaseBuffer` on the null/misaligned/overflow error path, `slice::from_raw_parts(p, frames x channels)` (GetBuffer length = frames x nBlockAlign = frames x channels x 4 since the format rule checked block align; non-null and `is_aligned` checked; read-only; not used after the callback returns, before ReleaseBuffer), `ReleaseBuffer(frames)`.
Tests (2): `Start`/`Stop` in `wasapi_hw_loopback_per_wake_path_does_not_allocate`.
No `unsafe impl Send/Sync`. lanmixer-dsp and lanmixer-protocol untouched.
Results ignored on purpose: the silent `ReleaseBuffer` on the capture error path (the error that follows is reported), and the reused `CloseHandle`/`AvRevertMmThreadCharacteristics` in Drop. `IAudioClient::cast::<IAudioClient3>()` failing selects the documented GetDevicePeriod fallback. Every other HRESULT is checked. GetBuffer returning 0 frames (AUDCLNT_S_BUFFER_EMPTY) gives no callback and no ReleaseBuffer.

Order of operations (acceptance 5, 6, 9): capture thread selects the endpoint and checks the mix format on a probe client, then starts the keepalive thread and waits until its stream is started, then initializes the loopback and reads `GetCurrentSharedModeEnginePeriod` (the period sent as capture_block_frames). On exit: loop ends, loopback `Stop`, loopback released, MMCSS reverted, then keepalive stop flag + join (its `Stop`, release, MMCSS revert, CoUninitialize), then the capture thread's CoUninitialize; the callback returns through the join and is dropped on the stopping thread.

Deviations from SPEC §4.C / §6.2 (all per Gate 1)
- §4.C "retry the capture init every 5 s" on an unsupported rate: not implemented; an unsupported rate (or a non-float32 format) is an open error, exit 1 naming `client.capture_device` (D10; fc1f21, 0.2.1).
- §6.2 default-device change and capture format change: not followed (no IMMNotificationClient, no FormatUpdate); fc1f21. A device error during capture sets the fault flag and the client exits 1.
- Worker detail decisions (no-mask downmix, 256-packet bound, 100 ms buffer, keepalive error wording) are in the decision note.

Tests (all on A, Windows 11 build 26300, this worktree)
- `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo test --workspace --release --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` (also `-p lanmixer-audio --document-private-items`), `cargo deny check` (advisories, bans, licenses, sources ok): all green.
- Not verified locally: the Linux build, clippy and docs (no Linux target installed); CI will show them. Acceptance 15 stays open for CI.
- Unknown capture device: error in about 7 ms on A, listing the 4 render endpoints.

Hardware on A (hw:win-a, release build; music was probably playing on the default endpoint, so the "nothing playing" condition of acceptance 16 was not controlled)
- `LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture`: 6 passed (3 playback, 3 loopback).
- Loopback opened "Speakers (Mesh Card)" (default render endpoint), 48000 Hz, 2 ch float32 (EXTENSIBLE, mask 0x3), no downmix, period_frames 336 (= capture_block_frames on A), loopback buffer 4800 frames, MMCSS ok; keepalive IAudioClient3 at the minimum period (336), buffer 738, MMCSS ok.
- 20 s capture: 2858 callbacks, all exactly 336 frames, 960288 frames (20.006 s), 142-143 packets in every second, max interval between wakes 7.2-7.4 ms, 1 DATA_DISCONTINUITY (the first packet), stop 10-11 ms, second open ok. Open without start then drop: open 15 ms, drop < 1 s. 300 real-device wakes on the test thread allocation-free (100800 frames).
- Local smoke on A (127.0.0.1, server `output_backend = "wav"`, client `capture_mode = "loopback"`, `capture_device = "default"`, 40 s, music playing): client logged the open line above and `session ended datagrams_sent=40750 send_errors=0 dropped_frames=0`; server telemetry after warm-up (31 lines): underrun, rebuffers, reacquires, pending_overflow, render_faults, wrong_epoch, lost, late, duplicate, timeline_reset, overrun, event_overflow all 0; |fill - target| mean 0.011 ms, max 0.020 ms; delta_ppm 4.6..14.8; no WARN/ERROR; WAV finalized, music at -16..-26 dBFS RMS per second. Ctrl-Break to client then server: both exit 0.

Remaining: acceptance 15 (CI on both OSes), 16 (rerun on A with nothing playing, if the orchestrator wants the condition controlled), 17-19 (human on C), 21 (c2320d closes in the Done commit).
Discovered work: none filed. Note for the hardware command: `-- --ignored wasapi_hw` also runs the 9e27ae playback tests, which need `LANMIXER_HW_DAC`; `-- --ignored wasapi_hw_loopback` runs only the loopback ones (they use the default endpoint, or `LANMIXER_HW_LOOPBACK`).

## [claude] 2026-12-05 14:38 UTC · decision
Gate 2 (Fable) on PR #90 at 1c71089: APPROVE, no blockers. Orchestrator decisions (2026-12-05; the human may revisit):
- Applied: (1) should-fix, test `a_wake_drains_at_most_max_packets_and_the_next_wake_takes_the_rest` for the 256-packet bound; (2) OPEN_TIMEOUT and `open` docs say open waits up to twice OPEN_TIMEOUT; (3) mojibake in this story's notes fixed; (4) test `downmix_drops_speakers_outside_the_spec_formula` (6.1, BC dropped); (7) the capture-fault client test allows 10 s instead of 5 s.
- The worker's downmix decisions are accepted (no mask = channels 0 and 1; FLC, FRC, BC and top speakers dropped; 2 channels pass through). Finding 5 (a Start failure's message lacks `client.capture_device`) goes to fc1f21 as context, along with the 6.1 / wide 7.1 note. Finding 6 (`period_frames.max(1)`): not applied, unreachable in practice.
- Item 16 on A, run by the orchestrator with nothing playing: `LANMIXER_HW_LOOPBACK=Realtek cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw_loopback --nocapture` passed 3 of 3 on the idle Realtek endpoint (keepalive IAudioClient3 at 480): 2001 packets of 480 frames in 20.010 s, 99-101 per second, max gap 10.183 ms, 1 discontinuity (first packet), stop 19.5 ms, second open OK. Earlier on the Mesh Card (default, music possibly playing): 2858 packets of 336 frames, max gap 7.4 ms.
- No second Gate 2 round: the changes are tests, docs and story text only.

## [claude] 2026-12-06 14:46 UTC · context
Hardware report for 534d97 on C, condensed by the orchestrator from the C agent's c-report-534d97.md (sent over a cross-session message on 2026-12-06; the full report is kept on C at C:\lanmixer-smoke). Times are UTC; C's clock is about 1 s behind A's.

```
Machine (hw:* tag):     hw:win-c (step 2 also hw:win-a)
OS and build:           Windows 11 Pro 26H2, build 26300.9974
Audio device:           Speakers (3- SoundWire Speakers), default render endpoint, WASAPI loopback
Audio format:           48000 Hz, 2 ch, float32 (EXTENSIBLE, mask 0x3); capture block 480; buffer 4800; keepalive IAudioClient3 at 480
lanmixer commit:        7eab378 (feature/534d97/wasapi-loopback), cargo build --release --locked
Commands run:           agent-driven: Start-Process (hidden, stderr to log), stop by console Ctrl-Break; test signal 997 Hz sine at -20 dBFS via SoundPlayer
Duration:               step 1b 13:56:22-13:58:42; step 2 14:00:15-14:11:59
Telemetry:              step 1b: all counters 0, fill 26.04-26.09 / target 26.06 ms, delta_ppm within +/-7.4
                        step 2 (A server): underrun 1, rebuffers 4, reacquires 11 in session 1; lost/late/render_faults 0
Verdict:                step 1 (human, Tee-Object harness) FAIL; step 1b PASS; step 2 C side PASS, A side FAIL (moved to 0db8ac)
```

- Step 1 (human, music, `| Tee-Object` harness): the pipeline let PowerShell kill both processes on Ctrl-C (exit -1, WAV header not finalized). One underrun and rebuffer at 12:50:15.97 (C clock), during music, local only and off the 30 s grid; it did not recur in step 1b. Open finding.
- Step 1b (agents, tone 60 s, silence 30 s, tone 30 s): client and server exit 0; WAV header finalized; `session ended ... dropped_frames=0`; gap scan finds no zero run or discontinuity inside the tone; level bit-exact (-20.00 dBFS, L == R).
- Step 2 (C to A over the LAN, tone 600 s, silence 30 s, tone 60 s; A server on the Mesh Card): `capture_block_frames=480`; session 1 `dropped_frames=0 send_errors=0`; A server restart → `server goodbye`, reconnect in 517 ms (500 ms backoff), 556.7 ms of silence on A's recording; client exit 0. Session 2's `dropped_frames=20640` is audio discarded while disconnected (counter is cumulative across sessions).
- Step 2, A side: a loopback recording of the Mesh Card has dropouts of 17.7 ms at 14:01:43.0, 14:02:43.1, 14:04:13.4 and 24.7 ms at 14:08:43.1 (session 1), 3.7 ms at 14:11:21.3 and 17.7 ms at 14:11:38.2 (session 2). Investigation: A's NIC receive path holds packets 10-20 ms for about 0.5 s every 30 s (seen with no lanmixer running, on pings to three LAN hosts); lanmixer's burst-size rule, re-buffer predicate and 10 s window / 20 s fall hold turn those holds into rebuffers and ±2000 ppm re-acquires. Fix story filed.

## [claude] 2026-12-06 14:46 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-06): merge PR #90 now and move the C-to-A acceptance (step 2) into the milestone story 0db8ac, which is rerun after the buffer-adaptation fix. Also decided: fix lanmixer's buffer adaptation in 0.2.0 (new story), rather than removing the hold on A.

Orchestrator notes: step 1 acceptance is met by step 1b, which used an agent-played 997 Hz tone instead of music (the human asked the agents to run the tests, 2026-12-06) and Ctrl-Break instead of Ctrl-C for processes started without a console; the human's console Ctrl-C was verified on A for 9e27ae and both use the same ctrlc handler. The step 1 underrun on C (12:50:15.97, local, music) is recorded as an open finding in the fix story.
