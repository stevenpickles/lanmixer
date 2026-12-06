---
title: "WASAPI playback to USB DAC with MMCSS"
status: "done"
rank: 20
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.0"]
blocked_by: ["897dfc", "9e8f77", "f69926"]
assignee: "opus-worker"
released: "0.2.0"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T18:28:00Z"
---
## Requirements

Fast-path 0.2.0 scope (human decision 2026-12-04): the smallest server change that plays the mix on A's DAC.

`output_backend = "wasapi"` renders the mixer output with event-driven shared-mode WASAPI on the endpoint named by `server.output_device` ("default" or a friendly-name substring), in the device mix format (float, any channel count via the existing §5.10 output mapping; refuse other sample formats with a clear error; the SPEC §6.1/§5.10 16/24/32-bit PCM mix formats are 0.2.1, 06af49). Log the opened endpoint's friendly name; when `output_device` matches nothing, the error lists the available render endpoint names (this stands in for `--list-devices` during 0db8ac setup). IAudioClient3 at the minimum period when available, else IAudioClient at the default period. MMCSS "Pro Audio" on the render thread, reverted on stop. Render timestamps are the wake-up time (SPEC §5.6.2, OI-3). Includes the server wiring that used to be in 1655a2 (CLI `output_backend = "wasapi"` no longer fails with "not implemented"); 1655a2 keeps only the network hardening (thread priority, DSCP) for 0.2.1.

Out of scope (0.2.1): device invalidation recovery (06af49; on device loss the server may log and use the existing 1 s reopen), `--list-devices`, format changes.

Inputs: SPEC §6.1 and the S1 data on f69926 and 9ccfe2 (archived), and the context notes on this story from 29fca1. Computer A is the orchestrator's machine, so the pre-merge smoke runs here with the human listening.

## Acceptance

Design (Gate 1 decisions D1-D7, accepted by the human 2026-12-04; record any deviation as a decision note)
- [x] `windows = "=0.101.0"` is a `[workspace.dependencies]` entry used only under `[target.'cfg(windows)'.dependencies]` of lanmixer-audio, with the smallest feature list that builds; `Cargo.lock` updated; `cargo deny check` passes with no new allow entries
- [x] FFI lives in `lanmixer-audio/src/win_playback.rs` and a private `win_common.rs` (cfg windows); pure logic lives in `wasapi_core.rs` (all OSes, no `unsafe`); SPEC §2 lists both new files; lanmixer-dsp and lanmixer-protocol are untouched and still `forbid(unsafe_code)`
- [x] Every `unsafe` block has a `// SAFETY:` comment naming the invariant (pointer validity and length from `GetBuffer`, alignment check before forming `&mut [f32]`, handle ownership, COM apartment); no `unsafe impl Send/Sync`; "the crate's only unsafe" wording is corrected in lib.rs, denormals.rs, SPEC §2 and PLAN §6 item 17
- [x] One backend thread does all COM work: `CoInitializeEx(MTA)` and `CoUninitialize` on that thread, every interface created and released there, every HRESULT checked; the thread has an abort-on-panic guard
- [x] Open: endpoint by `server.output_device` ("default" = default console render endpoint; else case-insensitive exact friendly name, then unique substring; no match or ambiguous match is an error that lists the active endpoints); IAudioClient3 at the minimum period, on `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` the current engine period, IAudioClient default period if IAudioClient3 is unavailable; shared mode, event-driven, mix format
- [x] Format: float32 only (FLOAT tag or EXTENSIBLE float subformat, 32 bits, block align 4 x channels), 1-32 channels, and for 2 or more channels either no mask or FL and FR both present; anything else is an `AudioError` whose text states the found format; `format()` reports the device rate and channel count, `period_frames()` the initialized period
- [x] Render loop: bounded wait of 2 x period; `BlockInfo::timestamp_ns` is `monotonic_ns()` read right after the wait returns; buffer prefilled with silence and kept full (write `buffer - padding` frames per wake, callback writes directly into the device buffer, never called with an empty slice); a timeout is not an error
- [x] Audio-thread code between waits does not allocate, lock, log or index with a possible panic; an error leaves the loop, stores the fault flag (`Arc<AtomicBool>`) and is returned through `stop()` for the host to log
- [x] MMCSS "Pro Audio" is registered on the render thread and reverted before the thread exits (Drop guard); a registration failure is not fatal and is reported in the open info, which the server logs (device name, format, period, buffer frames, mmcss ok or failed)
- [x] `stop()` and `Drop`: atomic stop flag plus join, no per-callback lock; `IAudioClient::Stop`, MMCSS revert, event handle close, COM release and `CoUninitialize` all run; the callback is dropped on the thread that called `stop`; `stop` is idempotent and returns within about 2 periods
- [x] Server wiring: `output_backend = "wasapi"` builds the WASAPI factory (the "not implemented" error is gone); the fault flag feeds the existing host loop, so a device error leads to `device_lost()`, a logged warning and the 1 s reopen; a first-open failure is a start error (exit 1) naming `server.output_device`
- [x] Doc comments in lanmixer-audio/src/lib.rs say OI-3 is decided (wake-up time, SPEC §5.6.2)

Tests in CI (windows-latest and ubuntu-latest; no audio endpoints)
- [x] Unit tests for `wasapi_core`: format classification (float, PCM 16/24/32, extensible, bad block align), the channel and mask rule, endpoint name matching (default, exact, unique substring, ambiguous, none; the error lists names)
- [x] The render-loop body runs against a fake device behind a small trait: normal wakes, timeout, zero space (no callback), device error (fault flag set, loop exits, callback handed back, no further callback), stop flag; the per-wake path runs inside `lanmixer_testkit::no_alloc::assert_no_alloc`
- [x] Windows only: opening a device name that cannot exist returns an error promptly (no hang, no panic), whether or not the runner has an audio service; a server run with that name exits 1 and stderr names `server.output_device`
- [x] Existing tests still pass unchanged in meaning (`server_example_platform_dependent`, render_host, server_runtime, skeleton)
- [x] `cargo fmt --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked`; `cargo test --workspace --release --locked`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`; `cargo deny check`; all green locally on Windows and in CI on both OSes

Hardware (hw:win-a; the orchestrator runs it, the human listens)
- [x] `#[ignore]` hardware tests in lanmixer-audio pass on A (`cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw`): open the DAC by name and the default endpoint, render 5 s of silence, callbacks arrive at the reported period, timestamps non-decreasing, the per-wake path (real device, driven on the test thread) is clean under `assert_no_alloc`, `stop` returns and a second open succeeds
- [x] Pre-merge smoke on A, release build: server with `output_backend = "wasapi"` and `output_device` naming the DAC; two local mock clients (997 Hz and 440 Hz, `level_dbfs = -30`, `drift_ppm` +100 and -100) for 10 minutes. The human hears two steady tones with no clicks, dropouts or pitch wobble, and A's own audio mixed with them. After a 10 s warm-up the 1 Hz telemetry shows underrun, rebuffers, reacquires, render_faults, lost and late all 0, and fill within 0.5 ms of target with delta_ppm settled near +100 and -100. The log shows the period (336 expected) and MMCSS ok. Ctrl-C exits with code 0 within 2 s
- [x] Best effort, report only: unplug and replug the DAC during a run; record whether the 1 s reopen recovers without a restart
- [x] Report pasted as a note with the docs/hw-report-template.md header

Handoff
- [x] Story has a `## Changelog` section (user wording, including the known limits: no device-change handling, no `--list-devices`, UDP source-IP check already in place but no DSCP or network-thread priority yet)
- [x] Handoff note: files changed, the final `windows` feature list, the SAFETY inventory (one line per unsafe block group), what 534d97 can reuse from `win_common` / `wasapi_core` (function names), deviations, and discovered work filed as new stories

## Changelog

The server can now play the mix on a Windows sound device: set `output_backend = "wasapi"` and `output_device` to `"default"` or part of the device's name. It uses shared mode at the device's shortest period, so other applications keep playing through the same device. Known limits in this version: the device's mix format must be 32-bit float; unplugging or switching the device is retried every second but there is no device-change notification handling yet; there is no `--list-devices` (an unknown `output_device` lists the available devices in the error); UDP packets are already checked against the client's control-connection address, but DSCP marking and a raised network-thread priority are not in place yet.

## [claude] 2026-12-01 17:11 UTC
From 29b102 Gate 2: the limiter passes subnormal signal samples through unchanged on its fast path by design (FTZ/DAZ belongs to lanmixer-audio). The WASAPI render backend MUST set FTZ/DAZ on the render thread (§5.2).

## [opus-worker] 2026-12-04 14:28 UTC · context
From 29fca1 (S1 fold into SPEC, 2026-12-04). The OI-3 ruling and §6.1 changes affect this story:

- OI-3 is closed. SPEC §5.6.2 "Timestamp source (OI-3)": on WASAPI, `t_j` and `Y_j` SHOULD come from one `IAudioClock::GetPosition` call per render block, after the wake-up. `Y_j = position × fs_out / f_dev` (f_dev from `GetFrequency`, 384,000 on A and C), f64 output frames. `t_j` = the call's QPC stamp (100 ns units) mapped into `monotonic_ns()`: right after the call read QPC in 100 ns units (`q_now`) and `monotonic_ns()` (`m_now`); `t_j = m_now − 100 × (q_now − qpc_stamp)` ns. Only differences of `Y` are used (offset to frames written: ~473 frames on C at 480, ~708 at 336 and ~937 at 480 on A).
- Fallback: a failed call uses the wake-up time for `t_j`; a render DLL fed from GetPosition never takes a wake-up point (the offset would be a phase step), so that block offers no point and computes its fill with `Y_j = Ŷ(t_j)`. If the call fails on the first block after the device opens, that device stream uses wake-up time + cumulative frames written for every block. §4.D now says this is the only OS-reported timestamp mixed into the time base.
- So the `BlockInfo::timestamp_ns` doc comment in `crates/lanmixer-audio/src/lib.rs` (module doc around line 100, and the item doc around line 333, both still say OI-3 is open / wake-up time) and the render backend must follow this ruling. Note `Y_j` is no longer necessarily the cumulative frames written; if `BlockInfo` has no field for the device position, this story needs one (or the Gate 1 review of this story decides how it is carried).
- §6.1 now has the `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` fallback: initialize at `GetCurrentSharedModeEnginePeriod`. Documented API behaviour, not measured by S1.
- Padding note (§6.1, not a requirement): the S1 probe kept the render buffer full; at each wake 402 frames (8.4 ms) were still queued at 336 (A; buffer 738) and 576 frames (12 ms) at 480 (A and C; buffer 1056). How much to keep queued is for this story and the latency tool (1a0079) to decide; the "prefill about one period" SHOULD was deliberately left out of SPEC (human decision Q4, 2026-12-04).
- Also measured (§6.1 table): GetStreamLatency = 0 on both (MUST NOT be used for latency accounting); engine keeps a min period ~10 s after a min-period stream closes (A); 0 bounded-wait timeouts in 60 s.

## [opus-worker] 2026-12-04 14:38 UTC · context
From 29fca1, Gate 2 round 1 (PR #83). This note SUPERSEDES my earlier 29fca1 context note on this story (2026-12-04, "The OI-3 ruling and §6.1 changes affect this story"); ignore its OI-3 part.

- OI-3 revised (human decision 2026-12-04 after Fable's B1): the render timestamp stays the wake-up time (`monotonic_ns()` read when the render thread wakes), as before S1. OS-reported device positions are not mixed in. SPEC §5.6.2 "Timestamp source (OI-3)", §4.D and Appendix B OI-3 say so. `Y_j` stays the cumulative output frame count.
- S1 data closing it: wake-up residual rms A 115.3 / 124.5 µs (B = 336 / 480), C 48.6 µs; p99 0.35–0.40 ms on A, 0.16–0.18 ms on C, unloaded; within S4's ≤ 1 ms p99.
- `IAudioClock::GetPosition` with its QPC stamp (residual rms A 41.0 / 82.3 µs, C 22.3 µs) is only an option this story may evaluate. Caveat (B1): feeding it into the §5.6.2 fill removes the first-order cancellation of render-wake jitter (Ŵ(t_j) and Ŷ(t_j) − Y_j no longer move together; S1's "GetPosition minus frames consumed" sd of 5.7 / 6.5 frames on A and 2.2 on C is that jitter), giving fill noise of about 0.12 ms rms on A. Using it would need a separate design and a SPEC change. Also unmeasured: GetPosition right after Start (S1 excluded the first 1 s of each run).
- `BlockInfo::timestamp_ns` / `monotonic_ns` doc comments in `crates/lanmixer-audio/src/lib.rs` (around lines 99-102 and 333-336): the behaviour they describe (stamp with `monotonic_ns()` at wake, no OS timestamps) is already correct, so no change is required. Only their wording that OI-3 is "TBD" / "open" is stale; update it to "decided: wake-up time (SPEC §5.6.2)" if this story touches the file.
- Still valid from the earlier note: §6.1 `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` fallback (initialize at `GetCurrentSharedModeEnginePeriod`), documented API behaviour, not measured by S1. Unverified: the documented PERIODICITY_LOCKED condition may apply only when `AUDCLNT_STREAMOPTIONS_MATCH_FORMAT` is set; check the Microsoft docs for `IAudioClient3::InitializeSharedAudioStream` before relying on it.
- Still valid: padding note (§6.1, not a requirement). The probe kept the buffer full; at each wake 402 frames (8.4 ms) were queued at 336 (A; buffer 738) and 576 frames (12 ms) at 480 (A and C; buffer 1056). How much to keep queued is for this story and the latency tool (1a0079); the prefill SHOULD was left out of SPEC (Q4).
- Also in §6.1: GetStreamLatency = 0 on both (MUST NOT be used for latency accounting); engine keeps a min period about 10 s after a min-period stream closes (A); 0 bounded-wait timeouts in 60 s.

## [claude] 2026-12-04 15:56 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-04): reach "sound from C plays through A's DAC" as fast as possible and tag that as 0.2.0. A's own apps mix with it in the Windows shared-mode engine. 0.2.0 = 8fb7d1 (CI flake), this story (WASAPI playback on A plus server wiring), 534d97 (loopback on C plus client wiring), 8e59a3 (licence notices for the first binaries) and the human C → A milestone check. Everything else formerly 0.2.0 moved to 0.2.1. Requirements rescoped accordingly; acceptance is rewritten at Gate 1.

## [claude] 2026-12-04 16:24 UTC · decision
Gate 1 (Fable, 2026-12-04, joint review with 534d97): Acceptance replaced. Run 9e27ae first; 534d97 reuses its win_common/wasapi_core and follows on a stacked branch.

Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-04), all as Fable recommended:
- D1: `windows = "=0.101.0"` pinned as in the S1 probe (not the wasapi crate or cpal).
- D2: FFI in lanmixer-audio (win_playback.rs, win_common.rs) with an unsafe-free, CI-tested wasapi_core.rs.
- D3: one backend-owned thread per stream does all COM work; no unsafe impl Send.
- D4: a fault flag (Arc<AtomicBool>) feeds the existing host loop: device lost, logged, reopened every 1 s. On the client a capture error exits 1.
- D5: keep the device buffer full (prefill silence, write buffer − padding per wake), as proven in S1; one-period prefill is left to the latency tool (1a0079).
- D6: SPEC §6.1 period chain: IAudioClient3 minimum, PERIODICITY_LOCKED → current engine period, else IAudioClient default.
- D7: float32 only; 1-32 channels with no mask or FL+FR present.
For 534d97: D7 downmix of more than 2 channels now (SPEC §4.C), D8 keepalive on its own thread, D9 packet handling as reviewed, D10 a rate outside §4.C exits 1 (retry in 0.2.1).

## [opus-worker] 2026-12-04 16:52 UTC · decision
Implementation choices within D1-D7 (no Gate 1 decision changed):

- D4 plumbing: the fault flag reaches the host through a new provided trait method `AudioPlayback::is_faulted(&self) -> bool` (default false; the mock and WAV sink are unchanged) and `RenderHost::is_faulted()`. The host loop treats it like a `report_device_lost` request each 10 ms tick: `device_lost()` (the stream's `stop` returns the loop's error, logged as "output device failed"), the "output device lost; reopening every 1 s" warning, service passes, reopen. The `Arc<AtomicBool>` stays inside `WasapiPlayback`, so no factory signature changed. 534d97 can mirror it on `AudioCapture`.
- New `AudioError` variants: `DeviceNotFound(String)`, `UnsupportedFormat(String)`, `Os { call, code, message }`. Inside the render loop errors are a `Copy` `OsError { call, code }` (no allocation); the message lookup happens in `stop()` on the host thread.
- The device buffer obtained from `GetBuffer` is zeroed before the `&mut [f32]` is formed, so every f32 is initialized; this also makes a callback that forgets a sample write silence.
- A wait timeout still reads padding and tops the buffer up (as the S1 probe did).
- `IAudioClient3::InitializeSharedAudioStream` failing with anything other than `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` is an open error (no fallback to `IAudioClient`), as the acceptance reads; the fallback is taken only when `IAudioClient3` cannot be activated.
- `WasapiPlayback::open` waits at most 10 s (`OPEN_TIMEOUT`) for the backend thread; on timeout the thread is left to finish and release what it opened.
- Hardware tests are `#[ignore]` unit tests in `win_playback` (the per-wake test needs the crate-private `open_stream`); they take the DAC name from `LANMIXER_HW_DAC` and are serialized by a mutex. The acceptance command `cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw` selects all three.

## [opus-worker] 2026-12-04 16:52 UTC · handoff
Code and CI-level work done; hardware phase pending (see "Hardware: pending").

Files changed
- `Cargo.toml`: `windows = "=0.101.0"` in `[workspace.dependencies]`; `Cargo.lock`.
- `crates/lanmixer-audio/Cargo.toml`: `windows` under `[target.'cfg(windows)'.dependencies]` only.
- `crates/lanmixer-audio/src/wasapi_core.rs` (new, all OSes, no `unsafe`): format rule, endpoint matching, period helpers, `OsError`, `RenderDevice` trait, `render_wake`, `run_render_loop`, unit tests with a fake device.
- `crates/lanmixer-audio/src/win_common.rs` (new, private, cfg windows): COM/event/MMCSS/format/endpoint/init plumbing.
- `crates/lanmixer-audio/src/win_playback.rs`: `WasapiPlayback`, `OpenInfo`, `OPEN_TIMEOUT`; CI test and three `#[ignore]` hardware tests.
- `crates/lanmixer-audio/src/lib.rs`: module declarations, `AudioPlayback::is_faulted` (default false), `AudioError::{DeviceNotFound, UnsupportedFormat, Os}`, OI-3 "decided" wording, unsafe wording. `denormals.rs`: unsafe wording.
- `crates/lanmixer/src/server/runtime.rs`: `wasapi_factory` (logs device, format, period, buffer, mix format, init path, mmcss), key `server.output_device`; host loop polls `host.is_faulted()`; new test `a_stream_fault_closes_and_reopens_the_device`.
- `crates/lanmixer/src/server/render_host.rs`: `RenderHost::is_faulted`.
- `crates/lanmixer/tests/config_cli.rs`: `server_wasapi_unknown_device_exits_1_naming_the_key` (cfg windows).
- `docs/SPEC.md` §2 (both new files, unsafe location), §5.2 wording; `docs/PLAN.md` §6 item 17.

Final `windows` feature list (each one removed in turn breaks the build; Foundation and System_Com come in through these)
Win32_Devices_FunctionDiscovery, Win32_Media_Audio, Win32_Security, Win32_System_Com_StructuredStorage, Win32_System_Threading, Win32_System_Variant, Win32_UI_Shell_PropertiesSystem.

SAFETY inventory (41 blocks; clippy `undocumented_unsafe_blocks` is deny and passes)
win_common.rs (27):
- COM apartment (2): `CoInitializeEx(MTA)` in `ComApartment::init_mta`, `CoUninitialize` in its `Drop`; guard is !Send (PhantomData raw pointer), balanced on S_OK/S_FALSE only.
- Event (3): `CreateEventW`, `WaitForSingleObject`, `CloseHandle` in `Drop`; handle owned by `Event` (!Send via HANDLE), closed once after the client is released.
- MMCSS (2): `AvSetMmThreadCharacteristicsW("Pro Audio")`, `AvRevertMmThreadCharacteristics` in `Drop`, same thread.
- Mix format (5): `GetMixFormat`, `read_unaligned` of WAVEFORMATEX, of WAVEFORMATEXTENSIBLE only when tag = EXTENSIBLE and cbSize >= 22, the all-u16 `Samples` union read, `CoTaskMemFree` in `Drop`.
- Strings (1): `take_pwstr` reads and frees a task-allocated PWSTR once.
- Enumeration (7): `CoCreateInstance(MMDeviceEnumerator)`, `GetId`, property store + `PropVariantToStringAlloc` + `PropVariantClear`, `EnumAudioEndpoints`, `GetDefaultAudioEndpoint`, `GetCount`, `Item`.
- Activation (1): `IMMDevice::Activate<T>`.
- Init chain (6): `GetSharedModeEnginePeriod`, `InitializeSharedAudioStream` (min, and current period on a fresh client), `GetCurrentSharedModeEnginePeriod` (format freed), `GetDevicePeriod`, `IAudioClient::Initialize(SHARED)`.
win_playback.rs (14):
- Open (5): `SetEventHandle` (event outlives client by field order), `GetService(IAudioRenderClient)`, `GetBufferSize`, prefill `GetBuffer`/`ReleaseBuffer(SILENT)` on the unstarted stream.
- Run (2): `IAudioClient::Start`, `IAudioClient::Stop`.
- Per wake (5): `GetCurrentPadding`; `GetBuffer(frames)`; on null/misaligned pointer `ReleaseBuffer(SILENT)` then error; `write_bytes` + `from_raw_parts_mut` (GetBuffer length = frames x nBlockAlign = frames x channels x 4 since the format rule checked block align; non-null and `is_aligned` checked; zeroed so initialized; slice dead before release); `ReleaseBuffer(frames, 0)`.
- Hardware test (2): `Start` / `Stop` in `wasapi_hw_per_wake_path_does_not_allocate`.
No `unsafe impl Send/Sync`. lanmixer-dsp and lanmixer-protocol untouched (`forbid(unsafe_code)`).
Results ignored on purpose: `CloseHandle` and `AvRevertMmThreadCharacteristics` in `Drop`, and the silent `ReleaseBuffer` on the misaligned-buffer error path (the error that follows is what is reported). Every other HRESULT is checked.

For 534d97 (reuse)
- win_common: `ComApartment::init_mta`, `Event::{new, handle, wait}`, `Mmcss::pro_audio`, `MixFormat::{of, as_ptr, raw}`, `device_enumerator`, `active_endpoints(en, flow)`, `select_endpoint(en, eRender|eCapture, request)` (error text says "render"/"capture"), `init_shared_event(device, extra_flags, check)` (D6 chain; the keepalive render stream can use it with a check that accepts any format), `AbortOnPanic`, `os_error`, `Ctx::ctx`, `From<OsError> for AudioError`.
- wasapi_core: `RawFormat`/`Extensible` (+ `Display` for error text), `classify_render_format` (render rule; capture needs its own rule for the D7 downmix), `match_endpoint`, `EndpointError`, `DEFAULT_DEVICE`, `hns_to_frames`, `wait_timeout_ms`, `InitPath`, `OsError`, `RenderDevice` + `render_wake` + `run_render_loop` (a silent keepalive can run the loop with a callback that leaves the zeroed buffer as is).
- win_playback's thread pattern (open on the backend thread, report OpenInfo over a sync_channel with a timeout, Start command carrying the callback, stop flag + join returning the callback) is the template for capture; the fault flag could become `AudioCapture::is_faulted` the same way.
- Loopback itself is `IAudioClient::Initialize` with `AUDCLNT_STREAMFLAGS_LOOPBACK` (as the probe's capture.rs); `init_shared_event` covers only the event-driven IAudioClient3 chain.

Tests (all on A, Windows, this worktree)
- `cargo fmt --check` ok; `cargo clippy --workspace --all-targets --locked -- -D warnings` ok; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` ok (also with `--document-private-items` for lanmixer-audio); `cargo deny check` ok (advisories, bans, licenses, sources ok; one new duplicate warning: windows-link 0.2.1 via windows-sys and 0.101.0 via windows; no allow entries added).
- `cargo test --workspace --locked`: all pass.
- `cargo test --workspace --release --locked`: all pass except two load-sensitive server_runtime tests (`idle_network_loop_period_is_bounded`, `raw_socket_session_writes_the_tone_to_the_wav`) in the first run, while another worker's release stress run was loading the machine; `cargo test -p lanmixer --release --locked --test server_runtime` alone then passed 12/12. Both use the WAV backend; neither touches the code changed here except the host loop's extra `is_faulted` poll.
- The unknown-device test lists A's endpoints in 66 ms. Not verified locally: the Linux and macOS builds (no cross target installed); CI will show them.

Hardware: pending
- DAC endpoint: "Speakers (Mesh Card)" (USB VID_30BE). Configs: server.toml (output_device = "Mesh Card"), client-tone-997.toml (+100 ppm), client-tone-440.toml (-100 ppm), all -30 dBFS, on 127.0.0.1, in the orchestrator's scratchpad smoke-9e27ae directory.
- To run: `LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture`, then the smoke.
- Acceptance 17 (CI on both OSes), 18-21 and 23 remain.

Discovered work: none filed. The two load-sensitive server_runtime tests above are reported to the orchestrator rather than filed.

## [opus-worker] 2026-12-05 13:50 UTC · handoff
Hardware tests on A (hw:win-a), commit 23b8db6, release build, 2026-12-05, machine quiet:
`LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture`: 3 passed.
- Every open: "Speakers (Mesh Card)" (also the default render endpoint), 48000 Hz, 2 ch, 32-bit float (WAVE_FORMAT_EXTENSIBLE, mask 0x3), IAudioClient3 at the minimum period 336 frames, buffer 738 frames, MMCSS ok.
- `wasapi_hw_dac_by_name_renders_silence`: 715 callbacks, 240240 frames in 5 s, mean callback interval 7.005 ms for a 7.000 ms period, timestamps non-decreasing, no empty or partial-frame slice, no fault, stop 5.1 ms, second stop no-op, second open ok.
- `wasapi_hw_default_endpoint_renders_silence`: same; mean interval 7.000 ms, stop 7.6 ms.
- `wasapi_hw_per_wake_path_does_not_allocate`: 500 real-device wakes driven on the test thread inside assert_no_alloc, timestamps non-decreasing.
The pre-merge smoke ran 13:38-13:49 UTC; its report (with the human's listening verdict) follows separately.

## [claude] 2026-12-05 14:00 UTC · decision
Orchestrator decision (2026-12-05), the human may revisit: the single fill excursion of 0.51 / 0.53 ms at 13:40:01 UTC in the pre-merge smoke (both slots at once, about 3 s, delta_ppm about -40 ppm common-mode, re-settled by 13:40:48; no counter moved; nothing audible per the human) is accepted for this story as a one-off against the 'fill within 0.5 ms of target' criterion. The investigation is story c59652 (release 0.2.1).

## [opus-worker] 2026-12-05 14:00 UTC · handoff
Hardware report, 9e27ae pre-merge smoke and hardware checks on A

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11, build 10.0.26300.9974
Audio device:           "Speakers (Mesh Card)" (USB, VID_30BE), default render endpoint, shared mode
Audio format:           48000 Hz, 2 ch, 32-bit float (WAVE_FORMAT_EXTENSIBLE, mask 0x3); IAudioClient3 minimum period 336 frames (7.0 ms), buffer 738 frames
lanmixer commit:        23b8db6 (release build)
Commands run:           LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture
                        lanmixer --config server.toml (output_backend = "wasapi", output_device = "Mesh Card", 127.0.0.1)
                        lanmixer --config client-tone-997.toml (mock 997 Hz, -30 dBFS, drift +100 ppm)
                        lanmixer --config client-tone-440.toml (mock 440 Hz, -30 dBFS, drift -100 ppm)
Duration:               server 2026-12-05 13:38:17 - 13:49:42 UTC; both clients streaming 13:38:20 - 13:49:34 UTC (about 11 min); A's own audio (classical music) playing through the same device

Telemetry (1 Hz, after the 10 s warm-up, 671 lines)
  Underruns:            0 (also rebuffers, reacquires, pending_overflow, render_faults, wrong_epoch, lost, late, duplicate, timeline_reset, event_overflow: 0 on both slots; malformed 0, unknown_session 0, limiter GR 0.00 dB)
  Overruns:             0
  Buffer fill:          target 23.81 ms (997 Hz) / 23.29 ms (440 Hz); |fill - target| mean 0.018 / 0.016 ms, max 0.51 / 0.53 ms (one line each, 13:40:01 UTC), otherwise <= 0.44 ms
  Trim (ppm):           settled +91.5 (sd 1.7, 86.7..97.1) and -108.4 (sd 1.7, -112.5..-103.2) over the second half; settled within 8 ppm from 13:40:48 / 13:40:38. The common -8.5 ppm offset is the DAC clock against QPC (the mock clients pace by the wall clock).
  Added latency:        not measured (latency tool 1a0079)

Verdict:                PASS (the 0.53 ms fill excursion accepted as a one-off by orchestrator decision; investigation c59652)
Notes:                  At 13:40:00 UTC (08:40:00 local) both slots moved together: fill -0.4..-0.53 ms for about 3 s and delta_ppm about -40 ppm (re-settled by 13:40:48); no counter moved. A common-mode change on both slots points at the server side (render wake timing or the device clock), not a client; worth matching to what the human did or heard at that time.
                        Log: "output device opened (WASAPI shared mode) device=Speakers (Mesh Card) default=true fs_out=48000 channels=2 period_frames=336 buffer_frames=738 ... init=IAudioClient3 at the minimum period (336) mmcss=ok". No WARN or ERROR lines.
                        Shutdown: a Ctrl-C console event from a helper (AttachConsole + GenerateConsoleCtrlEvent) did not reach the processes (they were started from a console-less background shell, so Ctrl-C was disabled for them); a Ctrl-Break console event (same handler in the ctrlc crate) was used. Event at about 13:49:42.15 UTC; "server stopped" logged 13:49:42.173; exit code 0 (well under 2 s). Clients also exited 0. A real console Ctrl-C was checked only on a mock client earlier (exit 0).
                        Hardware tests (wasapi_hw, 3 of 3 pass): by name and default, 715 callbacks / 240240 frames in 5 s, mean interval 7.005 / 7.000 ms at a 7.000 ms period, timestamps non-decreasing, stop in 5.1 / 7.6 ms, second open ok; 500 real-device wakes on the test thread allocation-free.
                        Human listening (the human, during the smoke, classical music on A through the same device): "I didn't notice anything in particular with the audio"; nothing heard at 13:40:00 UTC.
                        Console Ctrl-C (the human, PowerShell 7, release 23b8db6, WASAPI server): stopped promptly, exit code 0.
                        Unplug/replug (the human, server idle): opened 13:58:55.879 (period 336, mmcss ok); unplug 13:59:08.609 -> ERROR output device failed: IAudioClient::GetCurrentPadding 0x88890004 (AUDCLNT_E_DEVICE_INVALIDATED), WARN output device lost; reopening every 1 s; 13:59:09.6-13:59:20.6 one WARN reopen failed per second (no active render endpoint matches "Mesh Card", listing the other 3 endpoints); replug -> 13:59:21.675 output device opened (same format, period 336, mmcss ok), 13:59:21.677 reopened; telemetry continued at 1 Hz; Ctrl-C 13:59:29.67, stopped 13:59:29.69. Recovered through the 1 s reopen without a restart.
```

## [opus-worker] 2026-12-05 14:00 UTC · handoff
Hardware phase complete (addendum to the 2026-12-04 handoff, which still holds for files, features, SAFETY inventory, reuse and deviations).
- Hardware tests 3/3, pre-merge smoke, console Ctrl-C (exit 0) and DAC unplug/replug recovery all pass on A; report in the previous note. Acceptance 22/23.
- Open: item 17 (CI green on ubuntu-latest and windows-latest; the Linux and macOS builds were not compiled locally).
- Discovered work filed: c59652 (release 0.2.1, ready, blocked by 9e27ae): investigate the common-mode fill excursion seen at 13:40:00 UTC in the smoke.
- Note for smoke tooling: processes started from a console-less background shell ignore a generated Ctrl-C (the console's Ctrl-C is disabled for them); a Ctrl-Break event reaches the same ctrlc handler and gave a clean exit 0. A real console Ctrl-C was checked by the human.

## [claude] 2026-12-05 14:06 UTC · decision
Gate 2 (Fable) on PR #88 at f032827: APPROVE, no blockers. Orchestrator decisions (2026-12-05; the human may revisit):
- Applied in the Done commit: (1) should-fix, `open_stream` declares `event` before `shared` so error paths release the client before closing the handle (SAFETY comment updated); (2) nit, `take_pwstr` rejects a null PWSTR with E_POINTER before reading; (3) nit, SPEC §2 says "In shipping crates, `unsafe` code lives only in `lanmixer-audio`". Also fixed the CI `cargo doc` failure on Linux: the module doc in `server/runtime.rs` linked to the Windows-only `WasapiPlayback`; it is now plain code text.
- No hardware rerun: the change reorders two locals on the open path and adds a null check; the render loop and host loop are unchanged since the smoke on 23b8db6 (Fable recommendation).
- Finding 4 (any GetDefaultAudioEndpoint failure reads as "no default endpoint") and the host thread blocking for each 1 s reopen attempt (about 66 ms on A, worst case OPEN_TIMEOUT 10 s) go to 06af49 as context, no new story.
