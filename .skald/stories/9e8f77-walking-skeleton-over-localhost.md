---
title: "Walking skeleton over localhost: end-to-end acceptance"
status: "ready"
rank: 260
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["0a9415", "0e1b25", "2bacdb", "5380bb", "891428", "8edbf8", "a34ce8", "c2fa21", "eaf952", "f504a9", "fa9678"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T16:26:15Z"
---
## Requirements

Real server and client runtimes with mock audio: mock client → TCP handshake → UDP on
localhost → server ingest/mixer → WAV file sink. Runs in CI on all three OSes.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable): 9e8f77 is now the end-to-end acceptance story; the runtime work is split into the session manager, server runtime and client runtime stories (its blockers).

- [ ] Release-mode CI job `skeleton` on windows-latest and ubuntu-latest (macOS via nightly): server plus 2 mock clients (48 kHz stereo 997 Hz; 44.1 kHz mono 440 Hz), 10 s warm-up then 10 s measured; `target_latency_ms = 50.0` in the test config
- [ ] WAV: each tone within ±1 Hz and ±0.5 dB of expected; THD+N ≤ −60 dB (provisional; report the measured value)
- [ ] `underrun`, `rebuffers` and `render_faults` deltas are 0 over the measured window, with the render part present for the same generation at both samples (`None` fails)
- [ ] Client goodbye and reconnect reuse the slot (leak check: all slots Free at the end)
- [ ] Client reconnects after a server restart on the same port, within the backoff cap
- [ ] Binary smoke test: two `lanmixer --config` processes reach a streaming summary line (free-port pick, one retry)
- [ ] No panics; every test is bounded by a 60 s watchdog; a stall-monitor thread allows one retry only when it saw an overshoot ≥ 20 ms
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

## [claude] 2026-12-02 02:35 UTC · context
From a34ce8 Gate 1: 9e8f77 owns the telemetry runtime — 1 Hz control-thread timer calling summary_line, the network-thread publish call after each datagram/rebind, counting malformed/unknown_session drops, and 'zero underruns' checks via ControlSlots::telemetry().

## [claude] 2026-12-02 02:56 UTC · context
From PR #61 Gate 2 (Fable): publish ingest telemetry UNCONDITIONALLY after every on_datagram (whatever the outcome — no early continue on Dropped(WrongEpoch|Late|Duplicate)) and after every poll; add a test that a Dropped outcome just before a rebind does not appear in the next session. Use NetSlots::into_parts (not into_slots, which drops DropCounters). Treat render == None as 'no data', not as a pass, in zero-underrun checks.

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22 (SPEC follow-ups from renderer and slot-lifecycle reviews): contract changes for the network thread and runtime. (1) §5.3.2 'Network snapshot' + §5.4 step 1: a torn snapshot (state_gen re-read differs) is a not-Active slot: drop and count unknown_session, no retry loop. (2) §5.12 publish contract (normative): publish ingest telemetry after EVERY SlotIngest::on_datagram for a slot whatever the outcome, and after every SlotIngest::poll; counts made after the last old-session publish go to the new session. (3) §5.12: readers treat an absent part (never published, tag mismatch, retries exhausted) as 'no data', never zero. (4) §5.12 meters: report meters only with a current-generation render part and discard the first meter reading after the render part's generation changes. (5) Limiter GR: single reader (the control thread; the 1 Hz log takes it from there). (6) §3.2: saved strip defaults are rejected at config load (already so in config.rs), admit re-validates.

## [opus-spec4] 2026-12-02 04:39 UTC
From ac71ec (SPEC follow-ups from Mixer review): reader-visible change in §5.12. A Release(g) the render gate never bound (release with no bind, e.g. after the safety valve) publishes its render part with gate_off = true under the tag of the generation the gate bound last, so the control-thread reader of g sees g's render part as absent ("no data", never zero counts). §5.3.4 also now specifies the render-side park/drain filter: no audio, event or fade of one session reaches the next.

## [claude] 2026-12-02 12:45 UTC · decision
Gate 1 (Fable): 9e8f77 split into 0547d7 (session manager), 0a9415 (server runtime), fa9678 (client runtime) and 9e8f77 (end-to-end acceptance). Human decision 2026-12-02 made directly in the orchestrator session: use the ctrlc crate. Order: 0547d7, then 0a9415 and fa9678 in parallel, then 9e8f77.

## [claude] 2026-12-02 14:42 UTC · context
From PR #74 Gate 2 (Fable): (a) gate the measured window on lock / steady delta from telemetry, not on a fixed 10 s warm-up - one loaded 20 s run never locked; (b) do not run gates during parallel builds until 0e1b25 lands; (c) client Ctrl-C: run_role must install ctrlc::set_handler(|| lanmixer::client::request_stop()) right before the call; (d) a human should press Ctrl-C once in a real Windows console (a GenerateConsoleCtrlEvent check by Fable: 12/12 clean exits, WAV finalized).

## [claude] 2026-12-02 16:26 UTC · context
From PR #75 Gate 2 (Fable): the server-restart test must assert an immediate re-bind on the same port (no real-server test fails today if the normal path detaches instead of joining).
