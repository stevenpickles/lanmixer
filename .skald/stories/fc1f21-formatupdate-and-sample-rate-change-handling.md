---
title: "FormatUpdate: client capture re-init and rate change"
status: "done"
rank: 40
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-07T00:37:46Z"
---
## Requirements

Gate 1 (Fable, 2026-12-06) rewrote this section; the decisions are in the Gate 1 note (D1-D12).

Goal: a client whose capture format changes, or whose capture device goes away and comes back, keeps its session and tells the server with `format_update` (SPEC §4.B.5, §6.2). Today a capture fault ends the client with exit 1, and nothing in the client sends `format_update`.

State on `dev` (v0.2.0 plus 06af49 and 1655a2):
- Server side is done. The control thread validates and applies `format_update` (`on_format_update`, `crates/lanmixer/src/server/session.rs`; tests `format_update_is_validated_and_applied`, `format_update_refusals`); ingest drops `wrong_epoch` and starts a timeline at the new epoch (`epoch_change_starts_timeline_without_skipping_seq_check`, `crates/lanmixer-dsp/src/ingest.rs`); the renderer rebinds without allocation and click-free at renderer level (`format_change_48_to_96_renders_at_the_new_ratio`, `th14_dc_across_scenarios`). No server change is expected here. A server bug the new tests expose is fixed here only if the fix is small; otherwise it is filed as a story and named in the handoff.
- The server's own device recovery (its output device lost, reopened, another `fs_out`) is 06af49, merged. Not touched here.
- Client: `Client` owns one `Box<dyn AudioCapture>` for its lifetime, one capture ring sized for that format (`client/capture.rs`), `SessionConfig.hello` is fixed, `SenderCore` writes `stream_epoch: 0` and starts `seq` at 0. `run_client` (`client/mod.rs`) polls `capture_faulted()` every 50 ms and exits 1.

R1. Capture supervision (`crates/lanmixer/src/client/`). The client gets a capture opener (a closure returning `Result<Box<dyn AudioCapture>, AudioError>`; on Windows `open_loopback(&capture_device)`, for the mock the `MockCapture` constructor) besides, or instead of, the already opened capture. A capture is opened, started, stopped and dropped on one thread (captures are not `Send`). The exact API is the worker's choice; it goes into the module docs, and `Client` keeps working for the existing tests with a capture that never faults.
- Trigger: `AudioCapture::is_faulted()`, polled at most 50 ms apart. On Windows a rate or format change in Sound settings, an unplug and a keepalive failure all end as a fault (`AUDCLNT_E_DEVICE_INVALIDATED` or another failed call). A default-endpoint change does not fault; following it is 95f520.
- On a fault: stop the capture (log its error at WARN with the `client.capture_device` key path), and end the sender's timeline as SPEC §4.B.4 case 3: remaining ring frames with `END_OF_STREAM` on the last datagram, then the EOS marker (one zero frame, 3 identical copies, same `seq`). If the session has sent no datagram yet, send nothing. The control session stays up: pings continue, no `goodbye`, no reconnect.
- Reopen: first attempt at once, the second 1 s after the first failure, then every 5 s (SPEC §4.C). Every open error is retried once the client has had a capture. A failed attempt is logged at WARN when its error text differs from the previous attempt's, else at most once per 60 s with the number of attempts since the last line (the 06af49 rule). A stop request ends the wait at once.
- On success: allocate a new capture ring for the new format (on the supervising thread, never in the callback), start the capture into it, log "capture reopened" at INFO with `fs_in`, channels, `capture_block_frames`, the failed attempts and the time away. Rebuild the `client_hello` for later sessions from the new format and `period_frames`.
- A new format that cannot be packetized, or with more than 2 channels after the backend's downmix, counts as a failed open (retried).

R2. `format_update` (`client/session.rs`, `client/sender.rs`).
- A re-init with a live session always sends `format_update`, even when the format is unchanged (§6.2): `session_id`, `stream_epoch` = previous + 1 wrapping 255 -> 0, `sample_rate`, `channels`. Order (§4.B.5): the capture-lost ending of R1, then `format_update` on TCP, then new-epoch datagrams.
- New-epoch datagrams: `stream_epoch` = the new epoch, `seq` continues from the old epoch's last datagram + 1 (the marker counts once), `frame_index` starts at 0, no `RESET_STREAM` needed, channels and packetizer of the new format. Stale frames queued in the new ring before the sender starts are discarded as at a session start.
- `SenderCore`/`StreamParams` take the epoch and the starting `seq`; no allocation in `pump` (the existing no-alloc test stays).
- A re-init that completes while no session is live (connecting, backoff) sends nothing; the next `client_hello` carries the new format, epoch 0.
- A re-init that completes after `client_hello` was sent and before `server_welcome`: nothing is sent while waiting (the §4.A.5 rule); right after the welcome the client sends `format_update` (epoch 1) before its first datagram.
- A session welcomed while the capture is away sends pings and no datagrams; when the capture returns it sends `format_update` (epoch 1), then datagrams.
- A failed `format_update` send ends the session like a failed ping (reconnect with backoff, new hello with the new format).
- `capture_block_frames` is not in `format_update` (no protocol change, D8): the server's burst hint keeps the hello's value at the new `fs_in` (§5.6.4).

R3. Startup (`run_role`, `run_client`).
- `AudioError::UnsupportedFormat` from the first open: log an error naming `client.capture_device` and the format, retry every 5 s without connecting (§4.C), until an open succeeds or a stop is requested (exit 0 on a stop).
- Any other error from the first open still exits 1 naming `client.capture_device` (a wrong device name fails fast; existing behaviour and tests).
- A capture fault while running no longer exits; `a_capture_fault_stops_the_client_with_exit_1_naming_the_device_key` is replaced by the R1 tests.
- If `AudioCapture::start` fails (the 534d97 Gate 2 note: the loopback opens but `IAudioClient::Start` fails), the message carries the key: `error: client.capture_device: capture failed to start: ...` at startup (exit 1); during a re-init it is a failed attempt (retried).

R4. Counters (`ClientStats` and its snapshot): `capture_faults`, `capture_reopens` (successful re-inits), `capture_open_failures`, `format_updates` (sent). The client's `session ended` line or a new INFO line reports them.

R5. SPEC and docs.
- §6.2, last-but-two bullet: rewrite as R1/R2 (fault-driven re-init, capture-lost ending, retry schedule, session kept, `format_update` always). State that following a default-endpoint change without a fault is not implemented yet (95f520), and that a re-open with `capture_device = "default"` picks the default of that moment.
- §4.C last sentence: at startup only an unsupported format is retried (5 s, without connecting); while running every re-init failure is retried at 1 s then 5 s, with the session kept.
- §4.B.5 "Sender order": step 1 for a capture re-init is the case-3 ending (EOS on the last datagram, then the EOS marker); `seq` continues across the epoch. §4.B.4 case 2: cross-reference.
- §4.A.5 client step 3: a session without a capture sends pings only; a pending re-init is announced by `format_update` before the first datagram.
- §5.6.4 hint: one sentence that after a `format_update` the hint is still the hello's `capture_block_frames` at the new `fs_in`.
- Appendix B.1: a provisional row for the capture retry schedule and log rule.
- Module docs: `client/mod.rs` (threads, API, `run_role`), `client/session.rs`, `client/sender.rs`, and the two fc1f21 sentences in `crates/lanmixer-audio/src/win_capture.rs` (the 5 s retry is now the client's; default changes are 95f520).

Real-time rules (PLAN §6 item 11): the capture callback and the sender's `pump` stay allocation-free and lock-free; ring allocation, thread spawns, logging and the opener run on non-real-time threads only. Old rings and `Thread` handles are dropped off the audio threads.

Out of scope: following a default-endpoint change (95f520); the §4.C downmix formula (04d651); hardware runs (c7b228); `IMMNotificationClient` (e89c32); server changes beyond a small bug fix; PipeWire and macOS captures; a non-blocking capture open (a stop request during an open that hangs waits for the open's own timeout, at most about 20 s on Windows; documented, not fixed here).

## Acceptance

Client unit tests (`crates/lanmixer/src/client/tests.rs`, fake server and scripted captures; no audio hardware):
- [x] `capture_fault_ends_the_timeline_and_keeps_the_session`: after a fault the fake server receives the remaining frames with `END_OF_STREAM` on the last datagram, then 3 byte-identical EOS-marker datagrams; no `goodbye`; pings keep arriving for at least 3 intervals; `sessions == 1`
- [x] `reinit_sends_format_update_then_new_epoch_datagrams`: 48000 Hz stereo, fault, opener returns 44100 Hz stereo. The control connection receives exactly one `format_update {stream_epoch: 1, sample_rate: 44100, channels: 2}` with the session's `session_id`; every datagram after it has `stream_epoch == 1`, 2 channels, the first has `frame_index == 0`, and `seq` continues without a gap or repeat from the marker's `seq` + 1; no old-epoch datagram follows the first new-epoch one
- [x] `reinit_with_the_same_format_still_sends_format_update` (epoch 1, same rate and channels)
- [x] `reinit_to_mono_changes_channels`: stereo -> mono; `format_update.channels == 1` and the datagram headers and payload sizes are mono
- [x] `epoch_wraps_255_to_0`: on `SenderCore`/the session's epoch counter, 256 re-inits end at epoch 0 with `seq` still continuous (a sans-I/O test, no sleeps)
- [x] `reinit_while_disconnected_changes_the_next_hello`: fault and reopen during backoff; no `format_update`; the next `client_hello` has the new `sample_rate`, `channels` and `capture_block_frames`, and its datagrams have epoch 0
- [x] `reinit_before_the_welcome_is_announced_after_it`: reopen between hello and welcome; nothing arrives before the welcome; after it `format_update` (epoch 1) arrives before the first datagram
- [x] `failed_reopens_follow_the_retry_schedule`: an opener that fails 3 times is called at 0, about 1 s and about 6 s after the fault (each within +-300 ms; the test may inject shorter delays through a test-only parameter, then the bounds scale), `capture_open_failures == 3`, the session stays up, and the 4th call's capture streams with `format_update`
- [x] `unsupported_format_at_startup_retries_without_connecting`: `run_client` (or its testable core) with an opener that returns `UnsupportedFormat` twice, then a capture: no TCP connect before the third call; then a normal session; a stop request during the wait returns exit code 0 within 1 s
- [x] `other_open_errors_at_startup_exit_1_naming_the_device_key` (`DeviceNotFound`), and `start_failure_names_the_device_key`: a capture whose `start` fails gives stderr starting `error: client.capture_device: capture failed to start`
- [x] `capture_callback_does_not_allocate` and `sender_pump_does_not_allocate` still pass, and `sender_pump_does_not_allocate` also runs a pump at a nonzero epoch and starting `seq`
- [x] The four new `ClientStats` counters have the expected values at the end of the tests above (at least in the first two)

Server path under a format change:
- [x] `format_change_under_no_alloc` (`crates/lanmixer-dsp/tests/mixer.rs`, mixer rig): one slot streaming 48000 Hz stereo, then the §4.B.5 sequence with encoded datagrams to 44100 Hz stereo, then to 96000 Hz mono, with the ingest feed and every `process` call inside `assert_no_alloc`; `render_faults == 0`; old-epoch datagrams sent after the switch count in `wrong_epoch`; the slot is Streaming again within 500 ms of rig time after each change; the same generation throughout
- [x] `format_change_48_to_96_renders_at_the_new_ratio` and `th14_dc_across_scenarios` pass unchanged

End to end on localhost (`crates/lanmixer/tests/skeleton.rs`, real `Server` with the WAV sink at 48000 Hz, real `Client`, scripted mock captures, 997 Hz at -20 dBFS):
- [x] `client_rate_change_keeps_the_session`: 3 s at 48000 Hz, fault, reopen at 44100 Hz, 5 s more. The client's `sessions == 1` and `format_updates == 1`; the server slot keeps its `client_id` and generation, is Streaming within 5 s of the change and stays Streaming; `render_faults == 0`; `wrong_epoch` rises by at most 50; in the WAV the tone in the last 2 s is 997 Hz +- 1 Hz at -20 dBFS +- 1 dB (the server adopted the new rate); and over the whole WAV the largest sample-to-sample step is at most 1.5 x 0.1 x 2 x pi x 997 / 48000 (= 0.0196; click-free, TH-14 at the output)
- [x] The test passes 10 times in a row on A (`cargo test -p lanmixer --test skeleton client_rate_change -- --nocapture`), numbers in the handoff note

Docs and gates:
- [x] SPEC §6.2, §4.C, §4.B.5, §4.B.4, §4.A.5, §5.6.4 and Appendix B.1 are updated as R5; no SPEC sentence still says the client exits on a capture fault or that this story is pending
- [x] Module docs of `client/mod.rs`, `client/session.rs`, `client/sender.rs` and `win_capture.rs` match the code
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` pass on A
- [x] Smoke on A, agent-run, no device setting changed: server with `output_backend = "wav"` on 127.0.0.1 and a client with `capture_mode = "loopback"`, `capture_device = "Realtek"` for 30 s: the session streams, no capture fault, clean stop with exit 0 (the re-init path is not triggered; this checks the supervisor did not break the real backend). Log excerpt in the handoff note
- [x] A `## Changelog` section in this story (one or two sentences for users)

## Changelog

A Windows client whose capture device changes rate or format, or goes away and comes back, now keeps its session: it re-opens the capture (at once, after 1 s, then every 5 s) and tells the server the new format, instead of exiting. At startup an unsupported capture format is retried every 5 s instead of failing.

## [claude] 2026-12-04 16:04 UTC · context
Fast-path 0.2.0 (2026-12-04): this story now also owns, from 534d97, the client's default-device change and capture re-init (SPEC §6.2), the §4.C downmix of more than 2 channels, and the 5 s retry on an unsupported rate.

## [claude] 2026-12-05 14:38 UTC · context
From the 534d97 Gate 2 (2026-12-05): (a) if the loopback opens but IAudioClient::Start fails, the client prints "error: capture failed to start: ..." without the `client.capture_device` key; add it. (b) The SPEC §4.C downmix drops FLC, FRC, BC and the top speakers like LFE, so 6.1 and "wide" 7.1 lose them; revisit the formula here.

## [fable] 2026-12-06 23:37 UTC · decision
Gate 1 verdict (Fable, 2026-12-06): APPROVED after a split and a rewrite of the requirements and acceptance. Checked against SPEC §4.A.3, §4.A.5, §4.B.4, §4.B.5, §4.C, §5.3-§5.6, §6.1, §6.2, §6.5 and the code on `dev` (d390e75). No question for the human.

D1. What is already done. The server half of "end-to-end handling using stream_epoch without RT allocation" exists and is tested: control validation and the atomic format word, ingest `wrong_epoch` and the timeline start, the renderer's rebind (rate and ρ, re-prime, TH-14 on DC) inside `assert_no_alloc` at renderer level. The client half does not exist: nothing sends `format_update`, the sender hard-codes epoch 0, and a capture fault exits 1. So the core of this story is the client; the server gets tests only (one mixer-rig no-alloc test with real datagrams, one localhost end-to-end test).

D2. Blocker c2320d (Client runtime on Windows) is done and archived; removed. 7793e1 (soak) stays blocked by this story.

D3. Relation to 06af49 (merged today): it covers the server's output device (lost, non-blocking reopen every 1 s, another `fs_out`, slots re-prime) completely; nothing on the render side is redone here. The client's capture is the mirror case and gets its own supervisor. The 06af49 log rate-limit rule is reused for failed capture reopens.

D4. Relation to e89c32 (IMMNotificationClient, server side): a default-endpoint change does not fault a stream, so it needs the notification object e89c32 builds. Following the default on the client is split out as 95f520 (Client follows a default render endpoint change), blocked by this story and e89c32, so there is one COM callback implementation. What this story gives for free: a re-open with `capture_device = "default"` picks the default of that moment, so losing the default endpoint moves the capture.

D5. Split. Kept here (one PR, Opus): capture supervision and re-init on a fault, `format_update` with the §4.B.5 order, the retry schedule, the startup 5 s retry for an unsupported format, the Start-failure key, counters, SPEC and docs, tests. Split out: 95f520 (default follow; Opus; hw:win-a), 04d651 (downmix formula; Sonnet; pure function and SPEC §4.C), c7b228 (hardware checks on A; owner:human; blocked by this story).

D6. Capture-lost ending. A fault is §4.B.4 case 3 (the capture source stopped for a reason the client can observe), so the ending is EOS on the last frames and then the EOS marker, 3 copies. It also serves as step 1 of §4.B.5 when the re-init succeeds. The session is kept while the capture is away, as SPEC §6.4 already rules for the macOS permission case: the slot goes Idle (no 3 s stall release), and the client is back with one `format_update` instead of a reconnect.

D7. Downmix (for 04d651). The Q4 ruling fixed side and back at 0.7071 with no normalization and is silent on FLC, FRC, BC and the top speakers. Decision: left and right members (FLC, FRC, TFL, TFR, TBL, TBR) at 0.7071 to their side; centre-line members (BC, TC, TFC, TBC) at 0.5 to both sides (a −3 dB surround split again at −3 dB); LFE still dropped; no normalization. Provisional in Appendix B.1. It extends the ruling and changes none of its results; the human can overrule it on 04d651.

D8. No protocol change. `format_update` keeps its four fields; `capture_block_frames` stays a hello-only hint. After a rate change the hint is the hello's frame count at the new `fs_in` (480 frames read as 10.9 ms at 44100 Hz instead of 10 ms), which only matters until 10 s of active time exist, and the burst window is kept across an epoch change (§5.6.4).

D9. Retry schedule: at once, 1 s after the first failure, then every 5 s. SPEC §4.C says 5 s; the one early retry is added because the first open right after `AUDCLNT_E_DEVICE_INVALIDATED` can race the engine's reconfiguration, and a 5 s hole on every rate change would be audible for no reason. Provisional in Appendix B.1.

D10. Startup. Only `UnsupportedFormat` is retried at startup (the §4.C sentence, "without connecting"); a missing device or an OS error still exits 1, so a wrong `capture_device` fails fast as today. Once a capture has run, every open error is retried.

D11. Races fixed in the requirements: a re-init between hello and welcome (announce with `format_update` epoch 1 after the welcome, before any datagram), a re-init with no session (next hello), a session welcomed with no capture (pings only), `seq` continuity across epochs (§4.B.4), epoch wrap.

D12. Hardware. This session has no desktop control and must not change audio device settings on A without the human's OK, and the Mesh Card is absent (A's output is the Realtek endpoint at 48000 Hz). So the PR's acceptance is mock, unit and localhost tests plus one agent-run loopback smoke that changes no setting. The real rate change and device-away checks are c7b228, runnable on A alone with a loopback client against A's server on the WAV backend (no feedback loop, machine C not needed); it names the human steps and the agent-runnable alternative (`pnp-cycle.ps1`, one UAC prompt).

Rubric (PLAN §5, SPEC §8): every acceptance item is a named test, a command or a measured bound; real-time rules are stated and the two no-alloc tests are kept and extended; no public trait changes are required (`AudioCapture` is used as is); SPEC sections to edit are listed in R5.

## [opus-worker] 2026-12-07 00:03 UTC · handoff
Handoff (opus-worker, 2026-12-07). Commit c624df0 on feature/fc1f21/format-rate-change.

Files: new crates/lanmixer/src/client/supervisor.rs (capture thread, CaptureOpener, RetryTiming, CaptureEvent Lost/Ready, open/format/start checks, ReopenLog rule); client/mod.rs (Client::start_supervised[_with], CaptureOwner, ClientError::Open, 4 new counters, run_role builds an opener, run_client startup retry); client/session.rs (CaptureSide with capture generation, Stream with epoch/next_seq/announced generation, format_update, one UDP socket per session cloned per sender, counters on "session ended"); client/sender.rs (StreamParams.stream_epoch/first_seq, end_capture_lost, SenderMode::CaptureLost, finish returns next seq); server/runtime.rs (ReopenLog made pub(crate), no behaviour change); win_capture.rs docs; SPEC 4.A.5, 4.B.4 case 2, 4.B.5, 4.C, 5.6.4, 6.2, B.1 row. Client::start (owned, unsupervised capture) kept for existing tests and the skeleton.

Tests added (all pass on A): capture_fault_ends_the_timeline_and_keeps_the_session, reinit_sends_format_update_then_new_epoch_datagrams, reinit_with_the_same_format_still_sends_format_update, reinit_to_mono_changes_channels, epoch_wraps_255_to_0, reinit_while_disconnected_changes_the_next_hello, reinit_before_the_welcome_is_announced_after_it, failed_reopens_follow_the_retry_schedule (real schedule: attempts at 0.046, 1.050, 6.053 s after the fault, 4th at ~11 s opens; capture_open_failures 3), unsupported_format_at_startup_retries_without_connecting (+ stop during 5 s wait returns 0 well within 1 s), other_open_errors_at_startup_exit_1_naming_the_device_key, start_failure_names_the_device_key, start_failure_during_a_reinit_is_retried, capture_lost_sends_the_remaining_frames_with_eos_then_the_marker; sender_pump_does_not_allocate extended (epoch 7, first_seq 0xFFFFFFF0, end_capture_lost); format_change_under_no_alloc (dsp mixer rig: Streaming again 40 ms after each change, wrong_epoch 2 per change from late marker copies, render_faults 0, same generation, 997 Hz at the end); skeleton client_rate_change_keeps_the_session. a_capture_fault_stops_the_client_with_exit_1_naming_the_device_key removed (R3).

Note on acceptance 1: on localhost the sender has nearly always drained the ring before the fault is seen, so the localhost tests observe the marker alone after ordinary datagrams (the test accepts EOS on the last frame datagram or not, and checks contiguity, marker bytes, seq). The "remaining frames with END_OF_STREAM, then the marker" path is proven deterministically on the sender thread by capture_lost_sends_the_remaining_frames_with_eos_then_the_marker (13 datagrams: 9 plain, 1 EOS, 3 identical markers). Counters checked in tests 1, 2 and others.

Acceptance 16, 10 runs in a row on A (debug, `cargo test -p lanmixer --test skeleton client_rate_change -- --nocapture`): 10/10 ok. Streaming at 44.1 kHz 0.99-1.00 s after the change (the 1 Hz telemetry cadence), wrong_epoch +0 every run, last-2-s tone 996.983-997.017 Hz at -20.00 dBFS, largest sample step 0.01305-0.01307 (bound 0.01958), client sessions 1, format_updates 1. No timing test failed during this work, so no reruns were needed.

Gates on A: cargo fmt --check, clippy -D warnings, cargo test --workspace (all ok), cargo doc with RUSTDOCFLAGS=-D warnings ok.

Smoke (acceptance 20), release build, no device setting changed: server output_backend wav on 127.0.0.1:55401, client capture_mode loopback capture_device "Realtek", 30 s, stopped with Ctrl-Break:
  capture opened (WASAPI loopback with silent keepalive) device=Speakers (Realtek(R) Audio) default=true fs_in=48000 channels=2 ... capture_block_frames=480 mmcss=ok
  session started client_id=0 ... sender_priority=ok dscp_ef=on
  server telemetry: state=streaming underrun=0 rebuffers=0 render_faults=0 wrong_epoch=0 lost=0 late=0
  session ended datagrams_sent=32833 send_errors=0 dropped_frames=0 capture_faults=0 capture_reopens=0 capture_open_failures=0 format_updates=0
  client exited 0 after 923 ms, server exited 0 after 645 ms.

Decisions: at startup a format that cannot be packetized (ClientError::Format) is retried like UnsupportedFormat (both are "unsupported format" per 4.C). The startup failure log uses the 06af49 rate-limit rule too. Not done (out of scope): real rate change / device away on hardware (c7b228), default-endpoint follow (95f520), a hung open still blocks stop up to the open's own timeout (documented).

## [fable] 2026-12-07 00:37 UTC · decision
Gate 2 (fresh Fable, PR #102, 2026-12-07): round 1 CHANGES REQUIRED, one blocking finding: the first skeleton CI step still grepped for 5 passed (the PR adds `client_rate_change_keeps_the_session`). After 8e80f2 (PR #100) merged, the orchestrator merged origin/dev and pushed 630c8fc (7 passed, 600 s worst case, step timeout 12 min, job 40 min, ci.yml and macos-nightly.yml). Round 2: APPROVE; CI all green on 630c8fc. Round 1 found no defect in the supervisor/session/sender races (one `format_update` per announced re-init, `seq` continuity through the sender's join value, hello generation taken after the last drain), the real-time rules are met (`sender_pump_does_not_allocate` covers epoch 7, a wrapping `seq` and `end_capture_lost`; `format_change_under_no_alloc` wraps decode, ingest and poll), the acceptance-1 split is acceptable, the startup retry of an unpacketizable format matches §4.C, and the protocol matches §4.B.4/§4.B.5 with no server behaviour change. Non-blocking findings 2-6 are in triage story (see below). Finding 7: the orchestrator's claim commit d3b831b has `Skald-Story` in a separate paragraph, so git does not parse it as a trailer (also 139facd for ac9c71 and efc59f0 for 9c2f1b); fixed in the orchestrator's commit template from 630c8fc on.
