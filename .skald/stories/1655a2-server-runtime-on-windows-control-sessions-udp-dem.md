---
title: "Network thread priority (MMCSS) and DSCP EF marking, server and client"
status: "done"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-01T15:03:21Z"
updated_at: "2026-12-06T21:41:07Z"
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

- [x] `lanmixer-audio` has the public `thread_priority` module (R1); `git diff dev -- crates` adds no `unsafe` block, and `crates/lanmixer/Cargo.toml` gains no dependency
- [x] Test `thread_priority::tests::elevate_reports_a_state_and_reverts`: non-Windows returns "unsupported"; Windows returns "elevated" or "failed" (CI runners may have no MMCSS service) and never panics; elevate, drop, elevate again on one thread works
- [x] Test `net_thread_priority_is_reported` in `crates/lanmixer/tests/server_runtime.rs`: after start, `RuntimeStats` carries the outcome ("unsupported" on non-Windows, "elevated" or "failed" on Windows), and the server still shuts down cleanly
- [x] Test `sender_priority_is_reported` in `crates/lanmixer/src/client/tests.rs`: the outcome is in `ClientStatsSnapshot` after the first session and again after a reconnect (two sessions)
- [x] `net::run` and the sender loop body are unchanged apart from the lines before and after the loop; neither thread calls a `tracing` macro (review item, checked by `git diff` and grep)
- [x] Test `dscp_ef_sets_tos` (`cfg(unix)`): with `dscp_ef = true`, `tos_v4()` reads `0xB8` on the server listener, an accepted stream, the server UDP socket, the client TCP socket and the client UDP socket
- [x] Test `dscp_ef_false_leaves_tos_alone` (`cfg(unix)`): the same five sockets read `0`
- [x] On Windows the same code path runs in the existing integration tests with `dscp_ef = true` in at least one of them (skeleton or server_runtime) and passes
- [x] The DSCP failure warning is latched once per process and the sender-priority warning once per process (unit test of the latch, or shown in the diff)
- [x] SPEC §2, §4.D, §5.1, §6.5, the two module docs and the README are updated as in R5; the story has a `## Changelog` section
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on A; CI is green on the PR

Pre-merge smoke on A (agent-run, no human step, release build of the branch; report as a `--kind handoff` note using `docs/hw-report-template.md`):

- [ ] S1: server on A with `output_backend = "wasapi"`, `output_device` naming the Mesh Card, `bind_ip` = A's LAN address, `dscp_ef = true`; one client on A with `capture_mode = "mock"` (997 Hz at -30 dBFS or lower), `server_addr` = A's LAN address. Run 5 min. Logs show `net_priority=ok`, `sender_priority=ok`, render `mmcss` ok, `dscp_ef=on` on both sides and no DSCP warning; after the first 10 s the telemetry shows `underrun=0`, `malformed=0`, `unknown_session=0`; both processes exit 0 on Ctrl-C
- [x] S2: during S1, `(Get-Process lanmixer).Threads | Select Id,BasePriority,CurrentPriority` sampled 10 times 1 s apart: the server has at least 2 threads at priority 16 or higher (render and network), the client at least 1 (sender). The same sample on the v0.2.0 binary is recorded as the baseline (expected 1 and 0)
- [x] S3: during S1, capture at least 100 audio datagrams and the control packets with Npcap (it is installed with `AdminOnly=0` and loopback support; no Wireshark, so use a scratch script over `C:\Windows\System32\Npcap\wpcap.dll`, not committed). Record the TOS byte seen for UDP and TCP with `dscp_ef = true` and with `dscp_ef = false`. Without a QoS policy SPEC §4.D predicts `0x00`; either value passes, the recorded value and the absence of a warning are the result. No network setting is changed
- [x] S4: during a second 2 min run, flood the audio port for 10 s with junk datagrams from a scratch script on A (one socket, as fast as it sends). Pass: the server keeps printing a telemetry line at least every 2 s, the client's session is not dropped, `malformed` or `unknown_session` rises, and both exit 0 afterwards. Record the underruns during the flood and the same numbers for the v0.2.0 binary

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

## [opus-worker] 2026-12-06 21:11 UTC · context
Smoke S1-S4 on A (opus-worker, 2026-12-06 20:35-21:07 UTC). Agent-only; release build.

**Device: "Speakers (Realtek(R) Audio)", not the Mesh Card**, by the human's decision of 2026-12-06 (the Mesh Card is not on A this week). The Mesh Card re-check is deferred. Tone: mock 997 Hz at -30 dBFS (peak -30.0, rms -33.0 in telemetry). Ports 55301/55300 (55101/55100 left to other work). Another worker's local UDP tests were running on A during all runs (unrelated loopback flows in the captures).

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro, 10.0.26300.9974
Audio device:           Speakers (Realtek(R) Audio), default endpoint (WASAPI shared)
Audio format:           48000 Hz, 2 ch, f32; period 480 frames (IAudioClient3 minimum), buffer 1056
lanmixer commit:        4f51841 (run s1), bda7cff code (all later runs; differs only in log formatting); baseline: v0.2.0 release zip (SHA256 e2819aba...a2d, matches SHA256SUMS)
Commands run:           lanmixer.exe --config server-ef-<true|false>.toml / client-ef-<true|false>.toml, started hidden by a copy of milestone-a\lm.ps1 and stopped with Ctrl-Break (scratchpad\smoke-1655a2\run.ps1)
Duration:               S1 2 x 5 min (new), 1 x 5 min (v0.2.0); S3 off 1 min + 2 x 30 s TCP runs; S4 3 x 2 min new, 3 x 2 min v0.2.0

Telemetry (S1, run s1b, new binary, from +10 s)
  Underruns:            1 (one rebuffer at +112 s; s1: 1 at +103 s; v0.2.0 baseline b020: 1 at +66 s) -> story 36c322
  Overruns:             0
  Buffer fill:          26.2-56.5 ms
  Target and holds:     target 26.2-56.5 ms; burst_ms max 32.7; target_capped never
  Re-buffers/re-acq.:   1 / 0
  Trim (ppm):           final -6.9; range -22.1..+15.7
  Malformed/unknown:    0 / 0 for the whole run; lost 0, late 0; client datagrams_sent 298603, send_errors 0, dropped_frames 0
  Added latency:        not measured

Verdict:                S1 FAIL on the strict "underrun=0" (1 per 5 min, same on v0.2.0); everything else PASS. S2 PASS. S3 recorded. S4 PASS.
```

**S1** (5 min, `dscp_ef = true`). Logs, both runs: `output device opened ... mmcss=ok`, `server listening control=192.168.1.31:55301 audio=192.168.1.31:55300 fs_out=48000 net_priority=ok dscp_ef=on`, client `session started ... sender_priority=ok dscp_ef=on`. No WARN or ERROR line on either side (no DSCP warning). 301 telemetry lines in 300 s, max gap 1.005 s. Exit: client code 0 (802 ms after Ctrl-Break), server code 0 (658 ms); run s1: 0 and 0. **Not met:** `underrun=1`, `rebuffers=1` after the first 10 s in both runs (fill steps 26->49-56 ms, burst_ms doubles: an arrival hold of about 13-20 ms). The v0.2.0 binary on the same setup also gave exactly 1 (b020, +66 s), so this is not caused by this story; filed as 36c322.

**S2** (10 samples, 1 s apart, at +20 s; `CurrentPriority >= 16`):
- new: server 2 threads in all 10 samples (two threads at 24/24: render and network), client 1 thread in all 10 (24/24: sender). Same in s1, s1b, s3off, s4*.
- v0.2.0 baseline: server 1 (24/24, render), client 0, in all 10 samples. As expected (1 and 0).

**S3** (Npcap loopback adapter `\Device\NPF_Loopback`, DLT_NULL; scratch `tos_capture.py` over wpcap.dll, not committed; no setting changed). Local traffic between A's own LAN address goes over loopback, which here applies IP_TOS:
- `dscp_ef = true`: audio UDP client->55300: 20001 datagrams, TOS 0xB8 on all (s1b; s1: 20000, all 0xB8). The server's wake datagrams to 55300: 0x00 (not marked, as specified). TCP control (capture started before the client): client->55301 67 packets incl. SYN, all 0xB8; 55301->client 66 packets incl. SYN-ACK, all 0xB8.
- `dscp_ef = false`: audio UDP 20000 datagrams 0x00; TCP 67 + 66 packets 0x00.
- v0.2.0 with `dscp_ef = true` in its config: audio UDP 20000 datagrams 0x00 (the option was never applied before this story).
- No DSCP warning in any run. A has no QoS policy; whether a NIC-bound packet carries the mark is not shown here (local traffic never reaches a NIC): that is 3ad29e.

**S4** (2 min runs; at +40 s `flood.py` sends 64-byte junk to 192.168.1.31:55300 from one socket for 10 s, about 100k-115k datagrams/s):

| run | binary | junk sent = malformed | max telemetry gap | underruns in flood window | underruns whole run | session kept | exits |
| :-- | :-- | --: | --: | --: | --: | :-- | :-- |
| s4 | new | 1152361 | 1.004 s | 1 | 1 | yes (1 session) | 0 / 0 |
| s4r2 | new | 1001814 | 1.005 s | 1 | 1 | yes | 0 / 0 |
| s4r3 | new | 1124514 | 1.004 s | 0 | 0 | yes | 0 / 0 |
| b4 | v0.2.0 | 1141253 | 1.004 s | 0 | 0 | yes | 0 / 0 |
| b4r2 | v0.2.0 | 984564 | 1.005 s | 1 | 1 | yes | 0 / 0 |
| b4r3 | v0.2.0 | 1086573 | 1.004 s | 1 | 1 | yes | 0 / 0 |

Every junk datagram was counted `malformed` (counter = datagrams sent) on both binaries; `unknown_session` stayed 0 (junk does not parse as a header). Elevating the network thread did not starve the control or host threads: telemetry kept its 1 s cadence, pings continued, no client warning. Underruns under flood: new 2 of 3 runs, v0.2.0 2 of 3 runs, at most 1 per run, so no difference at this sample size (and possibly the same event as 36c322).

Files: scratchpad\smoke-1655a2\ (configs, run.ps1, prio.ps1, tos_capture.py, flood.py, ana*.py, per-run *.log, *-prio.txt, *-cap.out/csv, *-flood.txt).

## [opus-worker] 2026-12-06 21:11 UTC · handoff
Handoff (opus-worker). Commits 4f51841, bda7cff (+ this one) on feature/1655a2/net-hardening.

Files changed:
- New `crates/lanmixer-audio/src/thread_priority.rs`: `elevate_current_thread() -> (PriorityGuard, Priority)`; `Priority { Elevated, Unsupported, Failed(PriorityError) }` (Copy, `label()` ok|unsupported|failed, `to_bits/from_bits` for an atomic); guard `!Send`, wraps `win_common::Mmcss::pro_audio()` on Windows, does nothing elsewhere. No new `unsafe`.
- New `crates/lanmixer/src/dscp.rs`: `TOS_EF = 0xB8`, `mark(SockRef, which, enabled) -> Dscp {Off,On,Failed}` via `set_tos_v4`, one process-wide warn latch (`first_time`).
- `server/runtime.rs`: `bind_tcp`/`bind_udp` take `dscp_ef` and mark before bind; `lanmixer-net` elevates before `net::run` and sends the outcome on a sync_channel; `Server::bind` waits up to `PRIORITY_REPORT_WAIT` (2 s; disconnect returns at once), logs `net_priority=` and `dscp_ef=` on `server listening`, warns on failure; `RuntimeStats::net_priority: Option<Priority>`.
- `server/runtime/control.rs`: `Control::new(.., dscp_ef)`; accepted streams go through `prepare_accepted` (non-blocking, nodelay, explicit mark).
- `client/sender.rs`: `spawn_sender` elevates the thread before `discard_stale`, returns the outcome in `SenderThread::priority()` before it returns. Loop body unchanged.
- `client/session.rs`: `Conn::connect(.., dscp_ef)` marks before `connect_timeout`; `open_udp(.., dscp_ef)`; the `session started` line moved after `spawn_sender` and carries `sender_priority=` and `dscp_ef=`; sender-priority warning latched once per process; stores the outcome in `ClientStats::sender_priority` (AtomicU64, `Priority::to_bits`) -> `ClientStatsSnapshot::sender_priority: Option<Priority>`.
- `client/mod.rs`: `ClientParams::dscp_ef` (from `network.dscp_ef`), `SessionConfig::dscp_ef`.
- Docs: SPEC §2 tree (thread_priority.rs, dscp.rs), §4.D, §5.1, §6.5; module docs of server/runtime.rs, client/sender.rs, client/session.rs, client/mod.rs, lanmixer-audio lib.rs; README quick start (QoS policy, `New-NetQosPolicy` named, no command printed). Story `## Changelog` added.

Tests added: `thread_priority::tests::elevate_reports_a_state_and_reverts`, `thread_priority::tests::bits_round_trip_and_labels`, `dscp::tests::{dscp_ef_sets_tos, dscp_ef_false_leaves_tos_alone, latch_fires_once, combine_and_labels}`, `server_runtime::net_thread_priority_is_reported`, `client::tests::sender_priority_is_reported` (clears the stored outcome between sessions so the second session must write its own). `tests/skeleton.rs` now runs with `dscp_ef = true` (server and clients). Deviation: `dscp_ef_sets_tos` / `dscp_ef_false_leaves_tos_alone` are not `cfg(unix)`: on Windows `IP_TOS` reads back 0xB8 too (checked on A), so they run on every OS. If Windows CI reads something else, gate them back to `cfg(unix)`.

Results on A: `cargo fmt --check` ok; `cargo clippy --workspace --all-targets -- -D warnings` ok; `cargo test --workspace` all pass (lanmixer lib 140 passed, 1 ignored; no failures anywhere); `cargo doc --workspace --no-deps` with `-D warnings` ok. Linux not built locally (no Linux toolchain on A): CI must confirm, including the non-Windows `Unsupported` branches.

Smoke (context note above; device Realtek, not the Mesh Card, by the human's decision): S2 new 2 server / 1 client threads at priority 24, v0.2.0 1 / 0. S3 `dscp_ef=true` audio UDP and TCP (SYN, SYN-ACK) 0xB8 on loopback, `false` 0x00, v0.2.0 0x00. S4 passes; underruns under flood 2/3 runs on both binaries.

Unmet / for Gate 2:
- Acceptance 11: CI not run yet (orchestrator pushes).
- Acceptance 12 (S1): everything holds except the strict `underrun=0` after 10 s: 1 underrun + 1 rebuffer per 5 min in both runs; the v0.2.0 binary gives the same on this setup. Filed 36c322. Mesh Card re-run deferred (human decision).

## [fable] 2026-12-06 21:40 UTC · decision
Gate 2 (Fable) on PR #99. Round 1 at 36794ed: CHANGES REQUIRED, one blocking finding: clippy drop_non_drop failed `check (ubuntu-latest)` in test `elevate_reports_a_state_and_reverts`, so the Linux Test and Doc steps never ran. Fixed in 5df2adb (block scopes, no allow). Round 2 (fresh context) at 5df2adb: APPROVE; all ten CI checks green, and the new tests (thread_priority, dscp_ef_sets_tos, dscp_ef_false_leaves_tos_alone, sender_priority_is_reported, net_thread_priority_is_reported) ran and passed on Linux.
Judgements: (a) S1's one underrun + one rebuffer per 5 min run is pre-existing (v0.2.0 shows the same on this setup; lost/late/overrun/render_faults 0; nothing added to net::run or the sender loop) and is accepted with story 36c322; item 12 stays unticked with this deviation. Hold sizes were larger on the new binary in 2 samples vs 1 (25.4 and 32.7 vs 19.7 ms): not evidence, but 36c322 should compare on an idle A. (b) S4 flood: pass in all six runs (malformed equals datagrams sent, telemetry gap <= 1.005 s, session kept); the flood provokes a rebuffer in about 2 of 3 runs on both binaries (pre-existing; added to 36c322). Verified S2 (2/1 threads at priority 24 vs 1/0 for v0.2.0) and S3 (0xB8 on audio UDP and TCP incl. SYN/SYN-ACK with dscp_ef=true; wake 0x00; false -> 0x00) from the logs.
Non-blocking findings in one triage story.
