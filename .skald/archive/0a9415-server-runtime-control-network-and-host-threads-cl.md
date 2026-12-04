---
title: "Server runtime: control, network and host threads, CLI server role"
status: "done"
rank: 360
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0547d7"]
assignee: "opus-server"
released: "0.1.0"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). Server runtime: control I/O thread around the session manager, UDP receive thread, host loop with the WAV sink, `Server::start`/`ServerHandle`, CLI server role, Ctrl-C via `ctrlc`.

## Acceptance

- [x] `Server::start(&Config)` binds only `bind_ip`; the handle reports bound addresses (port 0 for tests); `shutdown()` returns within 1 s
- [x] Network thread follows §5.4 and §5.12: publish after every `on_datagram` whatever the outcome, and after every `poll`; `DropCounters` via `NetSlots::into_parts`; malformed and unknown-session counted; hint applied before a generation's first datagram
- [x] Test: a `Dropped` outcome just before a rebind does not appear in the next session
- [x] No allocation, lock or log on the per-datagram path (review plus no-alloc test of the handler function)
- [x] Raw-socket test (fake client via `lanmixer-protocol`): handshake plus 3 s of tone produces a WAV containing the tone; goodbye frees the slot; the WAV header is finalized
- [x] 1 Hz `summary_line` logged from the control thread; the handle exposes the latest telemetry sample
- [x] Host loop: 10 ms `service` and 1 s reopen while no device is open; WAV open failure exits 1 naming `server.wav.path`; the WAV finalize error is logged (decision 9)
- [x] `lanmixer --config <server.toml>` runs; Ctrl-C (`ctrlc` crate) finalizes the WAV; `tests/config_cli.rs` updated (no "runtime not implemented"); `ctrlc` passes cargo-deny and is added to SPEC §9
- [x] Assert the idle network-loop period ≤ 20 ms on Windows and elsewhere (average over 1 s; the 35 ms Windows bound of Gate 2 was tightened back by eaf952, which replaced the receive timeout)
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
## Gate 1 decisions (Fable, from the 9e8f77 split; shared by the session manager, server runtime, client runtime and 9e8f77)

1. Server threads: main is the host thread and owns `RenderHost` (open, service, reopen, shutdown). `lanmixer-control` owns `MixerState`/`ControlSlots`, all TCP, the polls and the 1 Hz summary. `lanmixer-net` owns the `NetSlot` parts, `SlotIngest`, `ArrivalClock` and `DropCounters`. Render runs on the WAV driver thread.
2. Client threads: session thread (TCP, ping, backoff); mock capture driver; one sender thread per session, which hands the ring consumer back on join. The sender discards stale ring content at session start.
3. Sockets: `socket2` for creation and options (`SO_RCVBUF` 1 MiB), then std. No tokio or mio. Control thread uses non-blocking sockets on a 5 ms tick with a bounded per-session out-buffer and a 2 s send deadline. DSCP and MMCSS stay with 1655a2.
4. Hint plumbing: a runtime-level `[AtomicU32; MAX_CLIENTS]` in `crates/lanmixer`. The control thread stores it (Release) before `admit`; the network thread loads it when a snapshot shows a new generation, before `on_datagram` or `poll`. No `lanmixer-dsp` change.
5. Time base: `monotonic_ns()` everywhere, primed in `main` before any thread starts. The wire carries no timestamps; the client timeline is `frame_index` only.
6. WAV: wall-clock `WavSink` through `RenderHost::open` in the runtime; the virtual clock stays in unit tests.
7. Timers: UDP read timeout 5 ms, poll pass at most every 5 ms; control tick 5 ms; host tick 10 ms; summary 1 Hz.
8. Telemetry reader: the control thread is the only reader; it copies each 1 Hz sample into a mutex-guarded cell for `ServerHandle`.
9. Shutdown: stop flag, then control sends `goodbye shutdown`, releases, polls releases up to 200 ms; network thread exits; host calls `device_lost()` (to get and log the WAV finalize error, since `RenderHost::shutdown` currently swallows the stop error) then `shutdown()`; join. Render stops last.
10. Errors: startup bind or open failure exits 1 with the key path. Per-connection errors close that session only. Thread panics abort.
11. Logging: `tracing` on the control, host and session threads only; never on the network, sender or callback paths.
12. Dependencies: `getrandom` (SPEC §9) with UUID v4 formatted by hand; `lanmixer-protocol` moves to `[dependencies]`. Human decision 2026-12-02 (made directly in the orchestrator session): use the `ctrlc` crate for the Ctrl-C handler, and add it to SPEC §9.

## Out of scope

- WASAPI and other OS backends, device-loss detection (06af49), MMCSS and DSCP (1655a2), mDNS, the HTTP API and UI, client-side `format_update` and rate change (fc1f21), `--list-devices`, authentication, IPv6.

## [claude] 2026-12-02 12:45 UTC · decision
Gate 1 (Fable): 9e8f77 split into 0547d7 (session manager), 0a9415 (server runtime), fa9678 (client runtime) and 9e8f77 (end-to-end acceptance). Human decision 2026-12-02 made directly in the orchestrator session: use the ctrlc crate. Order: 0547d7, then 0a9415 and fa9678 in parallel, then 9e8f77.

## [claude] 2026-12-02 13:17 UTC · context
From PR #72 Gate 2 (Fable): SessionManager::on_bytes processes the whole slice (three parse passes per frame) — cap bytes read per connection per tick so one flooding session cannot starve the stall poll; out-buffer overflow policy must be 'close'; rate-limit or debug-level pre-welcome refusal logs. Gap 6 in the 0547d7 handoff is overstated: on the ack path no other hello can take the freed slot.

## [opus-server] 2026-12-02 13:45 UTC · handoff
Implemented the server runtime in `crates/lanmixer/src/server/runtime.rs`, `runtime/control.rs` and `runtime/net.rs`; wired the CLI server role; added `ctrlc` 3.5.3 and `getrandom` 0.4.3 (SPEC §9 one-line edit for `ctrlc`). Not pushed.

## API for 9e8f77 (`lanmixer::server::runtime`)
- `Server::start(&Config) -> Result<ServerHandle, StartError>`: binds and opens the device on a spawned `lanmixer-host` thread (an `AudioPlayback` is not `Send`) and returns once bound. Ports 0 work: the handle reports the real ports, and `server_welcome.udp_port` is the bound UDP port.
- `ServerHandle`: `control_addr()`, `audio_addr()` (`SocketAddrV4` on `bind_ip`), `telemetry() -> Option<TelemetrySample>` (the latest 1 Hz sample; `None` during the first second), `device_rate() -> Option<u32>`, `stats() -> RuntimeStats { network_passes, service_passes, device_opens }`, `report_device_lost()` (hook for 06af49 and tests), `stop_signal()`, `shutdown(self) -> Result<(), RunError>` (measured well under 1 s; `Drop` also stops and joins).
- `TelemetrySample { at_ns, global: GlobalTelemetry, slots: Vec<(u16, SlotTelemetrySnapshot)> }` with `slot(id)` and `summary_line()`, in `server::telemetry` next to the new `read_sample`; `log_summary` now returns the sample. Every slot is included (Free too), so a leak check is "all `slot_state == Free`". For "zero underruns", read `slot(id)?.render` and treat `None` as no data.
- `Server::bind(&Config) -> Result<Server, StartError>` plus `Server::run(self)` runs the host loop on the calling thread; the CLI uses this (`main` is the host thread). `Server::stop_signal()` gives a `StopSignal` (`stop()`, `is_stopped()`).
- `StartError` Display starts with the key path: `network.control_port: cannot bind ...`, `network.audio_port: ...`, `server.wav.path: cannot open ...`, `server.output_backend: "wasapi" output is not implemented yet; use "wav"`. `RunError` = the device stop (WAV finalize) error at shutdown, also logged; the CLI exits 1 on either.
- CLI: `lanmixer --config <server.toml>` runs the server (exit 0 after Ctrl-C, 1 on start or finalize error). The client role prints `error: role: the client role is not available yet` and exits 1. fa9678 replaces that branch in `config::execute`.
- Log lines a smoke test can wait for: `server listening control=... audio=... fs_out=...` (info), the 1 Hz `telemetry ...` summary (target `lanmixer::telemetry`), and `server stopped`.

## Threads and timers
- Host (caller of `run`): 10 ms tick. While no device is open: `RenderHost::service()` every tick, a reopen through the device factory every 1 s. A loss request runs `device_lost()` (error logged). At stop: join control, then set `net_stop` and join net, then `device_lost()` (finalize error logged and returned), `shutdown()`. Render stops last.
- `lanmixer-control`: 5 ms tick, non-blocking listener and streams. Per tick: accept (≤ 16), read ≤ 16400 B per connection (the PR #72 cap), `SessionManager::poll`, actions, writes. Out-buffer cap 64 KiB: overflow closes the connection (`on_closed`, no goodbye). No write progress for 2 s also closes it. `Action::Close`: flush, `shutdown(Write)`, then read and discard until EOF (so unread input cannot turn the close into an RST that destroys the goodbye), dropped after 1 s. 1 Hz: `read_sample` + `info!` summary + copy into the `Mutex<Option<TelemetrySample>>` (the only telemetry reader). Stop: `mgr.shutdown()`, then tick (no accepts) until no release is pending and every connection has closed, at most 200 ms, then drop the rest. `SessionEnv`: `now_ms = tag_ms(monotonic_ns())`, `getrandom::u32()` (0 on error, so the manager redraws), `server_sample_rate` from an `AtomicU32` the host stores (0 without a device).
- `lanmixer-net`: blocking `recv_from` with a 5 ms `SO_RCVTIMEO` (the only blocking call); the poll pass runs when ≥ 5 ms have passed since the last one. `NetIngest::on_datagram`: decode failure gives `count_malformed`; a `client_id` out of range gives `count_unknown_session`. Otherwise it takes the snapshot, applies the hint on a new generation, runs `SlotIngest::on_datagram` with the `ArrivalClock` hook, does `drops.count(reason)` for `Dropped`, and publishes **unconditionally**. `poll`: snapshot, hint, `SlotIngest::poll`, publish, for every slot. Non-timeout recv errors sleep 1 ms (no spin, no log). DropCounters come from `NetSlots::into_parts`.
- Sockets: `socket2` then std. TCP `SO_REUSEADDR` is set on non-Windows only (it would allow port stealing on Windows), so a restarted server can rebind past TIME_WAIT. UDP requests `SO_RCVBUF` 1 MiB; a failure is a warning. Both bind `bind_ip` only. A one-time warn for `network.mdns_enabled = true` (SPEC §3.3). DSCP is not set (1655a2).
- Panics: an `AbortOnPanic` guard on the host, control and net threads.
- PR #72 note on refusal logs: pre-welcome refusals in `session.rs` (protocol violation, invalid first message, bad_format, name_in_use, server_full) are now `debug!`; the same events in a live session stay `info!`. The AwaitHello-cap refusal was already debug.

## Tests
- `runtime::net` unit tests (4): `handler_and_poll_do_not_allocate` (written, wrong-epoch, unknown-session, out-of-range, garbage datagrams and two poll passes, including the 50 ms stall firing, all under `assert_no_alloc`; global counts checked); `dropped_before_rebind_stays_with_the_old_session` (duplicate and wrong-epoch drops, then release, valve and re-admit: the new generation reads all-zero counters); `poll_publishes_the_new_generation`; `hint_is_applied_when_a_new_generation_appears` (through poll and through the datagram path).
- Mutants on `net.rs`, each caught: no publish after `Dropped`, no publish after `poll`, no hint on the datagram path or the poll path.
- `tests/server_runtime.rs` (7): binds only `bind_ip` with real ports and `device_rate`; bind conflicts name `network.control_port` / `network.audio_port`; WAV open failure names `server.wav.path`; the raw-socket session (hello and welcome fields, 3 s of 997 Hz at 0.25 in 1 ms datagrams paced by the wall clock with pings, telemetry showing the session, client goodbye then EOF, a second client gets `client_id` 0 on the single slot, `goodbye shutdown` with `session_id` at shutdown, WAV header finalized, a loud run ≥ 2 s, pitch ±1 Hz on the second half, level ±0.5 dB); malformed/unknown_session counted end to end; idle network loop period ≤ 20 ms (average over 1 s from `network_passes`); device loss: no device within 500 ms, reopen after 0.9–2.5 s, `device_opens` 2, ≥ 30 service passes. Every test checks shutdown < 1 s.
- `tests/config_cli.rs`: "runtime not implemented" test replaced by `client_role_is_not_available_yet`; new `server_wav_open_failure_exits_1_naming_the_key`; new `server_runs_until_ctrl_c` (on Unix: SIGINT via `kill -INT`, exit 0, `server stopped`, WAV RIFF and data sizes finalized; on Windows a console control event cannot be sent from the test, so it only checks the process runs and kills it; the in-process tests cover the finalize there).
- Flakiness: `server_runtime` ran 8× debug + 8× release on Windows and 6× on Linux (Docker `rust:1.100`, 5 debug + 1 release), all green. Tone 2.97–2.99 s. Second-half pitch 996.75–997.06 Hz. The whole-run pitch is 996.2–996.7 Hz, because the clock loop is still acquiring in the first second, so the test judges only the second half. Level −0.002 dB. Idle network loop: 15.2–15.4 ms per pass on Windows (`SO_RCVTIMEO` follows the 15.6 ms timer), 12–14.5 ms in Docker on WSL2. No native Linux runner was measured by this worker.
- Verified with `--locked`: fmt, clippy `--workspace --all-targets -D warnings`, `test --workspace` debug and release (Windows; Linux for `-p lanmixer`), doc `-D warnings`, `cargo deny check` (advisories, bans, licenses, sources ok).

## SPEC gaps / notes (no SPEC edits beyond §9)
1. §4.D / §4.A.6: SPEC states the 5 ms receive timeout and 2 s `SO_SNDTIMEO` but not timer granularity. On Windows the 5 ms timeout costs one or two 15.6 ms timer ticks, so the idle loop and stall-poll period is about 15 to 31 ms (15.4 ms measured locally, 30.3 ms on CI windows-latest; acceptance bound 35 ms). The control side uses non-blocking sockets with a manual 2 s no-progress deadline instead of `SO_SNDTIMEO` (decision 3).
2. SPEC has no per-connection read cap or out-buffer cap; the runtime uses 16400 B/tick and 64 KiB (overflow closes without a goodbye).
3. §3.6 does not say what the WAV sink does across a device loss. A reopen (only through `report_device_lost` today) re-creates and truncates `server.wav.path`.
4. §3.3 `output_backend = "wasapi"`: no WASAPI backend exists yet, so the runtime fails to start with exit 1 naming `server.output_backend`. Running `config/server.example.toml` on Windows therefore exits 1.
5. §3.3 `network.dscp_ef` is accepted and not applied (1655a2); no log, since the default is true and SPEC only asks for a warn on a failed set.
6. §4.A.1 close: the runtime half-closes and drains input before dropping, to avoid an RST that would discard the `goodbye`. SPEC's "flush, shut down its write half and close within 1 s" allows this but does not mention the drain.
7. SPEC §3.1 exit code 1 for a WAV finalize failure at shutdown is my reading of "runtime failure".

## [opus-server] 2026-12-02 13:47 UTC · handoff
Merge notes for fa9678 (not merged into origin/dev when this handoff was written; checked after fetch):
1. getrandom: both stories add `getrandom = "0.4.3"` to `[workspace.dependencies]` and to `crates/lanmixer`. Keep one copy of each line when merging. Cargo.lock should resolve to a single getrandom 0.4.3.
2. tests/config_cli.rs: this branch replaced `no_flags_reports_runtime_not_implemented` with `client_role_is_not_available_yet`. On merge, keep fa9678's version (exit 1 naming `client.capture_mode`) and its `server_addr = "auto"` test, and drop `client_role_is_not_available_yet`. Keep this branch's `server_wav_open_failure_exits_1_naming_the_key` and `server_runs_until_ctrl_c`. In `config::execute`, keep fa9678's client branch and this branch's `Role::Server => crate::server::runtime::run_cli(&cfg, err)`.
3. Ctrl-C for the client role is NOT wired here: only `server::runtime::run_cli` installs a `ctrlc` handler. After the merge (or in 9e8f77), the client role needs `ctrlc::set_handler(|| lanmixer::client::request_stop())` so it sends EOS and goodbye. `ctrlc::set_handler` can be called only once per process; that is fine because each process runs a single role.

## [opus-server] 2026-12-02 14:18 UTC · handoff
Gate 2 round 1 fixes for PR #74. origin/dev was already up to date (be0c97f).

- B1 applied: idle-loop bound 35 ms on Windows, 20 ms elsewhere; acceptance item 9, one SPEC §4.D sentence, and the "about 15 ms" and "about 5 ms on native Linux" claims in the first handoff corrected in place. The human decision reached this worker relayed by the orchestrator. The test is renamed `idle_network_loop_period_is_bounded`; it checks an average over 1 s, not the maximum.
- B2: `recv_error` classifies WSAEMSGSIZE (10040) as `count_malformed()` with no sleep, and ConnectionReset as ignored with no sleep; other errors still sleep 1 ms. Test: one 2000 B datagram, then 40 more, all counted. It proves the count, not the loop rate (telemetry is 1 Hz).
- B3 tests: `a_non_reading_ping_flooder_is_closed_and_its_slot_freed`, `a_peer_that_never_closes_after_goodbye_is_dropped_in_about_1_s`, `a_failing_device_stop_is_a_run_error_and_exit_1`, `the_out_buffer_is_capped` (unit, on `queue`). The flooder's 1.5 s bound is Windows-only: Linux buffers about 8 MB in the kernel first (closed after 1.85 s). The seam is a private `Server::bind_inner(config, stop, Option<DeviceFactory>)`, not `#[cfg(test)]`; `bind` passes None.
- N1: `run_cli` installs the handler before `Server::bind_with_stop(config, stop)`. N2: `ctrlc` `termination` feature; SIGTERM run by hand in Docker: exit 0, RIFF size finalized (no automated test). N5: `recv_buffer_size()` read back with a warn. N6: whole-run pitch asserted within 1 Hz.

Mutants. Killed: out-buffer cap removed (unit), overflow does not close (Windows), close deadline, `device_lost()` skipped at shutdown, oversized not counted (slept instead), datagram-path hint. NOT killed (optional): no read cap, no 2 s send deadline.

Corrections to the first handoff: the "no hint on the datagram path" mutant had not been run in isolation (that script removed both call sites); it has now, and is caught. Ctrl-C on Windows has never been exercised, by test or by hand.

Runs: `server_runtime` 5x debug and 5x release on Windows, 4x on Linux (Docker, debug), all green with nothing else running. Flakiness seen: in an earlier round, 3 of 5 Windows release repeats failed while a Docker build ran at the same time. Only the last was inspected (tone run 1.33 s, below 2 s); the cause was not established, host load is the likely one, so a busy runner may trip this test. N6 margin: one earlier Linux whole-run reading was 996.175 Hz (0.18 Hz inside the limit). `target_latency_ms` 50 was tried for robustness and dropped: its acquisition transient breaks N6 (whole run 997.7 Hz).

Deferred: N4 (no cap on closing connections; about 64 suggested), N7 (connections still open 200 ms into the stop sequence are dropped). The fa9678 merge notes above still apply (not on dev yet).

## [fable] 2026-12-02 14:42 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1-B3, N1, N2, N5, N6 verified; oversized-datagram probe 584 -> 223646 passes in 1.5 s; mutants killed. Tone-test flakiness under load traced to the wall-clock driver thread and sender stalls during acquisition (no datagram loss; not a defect in this PR). Follow-ups: 0e1b25 (test hardening, before 9e8f77), 9a7ea3 (pre-lock recovery, 0.2.0).

## [opus-recv] 2026-12-02 15:47 UTC
eaf952: the idle network-loop bound is 20 ms on Windows again (test, SPEC 4.D, acceptance item 9); the server receive no longer has a timeout.
