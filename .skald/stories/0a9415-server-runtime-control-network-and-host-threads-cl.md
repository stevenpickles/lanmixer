---
title: "Server runtime: control, network and host threads, CLI server role"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0547d7"]
assignee: "opus-server"
created_at: "2026-12-02T12:45:49Z"
updated_at: "2026-12-02T13:23:37Z"
---
## Requirements

Split from 9e8f77 at Gate 1 (Fable). Server runtime: control I/O thread around the session manager, UDP receive thread, host loop with the WAV sink, `Server::start`/`ServerHandle`, CLI server role, Ctrl-C via `ctrlc`.

## Acceptance

- [ ] `Server::start(&Config)` binds only `bind_ip`; the handle reports bound addresses (port 0 for tests); `shutdown()` returns within 1 s
- [ ] Network thread follows §5.4 and §5.12: publish after every `on_datagram` whatever the outcome, and after every `poll`; `DropCounters` via `NetSlots::into_parts`; malformed and unknown-session counted; hint applied before a generation's first datagram
- [ ] Test: a `Dropped` outcome just before a rebind does not appear in the next session
- [ ] No allocation, lock or log on the per-datagram path (review plus no-alloc test of the handler function)
- [ ] Raw-socket test (fake client via `lanmixer-protocol`): handshake plus 3 s of tone produces a WAV containing the tone; goodbye frees the slot; the WAV header is finalized
- [ ] 1 Hz `summary_line` logged from the control thread; the handle exposes the latest telemetry sample
- [ ] Host loop: 10 ms `service` and 1 s reopen while no device is open; WAV open failure exits 1 naming `server.wav.path`; the WAV finalize error is logged (decision 9)
- [ ] `lanmixer --config <server.toml>` runs; Ctrl-C (`ctrlc` crate) finalizes the WAV; `tests/config_cli.rs` updated (no "runtime not implemented"); `ctrlc` passes cargo-deny and is added to SPEC §9
- [ ] Windows `SO_RCVTIMEO` granularity: assert the idle network-loop period ≤ 20 ms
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
From PR #72 Gate 2 (Fable): SessionManager::on_bytes processes the whole slice (three parse passes per frame) — cap bytes read per connection per tick so one flooding session cannot starve the stall poll; out-buffer overflow policy must be 'close'; rate-limit or debug-level pre-welcome refusal logs. Gap 6 in the 0547d7 handoff is overstated: on the ack path no other hello can take the freed slot.
