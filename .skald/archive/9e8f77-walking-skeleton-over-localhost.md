---
title: "Walking skeleton over localhost: end-to-end acceptance"
status: "done"
rank: 400
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0a9415", "0e1b25", "2bacdb", "5380bb", "891428", "8edbf8", "a34ce8", "c2fa21", "eaf952", "f504a9", "fa9678"]
assignee: "opus-skeleton"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Real server and client runtimes with mock audio: mock client → TCP handshake → UDP on
localhost → server ingest/mixer → WAV file sink. Runs in CI on all three OSes.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable): 9e8f77 is the end-to-end acceptance story; the runtimes are its blockers (0547d7, 0a9415, fa9678). Re-checked at Gate 1 after 0e1b25 (PR #76). Test-only story: no runtime, DSP or SPEC change. If the unmodified code fails a check below, do not loosen or tune the check: report the measured values and stop (new story or `--kind question`).

### Files and shared helpers
- [x] New `crates/lanmixer/tests/skeleton.rs` with exactly five tests: `two_clients_mix_to_the_wav` (`#[ignore]`, timing-sensitive), `stopped_clients_free_their_slots`, `client_role_stops_on_request`, `client_reconnects_after_a_server_restart_on_the_same_port`, `binaries_reach_a_streaming_summary`.
- [x] Shared helpers move unchanged from `tests/server_runtime.rs` to `crates/lanmixer/tests/common/mod.rs` (`mod common;` in both files): `scratch`, `wait_for`, `monitor_stalls` with `STALL` (20 ms) and `BREAKING_STALL`, `SetOnDrop`, `rms`, `levels`, `WIN`, `read_wav` (extended to return both channels). The tone test's constants and assertions do not change; its diff is deletions, `use`, and nothing else. `clean_pair`, `gate`, `phase` and the raw-socket `Client` stay where they are (the skeleton gate is a new function, below).
- [x] `lanmixer-testkit::analysis` gains one function, `thd_n_db_excluding(signal, fs, f0, others: &[f64], f_lo, f_hi)`: power in the band outside the +-12-bin notches around `f0` and every tone in `others`, relative to the power in the `f0` notch. Unit tests: two clean tones read below -100 dB; a third tone at -50 dBc reads within 0.5 dB; with `others` empty it equals `thd_n_db`.

### 1. Two clients, mixed WAV (`two_clients_mix_to_the_wav`)
Setup, all in one process (real `Server::start`, two real `Client::start` with `MockCapture` on `Pacing::WallClock`):
- [x] Server: `output_backend = wav`, 48 kHz, `block_frames = 480`, `max_clients = 2`, `target_latency_ms = 50.0`, `master_gain_db = 0.0`, `limiter_ceiling_db = -0.3`, no strip defaults, ports 0.
- [x] Client A (started first; slot 0 must be Active before B starts): 48 kHz, 2 channels, 997 Hz, `level_dbfs = -20.0`, `block_frames = 480`, `drift_ppm = 0`, 1 ms packets. Client B (slot 1): 44.1 kHz, 1 channel, 440 Hz, `level_dbfs = -20.0`, `block_frames = 441`, `drift_ppm = 0`, 1 ms packets. All values set explicitly, not by default.

Gate (replaces the fixed 10 s warm-up). Poll `ServerHandle::telemetry()` every 10 ms; read `Client::stats()` of both clients at each new sample; a stall monitor (`monitor_stalls`) runs for the whole attempt.
- [x] A sample pair (a, b) is clean when `b.at_ns - a.at_ns < 2 s`, `global.limiter_gr_db == 0.0` in b, `malformed` and `unknown_session` are equal in a and b, and for both slots:
  - the slot is Active with the same `generation` in a and b, and the render and ingest parts are `Some` in both (`None` is never a pass);
  - state is Streaming in both;
  - `underrun`, `rebuffers`, `reacquires`, `pending_overflow`, `render_faults` and all seven ingest counters are equal;
  - `target_ms` is equal and at least 50.0;
  - `|delta_ppm| <= 500`, the two `delta_ppm` values differ, and they differ by at most `8 ppm/s x dt + 0.2`;
  - b has a meter reading with both channels' RMS within 0.998 to 1.06 of `0.1 / sqrt(2)`;
  - the client's `sessions == 1`, and its `dropped_frames`, `gaps_skipped`, `stream_resets` and `send_errors` are equal in a and b.
- [x] The gate passes at sample t when the last `GATE_PAIRS = 12` pairs are clean. Derivation, as in 0e1b25: counters hold over [t-12, t], meters (one sample late) over [t-13, t-1], both over [t-12, t-1]. Gate deadline 120 s per attempt (90 s before Gate 2 round 2, N1). Settle (Gate 2 round 1, human decision 2026-12-02): a pair (a, b) is clean only if, for both slots, `a.at_ns` is at least `SETTLE` = 20 s (SPEC TH-6, lock within 15 s of Streaming, plus the SPEC 5.11 post-lock settle, 5 s) after the first sample of the current unbroken run in which the slot is Active and Streaming with the same generation, `rebuffers` and `reacquires`; otherwise "not settled".
- [x] Measured window: the 10 s of wall time [t - 11.5 s, t - 1.5 s]. Map it to WAV frames from the WAV start: take `monotonic_ns()` just before and just after `Server::start`, assert the two are under 100 ms apart, and after shutdown assert the WAV length is within 0.25 s of (shutdown - start). An equivalent anchor with an asserted error of at most 0.25 s is acceptable.
- [x] Retry: a missed gate fails the test at once, unless the stall monitor saw an overshoot of 20 ms or more in that attempt; then one more attempt on a fresh server and fresh clients; a second miss fails. No other check is retried, and none is skipped after a miss. A retry prints a `RETRY` line to stderr, and `::warning title=skeleton retry::...` when `GITHUB_ACTIONS` is set.

Checks on the measured window (left channel unless stated; print every measured value):
- [x] Two FFT records of N = 2^18 (the first and the last 5.46 s of the window; they overlap), `lanmixer-testkit::analysis`, 7-term Blackman-Harris.
- [x] Frequency: the strongest bin within +-5 Hz of each nominal (`Spectrum::power`, not `peak_bin`, which only searches +-3 bins) is within +-1 Hz of 997 and of 440. Resolution is 0.18 Hz.
- [x] Level: `tone_level_db` of each tone is -20.0 +-0.5 dBFS, on the left and on the right channel, in both records. Expected -20.00: strips are at unity, centre pan is unity on both sides, mono is L = R at unity (SPEC 5.8), and the 0.2 peak sum (-14 dBFS) is below the limiter knee at -2.3 dBFS, so the limiter is at rest.
- [x] THD+N: for each tone, `thd_n_db_excluding` with the other tone excluded, 20 Hz to 20 kHz, is at most -90 dB in both records (Gate 2 round 1: -60 dB provisional before; tightened because every required row read -96 dB or lower with the settle gate). Report the worst value per tone. The residual is shared: the two figures differ only by the tones' level difference.
- [x] No break: every 10 ms window of the measured window has RMS within +-1.0 dB of 0.1 (the two-tone ripple is +-0.4 dB by calculation; one tone missing for 5 ms reads -1.25 dB).

Counters (item "zero deltas"):
- [x] `underrun`, `rebuffers` and `render_faults` deltas are 0 over the measured window for both slots, with the render part present for the same generation at both ends. The gate pairs already enforce this; assert it again on the first and last gate samples and print the values.
- [x] These zeros do not prove there was no break: a stall-initiated timeline restart is counted nowhere (2161ad). The per-slot meter condition in the gate, the 10 ms RMS check and THD+N are the checks that cover it; say so in the test's doc comment.
- [x] Whole run (not only the window): `render_faults == 0` for both slots, `malformed == 0`, `unknown_session == 0`, `limiter_gr_db == 0.0` in every sample, every WAV sample finite with `|x| <= 0.21`. Whole-run `underrun` and `rebuffers` are printed, not asserted.
- [x] End: stop A, then B (`Client::stop`); every slot is Free within 2 s; `shutdown()` returns `Ok` within 1 s; the WAV header is finalized.

### 2. Slot reuse and leak check (`stopped_clients_free_their_slots`)
- [x] `max_clients = 2`, client B connected throughout on slot 1. Three cycles of client A: start, slot 0 Active with a render part in Streaming within 5 s, stop, slot 0 Free within 2 s. The generation of slot 0 differs each cycle, and its counters start from 0.
- [x] B is undisturbed: same generation and `sessions == 1` at the end, and its ingest counters did not move.
- [x] After B stops, every slot is Free within 2 s (a leaked slot would also make cycle 3 fail with `server_full`). `malformed == 0` and `unknown_session == 0`.

### 3. Client stop path on every OS (`client_role_stops_on_request`)
- [x] `client::run_role` on a spawned thread against the real server; once slot 0 is Active, `client::request_stop()`; `run_role` returns 0 within 3 s and slot 0 is Free within 2 s. One test only (the stop flag and the Ctrl-C handler are process-wide).
- [x] Not covered, stated in the handoff: the OS signal on Windows. The human Ctrl-C check in a real Windows console (PR #74) stays open.

### 4. Server restart on the same port (`client_reconnects_after_a_server_restart_on_the_same_port`)
- [x] Fixed ports picked as free (bind to 0, read, release). Only the first `Server::start` may be retried, once, with new ports, on a `StartError::Bind`.
- [x] One real client (`reconnect_backoff_ms = 200`) reaches Streaming. `shutdown()` returns `Ok` within 1 s.
- [x] Immediate re-bind: the next statement is `Server::start` with the same ports (a second WAV path). It must succeed on the first call, with no sleep and no retry.
- [x] The client has a new session on the second server (slot Active, Streaming, `sessions == 2`, same `client_uuid`) within 8 s of the second start (5 s backoff cap + 2 s connect timeout + 1 s). Report the time taken.
- [x] The second WAV has at least 1 s of 10 ms windows with the tone. `unknown_session` on the second server is printed, not asserted (datagrams of the old session are expected there).

### 5. Binary smoke test (`binaries_reach_a_streaming_summary`)
- [x] Two `lanmixer --config` processes (`CARGO_BIN_EXE_lanmixer`): a WAV server and a mock client, config files in a scratch directory, free-port pick. If the server exits 1 naming `network.control_port` or `network.audio_port`, pick again once.
- [x] Pass: a server stderr line containing `clients=1` and `state=streaming` within 20 s of the client's start.
- [x] Both children's stderr are drained on reader threads from spawn to exit, stdout is null, and a drop guard kills both children on every exit path, including a panic.
- [x] Unix: SIGINT to the client, then the server; both exit 0 within 5 s; the WAV is finalized and has the tone. Windows: both are still running, then killed (as the existing `*_runs_until_ctrl_c` tests do).

### 6. Bounds and CI
- [x] Watchdog: every test in `skeleton.rs` starts a watchdog thread that prints the test name and exits the process with a failure when its limit passes (the smoke test's watchdog kills the children first). Limits: 300 s for `two_clients_mix_to_the_wav` (two attempts of 120 s plus start, stop and analysis), 60 s for each of the other four. Every wait inside a test has its own deadline; the watchdog is the backstop.
- [x] No panics: a panic on a server runtime thread or the mock audio driver aborts the process; a panic on a client session or sender thread is re-raised by `Client::stop` and fails the test; release binaries abort by profile (`panic = "abort"`).
- [x] `ci.yml`: new job `skeleton (${{ matrix.os }})` on windows-latest and ubuntu-latest, `timeout-minutes: 20`, with the same Linux dependency step as `check`, added to the `needs` of `ci-ok`. Two steps:
  1. build: `cargo test --release --locked -p lanmixer --test skeleton --no-run`;
  2. run, with a step `timeout-minutes: 10`: `cargo test --release --locked -p lanmixer --test skeleton -- --include-ignored --test-threads=1 --nocapture`, piped through `tee`, then `grep -q "test result: ok. 5 passed; 0 failed; 0 ignored"`.
- [x] `macos-nightly.yml`: the same two steps as a second job. Not part of `ci-ok`.
- [x] The four tests that are not ignored also run in `check` (debug) through `cargo test --workspace`. No GitHub settings change.
- [x] Time budget per `skeleton` job: tests about 1 minute expected, 9 minutes worst case (300 + 4 x 60 = 540 s), inside the 10-minute step limit.

### 7. Evidence in the handoff
- [x] Release, nothing else building; for each row give passes, failures, retries and gate times (min, max):
  - 20 runs of the whole file on a quiet host: 20 of 20 with 0 retries;
  - 10 runs restricted to 4 logical CPUs: 10 of 10;
  - 10 runs restricted to 2 logical CPUs: 10 of 10;
  - 5 runs in Linux Docker: 5 of 5;
  - 5 runs under 16 busy loops: reported, not required.
- [x] Measured values from the quiet runs: THD+N per tone (worst), level error, frequency error, `target_ms`, whole-run underruns.
- [x] Mutants, each killed, naming the assertion that fired:
  - slot 1 gain -0.9 dB;
  - mono written to the left channel only;
  - one frame dropped per second in slot 1;
  - one uncounted 16 ms silence in one slot inside the measured window;
  - the 44.1 kHz stream treated as 48 kHz;
  - a slot not freed on goodbye;
  - the clock loop's lock switch disabled (it never enters tracking): killed by THD+N on Linux;
  - shutdown that does not join the network thread: neither stopping nor joining it is killed by the re-bind; stopping it but detaching is killed by the unit test `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives`.
- [x] fmt, clippy -D warnings, doc -D warnings, `cargo deny check`, workspace tests in debug and release, all `--locked`.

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

## [opus-skeleton] 2026-12-02 22:32 UTC · handoff
Test-only; no runtime, DSP, SPEC or dependency change. NOT moved to review: mutant item 41 is not fully met (question below), and items 34 and 38 are not accurate as written. No check failed on unmodified code and no threshold was set or changed after a run. Not pushed. CI jobs have not run; both workflow files pass actionlint.

## Evidence (release, same test source throughout; Windows 11, 32 logical CPUs)
| Runs | Pass | Fail | Retries | Gate (s, min-max) | Worst THD+N (dB) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Quiet (system CPU busy 4-7 %) | 20 of 20 | 0 | 0 | 21-24 | -101.67 |
| 4 logical CPUs (0-3) | 10 of 10 | 0 | 0 | 22-24 | -102.08 |
| 2 logical CPUs (0-1) | 10 of 10 | 0 | 0 | 19-24 | -82.72 |
| Linux Docker rust:1.100 | 5 of 5 | 0 | 0 | 14-19 | -69.64 |
| 16 busy loops (busy 54-57 %, 16/16 alive) | 5 of 5 | 0 | 0 | 22-23 | -103.54 |

Restriction is a process affinity mask: the test shares the CPUs with the rest of the host. Discarded: a first Docker round (5 of 5 passed, gate 14-16, worst -64.47 dB) because the mutant script started during it; its fifth run overlapped a compile, and a run may have overlapped the edit of the mounted tree. My mistake. Extra, not required: 20 two-client runs in Docker, 20 pass, gate 14-18, worst -81.56. One more full run each on Windows and in Docker before the rounds: both passed (-103.52 and -79.65).

**THD+N margin is small on Linux: worst -64.47 dB (discarded round, first run, gate 14.0 s) against -60.** All readings above -90 dB are in record 0 with an early gate, so that record covers the end of acquisition: the gate's 8 ppm/s slew condition at 1 Hz can pass while the loop still settles. The mechanism is inferred from the telemetry. Record 1 in the same runs is -116 dB. I did not tune it. A CI failure of the THD+N check there would not be explained by a retry rule.

Quiet runs, measured: THD+N worst 997 Hz and 440 Hz -101.67 dB (identical); level error at most 0.0000 dB; frequency error at most 0.009 Hz (bin spacing 0.18 Hz); 10 ms RMS -0.387 to +0.282 dB; target_ms 52.00 to 53.76; whole-run underruns and rebuffers 0 (0 in every row); peak 0.20000; anchor error at most 0.015 s (0.068 s in the 4-CPU row); worst host stall 2.7 ms. Reconnect after a restart 1.03-1.04 s; shutdown at most 62 ms; unknown_session on the second server 0.

## Mutants (Windows, one run each unless stated)
- Slot 1 gain -0.9 dB: before the meter, gate deadline ("meter RMS"); after the meter, level (-0.900 dB).
- Mono to the left only: gate deadline (meter RMS).
- One frame dropped per second in slot 1: THD+N -41.62 dB.
- Uncounted 16 ms silence: before the meter every 5 s, gate deadline (meter RMS); after it every 4 s in the window, THD+N -19.10 dB (slot 0), -19.16 (slot 1).
- 44.1 kHz as 48 kHz: gate deadline (render counters, not Streaming).
- Slot not freed on goodbye: "slot 0 Free within 2 s" (two tests), "every slot Free within 2 s" (mix).
- Network thread neither stopped nor joined: re-bind fails, AddrInUse on network.audio_port.
- **Network thread asked to stop but detached, not joined: SURVIVES the skeleton** (1 run in the mutant round, then 0 of 20 quiet and 0 of 10 on 1 CPU killed). It ends before the next statement re-binds. An existing unit test kills it (`shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives`, only because that test makes the wake undeliverable); server_runtime passes.

## Deviations and notes
- `FS` and `struct Wav` also move: the listed helpers need them. `common` allows dead code (each binary uses a part).
- `stopped_clients_free_their_slots` starts a placeholder client to put B on slot 1; "counters start from 0" is checked on the first telemetry sample of each session, at most 1 s after it starts. Nothing makes them non-zero before a cycle ends, so it does not show that a counter is reset.
- THD+N and level measurements get the measured frequency as their centre (`peak_bin` looks only +-0.55 Hz).
- Item 34: the server threads and the mock audio driver abort on a panic. The client's session and sender threads (release test binaries unwind) propagate the panic through `Client::stop`, which fails the test but does not abort the process. I did not tick it.
- Item 38: 240 + 4 x 60 s is 480 s, 8 minutes, not 7 (still inside 10). Observed 40-45 s. Not ticked.
- One CONTRIBUTING.md paragraph updated for the new job (`ci-ok` list, which also lacked pipeline-sim).
- Checked with temporary edits, reverted: the retry path and its two lines (forced gate miss), the watchdog exit and the children it kills, and that children die on a panic.
- Item 23: not covered: the OS signal on Windows. The human Ctrl-C check in a real Windows console (PR #74) stays open.

## Not run
The CI jobs themselves, macOS, the 30-70 ms stall pattern (H4), debug builds of the ignored test, a run with a host stall of 20 ms or more (none was seen, so the real retry path was only forced by an edit).

## Checks (`--locked`, Windows)
fmt, clippy -D warnings, doc -D warnings, `cargo deny check`; workspace tests 653 passed, 0 failed, in debug and in release (each includes the four tests that are not ignored). `cargo test -p lanmixer` on Linux was not run beyond the skeleton.

## [opus-skeleton] 2026-12-02 22:32 UTC · question
Mutant "shutdown that does not join the network thread": as "neither stopped nor joined" it is killed (AddrInUse on the re-bind). As "asked to stop but detached" (the PR #75 wording) it survives in 31 of 31 runs (20 quiet, 10 on 1 CPU, 1 in the mutant round); the thread has exited before the next statement re-binds, so the test cannot see it. An existing unit test kills it. Options: (a) accept the first reading and the unit test as the kill; (b) a runtime-level seam in a new story that makes the missing join visible (for example a delayed wake); (c) other. I did not choose a looser reading. Also needed: items 34 and 38 corrected (see the handoff), and a decision on the THD+N limit (-64.47 dB worst seen on Linux, limit -60): keep, or close the gate's first pair later. All of these change the contract.

## [claude] 2026-12-03 00:38 UTC · decision
Human decisions made directly in the orchestrator session (AskUserQuestion, 2026-12-02), on Fable's Gate 2 round 1 for PR #78: (1) adopt the settle rule: a pair is clean only if each slot has been continuously Active and Streaming with the same generation, rebuffers and reacquires for at least SETTLE = 20 s (SPEC TH-6 15 s + 5.11 settle 5 s) before the pair's first sample; all other limits unchanged. (2) THD+N: tighten to -90 dB only if every required evidence row with the new gate reads -96 dB or lower; otherwise keep -60 dB and report. (3) Accepted wording: item 34 (server threads and mock driver abort; a client session or sender panic is re-raised by Client::stop and fails the test; release binaries abort by profile), item 38 (8 minutes worst case, 480 s), item 41 (neither-stops-nor-joins killed by the re-bind; stops-but-detaches killed by the existing unit test; add 'lock switch disabled', killed by THD+N on Linux, if the -90 dB limit is adopted).

## [opus-skeleton] 2026-12-03 02:29 UTC · handoff
Gate 2 round 1 (PR #78) applied: B1 (settle gate), the THD+N rule, the approved wording of items 34, 38 and 41, and nits 1 and 5. Test-only; no runtime, DSP, SPEC or dependency change. Not pushed.

## Changes
- B1: `SETTLE` = 20 s (SPEC TH-6 15 s + SPEC 5.11 post-lock settle 5 s). In `gate()`, per slot, the at_ns of the first sample of the current unbroken run (Active, Streaming, same generation, `rebuffers` and `reacquires`); a pair (a, b) is clean only if `a.at_ns` is at least `SETTLE` past it for both slots, otherwise "not settled". GATE_PAIRS, the 90 s deadline, the window, the other thresholds and the watchdogs are unchanged. The gate now opens at 33-34 s (was 14-24 s).
- THD+N: every required row of the first settle-gate round (below) read -96 dB or lower in both records (worst -103.56 dB), so by the approved rule the limit is -90 dB (`THD_N_LIMIT_DB`). Chosen after that round, before the final round. Nothing else changed between the two rounds.
- Nit 1: in the whole-run check, an Active slot whose render part goes missing after its session published one fails, and each slot must publish one. Releasing and Free slots are skipped (a released session's part is absent by SPEC 5.12).
- Nit 5: `common::scratch_in(prefix, name)`; `scratch(name)` keeps the `server_runtime` prefix, so the tone test is unchanged; skeleton directories are `skeleton_*`.
- Acceptance text: settle rule in the gate item, -90 dB in the THD+N item, items 34, 38 and 41 as approved, the lock-switch mutant added.

## Evidence on the final source (release, nothing else building; Windows 11, 32 logical CPUs)
| Row | Pass | Fail | Retries | Gate s | Worst THD+N record 0 / record 1 (dB) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Quiet (busy 4-12 %) | 20 of 20 | 0 | 0 | 33-34 | -104.50 / -106.51 |
| 4 logical CPUs | 10 of 10 | 0 | 0 | 33-34 | -104.76 / -106.69 |
| 2 logical CPUs | 10 of 10 | 0 | 0 | 33-34 | -107.72 / -104.02 |
| Linux Docker rust:1.100 | 5 of 5 | 0 | 0 | 33-34 | -116.36 / -113.80 |
| 16 busy loops (busy 54-55 %, 16/16 alive), reported | 5 of 5 | 0 | 0 | 33-34 | -104.78 / -106.42 |

Quiet, measured: THD+N worst -104.50 dB for each tone (the two tones read the same, as expected); level error 0.0000 dB (as printed); frequency error at most 0.009 Hz; 10 ms RMS -0.387 to +0.282 dB; target_ms 52.00 to 54.25; whole-run underruns and rebuffers 0 (0 in every row); peak 0.20000; anchor error at most 0.021 s; worst host stall 3.0 ms (17.9 ms on 2 CPUs). Restart: streaming again 1.03-1.04 s after the second start; unknown_session 0 on the second server. A full run takes about 55 s.

## Earlier rounds on this branch (not the final source)
- First settle-gate round, limit still -60 dB (the decision round for the THD+N rule): quiet 20 of 20 (gate 33-34, worst -104.17 / -106.14), 4 CPUs 10 of 10 with 1 retry (run 7: a 30 ms host stall and an underrun at 32.5 s restarted the settle run, the attempt missed its gate at 90 s, the retry passed with gate 33 s), 2 CPUs 10 of 10 (-104.84 / -103.56), Docker 5 of 5 (-114.04 / -114.74), 16 loops 5 of 5 (-109.08 / -105.37).
- Discarded: one batch never started the test binary (relative exe path in my wrapper; no results).
- Before the settle gate (commit eae2a93): see the previous handoff, including the discarded Docker round.

## The -82.72 dB on 2 CPUs (Windows, before the settle gate)
It did not recur: with the settle gate the 2-CPU rows read -103.56 dB or lower in 20 runs. In its saved log the gate's first pair came 7 samples after the start of B's stream, with the trim still moving from -204 to -50 ppm in the samples before it. The window began in the end of acquisition, the same mechanism as the Linux readings. This is inferred from the telemetry; I did not recover the trim from the WAV.

## Mutants (each killed; Windows unless stated; one run each)
- Gain -0.9 dB in slot 1: before the meter, gate deadline (meter RMS); after the meter, "record 0, 440 Hz, left: level off by -0.900 dB".
- One frame dropped per second in slot 1: THD+N -41.61 dB.
- Uncounted 16 ms silence: before the meter every 5 s, gate deadline (meter RMS); after the meter every 4 s, THD+N -37.85 dB (slot 0), -37.90 dB (slot 1).
- 44.1 kHz as 48 kHz: gate deadline (render counters, not Streaming).
- Lock switch disabled (`clock.rs`, the lock test never passes): Linux Docker 3 of 3 killed by THD+N (-78.99, -78.97, -77.59 dB; gate 33-34 s); Windows killed at the gate deadline (trim slew).
- Not re-run (no change to the code they exercise): mono to the left only (gate deadline, meter RMS), slot not freed on goodbye ("slot 0 Free within 2 s"), network thread neither stopped nor joined (re-bind AddrInUse), network thread stopped but detached (killed by the unit test `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives`; survives the skeleton, 31 of 31).

## Items 34 and 38
- 34, from reading the code: the server threads (`AbortOnPanic`) and the mock wall-clock driver abort; `Client::stop` re-raises a session-thread panic (`resume_unwind`), and the session thread re-raises the sender's; `[profile.release] panic = "abort"`.
- 38: 480 s worst case by the limits; about 55 s measured.

## Checks (final source, `--locked`, Windows)
fmt, clippy -D warnings, doc -D warnings, `cargo deny check`; workspace tests 653 passed, 0 failed, in debug and in release.

## Not run
The CI jobs, macOS, the 30-70 ms stall pattern, the ignored test in debug, the Windows OS signal (the human Ctrl-C check from PR #74 stays open; item 23).

## [claude] 2026-12-03 02:38 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-02), on Fable Gate 2 round 2 N1 (one reacquire late in an attempt cannot recover inside the 90 s gate deadline under the 20 s settle rule): raise the gate deadline to about 120 s before merge, with the two-client watchdog raised to match; the 10-minute CI step must still hold.

## [opus-skeleton] 2026-12-03 02:44 UTC · handoff
Gate 2 round 2 (PR #78), N1 and N2.

Correction (N2): my last handoff said the retry run (4 CPUs, run 7 of the first settle-gate round) had "a 30 ms host stall and an underrun at 32.5 s". The log shows underrun 0 and rebuffers 0 throughout. The cause was two reacquires on both slots: the target rose from 52.25 to 54.60 ms (reacquires 1) at 32.5 s, then came back to 52.00 ms (reacquires 2) about 30 s later. Each restarted the settle run, so the gate could not reopen before the 90 s deadline. The 30 ms host stall at 32.5 s is real and allowed the retry. My summary of that run's gate reasons also misread "render counters" (it was `reacquires`, which is part of that check) as an underrun.

N1: `GATE_DEADLINE` 90 -> 120 s; `LIMIT_TWO_CLIENTS` 240 -> 300 s (two attempts of 120 s plus at most about 15 s each of start, stop and analysis: 5 s Active wait, client stops, 2 s Free wait, 1 s shutdown). Worst case by the limits per job: 300 + 4 x 60 = 540 s, 9 minutes, inside the 10-minute step timeout. Acceptance text (gate deadline, watchdog limits, item 38) updated. No other code change.

Evidence (release, Windows, nothing else building): quiet 5 of 5, 0 retries, gate 33-34 s, worst THD+N -105.64 dB (record 0) / -106.48 dB (record 1). fmt, clippy -D warnings, doc -D warnings, `cargo test -p lanmixer --release --locked` 164 passed, 0 failed (3 ignored), all `--locked`.

## [claude] 2026-12-03 02:47 UTC · decision
Gate 2 approved by Fable: round 2 APPROVE on c6f852a; follow-up on 2e203c6 (gate deadline 120 s, watchdog 300 s, per human decision on N1) APPROVE conditional on green CI. Deferred nits in triage 933e24; SPEC nit to 839bba.

## [claude] 2026-12-04 14:39 UTC · context
Human Ctrl-C check in a real Windows console (the item left open from PR #74 Gate 2), run 2026-12-04 by the human in PowerShell 7 with the dev 8565ced release build. Server on 127.0.0.1 with the WAV backend; one mock client (997 Hz, 48 kHz stereo).

- Test 1, Ctrl+C on the streaming client: exited cleanly, exit code 0; the server logged the client goodbye and kept running.
- Test 2, Ctrl+C on the server while the client streamed: exited cleanly, exit code 0.
- WAV header check after the server exit: file 41,879,098 bytes; RIFF size 41,879,090 (= file − 8); data size 41,879,040 (= file − 58); 109.1 s at 48 kHz. RESULT: OK, header finalized.

Closes the manual Ctrl-C item for 0.1.0.
