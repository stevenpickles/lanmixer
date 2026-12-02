---
title: "Walking skeleton over localhost: end-to-end acceptance"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0a9415", "0e1b25", "2bacdb", "5380bb", "891428", "8edbf8", "a34ce8", "c2fa21", "eaf952", "f504a9", "fa9678"]
assignee: "opus-skeleton"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T21:17:33Z"
---
## Requirements

Real server and client runtimes with mock audio: mock client → TCP handshake → UDP on
localhost → server ingest/mixer → WAV file sink. Runs in CI on all three OSes.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable): 9e8f77 is the end-to-end acceptance story; the runtimes are its blockers (0547d7, 0a9415, fa9678). Re-checked at Gate 1 after 0e1b25 (PR #76). Test-only story: no runtime, DSP or SPEC change. If the unmodified code fails a check below, do not loosen or tune the check: report the measured values and stop (new story or `--kind question`).

### Files and shared helpers
- [ ] New `crates/lanmixer/tests/skeleton.rs` with exactly five tests: `two_clients_mix_to_the_wav` (`#[ignore]`, timing-sensitive), `stopped_clients_free_their_slots`, `client_role_stops_on_request`, `client_reconnects_after_a_server_restart_on_the_same_port`, `binaries_reach_a_streaming_summary`.
- [ ] Shared helpers move unchanged from `tests/server_runtime.rs` to `crates/lanmixer/tests/common/mod.rs` (`mod common;` in both files): `scratch`, `wait_for`, `monitor_stalls` with `STALL` (20 ms) and `BREAKING_STALL`, `SetOnDrop`, `rms`, `levels`, `WIN`, `read_wav` (extended to return both channels). The tone test's constants and assertions do not change; its diff is deletions, `use`, and nothing else. `clean_pair`, `gate`, `phase` and the raw-socket `Client` stay where they are (the skeleton gate is a new function, below).
- [ ] `lanmixer-testkit::analysis` gains one function, `thd_n_db_excluding(signal, fs, f0, others: &[f64], f_lo, f_hi)`: power in the band outside the +-12-bin notches around `f0` and every tone in `others`, relative to the power in the `f0` notch. Unit tests: two clean tones read below -100 dB; a third tone at -50 dBc reads within 0.5 dB; with `others` empty it equals `thd_n_db`.

### 1. Two clients, mixed WAV (`two_clients_mix_to_the_wav`)
Setup, all in one process (real `Server::start`, two real `Client::start` with `MockCapture` on `Pacing::WallClock`):
- [ ] Server: `output_backend = wav`, 48 kHz, `block_frames = 480`, `max_clients = 2`, `target_latency_ms = 50.0`, `master_gain_db = 0.0`, `limiter_ceiling_db = -0.3`, no strip defaults, ports 0.
- [ ] Client A (started first; slot 0 must be Active before B starts): 48 kHz, 2 channels, 997 Hz, `level_dbfs = -20.0`, `block_frames = 480`, `drift_ppm = 0`, 1 ms packets. Client B (slot 1): 44.1 kHz, 1 channel, 440 Hz, `level_dbfs = -20.0`, `block_frames = 441`, `drift_ppm = 0`, 1 ms packets. All values set explicitly, not by default.

Gate (replaces the fixed 10 s warm-up). Poll `ServerHandle::telemetry()` every 10 ms; read `Client::stats()` of both clients at each new sample; a stall monitor (`monitor_stalls`) runs for the whole attempt.
- [ ] A sample pair (a, b) is clean when `b.at_ns - a.at_ns < 2 s`, `global.limiter_gr_db == 0.0` in b, `malformed` and `unknown_session` are equal in a and b, and for both slots:
  - the slot is Active with the same `generation` in a and b, and the render and ingest parts are `Some` in both (`None` is never a pass);
  - state is Streaming in both;
  - `underrun`, `rebuffers`, `reacquires`, `pending_overflow`, `render_faults` and all seven ingest counters are equal;
  - `target_ms` is equal and at least 50.0;
  - `|delta_ppm| <= 500`, the two `delta_ppm` values differ, and they differ by at most `8 ppm/s x dt + 0.2`;
  - b has a meter reading with both channels' RMS within 0.998 to 1.06 of `0.1 / sqrt(2)`;
  - the client's `sessions == 1`, and its `dropped_frames`, `gaps_skipped`, `stream_resets` and `send_errors` are equal in a and b.
- [ ] The gate passes at sample t when the last `GATE_PAIRS = 12` pairs are clean. Derivation, as in 0e1b25: counters hold over [t-12, t], meters (one sample late) over [t-13, t-1], both over [t-12, t-1]. Gate deadline 90 s per attempt.
- [ ] Measured window: the 10 s of wall time [t - 11.5 s, t - 1.5 s]. Map it to WAV frames from the WAV start: take `monotonic_ns()` just before and just after `Server::start`, assert the two are under 100 ms apart, and after shutdown assert the WAV length is within 0.25 s of (shutdown - start). An equivalent anchor with an asserted error of at most 0.25 s is acceptable.
- [ ] Retry: a missed gate fails the test at once, unless the stall monitor saw an overshoot of 20 ms or more in that attempt; then one more attempt on a fresh server and fresh clients; a second miss fails. No other check is retried, and none is skipped after a miss. A retry prints a `RETRY` line to stderr, and `::warning title=skeleton retry::...` when `GITHUB_ACTIONS` is set.

Checks on the measured window (left channel unless stated; print every measured value):
- [ ] Two FFT records of N = 2^18 (the first and the last 5.46 s of the window; they overlap), `lanmixer-testkit::analysis`, 7-term Blackman-Harris.
- [ ] Frequency: the strongest bin within +-5 Hz of each nominal (`Spectrum::power`, not `peak_bin`, which only searches +-3 bins) is within +-1 Hz of 997 and of 440. Resolution is 0.18 Hz.
- [ ] Level: `tone_level_db` of each tone is -20.0 +-0.5 dBFS, on the left and on the right channel, in both records. Expected -20.00: strips are at unity, centre pan is unity on both sides, mono is L = R at unity (SPEC 5.8), and the 0.2 peak sum (-14 dBFS) is below the limiter knee at -2.3 dBFS, so the limiter is at rest.
- [ ] THD+N: for each tone, `thd_n_db_excluding` with the other tone excluded, 20 Hz to 20 kHz, is at most -60 dB (provisional) in both records. Report the worst value per tone. The residual is shared: the two figures differ only by the tones' level difference.
- [ ] No break: every 10 ms window of the measured window has RMS within +-1.0 dB of 0.1 (the two-tone ripple is +-0.4 dB by calculation; one tone missing for 5 ms reads -1.25 dB).

Counters (item "zero deltas"):
- [ ] `underrun`, `rebuffers` and `render_faults` deltas are 0 over the measured window for both slots, with the render part present for the same generation at both ends. The gate pairs already enforce this; assert it again on the first and last gate samples and print the values.
- [ ] These zeros do not prove there was no break: a stall-initiated timeline restart is counted nowhere (2161ad). The per-slot meter condition in the gate, the 10 ms RMS check and THD+N are the checks that cover it; say so in the test's doc comment.
- [ ] Whole run (not only the window): `render_faults == 0` for both slots, `malformed == 0`, `unknown_session == 0`, `limiter_gr_db == 0.0` in every sample, every WAV sample finite with `|x| <= 0.21`. Whole-run `underrun` and `rebuffers` are printed, not asserted.
- [ ] End: stop A, then B (`Client::stop`); every slot is Free within 2 s; `shutdown()` returns `Ok` within 1 s; the WAV header is finalized.

### 2. Slot reuse and leak check (`stopped_clients_free_their_slots`)
- [ ] `max_clients = 2`, client B connected throughout on slot 1. Three cycles of client A: start, slot 0 Active with a render part in Streaming within 5 s, stop, slot 0 Free within 2 s. The generation of slot 0 differs each cycle, and its counters start from 0.
- [ ] B is undisturbed: same generation and `sessions == 1` at the end, and its ingest counters did not move.
- [ ] After B stops, every slot is Free within 2 s (a leaked slot would also make cycle 3 fail with `server_full`). `malformed == 0` and `unknown_session == 0`.

### 3. Client stop path on every OS (`client_role_stops_on_request`)
- [ ] `client::run_role` on a spawned thread against the real server; once slot 0 is Active, `client::request_stop()`; `run_role` returns 0 within 3 s and slot 0 is Free within 2 s. One test only (the stop flag and the Ctrl-C handler are process-wide).
- [ ] Not covered, stated in the handoff: the OS signal on Windows. The human Ctrl-C check in a real Windows console (PR #74) stays open.

### 4. Server restart on the same port (`client_reconnects_after_a_server_restart_on_the_same_port`)
- [ ] Fixed ports picked as free (bind to 0, read, release). Only the first `Server::start` may be retried, once, with new ports, on a `StartError::Bind`.
- [ ] One real client (`reconnect_backoff_ms = 200`) reaches Streaming. `shutdown()` returns `Ok` within 1 s.
- [ ] Immediate re-bind: the next statement is `Server::start` with the same ports (a second WAV path). It must succeed on the first call, with no sleep and no retry.
- [ ] The client has a new session on the second server (slot Active, Streaming, `sessions == 2`, same `client_uuid`) within 8 s of the second start (5 s backoff cap + 2 s connect timeout + 1 s). Report the time taken.
- [ ] The second WAV has at least 1 s of 10 ms windows with the tone. `unknown_session` on the second server is printed, not asserted (datagrams of the old session are expected there).

### 5. Binary smoke test (`binaries_reach_a_streaming_summary`)
- [ ] Two `lanmixer --config` processes (`CARGO_BIN_EXE_lanmixer`): a WAV server and a mock client, config files in a scratch directory, free-port pick. If the server exits 1 naming `network.control_port` or `network.audio_port`, pick again once.
- [ ] Pass: a server stderr line containing `clients=1` and `state=streaming` within 20 s of the client's start.
- [ ] Both children's stderr are drained on reader threads from spawn to exit, stdout is null, and a drop guard kills both children on every exit path, including a panic.
- [ ] Unix: SIGINT to the client, then the server; both exit 0 within 5 s; the WAV is finalized and has the tone. Windows: both are still running, then killed (as the existing `*_runs_until_ctrl_c` tests do).

### 6. Bounds and CI
- [ ] Watchdog: every test in `skeleton.rs` starts a watchdog thread that prints the test name and exits the process with a failure when its limit passes (the smoke test's watchdog kills the children first). Limits: 240 s for `two_clients_mix_to_the_wav` (two attempts of 90 s plus start, stop and analysis), 60 s for each of the other four. Every wait inside a test has its own deadline; the watchdog is the backstop.
- [ ] No panics: a panic on any runtime thread aborts the process, which fails the run.
- [ ] `ci.yml`: new job `skeleton (${{ matrix.os }})` on windows-latest and ubuntu-latest, `timeout-minutes: 20`, with the same Linux dependency step as `check`, added to the `needs` of `ci-ok`. Two steps:
  1. build: `cargo test --release --locked -p lanmixer --test skeleton --no-run`;
  2. run, with a step `timeout-minutes: 10`: `cargo test --release --locked -p lanmixer --test skeleton -- --include-ignored --test-threads=1 --nocapture`, piped through `tee`, then `grep -q "test result: ok. 5 passed; 0 failed; 0 ignored"`.
- [ ] `macos-nightly.yml`: the same two steps as a second job. Not part of `ci-ok`.
- [ ] The four tests that are not ignored also run in `check` (debug) through `cargo test --workspace`. No GitHub settings change.
- [ ] Time budget per `skeleton` job: tests about 1 to 2 minutes expected, 7 minutes worst case (240 + 4 x 60 s), inside the 10-minute step limit.

### 7. Evidence in the handoff
- [ ] Release, nothing else building; for each row give passes, failures, retries and gate times (min, max):
  - 20 runs of the whole file on a quiet host: 20 of 20 with 0 retries;
  - 10 runs restricted to 4 logical CPUs: 10 of 10;
  - 10 runs restricted to 2 logical CPUs: 10 of 10;
  - 5 runs in Linux Docker: 5 of 5;
  - 5 runs under 16 busy loops: reported, not required.
- [ ] Measured values from the quiet runs: THD+N per tone (worst), level error, frequency error, `target_ms`, whole-run underruns.
- [ ] Mutants, each killed, naming the assertion that fired:
  - slot 1 gain -0.9 dB;
  - mono written to the left channel only;
  - one frame dropped per second in slot 1;
  - one uncounted 16 ms silence in one slot inside the measured window;
  - the 44.1 kHz stream treated as 48 kHz;
  - a slot not freed on goodbye;
  - shutdown that does not join the network thread.
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo deny check`, workspace tests in debug and release, all `--locked`.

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

## [claude] 2026-12-02 21:17 UTC · decision
Gate 1 re-check (Fable) after PR #76: CHANGES; the acceptance section was replaced with Fable's text. Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-02): H1 warm-up becomes a telemetry gate (12 clean pairs, 90 s) then the same 10 s; H2 watchdog 240 s for the two-client test, 60 s for the others; H3 THD+N stays <= -60 dB provisional with the stated method; H4 load: quiet, 4 CPUs and 2 CPUs required, 16 busy loops reported only, 30-70 ms stall pattern not required. Model changed to opus.
