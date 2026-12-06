---
title: "WASAPI device invalidation recovery"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T20:23:08Z"
---
## Requirements

State on `dev` (v0.2.0): the basic recovery already exists. A device error (for example `AUDCLNT_E_DEVICE_INVALIDATED`) ends the WASAPI render loop and sets the stream's fault flag; the host loop (`Server::run`, `crates/lanmixer/src/server/runtime.rs`) closes the device, runs the 10 ms no-device service loop and calls the device factory every 1 s. One human unplug/replug of the DAC on A recovered this way (9e27ae, server idle). This story hardens that path, aligns the SPEC, and proves it on hardware with a client streaming. Scope set at Gate 1 (2026-12-06, decision note D1-D8).

R1. Non-blocking reopen (`crates/lanmixer/src/server/runtime.rs`, `crates/lanmixer-audio/src/win_playback.rs`).
- After startup the host thread never waits for a device open. A reopen attempt is begun and then polled once per host tick (10 ms); service passes continue at the host tick while it is pending. Today `Server::reopen` calls `WasapiPlayback::open` inline, which waits up to `OPEN_TIMEOUT` (10 s; about 66 ms per failed attempt measured on A).
- Design (default; record a deviation as a decision note): streams stay not `Send`. Give `WasapiPlayback` a two-phase open: `begin_open(device) -> PendingOpen` spawns the backend thread and returns at once; `PendingOpen::poll()` is a `try_recv` that returns `None` while pending, else the stream or the error, and returns the existing timed-out error once `OPEN_TIMEOUT` has passed since `begin_open` (the thread is left to release what it opened, as today). `WasapiPlayback::open` stays (begin, then wait) for startup and tests. `DeviceFactory` becomes a begin/poll pair; the WAV factory completes at its first poll.
- At most one attempt is pending. A new attempt begins when none is pending and at least `REOPEN_PERIOD` (1 s) has passed since the previous one began; the first begins 1 s after the loss, as now.
- Stop while an attempt is pending: the pending open is dropped (its thread closes what it opened) and shutdown is not delayed by it.
- The startup open stays synchronous and a failure is still a `StartError` naming the key (exit 1).
- No new work on the render thread; the callbacks and the render loop are untouched (PLAN §6 item 11).

R2. Reopen failure logging (`runtime.rs`). A device that stays away must not log one WARN per second for hours. Log a reopen failure when its message differs from the previous attempt's, and otherwise at most once per 60 s with the number of attempts since the last line. The "output device reopened" line says how many attempts failed and how long the device was away. Put the decision in a small pure helper so it can be unit tested without a clock.

R3. Default endpoint lookup (`crates/lanmixer-audio/src/win_common.rs`, `active_endpoints` and `select_endpoint`). Only `E_NOTFOUND` from `GetDefaultAudioEndpoint` means "no default endpoint". With `output_device = "default"` (and the capture equivalent, which shares the code), any other failure is returned as `AudioError::Os` naming the call, not as `DeviceNotFound`. A listing for a named device stays tolerant (no endpoint marked default). Put the HRESULT classification in a pure function.

R4. SPEC (same PR).
- §6.1, mix format bullet, and §5.10, sample conversion bullet: the device mix format must be 32-bit float (no mask, or a mask with front left and front right); an integer PCM mix format is refused at open like an unsupported rate (the host stays without a device and retries). Remove the 16/24/32-bit PCM wording and the integer formula from the normative text and point at 8e4b9c (Integer PCM (16/24/32-bit) WASAPI render mix formats).
- §6.1, invalidation bullet, and §5.3.4 "Output device loss": reopen attempts every 1 s that do not pause the 10 ms service loop; the `IMMNotificationClient` trigger is not implemented yet and is e89c32 (IMMNotificationClient: reopen on device notifications and follow the default endpoint); the R2 logging rule in one sentence.
- Update the module docs of `runtime.rs` (thread table, "Output device") and `win_playback.rs` (the last paragraph names this story for `IMMNotificationClient`; it is now e89c32).

R5. Hardware check on A with a client streaming (the 9e27ae unplug was with the server idle, so the re-prime and the `fs_out` change have not run on hardware). Server `output_backend = "wasapi"`, `output_device = "Mesh Card"`, one mock tone client (`capture_mode = "mock"`, 997 Hz, -30 dBFS) on 127.0.0.1, both at INFO logging; the 9e27ae smoke configs can be reused. The triggers are in the acceptance list; who may run them is question Q1.

Out of scope: `IMMNotificationClient` and following a default-endpoint change (e89c32); integer PCM (8e4b9c); client capture device changes (fc1f21); the other ac9c71 items.

Add a `## Changelog` section before Review (user-visible: reopen no longer stalls the server, quieter log while the device is away).

## Acceptance

Tests (CI, all OSes unless marked):
- [ ] `a_pending_reopen_does_not_pause_the_service_loop` (`runtime.rs` tests): with a stub factory whose reopen stays pending for 500 ms, `service_passes` grows by at least 15 during those 500 ms, and `device_opens` becomes 2 afterwards
- [ ] `reopen_attempts_do_not_overlap` (`runtime.rs` tests): with a reopen pending for 2.5 s, the stub counts exactly 1 begun attempt until it completes
- [ ] `a_stop_during_a_pending_reopen_shuts_down_promptly` (`runtime.rs` tests): with a reopen that never completes, `Server::run` returns within 1 s of the stop signal
- [ ] `reopen_failures_log_on_change_and_once_a_minute` (`runtime.rs` tests, the R2 helper): first failure logged; the same message repeated is suppressed until 60 s; a changed message is logged at once; the success line carries the failed-attempt count
- [ ] `a_session_survives_device_loss_and_reopen` (`crates/lanmixer/tests/server_runtime.rs`): a streaming raw-socket client, `report_device_lost`, then within 5 s the same session (same `client_id` and generation, no `goodbye`) is Streaming again and `device_opens` is 2
- [ ] `only_e_notfound_means_no_default_endpoint` (`win_common.rs` or `wasapi_core.rs` tests, Windows): `E_NOTFOUND` classifies as no default; `E_FAIL` and `E_ACCESSDENIED` classify as errors
- [ ] Windows: `pending_open_of_an_unknown_device_fails_without_blocking` (`win_playback.rs` tests): `begin_open` returns in under 50 ms, and `poll` yields `DeviceNotFound` within `OPEN_TIMEOUT`
- [ ] Still passing unchanged: `device_loss_runs_service_passes_and_reopens_after_1_s`, `a_stream_fault_closes_and_reopens_the_device`, `loss_service_and_reopen_at_44k1_keeps_the_pitch`
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; `LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture` passes on A (3 tests)

SPEC and docs:
- [ ] SPEC §6.1 and §5.10 say 32-bit float only and name 8e4b9c; `grep -n "16/24/32" docs/SPEC.md` finds nothing normative
- [ ] SPEC §6.1 and §5.3.4 describe the non-blocking 1 s reopen and name e89c32 for `IMMNotificationClient`; the `runtime.rs` and `win_playback.rs` module docs match

Hardware on A (hw:win-a; report as a Skald note with `docs/hw-report-template.md`, log excerpts with timestamps). Setup as R5; the server and client processes are not restarted during any check:
- [ ] Rate change with a client streaming: the DAC's default format is changed from 48000 Hz to 44100 Hz (or another §4.C rate the device offers; if it offers none, a bit-depth change, noted) and back. Each time the log shows "output device lost", then "output device reopened" with the new `fs_out` within 3 s; the client's session stays connected (no reconnect, same generation); its slot is Streaming and locked again within 15 s of the reopen (TH-6); `underrun` and `rebuffers` do not increase after that. The original format is restored and confirmed (48000 Hz, the original bit depth). Trigger: an agent if Q1 allows it, else the human
- [ ] HUMAN STEP (one unplug and one replug, nothing else): unplug the DAC for at least 65 s with the client streaming, then replug. While it is away: service passes continue (telemetry lines at 1 Hz), the reopen-failure WARN appears at most once per 60 s after the first; after the replug "output device reopened" within 3 s of the endpoint being active again, the session stays connected, and the slot is Streaming and locked within 15 s
- [ ] Pre-merge hw smoke report from A (PLAN §3 Gate 2 step 7): 60 s of the tone with the final commit, 0 underruns after lock, no WARN or ERROR lines

## [claude] 2026-12-04 16:04 UTC · context
Fast-path 0.2.0 (2026-12-04): 9e27ae renders float mix formats only. This story also owns the SPEC §6.1/§5.10 16/24/32-bit PCM render formats.

## [claude] 2026-12-05 14:06 UTC · context
From the 9e27ae Gate 2 (2026-12-05): (a) `WasapiPlayback::open` runs on the server host thread for each 1 s reopen attempt while the device is gone, pausing the 10 ms no-device service loop (about 66 ms per attempt measured on A; worst case OPEN_TIMEOUT 10 s); notification-based recovery should move or bound this. (b) `active_endpoints` treats every GetDefaultAudioEndpoint failure as "no default endpoint", not only E_NOTFOUND; distinguish them when `output_device = "default"`.

## [fable] 2026-12-06 20:22 UTC · decision
Gate 1 verdict (2026-12-06): PASS after rewrite and split. The story text predated v0.2.0; requirements and acceptance are rewritten against `dev` at 5aa5268.

D1. What already exists. `dev` already closes a faulted stream, runs the 10 ms no-device service loop and reopens every 1 s (9e27ae, `Server::run`), and the DSP side of a reopen at another `fs_out` is tested (`loss_service_and_reopen_at_44k1_keeps_the_pitch`, clock `device_open_at_a_new_fs_out`). So this story is hardening, SPEC alignment and hardware proof, not a new recovery mechanism.

D2. Core kept here (one PR): non-blocking reopen (R1), reopen log rate limit (R2), the `E_NOTFOUND` distinction (R3, from the 9e27ae Gate 2 note), SPEC edits (R4), hardware checks with a client streaming (R5).

D3. Split out: `IMMNotificationClient` is e89c32 (IMMNotificationClient: reopen on device notifications and follow the default endpoint), ready, release:0.2.1, blocked by this story. Reason: it is a COM callback object (new `unsafe` surface, the `windows` crate's `implement` support, calls on a system thread) and is not needed for the M2 verification line "unplug/replug and a Sound-settings rate change recover without a restart": the 1 s poll gives that. It also carries the one behaviour the poll cannot give, following a default-endpoint change when `output_device = "default"`. It is not a blocker of the 7793e1 (Hardware verification: C → A 1 h soak) soak.

D4. Integer PCM does not belong here and is not planned. In shared mode `GetMixFormat` returns the audio engine format, 32-bit float on every endpoint measured (A and C); the integer path could not be exercised on any project machine. This story aligns SPEC §6.1 and §5.10 with the float-only rule of 9e27ae D7 (accepted by the human 2026-12-04 for 0.2.0). The implementation is parked as 8e4b9c (Integer PCM (16/24/32-bit) WASAPI render mix formats), backlog, no release tag, with a question for the human (drop or keep). The 2026-12-04 context note below ("this story also owns the PCM render formats") is superseded by this.

D5. This story absorbs two items of ac9c71 (Triage: v0.2.0 Gate 3 audit follow-ups): the SPEC §6.1 PCM text (R4) and the reopen blocking the host thread (R1). ac9c71 was edited in this commit to remove them, with a note.

D6. Reopen design. Streams are not `Send` (`lanmixer-audio` lib docs; the runtime tests rely on it), so the open is not moved to a helper thread that hands the stream over. The backend already opens on its own thread and reports through a channel; the host polls that channel (begin/poll). The 10 s limit stays as it is (the attempt resolves to the timed-out error and the thread cleans up by itself), so a hung audio service still costs at most one stray thread per attempt, as today, but no longer stops the service loop. The first attempt stays 1 s after the loss (existing tests assert it; an immediate first attempt is left to e89c32).

D7. Startup is unchanged: a missing or unsupported device at startup is still exit 1 (SPEC §4.C "fails startup"). Starting without a device is not in scope.

D8. Hardware. The 9e27ae unplug/replug was with the server idle, so the slot re-prime and the `fs_out` recompute have not run on hardware; both checks here run with a mock tone client streaming on 127.0.0.1 (no machine C needed). The unplug is the only step that physically needs the human (once, 65 s, to also see the log rate limit). The rate change can be run by an agent, but only by changing a system setting; see Q1. Observed today (read-only registry and PnP listing, 2026-12-06 about 20:15 UTC): the "Speakers (Mesh Card)" endpoint is in state 4 (not present), so the DAC is unplugged or off right now; its stored device format is 48000 Hz, 2 channels, 32 bit. Active render endpoints are "Speakers (Realtek(R) Audio)" (48000 Hz, 32 bit) and "Speakers (Sonic Studio Virtual Mixer)". The agent shell is not elevated.

Rubric (PLAN §5): acceptance items are named tests or recorded hardware runs; RT rules untouched (no change on the render thread; the host thread is not an RT thread but its 10 ms pass is what R1 protects); trust model (PLAN §6 item 15) not affected, no new input from the network; public API changes (`begin_open`, `PendingOpen`) are reflected in SPEC §6.1 and the module docs.

## [fable] 2026-12-06 20:22 UTC · question
Hardware triggers on A: what may an agent do? (The code PR does not wait for this; only the hardware acceptance items do.)

(a) Sound-settings rate change. There is no documented API for it. An agent can do it in one of two ways, and either one changes a system setting: the default format (shared-mode rate and bit depth) of the endpoint under test, from 48000 Hz to 44100 Hz and back to 48000 Hz at the original bit depth. While it is changed, every application playing on that endpoint has its stream invalidated (a short dropout, and applications that do not recover stay silent until restarted). Way 1: drive the Sound control panel (`mmsys.cpl`, device Properties, Advanced, Default Format) with desktop control (computer use); no download, no elevation. Way 2: an undocumented COM call (`IPolicyConfig::SetDeviceFormat`), through a downloaded third-party tool (for example NirSoft `svcl.exe /SetDefaultFormat`). Recommended: way 1. If neither is allowed, it is a human step: change the format twice in the Sound control panel while the agent watches the log.

(b) The DAC ("Speakers (Mesh Card)") is not present on A right now (endpoint state 4). Please plug it in or switch it on before the hardware checks. If it should stay unplugged, may the rate-change check run on "Speakers (Realtek(R) Audio)" instead (a -30 dBFS 997 Hz tone would play on whatever is connected to it)?

(c) Unplug/replug stays a human step (one unplug of at least 65 s, one replug). An agent alternative exists but needs an elevated shell, which the agent does not have: `Disable-PnpDevice` then `Enable-PnpDevice` on the DAC. It removes the device for every application while disabled, Windows may move the default endpoint to another device meanwhile, and if the run dies between the two commands the DAC stays disabled until re-enabled in Device Manager. Do you want that (you would start an elevated session or accept one UAC prompt), or will you do the one unplug/replug?
