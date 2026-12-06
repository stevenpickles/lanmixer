---
title: "Network thread priority (MMCSS) and DSCP EF marking, server and client"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T20:33:24Z"
---
## Requirements

Rescoped at Gate 1 (2026-12-06). Already on `dev` and out of scope here: bind_ip pinning (0a9415), the WASAPI wiring (9e27ae), the UDP source-IP check (`crates/lanmixer-dsp/src/ingest.rs`). This story adds the three things SPEC already requires and the code does not do yet. File and line references are for `dev` at 5aa5268.

### R1. Thread-priority helper in `lanmixer-audio`

New public module `crates/lanmixer-audio/src/thread_priority.rs`, compiled on every OS:

- A function that elevates the **calling** thread and returns a guard plus the outcome. The outcome has three states: elevated, unsupported on this OS, failed (with the OS error text for the log). The state itself is a small `Copy` value so it can sit in stats. Exact names are the worker's choice.
- The guard is `!Send` and reverts the elevation when dropped on the same thread.
- Windows: it wraps the existing `win_common::Mmcss::pro_audio()` (MMCSS "Pro Audio"). **No new `unsafe` block**; the `lanmixer` crate stays free of `unsafe` and gets no `windows` dependency.
- Other OSes: returns "unsupported" and does nothing. Linux and macOS elevation belongs to the client stories 907c1a and 7fcbfa.
- The render, capture and keepalive threads keep using `Mmcss` as they do now.

### R2. Server network receive thread (SPEC §4.D, §5.1)

- The `lanmixer-net` thread (`crates/lanmixer/src/server/runtime.rs`, the `spawn("lanmixer-net", ...)` closure in `Server::bind`) elevates itself before `net::run` and holds the guard until `net::run` returns.
- The network thread still never logs. It hands the outcome to the host before its loop starts. `Server::bind` waits for it with a bound (it must not hang if the thread dies) and reports it: the `server listening` info line gains `net_priority=ok|unsupported|failed`, and a failure is one `warn!` with the OS error. A failure is never fatal.
- `RuntimeStats` gains the outcome so tests can read it.
- `lanmixer-wake`, `lanmixer-control` and the host thread are not elevated.
- Nothing is added inside the receive loop (`net::run`).

### R3. Client sender thread (SPEC §6.5)

- The `lanmixer-sender` thread (`crates/lanmixer/src/client/sender.rs`, `spawn_sender`) elevates itself before `core.discard_stale` and holds the guard until the thread ends. One sender thread exists per session, so this runs once per session, before the loop.
- The loop stays as it is: no allocation, lock or log. The outcome reaches the session thread before `spawn_sender` returns.
- The session thread logs the outcome with the session (`sender_priority=ok|unsupported|failed`). A failure is a `warn!` **once per process**, not once per reconnect, and is never fatal.
- `ClientStats` and `ClientStatsSnapshot` gain the latest outcome.

### R4. Apply `network.dscp_ef` (SPEC §3.3, §4.D)

- One constant for the TOS byte (`0xB8`) and one helper that calls `socket2`'s `set_tos_v4` (through `SockRef` for std sockets). No `unsafe`.
- When `dscp_ef = true`, mark these sockets:
  - server TCP listener, in `bind_tcp`, before `bind`/`listen`;
  - every accepted control stream (`crates/lanmixer/src/server/runtime/control.rs`, beside `set_nodelay`), so marking does not depend on inheritance from the listener;
  - server UDP socket, in `bind_udp`, before `bind`;
  - client TCP control socket, in `Conn::connect` (`crates/lanmixer/src/client/session.rs`), before `connect_timeout` so the SYN is marked;
  - client UDP audio socket, in `open_udp`.
- Not marked: the wake socket (`net::Waker`, local only) and test sockets.
- When `dscp_ef = false`, the option is not touched at all.
- A failure to set the option is logged at `warn` **once per process** (one latch for all sockets, naming the socket and the error) and is never fatal. Logging happens on the host, control and session threads only.
- The server's `server listening` line and the client's connect line gain `dscp_ef=on|off|failed`. "on" means the option call succeeded, not that the wire carries the mark.
- IP_TOS only. The Windows QoS API (qWAVE) is out of scope (decision D4).

### R5. Documentation

- SPEC §2 tree: add `thread_priority.rs`.
- SPEC §4.D: list the marked sockets, say the wake socket is not marked, say accepted streams are marked explicitly, "once per process" for the warning, and that the network thread reports its priority outcome to the host, which logs it.
- SPEC §5.1 "Thread priority" bullet and §6.5: the server network thread and the client sender thread use MMCSS "Pro Audio" on Windows through `thread_priority`; a failure is logged and not fatal; other OSes are unsupported until 907c1a and 7fcbfa.
- Module docs: the thread table in `server/runtime.rs` and the header of `client/sender.rs`.
- README, Windows quick start: two or three sentences saying that `dscp_ef` only has an effect on Windows when a Policy-based QoS policy matches `lanmixer.exe`, and naming `New-NetQosPolicy`. Do not print a full command as verified unless it was run (story for that: see the decision note).
- Add a `## Changelog` section to this story (user wording).

### Out of scope

Linux and macOS thread priority; qWAVE; any change to ingest, the receive loop body or the packet format; verification of the mark on a real wire (follow-up story, needs C).

## Acceptance

Code and tests (CI, Windows and Linux):

- [ ] `lanmixer-audio` has the public `thread_priority` module (R1); `git diff dev -- crates` adds no `unsafe` block, and `crates/lanmixer/Cargo.toml` gains no dependency
- [ ] Test `thread_priority::tests::elevate_reports_a_state_and_reverts`: non-Windows returns "unsupported"; Windows returns "elevated" or "failed" (CI runners may have no MMCSS service) and never panics; elevate, drop, elevate again on one thread works
- [ ] Test `net_thread_priority_is_reported` in `crates/lanmixer/tests/server_runtime.rs`: after start, `RuntimeStats` carries the outcome ("unsupported" on non-Windows, "elevated" or "failed" on Windows), and the server still shuts down cleanly
- [ ] Test `sender_priority_is_reported` in `crates/lanmixer/src/client/tests.rs`: the outcome is in `ClientStatsSnapshot` after the first session and again after a reconnect (two sessions)
- [ ] `net::run` and the sender loop body are unchanged apart from the lines before and after the loop; neither thread calls a `tracing` macro (review item, checked by `git diff` and grep)
- [ ] Test `dscp_ef_sets_tos` (`cfg(unix)`): with `dscp_ef = true`, `tos_v4()` reads `0xB8` on the server listener, an accepted stream, the server UDP socket, the client TCP socket and the client UDP socket
- [ ] Test `dscp_ef_false_leaves_tos_alone` (`cfg(unix)`): the same five sockets read `0`
- [ ] On Windows the same code path runs in the existing integration tests with `dscp_ef = true` in at least one of them (skeleton or server_runtime) and passes
- [ ] The DSCP failure warning is latched once per process and the sender-priority warning once per process (unit test of the latch, or shown in the diff)
- [ ] SPEC §2, §4.D, §5.1, §6.5, the two module docs and the README are updated as in R5; the story has a `## Changelog` section
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on A; CI is green on the PR

Pre-merge smoke on A (agent-run, no human step, release build of the branch; report as a `--kind handoff` note using `docs/hw-report-template.md`):

- [ ] S1: server on A with `output_backend = "wasapi"`, `output_device` naming the Mesh Card, `bind_ip` = A's LAN address, `dscp_ef = true`; one client on A with `capture_mode = "mock"` (997 Hz at -30 dBFS or lower), `server_addr` = A's LAN address. Run 5 min. Logs show `net_priority=ok`, `sender_priority=ok`, render `mmcss` ok, `dscp_ef=on` on both sides and no DSCP warning; after the first 10 s the telemetry shows `underrun=0`, `malformed=0`, `unknown_session=0`; both processes exit 0 on Ctrl-C
- [ ] S2: during S1, `(Get-Process lanmixer).Threads | Select Id,BasePriority,CurrentPriority` sampled 10 times 1 s apart: the server has at least 2 threads at priority 16 or higher (render and network), the client at least 1 (sender). The same sample on the v0.2.0 binary is recorded as the baseline (expected 1 and 0)
- [ ] S3: during S1, capture at least 100 audio datagrams and the control packets with Npcap (it is installed with `AdminOnly=0` and loopback support; no Wireshark, so use a scratch script over `C:\Windows\System32\Npcap\wpcap.dll`, not committed). Record the TOS byte seen for UDP and TCP with `dscp_ef = true` and with `dscp_ef = false`. Without a QoS policy SPEC §4.D predicts `0x00`; either value passes, the recorded value and the absence of a warning are the result. No network setting is changed
- [ ] S4: during a second 2 min run, flood the audio port for 10 s with junk datagrams from a scratch script on A (one socket, as fast as it sends). Pass: the server keeps printing a telemetry line at least every 2 s, the client's session is not dropped, `malformed` or `unknown_session` rises, and both exit 0 afterwards. Record the underruns during the flood and the same numbers for the v0.2.0 binary

## Changelog

On Windows the server's network receive thread and each client's sender thread now run at Pro Audio priority (MMCSS), like the audio threads. `network.dscp_ef` is now applied: the control and audio sockets are marked DSCP EF when it is on (the default); on Windows the mark only reaches the network when a Policy-based QoS policy matches `lanmixer.exe`. The server's `server listening` line and the client's `session started` line show the outcome.

## [claude] 2026-12-04 15:57 UTC · decision
Fast-path 0.2.0 (2026-12-04, see 9e27ae): the WASAPI server wiring moved into 9e27ae. This story keeps the network hardening (source-IP check for UDP, elevated network thread priority, DSCP best effort) and is now release 0.2.1. "Binds only bind_ip" is already met by 0a9415.

## [claude] 2026-12-04 16:04 UTC · context
Correction to the decision note above (PR #87 Gate 2): the UDP source-IP check already exists (crates/lanmixer-dsp/src/ingest.rs, fed from runtime/net.rs). What remains here: elevated (MMCSS) network-thread priority, applying `dscp_ef` (parsed but never applied), the client sender-thread priority (SPEC §6.5), and the hw smoke on A.

## [fable] 2026-12-06 20:22 UTC · decision
Gate 1 verdict (Fable, 2026-12-06): PASS after rescope. One worker (Opus), one PR, finishable on A alone. Retitled; requirements and acceptance rewritten against dev 5aa5268.

What I checked: bind_ip pinning, WASAPI wiring and the UDP source-IP check are on dev. Not on dev: `network.dscp_ef` is parsed (`config.rs`) and never applied (no `set_tos` call anywhere); the `lanmixer-net` thread and the client `lanmixer-sender` thread run at normal priority although SPEC §4.D, §5.1 and §6.5 require elevation; MMCSS exists only as the private `win_common::Mmcss` in lanmixer-audio.

Decisions:
- D1. No split of the code. One follow-up story, 3ad29e, checks the DSCP mark on a real wire with C (C is away until about 2026-12-12); it is blocked by this story and blocks nothing.
- D2. MMCSS reaches the `lanmixer` crate through a new public, cross-platform `lanmixer_audio::thread_priority` module that wraps the existing `Mmcss`. Reason: `lanmixer` has no `unsafe` and no `windows` dependency today (PLAN §6 item 17 keeps `unsafe` in lanmixer-audio), and this adds neither.
- D3. The network and sender threads never log, so each hands its outcome to the thread that may log (host, session) before its loop starts. A failure is a warning and never fatal, as SPEC says. Tests on Windows CI accept "elevated" or "failed", because a runner may have no MMCSS service; "elevated" is required only in the smoke on A.
- D4. DSCP stays `IP_TOS` through socket2 `set_tos_v4`, as SPEC §4.D specifies. The Windows QoS API (qWAVE) is not added: it needs FFI in the runtime crate and SPEC already rules DSCP best effort with a documented QoS policy. 3ad29e files a qWAVE story only if a policy does not produce the mark.
- D5. Accepted control streams are marked explicitly, not left to inheritance from the listener. The wake socket is not marked (local only). "Logged once" in §4.D is read as once per process, for all sockets together.
- D6. Only the network receive thread and the sender thread are elevated. The 5 ms wake thread, the control thread and the host stay at normal priority: they are not in the per-datagram latency path.
- D7. Elevating the network thread raises the cost of a datagram flood (it now outranks the control and host threads). SPEC §1.3 assumes a trusted LAN but still asks for defence against resource exhaustion, so the smoke has a flood check (S4) with the v0.2.0 binary as baseline. Gate 2 should look at this result.
- D8. Smoke on A uses a mock-capture client on A, not loopback capture: loopback of A's default render device into A's own server would feed back. All four smoke steps are agent-runnable; no human step. Priority is checked from outside the process with `Get-Process` thread priorities (MMCSS "Pro Audio" threads sit at 16 or higher).
- D9. DSCP on A: Npcap is installed with `AdminOnly=0` and loopback support, no Wireshark or tshark, and the agent shell is not elevated (so no `pktmon`). A scratch script over `wpcap.dll` can capture without changing any setting. A has no QoS policy (`Get-NetQosPolicy` is empty), so the expected byte is 0x00; local traffic also never reaches a NIC. The capture on A therefore records behaviour and cannot prove marking; that is 3ad29e.
- D10. Blockers. fc1f21 (FormatUpdate) no longer depends on this story: what it needed (control sessions, demux, render integration) landed in 0a9415 and 9e27ae. Removed with `skald block fc1f21 -1655a2`. Both stories edit `client/session.rs` and `client/sender.rs`, so the second one to merge must rebase. 1a0079 (latency tool) stays blocked on this story: its ±0.5 ms repeatability and the N it measures depend on the thread priorities set here (SPEC §6.5 on the delay floor), and it needs C anyway.
- D11. Linux and macOS thread priority is left to 907c1a and 7fcbfa; SPEC §5.1 will name them. No note was added to those stories at this gate.
