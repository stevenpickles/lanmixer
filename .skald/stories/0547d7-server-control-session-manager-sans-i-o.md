---
title: "Server control session manager (sans-I/O)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-session"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-02T12:51:34Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). `crates/lanmixer/src/server/session.rs`: the SPEC §4.A.5/§4.A.6 server control-session state machine over `ControlSlots`, sans-I/O (injected time and RNG, no sockets or threads). Consumed by the server runtime story.

## Acceptance

- [ ] Hello validated in §4.A.5 order: `version_mismatch`, `bad_format` (including `capture_block_frames = 0`), `replaced`, `name_in_use`, `server_full`
- [ ] Same-UUID reconnect: old session gets `goodbye replaced`; admission is parked up to 200 ms and gets the freed slot on ack; other sessions are served while it is parked (virtual-time test)
- [ ] 2 s hello deadline, 2 s partial-frame deadline, cap of 4 in AwaitHello, heartbeat loss at 3 × interval gives `goodbye timeout`
- [ ] `ping` gives `pong`; `format_update` is validated and calls `ControlSlots::format_update`; a second hello is `protocol_error`
- [ ] `poll_stalls` and `poll_releases` run at ≤ 100 ms; a stalled slot gets `goodbye timeout`
- [ ] Saved strip defaults from `server.clients.<name>` are applied at admit
- [ ] The hint word is stored before `admit` (decision 4; the array lives in `crates/lanmixer`)
- [ ] Arbitrary bytes never panic; no `unwrap`/`expect` on input (property-style test)
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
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
