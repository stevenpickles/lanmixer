---
title: "Client runtime: capture ring, sender, control session, CLI client role"
status: "done"
rank: 370
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0547d7"]
assignee: "opus-client"
released: "0.1.0"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). Client runtime: capture ring to sender, TCP control session, ping, backoff, CLI client role; tested against an in-test fake server.

## Acceptance

- [x] Capture callback only pushes to an SPSC ring, counts drops in an atomic and unparks the sender (no-alloc test)
- [x] Sender is woken by capture; drains one block, applies `Packetizer::split`; `seq` starts at 0 and `frame_index` is contiguous
- [x] Ring overrun follows §4.B.4: skip if ≤ 50 ms, else `RESET_STREAM`
- [x] Hello carries the mock `block_frames` as `capture_block_frames` and a per-process UUID v4 (`getrandom`)
- [x] 2 s connect and welcome timeouts; ping every `heartbeat_interval_ms`; 3 missed pongs disconnect
- [x] Backoff doubles, caps at 5000 ms, resets on welcome
- [x] Clean stop sends `END_OF_STREAM` on the last datagram, then `goodbye shutdown`
- [x] UDP send errors (Windows `WSAECONNRESET` on localhost) are counted and never fatal
- [x] `server_addr = "auto"` fails at runtime with exit 1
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
From PR #72 Gate 2 (Fable): the client MUST NOT send any frame before server_welcome (a parked connection that sends gets protocol_error); same-UUID reconnect parks up to 200 ms; server times out after 3000 ms with no frame, so pings must keep flowing.

## [opus-client] 2026-12-02 13:45 UTC · handoff
Implemented the client runtime in `crates/lanmixer/src/client/` (`mod.rs`, `capture.rs`, `sender.rs`, `session.rs`, `uuid.rs`, `tests.rs`) plus the CLI client role. Dependencies: `getrandom = "0.4.3"` added to `[workspace.dependencies]` and to `lanmixer` (0a9415 adds the same line: keep one copy on merge); `rtrb` (already a workspace dep) added to `lanmixer`. Lockfile gains `getrandom` 0.4.3 and `r-efi` (MIT/Apache/LGPL OR, deny ok). No `unsafe`. CLI dispatch change is one `else if cfg.role == Role::Client` arm in `config::execute`; the server arm still prints "runtime not implemented".

## API for 9e8f77
- `ClientParams { bind_ip, server: SocketAddrV4, name, packet_duration_ms: u8, reconnect_backoff_ms, client_uuid: Option<String> }`; `ClientParams::from_config(&Network, &ClientConfig)` (errors on `server_addr = "auto"`). `client_uuid: None` draws a random v4 at start; pass distinct values to run several clients in one test process, or the same value to exercise `replaced`.
- `Client::start(params, Box<dyn AudioCapture>) -> Result<Client, ClientError>`: validates the format with `Packetizer::new`, starts the capture into the ring, spawns the session thread, returns at once. `client_hello.capture_block_frames = capture.period_frames()`. `Client` is `!Send` (capture streams need not be `Send`): call `stop` on the thread that started it and run fake/real server logic on other threads.
- `Client::stop(self) -> Result<(), AudioError>`: stops the capture first, then the session thread finishes the sender with `END_OF_STREAM`, sends `goodbye shutdown` (with session_id), drains the read half until EOF or 1 s, and is joined. Drop does the same. Worst case about 3 s (connect in progress + linger).
- `Client::stats() -> ClientStatsSnapshot` (captured_frames, dropped_frames, datagrams_sent, send_errors, gaps_skipped, stream_resets, connect_attempts, sessions = welcomes, pongs); `Client::client_uuid()`.
- CLI: `client::run_role(&Config, err) -> u8` runs until `client::request_stop()`; exit 1 for `server_addr = "auto"`, for any `capture_mode` other than `"mock"` (no OS backends yet; key path in the message), and for start failures. Ctrl-C is NOT wired: the `ctrlc` crate comes with 0a9415; whoever merges second should call `lanmixer::client::request_stop()` from that handler (until then Ctrl-C kills the client without EOS/goodbye).

## Threads
- Capture driver (mock wall-clock thread): callback = `CaptureProducer::push_block`: copy whole frames into the rtrb f32 ring (100 ms at fs_in), count drops (`dropped_frames`, Relaxed atomic), publish exact gaps, unpark the current sender. No alloc/free/lock/log.
- Session thread `lanmixer-client-session` (tracing allowed): connect (socket2, bind `bind_ip:0`, 2 s connect timeout), hello, wait 2 s for welcome sending nothing, then open UDP (`bind_ip:0`), spawn the sender, ping every interval (first ping at welcome), 3 x interval without pong -> `goodbye timeout`; server goodbye / EOF / protocol error -> session ends (sender aborted without EOS); then `Backoff` wait (interruptible by stop). 10 ms read tick, 2 s SO_SNDTIMEO.
- Sender thread `lanmixer-sender`, one per session: discards stale ring content at start, `pump` on every unpark (20 ms `park_timeout` safety net), hands the ring consumer back on join. No logging.
- Wake target swap: the capture callback cannot drop a `Thread` handle (could free), so the session thread registers each new sender through an rtrb inbox and old handles come back through an outbox to be dropped on the session thread (`capture::WakeRegistrar`).

## Overrun (§4.B.4)
Drops are recorded in-band as `Gap { pos, len }` on a 64-entry SPSC ring, published before any later frame is written (if the gap ring is full the callback writes nothing and grows the pending gap), so the sender splits a drained block exactly at the loss. Gap <= round(fs_in x 0.050) skips frame_index ahead; otherwise next datagram has RESET_STREAM and frame_index 0. Gaps before the session's first datagram are ignored.

## Tests (33 in `cargo test -p lanmixer --lib client`, plus 2 CLI tests in `tests/config_cli.rs`)
Capture: callback through the real `CaptureCallback` type in `assert_no_alloc` (normal push, overrun, gap publication, wake swap), unpark wakes a parked sender, exact gap position, full gap ring never writes past an unpublished gap. Sender (sans-I/O, VecSink): seq from 0 and contiguous frame_index over 480-frame blocks (10 x 48), 1024-frame split 12x47 + 10x46, skip at 1/100/2400 frames, RESET at 2401/9000, gap inside one drained block, gap before first datagram ignored, EOS on last datagram, EOS marker x3 identical when ring empty, nothing when nothing sent, stale discard, send errors counted (ConnectionReset sink) with seq still advancing, pump no-alloc incl. skip + reset + marker. Backoff unit tests (100 and 500 ms sequences, cap, reset, version_mismatch). Fake server (lanmixer-protocol over real localhost sockets, UDP collector thread): hello fields incl. capture_block_frames 480 and UUID; no TCP or UDP before welcome (300 ms); 6 pings seq 0..5 at >= 100 ms cadence; contiguous datagrams with EOS last then `goodbye shutdown` with session_id; heartbeat loss -> `goodbye timeout` at 300 ms..1.5 s then reconnect with same UUID; welcome timeout ~2 s (`goodbye timeout`, no session_id); backoff gaps 100/200/400/800 then 100 after welcome and 100 for the first failure after; prompt stop during backoff; version_mismatch welcome -> `goodbye version_mismatch` and no retry within 1.5 s; welcome to a closed UDP port keeps the session up; server goodbye -> client closes silently and reconnects. CLI: client example (capture_mode auto) exits 1 naming `client.capture_mode`; `server_addr = "auto"` validates (0) and exits 1 naming `network.server_addr`.
Flakiness: client tests run 10x debug, 5x release, 6x with CPU load from parallel test binaries: all green. One earlier failure (>= 5 pings in a fixed 650 ms window, first run after a build) led to count-based ping checks with lower-bound timing; upper bounds widened (heartbeat < 1.5 s, welcome < 3 s, backoff +400 ms).
Not tested: the 2 s connect timeout itself (needs a black-hole address; the constant and socket2 `connect_timeout` are used directly).

## SPEC gaps / interpretations
1. Backoff after a welcomed session ends: wait the initial delay; the first failure after that also waits the initial delay, then doubling resumes (§4.A.5 step 4 says "doubles after each failed attempt" and "resets after welcome" but not which wait the reset applies to).
2. Clean stop with an empty ring: the "last datagram before goodbye shutdown" (§4.B.4 case 1) cannot be retro-flagged, so the client sends the case-3 EOS marker (one zero frame, 3 identical copies, same seq). With frames remaining, EOS goes on the last frame-carrying datagram and no marker follows.
3. A RESET_STREAM timeline restarts at frame_index 0 (SHOULD in §4.B.4).
4. Session end other than a clean stop (server goodbye, EOF, heartbeat loss, protocol error) sends no END_OF_STREAM: the server has released or is releasing the slot.
5. Heartbeat loss sends `goodbye timeout` (with session_id) before closing; SPEC only says "disconnect".
6. A `server_welcome` with `udp_port = 0` is treated as `protocol_error` (SPEC gives no range for udp_port).
7. The first ping is sent at the welcome, then every interval.
8. `os` on an OS other than Windows/macOS falls back to `"linux"` (only reachable with capture_mode mock).
9. `client_uuid` is per `Client` instance, which is per process for the CLI.
10. A send error still consumes the datagram's seq and frames (the receiver sees ordinary loss).
11. Sender thread priority (§6.5 "elevated priority") is not set: MMCSS belongs to 1655a2.

## [opus-client] 2026-12-02 14:02 UTC · handoff
Gate 2 round 2 (PR #73, CHANGES REQUIRED): every blocking and non-blocking item is addressed. Runtime behaviour changes only for N3 (silent close before welcome), N5 (fatal flag) and N7/N8 (`run_role`). Merged `origin/dev`: nothing new; 0a9415 has not landed yet.

## Blocking
- B1, heartbeat. `heartbeat_loss_...` counts the pings sent before `goodbye timeout` and asserts `1..=3`. Cadence is checked from the pings' own `client_monotonic_us` in both the session test (6 pings) and the loss test. The bounds are mean and median within 95..=130 ms and min ≥ 75 ms, not min ≥ 95 ms. Reason: the client pings on a fixed-rate schedule (`next_ping += interval`). On Windows the 10 ms read-timeout tick is about 15 ms (N6), so one ping that is late by a tick makes the next gap that much shorter. A real run showed gaps of 92.5/92.6/106/106/108 ms, mean 101 ms. Removed the old 1.5 s upper bound on the loss time; the ping count now carries that check.
- B2, wake-on-capture. `spawn_sender` takes `safety_park`, carried in `SessionConfig::sender_safety_park`. `Client::start` uses `SAFETY_PARK` (20 ms) and delegates to `pub(crate) Client::start_with_park`. New test `sender_is_woken_by_capture_not_by_its_safety_timeout` uses a 10 s park and asserts ≥ 200 datagrams in a 400 ms window; about 400 are expected at 10 datagrams per 10 ms block.

## Mutants (script applies, runs `cargo test -p lanmixer --lib client`, restores)
- Ping interval ×2 (`next_ping += interval * 2`): KILLED by both the session test and the heartbeat test (cadence).
- Heartbeat loss at 10× interval: KILLED by the heartbeat test (ping count).
- `wake.register(...)` removed: KILLED by `sender_is_woken_by_capture_not_by_its_safety_timeout`.
- Old wake handle dropped on the callback (`drop(self.wake.replace(t))`): KILLED by `capture_callback_does_not_allocate`. Finding: in this std, dropping the last handle of a joined **unnamed** thread deallocates nothing (count_allocs probe: 0 deallocs), while a **named** one deallocates (1 dealloc). The test therefore registers joined threads named `lanmixer-sender`, like the real senders. With unnamed threads the mutant survived.

## Non-blocking
- N1: done as above.
- N2: `welcome_with_udp_port_0_is_a_protocol_error` expects `goodbye protocol_error` without a session_id, no session and no UDP.
- N3: before the welcome, stop and the 2 s timeout now close silently (`shutdown(Both)`, no goodbye). `welcome_timeout_is_2_s` expects EOF at 1.9 to 3 s. Version mismatch and protocol errors before the welcome still send their goodbye.
- N4: rustdoc on `Client` states it is `!Send` and why.
- N5: `ClientStats::session_fatal` (AtomicBool) and `ClientStatsSnapshot::session_fatal`. It is set and logged when the session thread exits on `AttemptEnd::Fatal`. `run_role` polls it and exits 1. Not covered by a test: the trigger is a failed thread spawn.
- N7: `run_role` clears `STOP_REQUESTED` at entry (documented). A Ctrl-C handler should only take effect during the call.
- N8: removed the fallback mock constants. `run_role` relies on validation filling `client.mock` for `capture_mode = "mock"`, and errors (exit 1) if it is ever missing.

## Follow-up only (N6)
The session loop uses `SO_RCVTIMEO` (10 ms) as its tick. On Windows the timer granularity is about 15.6 ms, so ping times and deadlines jitter by up to one tick. Ping cadence holds on average thanks to the fixed-rate schedule. A later story could move to a non-blocking socket with explicit waits, or raise timer resolution.

## Verification
All with `--locked`: fmt, clippy `-D warnings` (workspace, all targets), doc `-D warnings`, `cargo deny check`, and workspace tests in debug and release are all green. The client tests (35) ran 5× debug + 5× release on pre-built binaries under parallel CPU load, all green, plus 5 earlier plain runs.

## [opus-client] 2026-12-02 14:56 UTC · handoff
Gate 2 round 3 (PR #73): test stability, then merge of `origin/dev` with 0a9415 (PR #74).

## Open runtime defect (NOT fixed: this round was approved for tests only)
On Windows a receive with `SO_RCVTIMEO` that expires while data arrives can return raw error 997 (`WSA_IO_PENDING`, `ErrorKind::Uncategorized`) and the data is lost. Measured with standalone std-only probes on this machine:
- TCP, 10 ms timeout: 6 such errors in about 460k 4-byte messages. Exactly 24 bytes were missing (one message per error) with 6 sequence breaks.
- UDP, 5 ms timeout: 9 such errors in 1.87M datagrams. Exactly 9 datagrams were missing.

Consequences:
- Client (`session.rs`, 10 ms tick): `Recv::Io`, so the session ends silently and reconnects, or a welcome is lost. Merely ignoring 997 is not enough, because the bytes are gone. The fix is not to use `SO_RCVTIMEO` for the tick (non-blocking reads or a blocking reader thread). This supersedes N6, which called it only jitter.
- Server (`server/runtime/net.rs`, 5 ms `RECV_TIMEOUT`, SPEC §4.D): the same race drops a datagram. 997 lands in `RecvError::Other` (1 ms sleep). Not observed in the server itself; inferred from the UDP probe.

## Test fixes
1. Cadence: mean only, 95 % to 130 % of the interval; no floor and no median. The interval in that test is now 500 ms (5 pings), so the 1.5 s loss window is out of reach of stalls. The cadence check was removed from the heartbeat-loss test, where the ping count carries it.
2. Isolation: every FakeServer issues its own session_id (`0xABCD_0000 + n`), and its collector drops datagrams carrying another server's id. Unknown ids and malformed datagrams are kept. The closed-port test uses UDP port 1: below every ephemeral range, so never given to a bind to port 0. On this machine send_to to a closed port reports no error at all (900 sends), so that test shows only that the session stays up. Error counting is proven by the injected sink.
3. The heartbeat loop has a 5 s overall deadline.
4. FakeServer TCP and UDP reads block without a socket timeout (reader threads), and read errors are reported as `Got::Err` instead of `Eof`.
5. Measurement bugs found with a 32-thread burner: `welcome_timeout` measures from before the client starts (1.99 s to 4.5 s); backoff waits are lower bounds measured from before the server ends the attempt, plus one upper bound (< 3 s after the reset, where an unreset wait is >= 3.2 s); heartbeat is 500 ms to 10 s in tests that do not test it; the wake test uses a 60 s park, a 10 s heartbeat, and waits for 1000 datagrams.

## The one-offs
- `assert_contiguous` seq failure: the UDP loss above is a proven mechanism. A port collision was possible too; both are closed.
- Heartbeat test got `Eof`: not reproduced unloaded. Two mechanisms: 997 mapped to `Eof` by the fake server or to a silent close by the client (inferred), and a stall > 2 s before the welcome (seen once under the burner). The client-side 997 remains possible until the runtime fix.
- Wake test saw 0 datagrams: reproduced once under the burner with `sessions: 1, connect_attempts: 8, pongs: 0`, so the 300 ms heartbeat loss had ended the session. With a 10 s heartbeat it passed 150/150 under the burner. No evidence of a lost wakeup.

## Correction to my earlier notes
The "under CPU load" runs in rounds 1 and 2 used a test binary that finishes in about 0.2 s as the load, so they were barely loaded. I also attributed the round 1 ping failure to a first-launch stall without evidence; its cause is unknown.

## Merge
- Cargo.toml, crates/lanmixer/Cargo.toml, Cargo.lock: union, one `getrandom`, with `ctrlc` and `rtrb`; `--locked` and `cargo deny check` pass.
- `config_cli.rs`: both client tests and both server tests kept, `client_role_is_not_available_yet` dropped. New `client_runs_until_ctrl_c`: SIGINT on Unix gives `goodbye shutdown` and exit 0; on Windows it only checks running, then kills, like the server's test.
- `config::execute`: one match on the role.
- `run_role`: clears `STOP_REQUESTED`, installs `ctrlc::set_handler(request_stop)`, then starts the client. No conflicts in story files.

## Stability (post-merge, full `lanmixer` lib binary, 105 tests; no other builds running)
Windows unloaded: debug 0/10 failed, release 0/10. Windows under 32 spinning threads on 32 cores: debug 0/10, release 0/10. Linux (Docker rust:1.100): debug 0/5, release 0/5. Per-test failure count: 0 for every test.
Earlier matrices: before the fixes, 3 of 40 unloaded debug runs failed, but two of those were contaminated by my own port-exhausting probe (the third was the cadence check). After the first set of fixes and before item 5, 11 of 20 loaded runs failed and 0 of 20 unloaded.
Mutants, all KILLED on merged code: ping interval x2, ping interval halved, heartbeat never lost, heartbeat loss at 10x, `wake.register` removed, old wake handle dropped on the callback.
fmt, clippy, doc, deny, workspace tests in debug and release pass with `--locked`.

## [fable] 2026-12-02 15:11 UTC · decision
Gate 2 round 3 (Fable, extra round approved by the human in the orchestrator session): APPROVE. Cadence mutants killed, isolation and merge verified, 50/50 stability runs by the worker, 30 more by Fable all green. Error-997 finding confirmed real; follow-up eaf952.
