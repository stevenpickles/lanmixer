---
title: "Client runtime: capture ring, sender, control session, CLI client role"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0547d7"]
assignee: "opus-client"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-02T13:23:43Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). Client runtime: capture ring to sender, TCP control session, ping, backoff, CLI client role; tested against an in-test fake server.

## Acceptance

- [ ] Capture callback only pushes to an SPSC ring, counts drops in an atomic and unparks the sender (no-alloc test)
- [ ] Sender is woken by capture; drains one block, applies `Packetizer::split`; `seq` starts at 0 and `frame_index` is contiguous
- [ ] Ring overrun follows §4.B.4: skip if ≤ 50 ms, else `RESET_STREAM`
- [ ] Hello carries the mock `block_frames` as `capture_block_frames` and a per-process UUID v4 (`getrandom`)
- [ ] 2 s connect and welcome timeouts; ping every `heartbeat_interval_ms`; 3 missed pongs disconnect
- [ ] Backoff doubles, caps at 5000 ms, resets on welcome
- [ ] Clean stop sends `END_OF_STREAM` on the last datagram, then `goodbye shutdown`
- [ ] UDP send errors (Windows `WSAECONNRESET` on localhost) are counted and never fatal
- [ ] `server_addr = "auto"` fails at runtime with exit 1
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

## [claude] 2026-12-02 13:17 UTC · context
From PR #72 Gate 2 (Fable): the client MUST NOT send any frame before server_welcome (a parked connection that sends gets protocol_error); same-UUID reconnect parks up to 200 ms; server times out after 3000 ms with no frame, so pings must keep flowing.
