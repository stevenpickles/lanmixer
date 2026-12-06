---
title: "WASAPI device invalidation recovery"
status: "done"
rank: 20
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T21:35:08Z"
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
- [x] `a_pending_reopen_does_not_pause_the_service_loop` (`runtime.rs` tests): with a stub factory whose reopen stays pending for 500 ms, `service_passes` grows by at least 15 during those 500 ms, and `device_opens` becomes 2 afterwards
- [x] `reopen_attempts_do_not_overlap` (`runtime.rs` tests): with a reopen pending for 2.5 s, the stub counts exactly 1 begun attempt until it completes
- [x] `a_stop_during_a_pending_reopen_shuts_down_promptly` (`runtime.rs` tests): with a reopen that never completes, `Server::run` returns within 1 s of the stop signal
- [x] `reopen_failures_log_on_change_and_once_a_minute` (`runtime.rs` tests, the R2 helper): first failure logged; the same message repeated is suppressed until 60 s; a changed message is logged at once; the success line carries the failed-attempt count
- [x] `a_session_survives_device_loss_and_reopen` (`crates/lanmixer/tests/server_runtime.rs`): a streaming raw-socket client, `report_device_lost`, then within 5 s the same session (same `client_id` and generation, no `goodbye`) is Streaming again and `device_opens` is 2
- [x] `only_e_notfound_means_no_default_endpoint` (`win_common.rs` or `wasapi_core.rs` tests, Windows): `E_NOTFOUND` classifies as no default; `E_FAIL` and `E_ACCESSDENIED` classify as errors
- [x] Windows: `pending_open_of_an_unknown_device_fails_without_blocking` (`win_playback.rs` tests): `begin_open` returns in under 50 ms, and `poll` yields `DeviceNotFound` within `OPEN_TIMEOUT`
- [x] Still passing unchanged: `device_loss_runs_service_passes_and_reopens_after_1_s`, `a_stream_fault_closes_and_reopens_the_device`, `loss_service_and_reopen_at_44k1_keeps_the_pitch`
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; `LANMIXER_HW_DAC="Mesh Card" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture` passes on A (3 tests)

SPEC and docs:
- [x] SPEC §6.1 and §5.10 say 32-bit float only and name 8e4b9c; `grep -n "16/24/32" docs/SPEC.md` finds nothing normative
- [x] SPEC §6.1 and §5.3.4 describe the non-blocking 1 s reopen and name e89c32 for `IMMNotificationClient`; the `runtime.rs` and `win_playback.rs` module docs match

Hardware on A (hw:win-a; report as a Skald note with `docs/hw-report-template.md`, log excerpts with timestamps). Setup as R5; the server and client processes are not restarted during any check:
- [ ] Rate change with a client streaming: the DAC's default format is changed from 48000 Hz to 44100 Hz (or another §4.C rate the device offers; if it offers none, a bit-depth change, noted) and back. Each time the log shows "output device lost", then "output device reopened" with the new `fs_out` within 3 s; the client's session stays connected (no reconnect, same generation); its slot is Streaming and locked again within 15 s of the reopen (TH-6); `underrun` and `rebuffers` do not increase after that. The original format is restored and confirmed (48000 Hz, the original bit depth). Trigger: an agent if Q1 allows it, else the human
- [ ] HUMAN STEP (one unplug and one replug, nothing else): unplug the DAC for at least 65 s with the client streaming, then replug. While it is away: service passes continue (telemetry lines at 1 Hz), the reopen-failure WARN appears at most once per 60 s after the first; after the replug "output device reopened" within 3 s of the endpoint being active again, the session stays connected, and the slot is Streaming and locked within 15 s
- [x] Pre-merge hw smoke report from A (PLAN §3 Gate 2 step 7): 60 s of the tone with the final commit, 0 underruns after lock, no WARN or ERROR lines

## Changelog

The server no longer stalls while it tries to reopen a lost output device: reopen attempts run in the background every second, and audio sessions and telemetry keep running. While the device stays away, a repeated reopen failure is logged at most once a minute, and the reopen line says how long the device was away. With `output_device = "default"`, an error looking up the default device is now reported as such instead of as "no default endpoint".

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

## [claude] 2026-12-06 20:24 UTC · decision
Human decisions, 2026-12-06 (relayed by the orchestrator):
1. The Mesh Card is not present this week. The hardware checks (acceptance 12-14) run on "Speakers (Realtek(R) Audio)" instead, with a quiet tone. The Mesh Card re-check is deferred until it is back.
2. Rate change (item 12): an agent changes the endpoint's default format through the classic Sound control panel (mmsys.cpl) with desktop control, then restores it. No downloads.
3. Unplug/replug (item 13): an agent uses Disable-PnpDevice / Enable-PnpDevice on the Realtek render device (the human accepts a UAC prompt). The run must always re-enable the device in a finally path.
4. Integer PCM render formats (8e4b9c) are dropped from v1. 8e4b9c is closed in this branch; SPEC §6.1 and §5.10 say float-only without naming a follow-up story.
This answers Q1.

## [claude] 2026-12-06 20:24 UTC · decision
Answers Q1 [fable] 2026-12-06 20:22 UTC · Hardware triggers on A: what may an agent do? (The code PR does not wait for this; only the hardware acceptance items do.)
Answered by the human 2026-12-06: see the decision note (Realtek instead of the Mesh Card; rate change by an agent via mmsys.cpl; Disable/Enable-PnpDevice by an agent with a UAC prompt and a finally re-enable).

## [opus-worker] 2026-12-06 20:40 UTC · handoff
Handoff (opus-worker): code, tests and SPEC done (acceptance 1-11); hardware items 12-14 prepared, not run.

Commits on feature/06af49/device-recovery: 9188153 (audio), 8259cb3 (server), and the SPEC/story commit after them.

Files changed
- crates/lanmixer-audio/src/win_playback.rs: `WasapiPlayback::begin_open -> Result<PendingOpen, AudioError>` (spawns the backend thread, returns at once; only a spawn failure is an error). `PendingOpen::poll()` is a try_recv: None while pending, else the stream or the error; it returns the existing timed-out error once OPEN_TIMEOUT has passed since begin_open; after a result it returns `Stopped`. `PendingOpen::wait()` blocks for the rest of OPEN_TIMEOUT; `open` = begin_open + wait. Dropping a PendingOpen does not wait (the thread finds the channels closed and releases). Render thread, callbacks and render loop untouched. Module docs: two-phase open; IMMNotificationClient is e89c32.
- crates/lanmixer-audio/src/wasapi_core.rs: `is_no_default_endpoint(code)` (pure; only E_NOTFOUND). IntegerPcm text no longer points at a story.
- crates/lanmixer-audio/src/win_common.rs: `active_endpoints(en, flow, need_default)`. With "default", a GetDefaultAudioEndpoint failure other than E_NOTFOUND, or a failed GetId on the default, is returned as `Os` naming the call. A named lookup stays tolerant (nothing marked default). Capture shares the code through select_endpoint.
- crates/lanmixer/src/server/runtime.rs: `DeviceFactory = FnMut() -> PendingDevice` and `PendingDevice = FnMut() -> Option<Result<..>>` (a poll). `ready()` covers the WAV sink and stubs, which resolve at the first poll. The startup open waits (`wait_open`, 1 ms polls; a failure is still StartError naming the key, exit 1). Host loop: at most one attempt pending; a new one begins when none is pending and 1 s has passed since the previous one began (the first 1 s after the loss); polled once per tick after the service pass; dropped without waiting at stop. `ReopenLog` (pure, time passed in) gives the R2 rule. WARN "output device reopen failed (a repeat is logged at most once per 60 s)" carries message and attempts (attempts since the last line). INFO "output device reopened" carries fs_out, failed_attempts and away_ms. New pub const REOPEN_LOG_INTERVAL (60 s). Module docs: thread table and "Output device" rewritten.
- crates/lanmixer/src/server/render_host.rs: doc points at e89c32 for notification-based detection.
- crates/lanmixer/tests/server_runtime.rs: new integration test.
- docs/SPEC.md: §5.10 float-only (the integer formula is removed); §6.1 mix format bullet float-only (integer PCM is refused at open like a bad rate; on a reopen the host stays without a device and retries); new §6.1 bullet on the "default" E_NOTFOUND rule; §6.1 invalidation bullet: non-blocking 1 s attempts, at most one pending, 10 s attempt timeout, the R2 log rule, IMMNotificationClient and default-endpoint following are e89c32; §5.3.4 "Output device loss" says the attempts never pause the loop. `grep -n "16/24/32" docs/SPEC.md` finds nothing.
- Story 8e4b9c closed (done) with a decision note, per human decision 4. The SPEC names no follow-up story for integer PCM, which deviates from acceptance item 10's "name 8e4b9c" as the human directed.

Tests (Windows, A; debug unless marked)
- a_pending_reopen_does_not_pause_the_service_loop: 43-44 service passes in a 450 ms window inside the 500 ms pending reopen (5 runs; the threshold is 15); device_opens 2 afterwards.
- reopen_attempts_do_not_overlap: begun stays 2 (startup plus 1 reopen) for the whole 2.5 s pending attempt, which completes after at least 2.3 s; still 2 afterwards.
- a_stop_during_a_pending_reopen_shuts_down_promptly: run returned 7-11 ms after the stop (5 runs); the limit is 1 s.
- reopen_failures_log_on_change_and_once_a_minute: pure, at 1 s attempts. First logged (1), repeats suppressed 2-60 s, logged at 61 s with 60 attempts, a change logged at once (and a change back), the success gives 65 failed and away 66.25 s.
- a_session_survives_device_loss_and_reopen: same client_id and generation Streaming again in a sample read after the reopen, 3.0 s after the loss (5 runs, 2.99-3.00 s; the limit is 5 s); device_opens 2; no goodbye on the control connection.
- only_e_notfound_means_no_default_endpoint (in wasapi_core, so it also runs on Linux): E_NOTFOUND true; E_FAIL, E_ACCESSDENIED, AUDCLNT_E_SERVICE_NOT_RUNNING and S_OK false.
- pending_open_of_an_unknown_device_fails_without_blocking: begin_open well under 50 ms; resolved after 7.5 ms (7 polls, slowest poll 11 µs) with DeviceNotFound on A. CI without an audio service accepts an Os error, like the existing open_unknown_device_fails_promptly. Also dropping_a_pending_open_does_not_wait.
- Unchanged and passing: device_loss_runs_service_passes_and_reopens_after_1_s, loss_service_and_reopen_at_44k1_keeps_the_pitch, a_stream_fault_closes_and_reopens_the_device. The last one has a one-line edit: its factory closure is wrapped in the test helper `sync_factory(..)`, because the factory type changed. Its body and asserts are unchanged.
- cargo fmt --all --check, cargo clippy --workspace --all-targets -D warnings, cargo test --workspace (all green), and RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps: pass on Windows. Linux not built locally (the new portable code is in wasapi_core, which is compiled everywhere with dead_code allowed; log_opened is cfg(windows)); CI will confirm.
- Item 9 hardware part: the Mesh Card is absent. Per human decision 1, ran `LANMIXER_HW_DAC="Realtek" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture`. 6 passed (the 3 render tests plus 3 loopback capture tests). Render by name and default (Realtek is the default now): 501 callbacks, 240480 frames in 5 s, mean interval 10.000 ms at a 10.000 ms period (480 frames), stop 8.8 / 10.3 ms; per-wake path allocation-free. Mesh Card re-run deferred.

Not done: 12-14 (hardware, Realtek per the human decisions). Everything to run them is in scratchpad\hw-06af49\ (README.md with steps; server.toml with output_device "Realtek"; client-tone-997.toml at -40 dBFS; start-session.ps1 / stop-session.ps1; pnp-cycle.ps1, elevated, always re-enables in finally; read-format.ps1, read-only, shows Realtek's stored format: 48000 Hz, 24 valid bits in a 32-bit container; analyze.py; server-mesh.toml for the deferred re-check). No device setting was changed by this worker.

## [claude] 2026-12-06 21:34 UTC · context
Hardware smoke on A (acceptance 14), run by the orchestrator 2026-12-06 21:13-21:15 UTC, commit 1dc372b, release build:
- Machine A (Windows 11), output "Speakers (Realtek(R) Audio)" (the Mesh Card was absent; human decision), WASAPI shared mode, 48000 Hz 2 ch 32-bit float, IAudioClient3 at period 480, mmcss=ok. Local mock client on 127.0.0.1, 997 Hz at -40 dBFS, drift 100 ppm.
- 75 s run: client 0 gen 1 Streaming from the first telemetry line; underrun=0, rebuffers=0, reacquires=0, render_faults=0, lost=0, late=0 throughout; target 26.15 ms, fill 26.17 ms at the end; delta_ppm settled near +100 (the mock's drift).
- Server log: no WARN or ERROR. Client log: two WARN lines at shutdown only (server goodbye reason=Shutdown, then control connect failed), from stopping the server before the client.
- Both processes exited 0 on Ctrl-Break.
Logs: scratchpad\hw-06af49\smoke-server.log, smoke-client.log.

## [fable] 2026-12-06 21:34 UTC · decision
Gate 2 (Fable) on PR #97 at 1dc372b: APPROVE the code, no blocking finding in the diff; CI green on all 10 checks. Threading audit of the pending open: COM objects, event and MMCSS registration live and die on the backend thread inside its apartment; a dropped or timed-out pending open detaches the thread, which releases on its own; failed attempts are joined after reporting (no leak). Render path untouched.
Blocking for running item 13 (not for the diff): pnp-cycle.ps1 did not guarantee the re-enable; fixed by the orchestrator (5 guarded attempts, best-effort logging, exit 4 with the recovery command, "do not close" banner).
Non-blocking findings filed as one triage story: join on the host thread in the poll path; detached threads accumulate with a hung audio service; timeout-arm comment wording; tight timing bounds in three tests; R3 wiring only tested through the pure helper; alternating messages defeat the log limit; items 9 and 10 ticked with deviations (annotated by decision note); hardware scripts should also check the endpoint is active and the default unchanged after the cycle.

## [claude] 2026-12-06 21:35 UTC · decision
Human decision (2026-12-06, AskUserQuestion): merge 06af49 on its Gate 2 code review and the passing hardware smoke (item 14). The rate-change check (item 12) was attempted (session started 21:15 UTC) but skipped by the human (no desktop control in the orchestrator session, so it needed the human by hand); the device disable/enable check (item 13) was not run. Both move to follow-up story (3d1352 (Hardware checks for 06af49 on A)), to run when the human is available. Items 9 and 10: met with the documented deviations (wasapi_hw run on Realtek, not the Mesh Card; the SPEC names no story for integer PCM, which was dropped from v1).
