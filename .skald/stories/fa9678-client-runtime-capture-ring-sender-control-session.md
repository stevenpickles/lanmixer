---
title: "Client runtime: capture ring, sender, control session, CLI client role"
status: "review"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0547d7"]
assignee: "opus-client"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-02T13:45:46Z"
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
