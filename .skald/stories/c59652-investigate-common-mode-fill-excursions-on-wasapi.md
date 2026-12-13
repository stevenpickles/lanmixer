---
title: "Investigate common-mode fill excursions on WASAPI output (both slots at once)"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
assignee: "opus-worker"
created_at: "2026-12-05T14:00:24Z"
updated_at: "2026-12-13T02:12:59Z"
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

- [ ] Unit tests in `lanmixer-audio` (`wasapi_core`, fake `RenderDevice`): `wake_trace_records_every_wake` (fields and order, including a timed-out wake and a wake with no free space), `wake_trace_full_ring_drops_and_counts`, `wake_trace_wake_path_does_not_allocate` (`lanmixer_testkit::no_alloc`, log on), and `wake_trace_off_records_nothing`; the existing render-loop tests pass unchanged
- [ ] A writer test: records pushed to the ring appear in the file in order with the `# open` header, a `# dropped total=` line appears when the counter grew, and the file is complete after stop
- [ ] `LANMIXER_WAKE_LOG` unset or empty: no file, no writer thread; a path that cannot be created gives one `warn` and a running server (test in `crates/lanmixer`); WAV backend ignores it
- [ ] Ignored hardware test `wasapi_hw_wake_trace_writes_a_log`, run on A with `LANMIXER_HW_DAC="Speakers (Realtek(R) Audio)"` (5 s of silence): 95 to 105 records per second, no `# dropped`; `wasapi_hw_per_wake_path_does_not_allocate` passes on the same device; output in a note
- [ ] Pilot (5 min) passed as defined in Requirements 3; result in a note
- [ ] "READY FOR A" reported and the orchestrator's go recorded in a note before R1
- [ ] R1 (75 min, segments Q, A, L) completed on `Speakers (Realtek(R) Audio)` at -120 dBFS with the wake log; note with commit, UTC start and end, the S1 open line, record count, `dropped`, and the per-segment tables of Requirements 4 (docs/hw-report-template.md)
- [ ] Analysis note: every common-mode event with its join, or "none" with the counts of S2 transitions, late wakes and render line steps and the loop's largest response to them; a verdict for H1, H2, H3; H4 named as open
- [ ] Decision note with one of the three outcomes of Requirements 5; any follow-up story filed and named in it
- [ ] SPEC §6.1: the wake log bullet and the Realtek measurements of R1; §5.1 if a writer thread was added; `## Changelog` section in this story (one sentence on the diagnostic switch)
- [ ] No change under `crates/lanmixer-dsp`; no change to a threshold or constant of SPEC Appendix B.1
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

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
