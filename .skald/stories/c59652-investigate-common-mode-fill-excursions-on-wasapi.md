---
title: "Investigate common-mode fill excursions on WASAPI output (both slots at once)"
status: "done"
rank: 600
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-05T14:00:24Z"
updated_at: "2026-12-13T03:50:22Z"
---
## Found by

The 9e27ae (WASAPI playback to USB DAC with MMCSS) pre-merge smoke on A (2026-12-05, commit 23b8db6, release build). Setup: WASAPI output to "Speakers (Mesh Card)" (48 kHz, 2 ch, float, IAudioClient3 period 336, buffer 738), two local mock clients (997 Hz at +100 ppm, 440 Hz at -100 ppm, -30 dBFS), A's own music playing through the same device. Server opened 13:38:17 UTC, clients admitted 13:38:19.

What happened, from the 1 Hz telemetry of that run (re-read at Gate 1, 2026-12-12; this replaces the 1-minute extract of the first version of this story, which understated the trim swing as "about -40 ppm"):

- `fill_ms - target_ms` of both slots left 0.00 at 13:39:58 (99 s into the run): -0.07 / -0.08, then -0.27 / -0.29, -0.41 / -0.43, **-0.51 / -0.53** at 13:40:01, back to -0.08 / -0.12 at 13:40:05, a second trough of -0.32 / -0.30 at 13:40:09 to 13:40:10, an overshoot of +0.33 / +0.30 at 13:40:26, and within 0.03 of 0 from 13:40:47.
- `delta_ppm` moved at the 8 ppm/s slew limit on both slots: 997 Hz slot from +88 to **-10** at 13:40:12, up to **+154** at 13:40:33, settled at +92 from 13:40:50; 440 Hz slot from -108 to **-210** at 13:40:11, up to **-53** at 13:40:31, settled at -108 from 13:40:44. That is a swing of about -100 ppm at 13 s and about +60 ppm at 34 s after the onset, on both slots.
- No counter moved (underrun, rebuffers, reacquires, render_faults, lost, late all 0), nothing was heard, no WARN or ERROR was logged. Otherwise the run had mean |fill - target| 0.018 / 0.016 ms.

Gate 1 reading: the shape matches the deterministic tracking-loop model of SPEC §5.6.2 (the fill-step table under "Re-phase with a provisional phase", story 68b97d) for a fill step of about 0.9 ms (peak 106 ppm at 13.2 s, undershoot 74 ppm at 36 s). So the event was most likely one step of about -0.8 to -0.9 ms in the fill estimate of both slots at 13:39:58, answered by the PI loop as designed; it was not a slow drift. What stepped is unknown. The run was not reproduced.

The 0.53 ms value exceeded the 9e27ae smoke criterion (fill within 0.5 ms of target); the orchestrator accepted it there as a one-off (decision note on 9e27ae). The trim swing also exceeded TH-7.

Data: `smoke-9e27ae/server.log` in the session scratchpad (may be gone after a cleanup; the numbers above are the extract).

## Candidate causes

- **H1, render line step.** The device line `Y(t)` (cumulative frames written against wake time) stepped: the padding at wake or the wake phase changed for good, for example when another stream started or stopped on the endpoint. SPEC §5.6.2 (min-delay prefilter): "if the floor itself steps, the DLL follows it as a phase step".
- **H2, late render wakes.** One or more wakes late by less than `RENDER_GAP` (100 ms), so the render-gap rule did not act.
- **H3, arrival side of both clients.** Both mock clients ran on A and are paced by sleeps (`lanmixer-audio/src/mock/engine.rs`, wall-clock driver, 2 ms sleep slices). A change of A's scheduling or timer behaviour steps both arrival-delay floors at once (SPEC §6.5 "Delay-floor steps"). This would be a property of the test setup, not of the server.
- **H4, specific to the USB DAC** (its clock, USB scheduling, or the 336-frame IAudioClient3 period). Cannot be tested now: the DAC is not connected to A (afeb67 (Hardware check of the e96666 period check on A's USB DAC (minimum 336) and one open line on C), 36d3c4). Follow-up story 3e2d19 (Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)).

## Requirements

Scope: one PR with (a) an opt-in per-wake log of the WASAPI render loop, (b) one recorded run on A with it, (c) the analysis and a decision. **This story does not change the clock loop, the padding policy or any threshold.** If the data calls for such a change, file a story with the data and stop (see "Stop conditions").

### 1. What exists (checked at Gate 1; do not rebuild)

- The server's 1 Hz telemetry line (`crates/lanmixer/src/server/telemetry.rs`): per slot `fill_ms`, `target_ms`, `setpoint_ms`, `delta_ppm` and the counters. Enough to detect an excursion, not to explain it.
- The WASAPI render loop (`crates/lanmixer-audio/src/wasapi_core.rs`, `render_wake` and `run_render_loop`; device side in `win_playback.rs`) records nothing per wake. `Wake { timed_out, frames }` is returned and dropped.
- Not usable here: the test-side host stall monitor of e00bda (`crates/lanmixer/tests/common`, tests only), the WAV sink's delay record (`mock::wav_sink_delays`, WAV backend only), the reopen records of 123304 (`reopen_log.rs`, device loss only), and the S1 probe (`spikes/s1-wasapi-probe`, its own stream, no mixer).

### 2. Wake log (code)

An opt-in diagnostic, off by default.

- **Switch.** Environment variable `LANMIXER_WAKE_LOG=<file path>`, read once at server start in the `lanmixer` crate (`server/runtime.rs`, where the WASAPI factory is built), not in `lanmixer-audio` and never on the audio thread. Unset or empty: no log, and the render loop does exactly what it does today. With `output_backend = "wav"` it is ignored with one `debug` line. A file that cannot be created is one `warn`; the server runs without the log. No config key (a key would make it part of the schema of SPEC §3.3; this is a diagnostic).
- **Record**, one per wake that returned without a device error: `t_wake_ns` (the same `monotonic_ns()` value that becomes `BlockInfo::timestamp_ns`), `t_done_ns` (`monotonic_ns()` read after the write was released, or after the padding read when no frame was written), `padding` (frames, from `GetCurrentPadding`), `frames` (frames written), `timed_out`.
- **Real-time rules** (PLAN §6 item 11, CONTRIBUTING "Real-time rules", SPEC §5.1):
  - The ring is a fixed-capacity SPSC queue (`rtrb` is already a workspace dependency), at least 4096 records, allocated before `IAudioClient::Start`, off the render loop.
  - On the audio thread, per wake: at most one extra `monotonic_ns()` and one wait-free push. A full ring drops the record and adds 1 to an atomic `dropped` counter. No allocation, lock, system call, formatting or logging.
  - A non-real-time thread drains the ring, formats and writes the file, at least 4 times per second, and flushes at least once per second, so a killed server loses at most about 1 s. Preferred: a writer thread owned by the stream in `lanmixer-audio` (spawned at open only when the log is on, joined at stop after a last drain). Draining from the server's host thread is acceptable if simpler; say why in the handoff. The writer never holds anything the audio thread waits on.
  - With the log off: no ring, no thread, no extra clock read; the cost is one branch per wake.
- **File format** (text). At every stream open (startup and each reopen) one header line `# open unix_ns=<wall clock> monotonic_ns=<same instant> device="<name>" fs=<Hz> period_frames=<n> buffer_frames=<n>`; then one line per record `t_wake_ns,t_done_ns,padding,frames,timed_out(0|1)`; whenever the writer sees `dropped` grow, a line `# dropped total=<n>`. The file is truncated at server start and appended to on reopen.
- **API.** Extend the playback open (`WasapiPlayback::begin_open` or a sibling) to take the optional log target. Keep `render_wake` generic over `RenderDevice` so the fake devices of the existing unit tests drive the traced path. Any new public item has rustdoc and is named in the SPEC §6.1 bullet below (PLAN §5: public API changes are reflected in SPEC).
- **Trust** (PLAN §6 item 15): the path comes from the environment of the user who starts the server and is written with that user's rights, like `server.wav.path`. Nothing received from the network reaches the log.
- **SPEC.** §6.1: one bullet "Wake log (diagnostic, story c59652)" with the switch, the record, the real-time bounds above and the format. §5.1: the writer thread, if one is added.

### 3. Hardware run on A

Standing constraints: agents run everything (no human music or key presses); no change to A's network, firewall or audio settings, including the default device; never read or write `%LOCALAPPDATA%\lanmixer` (every server gets a scratch `state_dir`); stop only processes you started, by process id.

**Device and level.** `output_device = "Speakers (Realtek(R) Audio)"`, named in full. At Gate 1 it was the only active render endpoint on A and the default (48 kHz, 2 ch, float; engine period default = min = 480 frames; expected buffer 1056). Naming it changes no setting. Mock clients at `level_dbfs = -60.0` and the server at `master_gain_db = -60.0`: each tone reaches the endpoint at about **-120 dBFS** peak (inaudible at any volume setting; below one 16-bit step). It is still a live stream on A's speakers, so **it needs the orchestrator's go** (the user approves such runs case by case). The level does not matter to the clock loop (there is no silence gate), and a nonzero signal keeps the path identical to the original run.

**Processes** (release build of this branch, `--locked`; all on 127.0.0.1, `mdns_enabled = false`, `dscp_ef = false`):

- S1: server, control 56101, audio 56100, `api_bind = "127.0.0.1:56102"`, `max_clients = 4`, scratch `state_dir`, `LANMIXER_WAKE_LOG` set, stderr to a file.
- C1, C2: mock clients to S1, 997 Hz at `drift_ppm = +100` and 440 Hz at `drift_ppm = -100`, other mock keys default (as in the original run).
- S2 (the "other stream"): a second server with **no clients**, control 56201, audio 56200, `api_bind = "127.0.0.1:56202"`, its own scratch `state_dir`, the same `output_device` and `master_gain_db = -60.0`, no wake log. A server with no clients opens the endpoint and renders silence, so starting and stopping S2 is a stream starting and stopping on the device, done by the agent with no setting change. It stands in for A's music of the original run (a real player is not used: no human, no app the agents do not own).
- A 1 Hz sample of host load for the whole run, to a file: `typeperf "\Processor(_Total)\% Processor Time" "\Processor(_Total)\% DPC Time" "\Processor(_Total)\% Interrupt Time" -si 1` (read-only).
- Stopping: Ctrl-Break through a console helper (the Ctrl-C helper of the 9e27ae smoke did not stop the processes; Ctrl-Break did), else stop the process by id. S2 may be stopped by id every cycle (an application that exits closes its stream the same way).

**Pilot** (5 min, before asking for the quiet machine; needs the same go for the device): S1 + C1 + C2, two S2 cycles. Pass: both slots `state=streaming`; the open line names `Speakers (Realtek(R) Audio)`; the wake log has 95 to 105 records per second, `# dropped` absent; S2 opens while S1 runs and S1 logs no WARN or ERROR; the analysis script runs end to end. If S2 cannot open the endpoint alongside S1, say so in a note and replace it by the ignored hardware test `wasapi_hw_dac_by_name_renders_silence` with `LANMIXER_HW_DAC="Speakers (Realtek(R) Audio)"` in a loop (5 s of silence per run).

**Run R1** (75 min, one S1 process for the whole run). It needs a quiet machine: other agents build on A. When the pilot has passed, report **"READY FOR A"** to the orchestrator with the device, the level and the 80 min window, and wait for the go. Record `git rev-parse HEAD`, the start time (UTC) and whatever is known about other audio on A at the start.

| Segment | From to (min) | What runs besides S1, C1, C2 |
| :--- | :--- | :--- |
| Q, quiet | 0 to 35 | nothing |
| A, other stream | 35 to 65 | S2 started at every full minute and stopped 30 s later (30 starts, 30 stops; log each time in UTC) |
| L, loaded host | 65 to 75 | one busy loop per logical processor at normal priority, started at 65:00, stopped at 75:00; no S2 |

Segment L makes A busy on purpose; it exists to get late wakes for H2, and its numbers are reported apart from Q and A.

### 4. Analysis

A script (Python; keep it in the scratchpad, do not commit it; the definitions below are the record). Times are joined through the header's `unix_ns` / `monotonic_ns` pair and the UTC stamps of the server log.

- **Excursion** (telemetry; from 30 s after both slots first show `state=streaming`; per line): E1 = both slots have `|fill_ms - setpoint_ms| >= 0.25` with the same sign; E2 = both slots have `delta_ppm` 25 ppm or more away from their own median of the previous 60 lines, same sign. A **common-mode event** is a line with E1 or E2; lines less than 90 s apart are one event. Report per event: onset time, segment, peak `fill_ms - setpoint_ms` and peak trim deviation per slot, duration, the counters that moved. Report single-slot excursions (same thresholds, one slot only) separately as a count.
- **Wake intervals** `d_k = t_wake_k - t_wake_(k-1)`: p50, p99, max; **late wakes** (`d_k >= 1.5 x period`, 15 ms at 480) with time and size; timeouts; callback time `t_done - t_wake` p99 and max. Per segment.
- **Padding at wake**: median, min, max; wakes with `padding = 0` (the buffer ran dry); wakes whose `frames` differs from the period. Per segment.
- **Render line**: `Y_k` = sum of `frames` up to wake k; residual `e_k = (Y_k - r x (t_wake_k - t_wake_0)) / fs` in ms with `r` the least-squares rate of the run; envelope = the largest `e_k` in each 100 ms (the earliest wake, what the min-delay prefilter keeps). A **render line step** at time t is a difference of 0.15 ms or more between the medians of the envelope in the 5 s before and the 5 s after t. List every step with time, size and sign.
- **Join**: for each common-mode event, what happened in the 10 s before its onset to 2 s after: late wakes, render line steps, padding anomalies, S2 starts and stops, load samples above 50 %. And the reverse: for each S2 start and stop and each late wake of 15 ms or more, the largest `|fill_ms - setpoint_ms|` and trim deviation in the following 40 s.
- **Verdict per cause**: H1 ruled in for an event if a render line step of the same sign and at least half the size of the fill step lies in its join window; H2 if a late wake does and no line step; H3 (by exclusion) if the render side is clean in the window; H4 stays open (follow-up story). With no event: say for H1 and H2 whether the stimulus occurred at all (how many S2 transitions, how many late wakes, how many line steps) and what the loop did then.

### 5. Decision

One `--kind decision` note with the result and one of:

- **Not reproduced** on Realtek (no common-mode event in Q and A): no change for 0.2.1; the event stays a one-off of the Mesh Card setup, to be retried by 3e2d19 when the DAC is back. This outcome completes the story.
- **Reproduced, cause on the render side (H1 or H2)**: file a story (`model:opus`, `epic:m2-windows`) with the event data, the cause and the proposed change (for example robustness of the render DLL to a line step, or the padding policy D5). Do not implement it here. The orchestrator decides its release.
- **Reproduced, render side clean (H3)**: no server change; file a story for arrival-side evidence only if the event also exceeds TH-10 (0.5 ms).

SPEC: §6.1 "Measured engine periods" gets the Realtek numbers of R1 (wake interval p99 / max, padding at wake, late wakes per segment) as a per-device measurement. No threshold or behaviour changes in this story.

### Stop conditions

- **Abort a run at once** (stop everything you started, keep the files, write a note) if: the open line names any device other than `Speakers (Realtek(R) Audio)`; S1 logs an ERROR or loses the device; the wake log shows `# dropped` in the first 5 min; the orchestrator says stop.
- **Do not start R1** without the orchestrator's go, or if the pilot failed and the cause is not fixed.
- **At most two full runs.** A second R1 only if the first was aborted or invalid (for example another agent's build ran during Q or A), or to confirm an event seen once. At most 3 h of quiet-machine time in total. After that, conclude with what there is.
- **No fix here.** The first sign that a clock or render change is wanted ends the investigation part: file the story and write the decision.
- **Machine C and the Mesh Card are not needed** for this story and do not block the PR.

## Acceptance

- [x] Unit tests in `lanmixer-audio` (`wasapi_core`, fake `RenderDevice`): `wake_trace_records_every_wake` (fields and order, including a timed-out wake and a wake with no free space), `wake_trace_full_ring_drops_and_counts`, `wake_trace_wake_path_does_not_allocate` (`lanmixer_testkit::no_alloc`, log on), and `wake_trace_off_records_nothing`; the existing render-loop tests pass unchanged
- [x] A writer test: records pushed to the ring appear in the file in order with the `# open` header, a `# dropped total=` line appears when the counter grew, and the file is complete after stop
- [x] `LANMIXER_WAKE_LOG` unset or empty: no file, no writer thread; a path that cannot be created gives one `warn` and a running server (test in `crates/lanmixer`); WAV backend ignores it
- [x] Ignored hardware test `wasapi_hw_wake_trace_writes_a_log`, run on A with `LANMIXER_HW_DAC="Speakers (Realtek(R) Audio)"` (5 s of silence): 95 to 105 records per second, no `# dropped`; `wasapi_hw_per_wake_path_does_not_allocate` passes on the same device; output in a note
- [x] Pilot (5 min) passed as defined in Requirements 3; result in a note
- [x] "READY FOR A" reported and the orchestrator's go recorded in a note before R1
- [x] R1 (75 min, segments Q, A, L) completed on `Speakers (Realtek(R) Audio)` at -120 dBFS with the wake log; note with commit, UTC start and end, the S1 open line, record count, `dropped`, and the per-segment tables of Requirements 4 (docs/hw-report-template.md)
- [x] Analysis note: every common-mode event with its join, or "none" with the counts of S2 transitions, late wakes and render line steps and the loop's largest response to them; a verdict for H1, H2, H3; H4 named as open
- [x] Decision note with one of the three outcomes of Requirements 5; any follow-up story filed and named in it
- [x] SPEC §6.1: the wake log bullet and the Realtek measurements of R1; §5.1 if a writer thread was added; `## Changelog` section in this story (one sentence on the diagnostic switch)
- [x] No change under `crates/lanmixer-dsp`; no change to a threshold or constant of SPEC Appendix B.1
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## Changelog

Diagnostic: on Windows, setting the environment variable `LANMIXER_WAKE_LOG` to a file path before starting the server records every WASAPI render wake (time, padding, frames written) to that file; it is off by default.

## [fable] 2026-12-13 00:24 UTC · decision
Gate 1 (Fable), 2026-12-12. Verdict: APPROVED WITH CHANGES; the body is rewritten (Found by, Candidate causes, Requirements, Stop conditions, Acceptance).

1. **Stays on release:0.2.1** as an investigation. Both outcomes complete it: a reproduced cause (then the fix is a new story, not this PR) or a documented no-change decision when the event is not reproduced. The release does not wait for the Mesh Card.
2. **Split.** The DAC is not connected (afeb67, 36d3c4), so the run here is on Realtek and the DAC-specific cause (H4) goes to 3e2d19 (Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)), blocked by this story, no release tag, human step "connect the DAC" shared with afeb67. A clock or render change, if the data asks for one, is also a new story filed by the worker; this PR changes nothing under `crates/lanmixer-dsp` and no threshold.
3. **The original event, re-read.** The story's extract said trim moved "about -40 ppm". The 1 Hz log shows a swing of about -100 ppm at 13 s and +60 ppm at 34 s on both slots at the 8 ppm/s slew limit, fill trough -0.51 / -0.53 ms within 3 s. That matches the SPEC §5.6.2 tracking-loop model for a fill step of about 0.9 ms. So the loop behaved as specified for a step; the open question is only what stepped. A simulation is therefore not asked for.
4. **A third candidate.** "Both slots together means the server side" does not hold for this setup: both mock clients ran on A and are sleep-paced, so a change in A's scheduling steps both arrival floors too (H3). The wake log tells H1/H2 from H3: a render line step is visible in it or it is not.
5. **No per-wake logging exists.** `render_wake` drops its `Wake`; e00bda's stall monitor is test-side, the WAV sink's delay record is WAV-only, 123304's reopen records are device loss only, the S1 probe has no mixer. So a wake log is new: opt-in by `LANMIXER_WAKE_LOG` (environment, not a config key, so SPEC §3.3 and the schema tests do not change), a preallocated SPSC ring of at least 4096 records, one extra clock read and one wait-free push per wake, drops counted, drained and written off the audio thread, nothing at all when off.
6. **Run design.** Device: `Speakers (Realtek(R) Audio)` named in full (the only active render endpoint on A today, also the default; period 480 only; no setting changes). Level: mock -60 dBFS x master -60 dB = about -120 dBFS at the endpoint, inaudible, but a live stream on A's speakers, so the orchestrator's go is required. Duration: 5 min pilot, then R1 = 75 min (35 quiet, 30 with a second no-client lanmixer server opening and closing the same device every minute as the "other stream", 10 with a loaded host for late wakes). Scratch `state_dir`s, ports 561xx / 562xx on 127.0.0.1, typeperf for load. Worker reports "READY FOR A" after the pilot and waits.
7. **Limits of the Realtek run**, accepted: no 336-frame period, no USB, and a silent second stream instead of a music player. "Not reproduced" therefore closes this story but not H4.
8. **Stop conditions**: abort on a wrong device, an ERROR, a device loss or early drops; at most two full runs and 3 h of quiet-machine time; no fix here.
9. Detection thresholds (0.25 ms on both slots, 25 ppm against the 60 s median, 0.15 ms render line step, late wake at 1.5 periods) are analysis definitions for this story, not SPEC thresholds.

## [fable] 2026-12-13 00:24 UTC · question
For the human (through the orchestrator), before the worker's pilot: may the agents play on A's `Speakers (Realtek(R) Audio)` (named directly, no setting changed) two mock tones at about -120 dBFS each (mock -60 dBFS, master gain -60 dB; inaudible) for a 5 min pilot and one 75 min run (at most two runs), with a second lanmixer server opening and closing the same device every minute for 30 min of it, and 10 min of full CPU load at the end? The run also needs A free of other agents' builds for about 80 min. If you play music on A during the run it does no harm, but please say so (it is then an uncontrolled "other stream").

## [opus-worker] 2026-12-13 00:43 UTC
Phase 1 (code, no device opened). The wake log is built: `lanmixer_audio::wake_log` (portable; `WakeLog`, an rtrb ring of 8192 `WakeRecord`s, the writer thread `lanmixer-wake-log` owned by the stream, draining every 100 ms and flushing every 0.5 s, joined in `stop` after the render thread with a last drain); `wasapi_core::render_wake_traced` / `run_render_loop_traced` (one extra `monotonic_ns()` and one wait-free push per wake; `render_wake` / `run_render_loop` keep their signatures and call them with `None`); `WasapiPlayback::begin_open_with_log` and `OpenInfo::wake_log`; in `lanmixer`, `WAKE_LOG_ENV` read once in `device_factory` at bind (WAV: one debug line; create failure: one warn, server runs without it; open-time writer failure: one warn after the open line). Writer thread owned by the stream (the preferred option), not the host thread. SPEC §6.1 bullet and §5.1 writer bullet added. Tests: `wake_trace_records_every_wake`, `wake_trace_full_ring_drops_and_counts`, `wake_trace_wake_path_does_not_allocate`, `wake_trace_off_records_nothing` (wasapi_core), `wake_log_writer_writes_header_records_and_drops_in_order`, `wake_log_create_fails_for_a_missing_directory` (wake_log), four `wake_log_*` tests in `server::runtime` (unset/empty, created truncated, cannot be created = one warn and off, WAV ignores), ignored `wasapi_hw_wake_trace_writes_a_log` (not run yet). Existing render-loop tests unchanged and passing. fmt, clippy -D warnings, doc -D warnings, test debug and release all green on A (Windows; no Linux target here, the new module is portable and `allow(dead_code)` off Windows like `wasapi_core`). Waiting for the orchestrator's go before any hardware test, pilot or R1.

## [opus-worker] 2026-12-13 02:12 UTC · decision
Orchestrator's go for the hardware runs (relayed; not yet acted on). The orchestrator passed on the user's answer: "The user approved the c59652 run on A as planned: a pilot and up to two 75 min runs on "Speakers (Realtek(R) Audio)" at about -120 dBFS, including S2 and the 10 min CPU load."

Other audio on A: the user was asked to say whether they play music on A during the run and has not said so. Recorded as "no other audio reported by the user"; this is not verified.

Timing: the orchestrator says HOLD. Another worker is running a timing loop on A, and nothing starts on A (hardware tests, pilot, R1) until the orchestrator sends GO.

## [opus-worker] 2026-12-13 02:24 UTC
Orchestrator GO (relayed, 2026-12-13): "GO for Step 1 (the two ignored hardware tests on Realtek) and then the 5 min pilot, exactly as you planned. A is free now." R1 was approved on two conditions: the pilot meets every pass criterion, and the device and levels are unchanged. Both conditions were met; see below.

Step 1, hardware tests on A, 2026-12-13 02:17:18Z to 02:17:54Z. Release build of c198b77, LANMIXER_HW_DAC="Speakers (Realtek(R) Audio)", --test-threads=1.
- `wasapi_hw_per_wake_path_does_not_allocate`: ok. Realtek, 48000 Hz, 2 ch, float. IAudioClient3 at the minimum period (480), buffer 1056, MMCSS ok.
- `wasapi_hw_wake_trace_writes_a_log`: ok. 502 records over 5.009 s, which is 100.02 per second (nominal 100.00). 0 timeouts, no `# dropped`, `OpenInfo.wake_log = Some(Ok(()))`.
- On A today, "Speakers (Mesh Card)" is present and is the default render endpoint; Realtek reports `default=false`. The runs name Realtek in full, so this does not affect them.

Pilot: an aborted first attempt, then the run that counts.
- First attempt, 02:18:06Z, aborted after about 30 s. A bug in my scratch run script (log lines leaked into function return values) would have broken its stop path. All processes the script had started were ended, and a check by pid found none left. Nothing else was touched. Its state-s1 burst memory file was kept, so the pilot loaded 2 entries.
- Pilot, 02:19:04Z to 02:24:12Z. S1 open line: `device=Speakers (Realtek(R) Audio) default=false fs_out=48000 channels=2 period_frames=480 buffer_frames=1056 init=IAudioClient3 at the minimum period (480) mmcss=ok`. The burst memory path is in the scratch state-s1, and the wake log is in the scratch pilot dir.
- Clients: C1 997 Hz at +100 ppm and C2 440 Hz at -100 ppm, both at -60 dBFS, with master gain -60 dB.
- S2 cycles: started 02:21:06 and 02:22:06, each stopped 30 s later. Both opened the same device alongside S1.
- Results:
  - 30265 records, 100.00 per second over 302.6 s, dropped 0, late wakes 0, timeouts 0.
  - Wake interval p50 / p99 / max: 9999.9 / 10047.4 / 10648.1 us. t_done - t_wake p99 / max: 76.6 / 2387.1 us.
  - Padding at wake: 576 at every wake. Frames: 480 at every wake.
  - Render line: rate 48000.41 frames/s, envelope range 0.11 ms, 0 steps.
  - Both slots were `state=streaming` to the end. S1 logged no WARN or ERROR.
  - 0 common-mode events and 0 single-slot excursion lines.
  - Largest response to an S2 start or stop: |fill - setpoint| 0.02 ms, trim deviation 9 ppm.
  - Host load: mean 3.2 %, max 31.2 %.
- Every process stopped on Ctrl-Break with exit code 0. The analysis script ran end to end.
- Pilot verdict: PASS on every criterion.

R1 started at 02:24:33Z (t0, when the clients started). Same device and levels as the pilot; HEAD at start was 7d5f51f, and the binary is the release build of the c198b77 code. Other audio on A: none reported by the user (not verified).

## [opus-worker] 2026-12-13 03:40 UTC
R1 hardware report (docs/hw-report-template.md).

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro, 10.0.26300.10253
Audio device:           Speakers (Realtek(R) Audio), named in full; default=false (Speakers (Mesh Card) is the default today)
Audio format:           48000 Hz, 2 ch, 32-bit float (WAVE_FORMAT_EXTENSIBLE, mask 0x3); IAudioClient3 at the minimum period 480; buffer 1056; MMCSS ok
lanmixer commit:        code c198b77 (release build, --locked); HEAD at start 7d5f51f (story note only on top)
Commands run:           pwsh -File run.ps1 -Mode r1 (scratch script). It starts:
                          - typeperf "\Processor(_Total)\% Processor Time" "\Processor(_Total)\% DPC Time" "\Processor(_Total)\% Interrupt Time" -si 1
                          - S1: lanmixer --config s1.toml, LANMIXER_WAKE_LOG=<scratch>\r1\wake.log; 127.0.0.1:56100/56101, api 56102, master_gain_db -60, state_dir scratch state-s1
                          - C1: lanmixer --config c997.toml (997 Hz, +100 ppm, -60 dBFS)
                          - C2: lanmixer --config c440.toml (440 Hz, -100 ppm, -60 dBFS)
                          - S2: lanmixer --config s2.toml (no clients, same device, master -60, state-s2), started at every full minute 35..64 and stopped by pid with Ctrl-Break 30 s later
                          - 32 x pwsh "while($true){}" at normal priority from 65:00 to 75:00, killed by pid
                        All lanmixer processes were stopped by their own pids with Ctrl-Break; every one exited with code 0.
Duration:               t0 (clients started) 2026-12-13 02:24:33Z; end 03:39:34Z (75 min). S1 open 02:24:31.48Z, stopped 03:39:35Z.
                        Segments: Q 02:24:33-02:59:33, A 02:59:33-03:29:33, L 03:29:33-03:39:34.
S1 open line:           output device opened (WASAPI shared mode) device=Speakers (Realtek(R) Audio) default=false fs_out=48000 channels=2 period_frames=480 buffer_frames=1056 mix_format=32-bit float, 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3) init=IAudioClient3 at the minimum period (480) mmcss=ok
Wake log:               450,350 records, 100.00 per second over 4503.5 s; # dropped: none (total 0)
S2:                     30 starts and 30 stops; every S2 logged "output device opened" on the same device; no S2 WARN or ERROR

Telemetry (per slot; Q / A / L)
  Underruns:            0 / 0 (both slots, whole run)
  Overruns:             0 / 0
  Buffer fill:          |fill - setpoint| mean 0.004-0.005 ms in every segment
                          - max, slot 0: 0.06 / 0.03 / 0.02 ms
                          - max, slot 1: 0.04 / 0.02 / 0.02 ms
  Target and holds:     target_ms: slot 0 27.79..28.04, slot 1 28.02; setpoint = target; burst_ms max 12.54; target_capped never
  Re-buffers/re-acq.:   0 / 0
  Restarts:             0
  Trim (ppm):           slot 0 (+100 ppm client): final +91.0; range +85.3..+98.7 in Q after 2 min, +83.7..+99.5 in A, +86.2..+96.0 in L
                        slot 1 (-100 ppm client): final -109.0; range -115.9..-100.9 in Q after 2 min, -115.6..-102.1 in A, -114.1..-102.3 in L
                        (The first 2 min of Q include the start-up lock, -327..+198 and -560..+12 ppm.)
  render_faults, lost, late: 0
  Added latency:        not measured (not in scope)

Wake intervals, callback time, padding (per segment):
| Seg | wakes | d p50 / p99 / max (us) | late (>= 15 ms) | timeouts | t_done - t_wake p99 / max (us) | padding median / min / max | padding = 0 | frames != 480 |
| :-- | --: | :-- | --: | --: | :-- | :-- | --: | --: |
| Q | 210001 | 9999.7 / 10058.9 / 10440.8 | 0 | 0 | 80.5 / 474.5 | 576 / 576 / 576 | 0 | 0 |
| A | 180002 | 9999.8 / 10077.6 / 10829.3 | 0 | 0 | 91.4 / 266.4 | 576 / 576 / 576 | 0 | 0 |
| L | 60000 | 9999.8 / 10022.9 / 11763.8 | 0 | 0 | 92.8 / 116.6 | 576 / 576 / 576 | 0 | 0 |
(347 wakes fell before t0, between the S1 open and the client start.)

Host load, mean / max % processor (max % DPC, max % interrupt):
- Q: 3.8 / 47.3 (1.6, 0.9)
- A: 4.3 / 40.4 (1.5, 3.1)
- L: 99.8 / 100.0 (0.5, 0.7)
No load sample was above 50 % in Q or A.

Render line: rate 48000.414 frames/s; envelope range 10.898..11.069 ms (0.17 ms over 75 min); 0 steps of 0.15 ms or more.

Verdict:                PASS (valid run). No abort condition occurred.
Notes:
- Quiet machine: the orchestrator kept other agents' builds and tests off A for the window. Host load confirms Q and A were quiet (mean under 5 %).
- Other audio on A: none reported by the user (not verified).
- Nothing was heard or listened for; the level was about -120 dBFS.
- Files are in the session scratchpad c59652\r1: wake.log, s1.log, s2-*.log, events.txt, load.csv. The analysis output is in c59652\r1-analysis.txt.
```

## [opus-worker] 2026-12-13 03:40 UTC
Analysis of R1 (Requirements 4; definitions as in the story).

Common-mode events: **none**.
- 4470 telemetry lines were analysed, from 02:25:04Z (30 s after both slots were first streaming) to the end of segment L.
- E1 (both slots |fill - setpoint| >= 0.25 ms, same sign) never occurred. E2 (both slots' trim 25 ppm or more from their own 60 s median, same sign) never occurred.
- Single-slot excursion lines: 0.
- The largest |fill - setpoint| of either slot in the whole analysed run was 0.06 ms.
- The original Mesh Card event started 99 s into its run. R1 passed that point in Q with nothing.

The stimuli, and what the loop did after each:
- **S2 transitions (the H1 stimulus): 60** (30 starts, 30 stops, segment A), and every S2 opened the endpoint.
  - Largest response in the 40 s after any start or stop: |fill - setpoint| 0.03 ms, trim deviation 8 ppm. Typical: 0.01-0.02 ms and 3-7 ppm.
  - Render line around each transition: no step, the envelope stayed inside a 0.17 ms band for the whole run, and the padding at wake stayed 576 frames.
- **Late wakes (the H2 stimulus): 0** in all segments, including L at 100 % CPU on all 32 logical processors.
  - Interval max: 10.44 ms (Q), 10.83 ms (A), 11.76 ms (L), against a 15 ms threshold.
  - Bounded-wait timeouts: 0.
  - The render thread's MMCSS "Pro Audio" registration kept it on time under the load.
- **Render line steps (>= 0.15 ms): 0.**
  - Rate 48000.414 frames/s, about +8.6 ppm on the A monotonic clock against 48 kHz nominal.
  - Envelope range 0.17 ms over 75 min.
  - Every wake wrote 480 frames; no wake found padding 0.

Verdicts:
- **H1 (render line step): not observed.** The stimulus occurred 60 times on Realtek (another stream starting and stopping on the endpoint), with no line step, no padding change and a loop response of at most 0.03 ms / 8 ppm. On this endpoint, a stream starting or stopping on the device does not step the render line.
- **H2 (late render wakes): not observed, and the stimulus did not occur.** There was no late wake even under full CPU load, so the run cannot say how the loop answers a late wake; it says that on A, with MMCSS, host load does not produce one.
- **H3 (arrival side of the two local, sleep-paced mock clients): not observed.**
  - Q, A and L, including 10 min at 100 % CPU, moved neither arrival floor enough for E1 or E2.
  - The trim of each slot stayed within about ±8 ppm of its settled value after the start-up lock.
  - Since the render side was also clean, there is no event to attribute to H3.
- **H4 (specific to the USB DAC: Mesh Card, 336-frame period, USB scheduling): open.** It is not tested by a Realtek run; it is follow-up 3e2d19.
  - The Mesh Card is now present on A as "Speakers (Mesh Card)" and is the default render endpoint. Its engine period is min 336, default 480, and it was listed read-only by --list-devices.
  - So the human step "connect the DAC" shared by 3e2d19 and afeb67 looks done. The orchestrator decides when to run them.

Limits:
- One endpoint, period 480 (no 336-frame period, no USB).
- The other stream was a silent lanmixer server, not a music player.
- One run: a second R1 was not needed, because there was no event to confirm and the run was valid.

## [opus-worker] 2026-12-13 03:40 UTC · decision
Decision (Requirements 5): **Not reproduced on Realtek.** R1 (75 min: segments Q, A and L, 60 S2 transitions, 10 min at 100 % CPU) had no common-mode event, no render line step and no late wake. The wake log recorded 450,350 wakes with no drop.

- No change for 0.2.1: no clock, padding policy or threshold change, and no new story.
- The 2026-12-05 event stays a one-off of the Mesh Card setup. H4 is open and is to be retried by 3e2d19 (Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)) with `LANMIXER_WAKE_LOG` on.
- The DAC appears to be connected again, so 3e2d19 can be scheduled when the orchestrator chooses.
- This outcome completes the story. No follow-up story was filed. Discovered work: none beyond the existing 3e2d19.

## [opus-worker] 2026-12-13 03:41 UTC · handoff
Handoff (opus-worker), c59652.

Files changed:
- New: `crates/lanmixer-audio/src/wake_log.rs`. Contents: `WakeLog`, `WakeRecord`, the rtrb ring (8192), `WakeTracer::push`, and the `WakeWriter` thread `lanmixer-wake-log` (drains every 100 ms, flushes every 0.5 s, joined after the render thread with a last drain).
- `crates/lanmixer-audio/src/wasapi_core.rs`: `render_wake_traced`, `run_render_loop_traced`. The old functions keep their signatures and delegate with `None`.
- `crates/lanmixer-audio/src/win_playback.rs`: `WasapiPlayback::begin_open_with_log` (the ring is allocated there, before Start; the writer is spawned when the open resolves), `OpenInfo::wake_log`, and `stop` joins the writer after the render thread. Also the ignored hardware test `wasapi_hw_wake_trace_writes_a_log`.
- `crates/lanmixer-audio/src/lib.rs` and `Cargo.toml`: the module, plus rtrb as a dependency. `Cargo.lock` gains one line.
- `crates/lanmixer/src/server/runtime.rs`: `WAKE_LOG_ENV`, read once in `device_factory`; `wake_log_setting` (WAV backend: one debug line; create failure: one warn); a warn after the open line when the writer fails.
- `docs/SPEC.md`: §6.1 wake log bullet and the Realtek R1 measurements; §5.1 writer-thread bullet.
- Story: `## Changelog`.
- Nothing under `crates/lanmixer-dsp`, and no threshold or B.1 constant changed.

Writer thread: owned by the stream in lanmixer-audio (the preferred option), not the server's host thread.

Tests:
- wasapi_core: `wake_trace_records_every_wake`, `wake_trace_full_ring_drops_and_counts`, `wake_trace_wake_path_does_not_allocate`, `wake_trace_off_records_nothing`.
- wake_log: `wake_log_writer_writes_header_records_and_drops_in_order` (it also covers append on reopen), `wake_log_create_fails_for_a_missing_directory`.
- runtime: `wake_log_unset_or_empty_is_off_without_a_file_or_a_line`, `wake_log_is_created_truncated_for_wasapi`, `wake_log_that_cannot_be_created_is_one_warn_and_off`, `wake_log_is_ignored_by_the_wav_backend`.
- Hardware, on Realtek: `wasapi_hw_wake_trace_writes_a_log` (100.02 records per second, no drops) and `wasapi_hw_per_wake_path_does_not_allocate`, both ok.
- fmt, clippy -D warnings, doc -D warnings, and test in debug and release: all green, --locked, on A (Windows).

Results:
- Pilot PASS.
- R1 valid: 450,350 wakes, 0 dropped, 0 late wakes, 0 line steps, 0 common-mode events across 60 S2 transitions and 10 min of full CPU load.
- Decision: not reproduced on Realtek, no change. H4 is open and goes to 3e2d19.
- Details are in the notes above (hardware report, analysis, decision).

Not met, or for review:
- Acceptance 3 is left unticked. "Bad path, the server keeps running" is tested at the setting resolver: it returns `None` with one warn, the same factory input as when the variable is unset. No whole-server WASAPI test with a bad path exists, because none can run in CI and I did not add an extra device open on A outside the approved plan.
- Not checked on Linux: there is no Linux target on A. The new module is portable and has `allow(dead_code)` off Windows, like `wasapi_core`. CI will show it.
- The first pilot attempt was aborted (a bug in my scratch script) and rerun; see the pilot note.
- The Mesh Card is now present and is A's default render endpoint, which is relevant to 3e2d19 and afeb67.
- The analysis script is in the session scratchpad (`c59652\analyze.py`), not committed, as the story says.

## [orchestrator] 2026-12-13 03:49 UTC · review
Gate 2 (Fable, PR #171): APPROVE. CI green on c246f27 (Windows and Ubuntu jobs, deny, ci-ok); the Ubuntu check confirms the Linux build. The reviewer recomputed the R1 figures from `r1/wake.log` and `r1/s1.log` with its own script: they match, with one correction below.

- Correction to the analysis note: the 0.06 ms largest |fill - setpoint| is on the first streaming telemetry line (02:24:34.5Z, start-up lock), outside the analysed window that starts at 02:25:04.5Z. Inside the analysed window the largest is 0.03 ms. The conclusion stands.
- Acceptance item 3 ticked by the orchestrator: the four `wake_log_*` tests in `server::runtime` cover unset and empty, a bad path (one warn, `None`, the same factory input as unset) and WAV. Only the `std::env::var_os` read in `device_factory` is untested; a whole-server test would need `set_var` (unsafe in edition 2024, racy) or a device open. Resolver-level coverage accepted.
- Non-blocking findings filed as a follow-up story (not on 0.2.1): the no-alloc test comment claims a full-ring wake that never happens; a writer I/O error is silent; doc nits; two servers sharing one log file.
