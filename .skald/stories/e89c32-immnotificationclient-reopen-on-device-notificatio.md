---
title: "IMMNotificationClient: reopen on device notifications and follow the default endpoint"
status: "done"
rank: 320
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["06af49"]
assignee: "opus-worker"
created_at: "2026-12-06T20:20:23Z"
updated_at: "2026-12-08T20:11:04Z"
---
## Requirements

Split from 06af49 (WASAPI device invalidation recovery) at its Gate 1 (2026-12-06); rewritten at this story's Gate 1 (Fable, 2026-12-08) against `dev` at 3f338a4. Decisions D1-D10 are in the Gate 1 note below.

State on `dev`: a device error ends the WASAPI render loop and sets the fault flag; the host loop (`Server::run`, `crates/lanmixer/src/server/runtime.rs`) closes the device, runs the 10 ms service loop and begins a non-blocking reopen every `REOPEN_PERIOD` (1 s), the first 1 s after the loss (06af49). Nothing listens to Windows device notifications. With `output_device = "default"`, a change of the default render endpoint does not fault the stream, so the server keeps playing on the old endpoint. This story adds the `IMMNotificationClient` half of SPEC §6.1.

R1. Device watch in `lanmixer-audio` (new, public, shared with the client story 95f520).
- A cross-platform module `crates/lanmixer-audio/src/device_watch.rs` with no `unsafe`:
  - `DeviceSignal` (shared through `Arc`): an `events` counter (`AtomicU64`: something about the endpoints changed), a `default_changes` counter (`AtomicU64`) and the ID of the current default console render endpoint (`Option<String>` behind a `Mutex`; `None` when there is no default). Readers: `events()`, `default_changes()`, `default_render_id()`. One writer entry point that tests and the Windows backend share (for example `notify(default_id: Option<String>)`): it bumps `events`, and bumps `default_changes` and stores the ID only when the ID differs from the stored one. This is the seam for the stub notifier in every test below.
  - `DeviceWatch::start(signal: Arc<DeviceSignal>) -> Result<DeviceWatch, AudioError>`: Windows starts the watch thread (below); other OSes return an "unsupported" error without spawning anything. Dropping the `DeviceWatch` stops and joins the thread.
- Windows backend `crates/lanmixer-audio/src/win_notify.rs` (private, `cfg(windows)`; all new `unsafe` is here, each block with a `SAFETY:` comment):
  - A thread `lanmixer-device-watch` owns all COM work, as the render backend thread does (no COM interface crosses a thread, no `unsafe impl Send`/`Sync`): `ComApartment` (MTA), `device_enumerator()`, the callback object, `RegisterEndpointNotificationCallback`, the first default lookup (so `default_render_id()` is right before any notification), then the report to `start` (which waits for it, at most 2 s). It then sleeps until a callback or the stop wakes it. On a wake it reads the default console render endpoint's ID (`GetDefaultAudioEndpoint(eRender, eConsole)` then `GetId`; `E_NOTFOUND` means `None`, classified with the existing `is_no_default_endpoint`; any other error keeps the stored ID) and calls the signal's writer. At stop: `UnregisterEndpointNotificationCallback`, release everything, `CoUninitialize` last. A failed registration is the `Err` of `start`.
  - The callback object is `#[implement(IMMNotificationClient)]` from the `windows` crate (`windows-implement` is already in `Cargo.lock` through `windows-core`; no new crate, and `windows` features are added only if the build needs them). The callbacks run on a system thread. Each one does at most: atomic operations and one non-blocking wake of the watch thread (`SetEvent` on a `win_common::Event`, or `Thread::unpark`). No allocation, lock, logging or COM call, no read of the ID string argument, and an `AbortOnPanic` guard (SPEC §5.1: a panic in an OS callback aborts). They always return `S_OK`.
  - Which callbacks wake the thread: `OnDeviceAdded`; `OnDeviceStateChanged` (any new state: an endpoint that leaves can change the default); `OnDeviceRemoved`; `OnDefaultDeviceChanged` (any flow and role; the thread's own lookup decides whether the console render default changed). `OnPropertyValueChanged` does nothing (it fires on volume and other property writes).
- `lib.rs` module docs: list both files and state the thread and callback rules.

R2. Server: reopen at once on a notification (`crates/lanmixer/src/server/runtime.rs`).
- `output_backend = "wasapi"`: `Server::bind` starts one `DeviceWatch` after the startup open and keeps it until shutdown (dropped after the device stop, so shutdown order is otherwise unchanged; its stop must not add more than 100 ms to shutdown). A failed `start` is one WARN naming the error and never fatal: the server then behaves as on `dev` today (1 s poll only). The outcome is a field on the `server listening` line: `device_watch=ok|unsupported|failed|off` (`off` for the WAV backend, which starts none).
- While no device is open: when `events()` has grown since the host last looked, the next reopen attempt begins at that host tick instead of at `next_reopen`, if none is pending and at least `NOTIFY_REOPEN_GAP` (new constant, 100 ms, *provisional*) has passed since the previous attempt began. A notification that arrives while an attempt is pending, or inside the gap, is remembered: the attempt begins when the pending one has resolved (as a failure) and the gap has passed. At most one attempt is pending, as today. The 1 s poll stays as the fallback and its timer restarts at each attempt begun.
- The "output device reopened" line gains `trigger=notification|poll|default` (what began the successful attempt; `default` is R3). `RuntimeStats` gains what the tests need: the watch outcome and the trigger of the last reopen.
- The host reads the signal with atomic loads once per tick; it takes the signal's mutex only when `default_changes()` changed.

R3. Server: follow the default endpoint (`runtime.rs`; `render_host.rs` if it needs an accessor for the open stream's ID).
- Only with `server.output_device = "default"` (the literal request, `DEFAULT_DEVICE`). A named device never follows; a default change is then only an R2 event.
- While a device is open, whenever `default_changes()` has grown since the host last compared, and once after every completed (re)open: if `default_render_id()` is `Some(id)` and `id` differs from the open stream's `DeviceInfo::id()`, the host closes the stream through the existing device-lost path (slots re-prime, sessions stay), logs at INFO `default output device changed; reopening` (not the "output device lost" WARN), and begins a reopen at that tick (it does not wait 1 s or for the gap). `None` (no default endpoint) or an equal ID does nothing: the open device keeps playing. So a re-announced unchanged default causes no break, and a default that changes again while a reopen is pending is caught by the comparison after the open completes.
- If the open on the new default fails, the host is in the ordinary no-device state (1 s poll, R2 notifications, the 06af49 failure logging).
- No change on the render thread, in the render loop or in `wasapi_core` (PLAN §6 item 11).

R4. SPEC and docs (same PR).
- §6.1: replace the last two sentences of the invalidation bullet ("Reopening on an `IMMNotificationClient` callback ... is not implemented yet") with the R2 and R3 behaviour, including the 100 ms gap, the fallback when the watch cannot start, and that a named device does not follow the default.
- §5.3.4 "Output device loss": reopen attempts every 1 s, or at once on a device notification.
- §5.1: the `IMMNotificationClient` callbacks are OS callbacks, not audio threads; state their rule (atomics and one non-blocking wake). §2 tree: `device_watch.rs`, `win_notify.rs`. Appendix B.1: `NOTIFY_REOPEN_GAP` as provisional.
- §6.2 keeps its "not implemented yet (story `95f520`)" sentence for the client.
- Module docs of `runtime.rs` (thread table: `lanmixer-device-watch`; "Output device") and `win_playback.rs` (last paragraph no longer says "is story e89c32").
- Add a `## Changelog` section to this story before Review.

Out of scope: the client following the default endpoint (95f520, which reuses `DeviceSignal`/`DeviceWatch` unchanged and adds no second COM callback); the WAV backend; Linux and macOS; a replug measurement on hardware (cae983, later, human step); IPolicyConfig or any other API that changes device settings in shipped code.

## Acceptance

Tests (CI, all OSes unless marked; the runtime tests use a stub factory and a `DeviceSignal` driven by the test, no real device):
- [x] `device_watch` tests, `signal_counts_events_and_default_changes`: `notify` with the same ID bumps `events` only; with another ID, or `None` after `Some`, it bumps both and `default_render_id()` returns the new value
- [x] Windows, `win_notify` tests, `callbacks_through_the_com_interface_wake_the_watch`: the callback object is cast to `IMMNotificationClient` and called through the interface (this is the in-process fake notification): `OnDeviceAdded`, `OnDeviceRemoved`, `OnDeviceStateChanged` (active and disabled) and `OnDefaultDeviceChanged` (with an ID and with a null ID) each return `Ok` and each produce one wake; `OnPropertyValueChanged` returns `Ok` and produces none
- [x] Windows, `win_notify` tests, `callbacks_do_not_allocate`: the same calls under `lanmixer-testkit::no_alloc` allocate nothing
- [x] Windows, `device_watch_starts_and_stops_promptly`: `DeviceWatch::start` returns within 2 s with `Ok` or `Err` (a CI runner may have no audio service), and the drop returns within 1 s; non-Windows: `device_watch_is_unsupported_off_windows` (an error, no thread)
- [x] `a_notification_starts_a_reopen_at_once` (`runtime.rs` tests): device reported lost, a notification 100 ms later; the stub factory has begun 1 attempt within 100 ms of the notification (the poll alone would begin it 1 s after the loss) and "reopened" carries `trigger=notification` (assert on the recorded trigger, not on log text)
- [x] `notifications_neither_overlap_nor_storm_reopens`: with an attempt pending, 20 notifications begin no second attempt; with a factory that always fails and a notification every 10 ms for 500 ms, at most 6 attempts begin
- [x] `a_notification_during_a_failing_attempt_is_not_lost`: a notification while an attempt is pending that then fails begins the next attempt within 150 ms of the failure, not at the 1 s poll
- [x] `a_default_change_reopens_an_open_default_device`: request `"default"`, open stream ID `A`; the signal reports default `B`; within 200 ms the device is closed and a reopen begun, and `device_opens` is 2 after it resolves
- [x] `an_unchanged_or_missing_default_keeps_the_open_device`: the signal re-announces `A`, then reports `None`; 300 ms later `device_opens` is still 1 and no attempt was begun
- [x] `a_named_device_does_not_follow_the_default`: request `"Stub"`, the signal reports default `B`: `device_opens` stays 1
- [x] `a_default_change_during_a_pending_reopen_is_followed`: the default becomes `C` while the reopen opened for `B` is pending; after it resolves with ID `B` the host reopens again without a further notification, and the final open has been requested after `C` was reported
- [x] `a_failed_device_watch_keeps_the_1_s_poll`: with a watch that failed to start, the server binds, `device_watch=failed` is recorded in `RuntimeStats`, and `device_loss_runs_service_passes_and_reopens_after_1_s` behaviour holds
- [x] `a_session_follows_a_default_change` (`crates/lanmixer/tests/server_runtime.rs`): a streaming raw-socket client, the signal reports another default; within 5 s the same session (same `client_id` and generation, no `goodbye`) is Streaming again and `device_opens` is 2
- [x] Still passing unchanged: `device_loss_runs_service_passes_and_reopens_after_1_s`, `a_stream_fault_closes_and_reopens_the_device`, `a_pending_reopen_does_not_pause_the_service_loop`, `reopen_attempts_do_not_overlap`, `a_stop_during_a_pending_reopen_shuts_down_promptly`, `a_session_survives_device_loss_and_reopen`
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` (with `-D warnings`) pass on A; CI is green on the PR (Windows and Linux), `cargo deny check` unchanged (no new crate in `Cargo.lock`)

SPEC and docs:
- [x] SPEC §6.1, §5.3.4, §5.1, §2 and Appendix B.1 updated as R4; `grep -n "e89c32" docs/SPEC.md` finds no "not implemented yet"
- [x] Module docs of `runtime.rs`, `win_playback.rs` and `lanmixer-audio/src/lib.rs` match; every new `unsafe` block has a `SAFETY:` comment; `## Changelog` section added

Hardware on A (hw:win-a; report as a `--kind handoff` note with `docs/hw-report-template.md`; release build of the branch; mock tone client at -45 dBFS on A's LAN address; a scratch `state_dir`, so the user's burst memory file is not written; confirm first that no cargo, rustc or test process is busy):
- [x] H1, agent, changes nothing on the machine: server with `output_backend = "wasapi"`, `output_device = "default"`, 60 s. The `server listening` line has `device_watch=ok`; 0 underruns after lock; no WARN or ERROR line; both processes exit 0 on Ctrl-Break, and `server stopped total=` is within 100 ms of the same run on the `dev` binary. Also `LANMIXER_HW_DAC="Realtek" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture` passes, with one new ignored test `wasapi_hw_device_watch_registers` that requires `DeviceWatch::start` to be `Ok` and `default_render_id()` to equal the ID that `--list-devices` marks as default
- [x] H2 (reworded at Gate 2, 2026-12-08): **changes the default playback device of A for about 2 minutes; only after the human's answer to Q1** (who triggers it: an agent with a scratch script, or the human with two clicks in the Sound flyout). A has two active render endpoints today: "Speakers (Realtek(R) Audio)" (default) and "Speakers (Sonic Studio Virtual Mixer)". With `output_device = "default"` and the client streaming: the default is switched to the other endpoint and, at least 20 s later, back. Each time the log shows `default output device changed; reopening`, then "output device reopened" naming the new endpoint with `trigger=default`, less than 1 s after the switch; the session stays connected (same generation, no reconnect); the slot is Streaming and locked again within 15 s (TH-6). Then the same two switches with `output_device = "Realtek"`: no reopen, no log line, `underrun` and `rebuffers` unchanged. Afterwards `--list-devices` shows the original default again, and the note says so The "Streaming and locked again within 15 s" clause applies to the leg that returns to Realtek; on the Sonic Studio leg H2 shows the notification, the follow and the named-device behaviour only, and that endpoint's lock is deferred to e96666 (it opens at a 128-frame period and does not stream; not this story's code)
- [x] Pre-merge hw smoke (PLAN §3 Gate 2 step 7): H1 on the final commit counts as it

## Gate 1 notes for the worker

- Windows fires several callbacks for one user action (one `OnDefaultDeviceChanged` per role, state changes around a plug). The design above needs no debounce: wakes coalesce, the watch thread does one lookup per wake, and `default_changes` moves only when the ID differs.
- `UnregisterEndpointNotificationCallback` waits for callbacks in flight and must not be called from a callback; the watch thread is the only caller.
- The test seam for the runtime is the `DeviceSignal` handed to `bind_inner` beside the factory (tests pass their own and never start a `DeviceWatch`).

## Changelog

On Windows the server now listens for audio device notifications: when the output device comes back (or another one is added) it reopens at once instead of on the next 1 s retry, and with `output_device = "default"` it follows a change of the Windows default playback device, moving playback to the new device while clients stay connected. A named `output_device` stays on that device.

## [fable] 2026-12-08 14:07 UTC · decision
Gate 1 verdict (Fable, 2026-12-08): PASS after rewrite. One worker (Opus), one PR, finishable on A alone this week. Requirements and acceptance rewritten against `dev` at 3f338a4. One follow-up story filed (cae983); one question for the human (Q1, the default switch on A).

What I checked: 06af49 (blocker) is done and on `dev`: the reopen is begun and polled (`DeviceFactory`/`PendingDevice`, `REOPEN_PERIOD`), `is_no_default_endpoint` exists, and SPEC §6.1 names this story for the missing half. No code registers an `IMMNotificationClient`. `windows` is pinned at 0.101.0 and `windows-implement` is already in `Cargo.lock` through `windows-core`, so `#[implement]` needs no new crate. fc1f21 (the other blocker of 95f520) is done.

Decisions:
- D1. Where the COM object lives: in `lanmixer-audio` (PLAN §6 item 17 keeps `unsafe` there; the `lanmixer` crate has no `windows` dependency), in a private `win_notify.rs` behind a cross-platform `device_watch.rs`. A dedicated thread `lanmixer-device-watch` owns the enumerator and the registration. Reason: the render backend thread exists only while a device is open, and the main use is the time when none is; the host thread has no COM apartment. This keeps the 9e27ae rule that no COM interface crosses a thread.
- D2. The callbacks do only atomics and one non-blocking wake; the default lookup runs on the watch thread, not in the callback (Microsoft's rule: callbacks must not block or call back into the enumerator's registration). They are OS callbacks (abort on panic) but not audio threads; SPEC §5.1 gets one sentence.
- D3. The host follows a default change by comparing endpoint IDs (the watch thread's looked-up default against the open stream's `id()`), not by reacting to every `OnDefaultDeviceChanged`. Reason: Windows sends that callback once per role and re-announces an unchanged default around plugs; reopening on each would put a re-prime gap into the audio for nothing. The ID string lives behind a mutex between two non-real-time threads (watch and host); the host touches it only when the change counter moved.
- D4. The comparison also runs once after every completed open, so a default that changes during a pending reopen is not missed (test `a_default_change_during_a_pending_reopen_is_followed`).
- D5. A named `output_device` never follows the default. No default endpoint (`None`) never closes an open device.
- D6. Notification-triggered attempts are limited by a 100 ms gap between attempt starts (`NOTIFY_REOPEN_GAP`, provisional): a plug produces several callbacks, the first of which can arrive before the endpoint is active, so the next one must be able to retry, but a storm must not spin opens. The 1 s poll stays as the fallback.
- D7. A watch that cannot start is a WARN and the `dev` behaviour (poll only), never a start error: Windows CI runners may have no audio service, and the notification path is an optimisation plus the default-follow feature.
- D8. Split with 95f520 (client follows the default render endpoint): this story delivers `DeviceSignal`/`DeviceWatch` as a public `lanmixer-audio` API that reports the default console *render* endpoint, which is also what a loopback capture with `capture_device = "default"` records. 95f520 consumes it unchanged in the capture supervisor (compare with the capture's endpoint ID; wake the retry wait on `events`) and adds no COM code. Nothing of the client is touched here. 95f520's blockers stay e89c32 and fc1f21 (done). Noted on 95f520.
- D9. Hardware. No step changes a device setting without the human. H1 (agent, changes nothing) is the pre-merge smoke and proves registration, the first default lookup and clean unregistration on A. The agent-runnable fake notification is the CI test that calls the callback object through its COM interface in-process. H2 is the only proof that a real Windows notification moves the output; it needs the default playback device of A switched to the second endpoint and back (Q1). A replug check needs a device to leave and return (USB replug or a UAC-prompted disable/enable), and the Mesh Card is not on A today (`--list-devices` on A, 2026-12-08: Realtek, default, and Sonic Studio Virtual Mixer), so it is cae983, blocked by this story, to run with 3d1352's device-away step. It does not block the merge.
- D10. Security and RT (PLAN §6 items 11, 15): nothing new on the render or network thread; endpoint IDs come from the OS, are only compared and logged, and are never used to build a path. The watch adds one sleeping thread.

Rubric: every acceptance item is a named test, a command or a recorded run with a bound. The 1 s reopen tests of 06af49 must pass unchanged.

## [fable] 2026-12-08 14:07 UTC · question
For the human (Gate 1, Fable, 2026-12-08), needed before hardware step H2, not before the code: H2 switches the default playback device of A from "Speakers (Realtek(R) Audio)" to "Speakers (Sonic Studio Virtual Mixer)" and back, twice (about 2 minutes in total), while a quiet test tone plays. Anything else playing on A moves with the default for that time. Who does it? (a) An agent, with a scratch PowerShell script that calls the per-user IPolicyConfig interface (undocumented, no elevation; it sets the default for all three roles and restores the original afterwards, checked with `--list-devices`); or (b) you, with two clicks in the taskbar Sound flyout each time, when an agent tells you. If neither is wanted this week, H2 moves to cae983 and the PR merges on H1 and the unit tests alone.

## [opus-worker] 2026-12-08 17:27 UTC · decision
Q1 answer as relayed to opus-worker by the coordinator on 2026-12-08: option (a), "Agent does it" (an agent switches the default playback device with a scratch IPolicyConfig script and restores it). opus-worker did not run H2 on this relay: changing the default playback device of A is a machine setting change, and the only consent for it reached the worker through another agent, not from the human. H2 needs the human's answer recorded first-hand (`skald answer e89c32 --question 1 ...` by the human), or the human runs the two switches from the Sound flyout (option b), or H2 moves to cae983. No device setting was changed; Q1 stays open.

## [opus-worker] 2026-12-08 17:27 UTC · handoff
Handoff (opus-worker, 2026-12-08). Branch feature/e89c32/immnotificationclient-reopen-on-device: 84ea95d (code, docs, SPEC), 72cf345 (log fields as plain values: H1 showed device_watch="ok"), plus this story commit. Not pushed.

Files: new crates/lanmixer-audio/src/device_watch.rs (DeviceSignal, DeviceWatch; all OSes, no unsafe), new crates/lanmixer-audio/src/win_notify.rs (#[implement(IMMNotificationClient)], lanmixer-device-watch thread; every unsafe block has SAFETY), lib.rs (modules, AudioError::Unsupported, DEFAULT_DEVICE public, docs incl. the callback rule), win_common.rs (device_id pub(crate)), wasapi_core.rs, win_playback.rs (docs), crates/lanmixer/src/server/runtime.rs (watch start, WatchCursor, NOTIFY_REOPEN_GAP 100 ms, default following, DeviceWatchState / ReopenTrigger, RuntimeStats fields, bind_with_device_signal / start_with_device_signal seams, module docs), render_host.rs (device_id, device_name), tests/server_runtime.rs, docs/SPEC.md (§2, §5.1, §5.3.4, §6.1, B.1), Cargo.toml + crates/lanmixer-audio/Cargo.toml (windows-core =0.101.0 direct: the #[implement] macro names ::windows_core; Cargo.lock gains only that edge, still 84 packages; cargo deny check ok).

Tests added: device_watch: signal_counts_events_and_default_changes, device_watch_starts_and_stops_promptly (Windows; start 6 ms, drop 0.3 ms) / device_watch_is_unsupported_off_windows; win_notify: callbacks_through_the_com_interface_wake_the_watch (wakes [1..7,7]), callbacks_do_not_allocate, the_watch_thread_is_named_and_reports_first, wasapi_hw_device_watch_registers (ignored, hw); runtime.rs: a_notification_starts_a_reopen_at_once, notifications_neither_overlap_nor_storm_reopens, a_notification_during_a_failing_attempt_is_not_lost, a_default_change_reopens_an_open_default_device (reopen begun about 4 ms after the change), an_unchanged_or_missing_default_keeps_the_open_device, a_named_device_does_not_follow_the_default, a_default_change_during_a_pending_reopen_is_followed, a_failed_device_watch_keeps_the_1_s_poll, device_watch_labels; server_runtime.rs: a_session_follows_a_default_change (same generation Streaming again 1.99-2.00 s after the change, device_opens 2, no goodbye).

Results on A: cargo fmt --check, clippy --workspace --all-targets -D warnings, cargo doc -D warnings clean; cargo test --workspace green (41 binaries, 0 failed); the six item-14 tests unchanged and passing. Linux not built locally (no target installed): CI must confirm.

H1 (scratchpad hw-e89c32, -40 dBFS 997 Hz mock client, output_device = "default" = Speakers (Realtek(R) Audio)):
- smoke on 72cf345: server listening device_watch=ok; 78 telemetry lines, 1 priming then 76 streaming, underrun 0, rebuffers 0 throughout, delta_ppm about 97.5 (client drift +100 ppm); 0 WARN/ERROR lines in the server log; server and client exit 0 on Ctrl-Break; server stopped total=31.5 ms (84ea95d run: 30.9 ms) vs dev 3f338a4 total=28.7 ms (within 100 ms).
- The client log has two WARN lines at the end of every run, dev included (server goodbye reason=Shutdown, then control connect timed out): shutdown order, not this story.
- LANMIXER_HW_DAC="Realtek" cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw: 7 passed; wasapi_hw_device_watch_registers start 6.1 ms, default_render_id {0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2} = the --list-devices default (Speakers (Realtek(R) Audio)), drop 0.13 ms.

Unmet: H2 (item 19) not run, no device setting changed; see the decision note: the Q1 answer reached me only through the coordinator. Item 15's CI part not ticked (no PR yet).

For Gate 2 (deviations from the story text):
1. Reopen-loop guard (WatchCursor::followed): after a reopen begun for default D, if the opened stream's ID still differs from D, the host does not leave it again for D; a different later default is followed, and any open that lands on the default, or a reopen by poll/notification, clears the guard. Without it a mismatch between the opened ID and the default would reopen every tick; the integration test needs it (the WAV sink's ID is its path).
2. Notification drop while open: the host reads the event count every tick, also while a device is open, and drops those events (R2 "since the host last looked"). A notification seen in the same tick as the fault, or after it, begins the reopen at once; one that arrives a tick or more before the fault is noticed is lost and the 1 s poll reopens. cae983 (a returning device) is not affected: the return notification comes while no device is open.
3. DeviceWatchState::Injected ("injected") for test seams only.
4. a_session_follows_a_default_change asserts only the reopened part of the ReopenRecord: the reopen follows within a host tick, faster than the 5 ms watcher sees the close or the stop record.

## [human] 2026-12-08 17:28 UTC · decision
Answers Q1 [fable] 2026-12-08 14:07 UTC · For the human (Gate 1, Fable, 2026-12-08), needed before hardware step H2, not before the code: H2 switches the default playback device of A from "Speakers (Realtek(R) Audio)" to "Speakers (Sonic Studio Virtual Mixer)" and back, twice (about 2 minutes in total), while a quiet test tone plays. Anything else playing on A moves with the default for that time. Who does it? (a) An agent, with a scratch PowerShell script that calls the per-user IPolicyConfig interface (undocumented, no elevation; it sets the default for all three roles and restores the original afterwards, checked with `--list-devices`); or (b) you, with two clicks in the taskbar Sound flyout each time, when an agent tells you. If neither is wanted this week, H2 moves to cae983 and the PR merges on H1 and the unit tests alone.
Agent does it: an agent switches A's default playback device between Speakers (Realtek(R) Audio) and Speakers (Sonic Studio Virtual Mixer) with a scratch IPolicyConfig script and restores the original. (The human's choice in the orchestrator session, 2026-12-08, recorded by the orchestrator.)

## [orchestrator] 2026-12-08 17:40 UTC · hardware-report
H2 run by the orchestrator on A, 2026-12-08 17:37 to 17:40 UTC. The opus-worker declined H2 on a relayed answer, so the orchestrator ran it under the human's own Q1 answer (option a, given directly to the orchestrator). Binary from e89c32 at 8c06628 (log: commit beee391, story-only changes after it). Mock tone at -40 dBFS. The scratch script `defdev.ps1` (IPolicyConfig SetDefaultEndpoint for roles 0, 1 and 2) and the runner `h2.ps1` are in the orchestrator's scratchpad `hw-e89c32/`, not in the repo.

* **Original default:** Speakers (Realtek(R) Audio), `{0.0.0.00000000}.{7aa2c978-ca3c-471a-8b14-4c737c13c8e2}`, for console, multimedia and communications.
* **Restored:** Realtek for all three roles, set in `finally` and read back at the end. No other setting was touched. No lanmixer process is left.
* **First attempt:** hung at session start before any switch (pipe inheritance in the runner). It was stopped, the default read back unchanged, and the runner fixed.
* **Default arm** (`output_device = "default"`):
  * Switch to Sonic Studio at 17:37:36.50 (the script start, including PowerShell start-up). `default output device changed; reopening` at 37.232, and `output device reopened device=Speakers (Sonic Studio Virtual Mixer) trigger=default away_ms=21` at 37.254, 0.76 s after the script start.
  * Back to Realtek at 17:38:02.28. Reopened on Realtek with `trigger=default away_ms=32` at 02.820, 0.55 s after.
  * The same session throughout (gen 1, no reconnect).
  * After the return to Realtek: Streaming 0.7 s after the reopen, `|fill - target|` within 0.1 ms, `delta_ppm` back near +95. Met.
  * On Sonic Studio the slot did NOT reach a locked Streaming state within 15 s. The endpoint opened at a 128-frame period. The fill grew about 70 ms/s and `underrun` rose about 14/s (0 to 364) until the switch back. This is the device path on that endpoint, not the notification code; filed as e96666.
* **Named arm** (`output_device = "Realtek"`): the same two switches. No reopen line and no device event. Streaming throughout, `underrun` 0 and `rebuffers` 0. Met.
* **Item 19:** left unticked for Gate 2. The notification, follow and named parts are met; the "locked within 15 s" part fails on the Sonic Studio leg because of e96666.

## [opus-worker] 2026-12-08 17:50 UTC
Gate 2 fixes (opus-worker): runtime.rs drops the device watch with `self.device_watch = None` (clippy::drop_non_drop off Windows; same order); Shutdown docs say the watch stops after RenderHost::shutdown, inside total, no phase of its own; NOTIFY_REOPEN_GAP marked PROVISIONAL in SPEC §6.1 and B.1; new tests a_reopen_that_misses_the_default_is_not_repeated (default B, open lands on X: 2 attempts in total, none more in 300 ms; default C: followed, 3 opens, trigger default) and the_device_watch_is_unsupported_off_windows (cfg(not(windows))); the events() checks right after start are >= 1. On A: fmt, clippy -D warnings (Windows), cargo doc -D warnings clean; lanmixer-audio lib 60 passed, lanmixer lib 191 passed. Non-Windows clippy and the cfg(not(windows)) test not run locally (no Linux target): CI.

## [fable] 2026-12-08 20:02 UTC · review
Gate 2 round 1 (Fable, fresh reviewer) on PR #149, head 16bd9d7: CHANGES REQUIRED. There was one blocking finding; the worker has fixed it, along with the others, in 4424ed1.

1. BLOCKING, fixed. Linux clippy failed with `clippy::drop_non_drop` at `runtime.rs:1386`. The fix is `self.device_watch = None;`. Linux CI must be green before item 15 is ticked.
2. The hardware runs used the user's real burst-memory file (`%LOCALAPPDATA%\lanmixer\burst-memory.toml`): H1, the dev baseline, and the orchestrator's H2 arms. This is corrected below. The human was told, and the folder has been deleted with their OK.
3. Fixed: `NOTIFY_REOPEN_GAP` is now marked PROVISIONAL in §6.1 and B.1.
4. Fixed: the Shutdown module docs now mention the watch stop.
5. Fixed: new guard test `a_reopen_that_misses_the_default_is_not_repeated`.
6. Accepted as written: notifications are dropped while a device is open, matching R2. The cost is a fall-back to the 1 s poll. The question goes to cae983: keep an event seen shortly before the fault if the replug measurement shows the lag matters.
7. Fixed: new `#[cfg(not(windows))]` test `the_device_watch_is_unsupported_off_windows`.
8. Noted: the 100 to 500 ms bounds in the runtime tests are tight. If they flake, apply the e00bda measured-stall rule rather than widening them.
9. Minor, part fixed: the `events() >= 1` checks are changed. `Watch::drop` still joins unconditionally, so a hung audio service could hang shutdown; this is left as is.

Checked and sound: `unsafe` and COM in `win_notify.rs` (apartment order, unregister on the registering thread, refcounted callback object holding only an `Arc`, no `unsafe impl Send/Sync`, `SAFETY:` comments); the park/unpark protocol; real-time safety of the callbacks (one `fetch_add` plus unpark, `AbortOnPanic`); role and ID consistency (`eConsole`, `GetId`); the host loop (pending is never overwritten, the gap applies to notifications only, a notification during an attempt is kept); shutdown order; no new crate; the orchestrator's merge adaptation of `a_session_follows_a_default_change`; SPEC sections.

Item 19 (H2): reworded and ticked per the reviewer's proposal. The 15 s lock clause applies to the return to Realtek, which was met. The Sonic Studio leg shows the notification, the follow and the named-device behaviour only; its lock is deferred to e96666, because this diff adds nothing on the render or open path. e96666 should also record a dev baseline with `output_device` naming Sonic Studio directly.

## [orchestrator] 2026-12-08 20:02 UTC · decision
Correction to the orchestrator's H2 hardware report: "No other setting was touched" is wrong. H1, the dev baseline, the aborted first H2 attempt and both H2 arms ran with no scratch `state_dir`, so the server read and wrote the user's `%LOCALAPPDATA%\lanmixer\burst-memory.toml` (created 13:28 UTC by 709261's hardware step; last written 17:35:59 UTC). It held only two test-client entries ("a-mock" and "tone-997"). The human was told and chose to delete the folder, which the orchestrator did. Hardware runs from now on set a scratch `state_dir`.

## [fable] 2026-12-08 20:10 UTC · review
Gate 2 round 2 (same reviewer) on 6ba35ae: APPROVE. All round 1 findings fixed or accepted; the guard and Unsupported tests test what was asked and passed on A and on Linux CI. CI green on 6ba35ae on Ubuntu and Windows (check, clock-sim, pipeline-sim, skeleton, deny, ci-ok); item 15 ticked.
