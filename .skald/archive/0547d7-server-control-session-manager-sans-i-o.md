---
title: "Server control session manager (sans-I/O)"
status: "done"
rank: 350
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-session"
released: "0.1.0"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). `crates/lanmixer/src/server/session.rs`: the SPEC §4.A.5/§4.A.6 server control-session state machine over `ControlSlots`, sans-I/O (injected time and RNG, no sockets or threads). Consumed by the server runtime story.

## Acceptance

- [x] Hello validated in §4.A.5 order: `version_mismatch`, `bad_format` (including `capture_block_frames = 0`), `replaced`, `name_in_use`, `server_full`
- [x] Same-UUID reconnect: old session gets `goodbye replaced`; admission is parked up to 200 ms and gets the freed slot on ack; other sessions are served while it is parked (virtual-time test)
- [x] 2 s hello deadline, 2 s partial-frame deadline, cap of 4 in AwaitHello, heartbeat loss at 3 × interval gives `goodbye timeout`
- [x] `ping` gives `pong`; `format_update` is validated and calls `ControlSlots::format_update`; a second hello is `protocol_error`
- [x] `poll_stalls` and `poll_releases` run at ≤ 100 ms; a stalled slot gets `goodbye timeout`
- [x] Saved strip defaults from `server.clients.<name>` are applied at admit
- [x] The hint word is stored before `admit` (decision 4; the array lives in `crates/lanmixer`)
- [x] Arbitrary bytes never panic; no `unwrap`/`expect` on input (property-style test)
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

## [opus-session] 2026-12-02 13:09 UTC · handoff
Implemented `crates/lanmixer/src/server/session.rs` (+ `session_tests.rs`): the sans-I/O SPEC §4.A.5/§4.A.6 server control-session manager over `ControlSlots` (via `MixerState`). `lanmixer-protocol` moved to `[dependencies]` of `lanmixer` (decision 12); no other dependency change, `getrandom` NOT added (the runtime wires it). Cargo.lock unchanged.

## API for 0a9415 (server runtime, control thread)
- `SessionManager::<E: SessionEnv, H: HintSink = Arc<CaptureHints>>::new(MixerState, SessionConfig, env, hints)`.
- `SessionConfig::from_server(&ServerConfig)`: udp_port = audio_port, heartbeat 1000 ms, saved strip defaults from `server.clients.<name>`.
- `SessionEnv` trait: `now_ms()` (monotonic ms since server start, wrapping u32 = the stalled_since clock; derive from `monotonic_ns()`), `random_u32()` (getrandom; 0 and collisions are retried up to 16 times, then the hello gets `server_full` "no session_id available"), `server_sample_rate()` (current fs_out or 0; read an atomic the host publishes).
- `CaptureHints` = the decision-4 `[AtomicU32; MAX_CLIENTS]` holding `capture_block_frames`; share it as `Arc<CaptureHints>` with the network thread, which calls `hints.load(index)` when its snapshot shows a new generation and passes it to `ArrivalClock::set_capture_block_frames`. The manager stores it (Release) before `admit` (it predicts the lowest Free slot that `admit` will take).
- Events in: `accept(peer) -> Option<ConnId>` (None = close at once, no goodbye: AwaitHello cap 4 or shutting down); `on_bytes(conn, &[u8])`; `on_closed(conn)` for EOF / I/O error / 2 s send-deadline expiry (releases the slot, queues nothing); `poll()` every 5 ms tick (runs poll_stalls + poll_releases every call, then hello/partial/heartbeat deadlines, then parked admissions); `shutdown()` then `poll()` until `!releases_pending()` or 200 ms (decision 9).
- Actions out: `drain_actions()` yields `Action::Send { conn, frame }` (complete length-prefixed frame for the bounded out-buffer) and `Action::Close { conn }` (flush, shut write half, close within 1 s; the manager has forgotten the conn, later calls naming it are ignored).
- Accessors: `mixer()/mixer_mut()` (for `log_summary` and the 1 Hz telemetry), `phase(conn)`, `session(conn) -> SessionInfo`, `awaiting_hello()`, `connection_count()`, `hints()`, `env_mut()`.
- Logging uses `tracing` (control thread only, decision 11).

## Relevance for fa9678 (client runtime)
The server side it talks to: welcome carries client_id/session_id/udp_port/server_sample_rate/heartbeat 1000; server heartbeat loss = 3000 ms without any frame (client pings every interval keep it alive); a reconnect with the same per-process UUID gets the old slot after <=200 ms (the old connection receives `goodbye replaced`); any frame sent before the welcome while parked is a protocol_error, so the client must wait for the welcome; `format_update` must carry the session_id and a changed epoch.

## Tests (39, `cargo test -p lanmixer --lib session`)
Happy path; byte-by-byte and batched frames; validation order (version_mismatch beats bad fields; bad_format incl. capture_block_frames=0 beats replace and leaves the old session alone; replace beats name_in_use and server_full; name_in_use beats server_full); parked admission in virtual time (ack at +50 ms -> welcome on slot 0 with gen 2, while another session gets pong and another hello gets server_full; no ack -> parked at +199, checks at +200; valve at +100 with device closed; second reconnect supersedes parked one; frame while parked = protocol_error); hello 2 s, partial-frame 2 s (not restarted by more bytes, cleared on completion), heartbeat 3x, AwaitHello cap 4; ping/pong; format_update accepted/refused (session_id, same epoch, bad rate, bad channels); invalid-in-session messages; goodbye/EOF release; stall -> goodbye timeout (wrong-generation tag ignored); release poll every poll; strip defaults applied (also seen by the render gate); invalid defaults fall back; SessionConfig::from_server; hint stored while the slot is still Free (OrderSink checks the network snapshot at store time, fresh and reconnect); session_id skip 0/used; shutdown; clock stepping back. Property-style: 150 cases x 250 random steps (noise, bad headers, valid/truncated/bit-flipped frames, split at random points, random time, acks, stalls, EOF, shutdown) asserting no panic, every sent frame decodes, no frame after Close, AwaitHello <= 4, each Session conn's slot is Active with its generation/session_id, no two sessions on one slot, and that all 8 goodbye reasons, >100 welcomes and >100 pongs are reached; plus 2000 pure-noise connections.

## Mutants (manual script, all 25 caught)
Validation order: version_mismatch->protocol_error, bad_format after replace, name_in_use before replace, server_full before replace, server_full before name_in_use, capture_block_frames=0 accepted. Park: 200->250, 200->150, deadline ignored, ack ignored, no park. Heartbeat 3x->2x, 3x->4x; deadline >= -> >; hello and partial deadlines 2000->2500. Cap 4->5, 4->3, >= -> >, parked counted in cap. Hint stored after admit, hint not stored. Release poll skipped, stall goodbye skipped, defaults not applied.

## SPEC gaps / interpretations (documented in the module docs)
1. §4.A.6 cap counts only AwaitHello; a parked admission does not count.
2. A hello whose UUID matches a *parked* connection supersedes it (`goodbye replaced` without session_id); the newcomer parks on the same slot with a fresh 200 ms. SPEC only defines replace for live sessions.
3. A complete frame from a parked connection (before its welcome) is `protocol_error`.
4. `session_id` RNG exhaustion (16 draws of 0/in-use) -> `server_full` "no session_id available"; SPEC has no reason code for it.
5. Saved strip defaults failing the admission backstop (§3.2) -> neutral strip + warn; SPEC says the backstop exists but not what happens.
6. §4.A.5 says parked admission "normally gets the freed slot"; admit takes the lowest-index Free slot, and another hello served during the park can take it first (then the parked one may get server_full).
7. format_update accepts any epoch different from the current one (only "MUST differ" is enforced; "+1" is not).
Pre-existing, not from this story: `cargo::unused_dependencies` manifest warning for `socket2` in `crates/lanmixer` (consumed by 0a9415).

## [fable] 2026-12-02 13:17 UTC · decision
Gate 2 (Fable): APPROVE. §4.A.5 order, deadlines, park, cap, release on every exit path, hint-before-admit all verified; lints real; 11/13 mutants caught (1 equivalent, 1 filed). Rulings on the 7 interpretations recorded; follow-ups 4fa500; notes on 0a9415/fa9678.
