---
title: "WASAPI output on a 128-frame-period endpoint (Sonic Studio Virtual Mixer): fill grows about 70 ms/s with about 14 underruns/s"
status: "done"
rank: 340
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-08T17:40:55Z"
updated_at: "2026-12-08T21:06:30Z"
---
## Found by

The orchestrator's e89c32 H2 run on A, 2026-12-08 17:37 to 17:38 UTC (logs in the orchestrator's scratchpad `hw-e89c32/h2a-server.log`; the scratchpad may be cleared). The server follows the default device and reopened on "Speakers (Sonic Studio Virtual Mixer)", 21 ms away, with: `period_frames=128 buffer_frames=280 init=IAudioClient3 at the minimum period (128) mmcss=ok`. Realtek, before and after, opens at 480 frames and streams cleanly.

## What the log shows

1 Hz telemetry for the one mock client (997 Hz, -40 dBFS, +100 ppm), from the reopen:

* At +0.3 s the slot is Priming, with fill 32.4 ms and target 23.6 ms.
* From then on, fill grows by about 60 to 90 ms each second: 92 ms at +1.3 s, 221 ms at +3.3 s, 762 ms at +11.3 s, 1480 ms at +25 s.
* `underrun` rises by about 14 each second (7, 22, 36, ... 364), with `rebuffers` 0 and `reacq` 0.
* The state cycles between priming, concealing and stalled, and is streaming only briefly.
* `delta_ppm` stays pinned at +2000.
* After the switch back to Realtek, the fill is back at 30.9 ms within 0.7 s and Streaming, with no further underruns.

The jitter buffer fills while the render path counts underruns. So the render side consumes far less than 48 kHz on this endpoint, or it pulls in a way that the PLC reads as an underrun every few blocks, while the network side keeps delivering. Not yet known: whether the cause is the 128-frame period with lanmixer's render block, the virtual endpoint's own clock or event cadence, or the buffer of 280 frames.

## As filed (before Gate 1)

* Reproduce with `output_device = "Sonic Studio"` named, which changes no default and is agent-runnable. Record the render callback cadence and the frames written per event against the device clock.
* Name the cause: the lanmixer render path at small periods, or the endpoint.
* If it is lanmixer, fix it with a test at a 128-frame period, for example in the WASAPI hardware tests or a mock host with that period. If it is the endpoint, document the limit and, if the evidence supports it, refuse or warn at open.
* Check whether other devices with small minimum periods are affected; machine C is next weekend.

* Baseline (from e89c32's Gate 2): run dev with `output_device` naming Sonic Studio directly, so the fault is confirmed as the 128-frame path and not specific to reopening from a 480-frame device. Use a scratch `state_dir`.

## Gate 1 findings (2026-12-08, agent-only runs on A at dev 3378c52)

The cause is the endpoint, not lanmixer's handling of a period below 480 frames. At its advertised minimum period the Sonic Studio endpoint takes frames from the client buffer one third too fast. lanmixer's part is that §6.1 always opens at the engine minimum and never checks what the device consumes.

Runs (logs in the orchestrator's scratchpad `hw-e96666/`, which may be cleared; the numbers are here):

* **S1 probe** (`spikes/s1-wasapi-probe`, `render --device "Sonic Studio" --period both --seconds 10`, silence):
  * Minimum period (`InitializeSharedAudioStream`, 128 frames, buffer 280): 4995 wakes in 10 s, no timeouts. Inter-wake interval mean 1999.9 µs, p50 2082 µs (nominal 2667 µs). Every wake wrote exactly 128 frames (padding 152 at each wake). Rate of frames consumed against the wake time: **+333,333 ppm** (64,000 frames/s). `IAudioClock::GetPosition` over the same run: −28 ppm (48 kHz), so it fell 16,000 frames further behind the frames taken every second (−16,249 frames after 1 s, −160,062 after 10 s). The endpoint plays at 48 kHz and takes a 128-frame packet every 2 ms.
  * Default period (`IAudioClient::Initialize`, 480 frames, buffer 1056): 1001 wakes in 10 s, mean 10,000.3 µs, 480 frames per wake, rate −1 ppm, `GetPosition` −7 ppm. Healthy.
  * The engine period was back at 480 when the default-period stream opened, straight after the minimum-period stream closed.
  * After 50 ms the minimum-period stream had taken 3328 frames (2400 nominal), after 100 ms 6528 (4800), after 250 ms 16,128 (12,000).
* **Existing hardware test** `wasapi_hw_dac_by_name_renders_silence` with `LANMIXER_HW_DAC="Sonic Studio"`: fails at `mean interval 2.000 ms (period 2.667 ms)`; 2502 callbacks and 320,256 frames in 5 s.
* **Baseline the story asked for** (server with `output_device = "Sonic Studio"`, scratch `state_dir`, one local mock client 997 Hz, −40 dBFS, +100 ppm, 62 s; no reopen involved): opened `period_frames=128 buffer_frames=280 init=IAudioClient3 at the minimum period (128)`; `underrun` 895 at the end (14.4 per second from the first second), `fill_ms` 219 at +3 s, 1237 at +18 s, then level at about 1560 to 1580 from +26 s; `delta_ppm` at +2000 from +5 s; state cycling priming and concealing; `rms_dbfs` −59.7 (−43.0 expected); `rebuffers`, `reacquires`, `render_faults`, `overrun` 0. So the fault is the 128-frame stream on this endpoint, with or without a reopen from a 480-frame device.

Why the telemetry looks as it does: the callback is asked for 64,000 frames per second, so each slot's ring empties 16,000 frames per second faster than the network fills it and the low watermark fires about 14 times per second. The render DLL's rate is bounded to ±1000 ppm (§5.6.2), so `Ŷ` falls behind the frames written and the DLL fill (`fill_ms`) grows although the ring is empty; the trim goes to its clamp.

Other endpoints: Realtek on A and every endpoint on C have minimum = default = 480, so they never open below the default period. A's USB DAC (minimum 336) measured a 7 ms wake interval at 336 in S1 (`f69926`), so it is healthy; it is not connected today (`--list-devices` shows only Realtek and Sonic Studio). Its re-check with the new code is story `afeb67`.

The loopback keepalive (`win_capture`) opens a render stream through the same `init_shared_event` at the minimum period. What that does to loopback capture on such an endpoint is not measured; it is story `36d3c4`, not this one.

## Requirements

Scope: the server's WASAPI playback open (`crates/lanmixer-audio/src/win_playback.rs`, `wasapi_core.rs`, `win_common.rs`), the server's open log line, SPEC. Not the capture side, not the mixer, PLC or clock.

1. **Consumption check at open.** In `open_stream` (on the backend thread, before the `OpenInfo` is reported), when the stream was initialized at a period below the engine's default period (`GetSharedModeEnginePeriod` default; the `Minimum` and `Locked` paths), measure what the endpoint consumes before the stream is handed over:
   * Start the stream and run the ordinary wake (bounded wait, `GetCurrentPadding`, top the buffer up to full) writing silence (`AUDCLNT_BUFFERFLAGS_SILENT` or zeros).
   * The first wake is the reference: its time is `t_0` and its frames are not counted. Count the frames written at every later wake. The check ends at the first wake at or after `t_0 + PERIOD_CHECK_WINDOW` (200 ms, **PROVISIONAL**).
   * The stream **runs fast** when `frames > (1 + PERIOD_CHECK_FAST) × fs × (t_last − t_0)` with `PERIOD_CHECK_FAST` = 0.10 (**PROVISIONAL**). Only the fast side is judged: a late wake lets the buffer run dry and can only lower the count.
   * A stream at the default period or above is not checked (no shorter alternative, no open delay on Realtek or on C).
   * A failed call during the check is an open error, as any other failed call in `open_stream`.
2. **Pass.** The stream is returned as today: stopped, buffer prefilled with silence, same `OpenInfo` (`Stop` + `Reset` + prefill, or a fresh client at the same period; the worker chooses). `init=` is unchanged.
3. **Fallback.** When the stream runs fast, release it and initialize a new stream at the engine default period (`IAudioClient::Initialize` shared event-driven at the default period, as `init_default_period` does and as the S1 probe measured; `InitializeSharedAudioStream` at the default period is acceptable if the hardware run shows the same result). Run the same check on it.
   * Pass: return it. `InitPath` gets a new variant whose text names the default period, the refused period and the measured rate, for example `IAudioClient at the default period (480; minimum 128 refused: it consumed 64000 frames/s at 48000 Hz)`. `OpenInfo` (it is `#[non_exhaustive]`) gets a field that says the fallback happened, with the refused period and the measured rate in frames per second.
   * Fast again: the open fails with an `AudioError` whose text names the endpoint, both periods and both measured rates. The server then stays without a device and retries as §6.1 says (the failed-attempt log is already rate-limited).
4. **Structure for tests.** The measurement (`wasapi_core`, over the `RenderDevice` trait and an injected clock) and the verdict are pure and unit-tested with the fake device. The order "minimum, check, default, check, error" is a function that the unit tests drive with fakes, not code reachable only through COM.
5. **Server log.** When the opened stream's `OpenInfo` reports the fallback, the runtime logs one `warn` per open, after the `output device opened` line, that names the device, the refused period, the measured rate and the period in use. The `output device opened` line itself is unchanged apart from `period_frames`, `buffer_frames` and `init`.
6. **No memory across opens.** Every open measures again. (Gate 1 decision D4; raise a blocker note if the hardware run shows the default-period check failing because the engine is still at the small period.)
7. **Real-time rules.** The check runs before `start` hands the callback over; it must not change `render_wake` or `run_render_loop` behaviour, and the per-wake path stays free of allocation, locks and logging (`wasapi_hw_per_wake_path_does_not_allocate` still passes on A).
8. **SPEC.**
   * §6.1, first bullet: the check, the one-sided rule, the fallback and the refusal. Add Sonic Studio to the measured notes below the engine-period table with the numbers above (per-device measurement, not a guarantee).
   * Appendix B.1: `PERIOD_CHECK_WINDOW` and `PERIOD_CHECK_FAST` as provisional rows, with the basis: the measured fault is +33.3 %; a false "fast" needs the first counted wake 20 ms later than the last, and costs only the longer period; a missed fault needs the last wake about 40 ms late and is found at the next open.
   * §6.1 or Appendix B.1: the open takes about 0.2 s longer on an endpoint whose minimum is below its default, about 0.4 s when the fallback is taken. State the limit: a stream at the default period is never checked, and the check runs only at open.
   * OI-2 row: one clause that the minimum period is used only when the endpoint consumes at the nominal rate there.
9. Add a `## Changelog` section to this story (user-visible: such endpoints now play, at the default period, with a warning).

## Acceptance

Unit tests (CI, no hardware; names may differ, the cases may not):

- [x] `period_check_passes_at_the_nominal_rate`: fake devices at 128, 336 and 480 frames per nominal period, with ±1.5 ms wake jitter, are not fast.
- [x] `period_check_flags_128_frames_every_2_ms`: the measured Sonic Studio pattern (128 frames per 2 ms wake at 48 kHz) is fast, and the reported rate is 64,000 ± 700 frames/s.
- [x] `period_check_bound_is_ten_percent`: +9 % is not fast, +11 % is.
- [x] `period_check_ignores_the_first_wake_and_a_slow_device`: frames written at the first wake are not counted; a device with timeouts or a dry buffer (fewer frames than nominal) is not fast.
- [x] `open_falls_back_to_the_default_period_when_the_minimum_runs_fast` and `open_fails_when_the_default_period_runs_fast_too` drive the open order with fakes; the second checks the error text names both periods and rates. A stream initialized at the default period is not checked (asserted by a fake that counts checks).
- [x] The new `InitPath` variant's `Display` text is pinned by a test.
- [x] `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo fmt --check` pass; CI green on all three OSes.

Hardware on A (agent-run; names `Sonic Studio` directly, changes no default and no device setting; every server uses a scratch `state_dir`, confirmed by the `burst memory` log line; no build or test running meanwhile):

- [x] H1: `LANMIXER_HW_DAC="Sonic Studio" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_dac_by_name_renders_silence` passes (it fails on dev: mean interval 2.000 ms against 2.667 ms). The printed `OpenInfo` has `period_frames: 480`, the fallback field set and a measured rate of 64,000 ± 2,000 frames/s. `wasapi_hw_per_wake_path_does_not_allocate` passes with the same variable.
- [x] H2: server with `output_device = "Sonic Studio"` and one local mock client (997 Hz, −40 dBFS, +100 ppm), 60 s. The open line has `period_frames=480`; the `warn` of requirement 5 appears once. `underrun`, `rebuffers`, `reacquires` and `render_faults` are 0 at the end. From 15 s after the client connects every telemetry line has `state=streaming` and `|fill_ms − target_ms|` ≤ 1.0; from 30 s `delta_ppm` is within 100 ± 30 and `rms_dbfs` within −43.0 ± 0.5. (Dev baseline: 895 underruns in 62 s, fill 1.57 s, `delta_ppm` 2000, rms −59.7.)
- [x] H3: the time from process start to the `output device opened` line, or the open duration printed by a test, for Sonic Studio is below 1.0 s, and is recorded in the handoff.
- [x] H4 (regression): the same 30 s run with `output_device = "Realtek"`: open line `period_frames=480 ... init=IAudioClient3 at the minimum period (480)`, no `warn`, the H2 bounds hold, and the open is not slower than on dev (both times recorded; the check must not run).
- [x] SPEC §6.1, Appendix B.1 and the OI-2 row are updated as in requirement 8, with the H1 to H4 numbers where they are measurements.

Not in this story: A's USB DAC (story `afeb67`, needs the human to connect it), the loopback keepalive and capture (story `36d3c4`), machine C (its endpoints are fixed at 480 frames, so the check never runs there).

## Changelog

An output device whose smallest period plays audio faster than its sample rate (seen on the Sonic Studio Virtual Mixer endpoint) now plays correctly: the server measures this when it opens the device and falls back to the device's default period, with a warning in the log.

## [fable] 2026-12-08 20:34 UTC · decision
Gate 1 verdict: APPROVE with the requirements rewritten (fix in lanmixer; the cause is the endpoint).

Evidence, agent-only on A at dev 3378c52 (details in "Gate 1 findings"): the S1 probe on "Sonic Studio" shows the endpoint taking a 128-frame packet every 2.000 ms at its advertised minimum period (64,000 frames/s, +333,333 ppm, while `IAudioClock::GetPosition` runs at 48 kHz) and −1 ppm at the default period of 480. The dev baseline with `output_device = "Sonic Studio"` named (no reopen) reproduces the story: 895 underruns in 62 s, `fill_ms` to 1.57 s, `delta_ppm` +2000, rms −59.7 dBFS. The existing hardware test `wasapi_hw_dac_by_name_renders_silence` fails on it (mean interval 2.000 ms against 2.667 ms).

Decisions:

* D1. Cause named: the endpoint at its minimum period, not the render block, the 280-frame buffer or the PLC. The render path writes exactly what the device takes (128 frames per wake, padding 152); the low watermark fires because the callback is asked for one third more audio than arrives, and `fill_ms` grows because the render DLL is bounded to ±1000 ppm. No change to the mixer, PLC or clock.
* D2. Fix, not refuse: measure consumption at open on any stream below the engine default period and fall back to the default period when it runs fast; refuse (open error, ordinary retry) only when the default period runs fast too. A rule on the period value (for example "whole milliseconds only") was rejected: it is a guess from one device. A run-time monitor on the render thread was rejected for this story: about 1 s of broken audio before it can act, a second reopen, and more state in the host; the open-time check is contained in `lanmixer-audio`.
* D3. One-sided, provisional thresholds: window 200 ms, fast above +10 %. A late wake can only lower the count (the 280-frame buffer runs dry), so a slow reading is not evidence. A false "fast" needs the first counted wake 20 ms later than the last and costs only the longer period. Cost: the open is about 0.2 s longer on endpoints with minimum < default (A's USB DAC), 0.4 s on a fallback; Realtek and C are not checked.
* D4. No per-endpoint memory of a refused period: every open measures again. On this endpoint the engine was back at 480 as soon as the minimum-period stream closed. If the worker's hardware run shows the default-period check failing because the engine is still at the small period, that is a blocker note, not a silent redesign.
* D5. Split: the loopback keepalive uses the same minimum-period open and is unmeasured on such an endpoint: story 36d3c4 (blocked by this one). A's USB DAC (minimum 336, not connected today) and machine C: story afeb67 (blocked by this one, needs the human to connect the DAC; not tagged for 0.2.1). Neither blocks this PR.
* D6. The "128-frame mock host" test the filed text suggested is dropped: a 128-frame period at the nominal rate is already covered (`clock_sim`, `pipeline_sim`, mixer tests at B = 128) and is not the fault. The new tests are the check itself with the fake `RenderDevice`.

Runs made for this gate changed no device setting or default, used a scratch `state_dir` (log line `no burst memory state file; starting empty path=...scratchpad/hw-e96666/state`), and every process started was stopped.

## [opus-worker] 2026-12-08 20:52 UTC · handoff
Handoff (opus-worker). Code commit 6e5ffe6; SPEC numbers and this note in the next commit.

Files changed:
* `crates/lanmixer-audio/src/wasapi_core.rs`: `PERIOD_CHECK_WINDOW_NS` (200 ms) and `PERIOD_CHECK_FAST` (0.10), both provisional; `Consumption` with its verdict (`is_fast`, one-sided); `measure_consumption` over `RenderDevice` with an injected clock; the `PeriodOpener` trait and `open_checked` (chain, check, default, check, error); the new `InitPath::DefaultAfterFast`.
* `crates/lanmixer-audio/src/win_common.rs`: `SharedStream::default_frames`; `init_default_period` is now pub(crate) and takes the path.
* `crates/lanmixer-audio/src/win_playback.rs`: an `Opener` (the WASAPI `PeriodOpener`). Measure runs Start, the wakes, Stop, Reset and the prefill again. MMCSS and FTZ/DAZ now come before the open, so the check wakes as the loop will. `Device` now holds client, render and event references; the per-wake code is unchanged. New `OpenInfo::refused_period: Option<RefusedPeriod>`.
* `crates/lanmixer-audio/src/lib.rs`: `AudioError::DeviceRate(String)`.
* `crates/lanmixer/src/server/runtime.rs`: one `warn` after the open line when `refused_period` is set.
* `docs/SPEC.md`: §6.1 (the check bullet and the Sonic Studio measured note), the Appendix B.1 rows and the OI-2 clause.

Tests added (`wasapi_core::period_check_tests`, fake devices on a virtual clock):
* the five named in acceptance items 1 to 5;
* `a_stream_at_the_default_period_or_above_is_not_checked`;
* `measurement_does_not_allocate`;
* `default_after_fast_init_path_text`, which pins the Display text.

Results:
* `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -D warnings`, `cargo test --workspace --locked` and `cargo doc` with `-D warnings` all pass on A. CI has not run yet (item 7 is unticked).
* H1 (`LANMIXER_HW_DAC="Sonic Studio"`, release): `wasapi_hw_dac_by_name_renders_silence` passes with `period_frames: 480`, buffer 1056, `refused_period` = 128 (minimum), 63,928 frames/s; 501 calls, mean interval 9.998 ms against 10.000 ms, stop 13.7 ms. `wasapi_hw_per_wake_path_does_not_allocate` passes (63,913 frames/s refused).
* H2 (Sonic Studio, one mock client at 997 Hz, −40 dBFS, +100 ppm, 62 s): the open line has `period_frames=480` and `init=IAudioClient at the default period (480; minimum 128 refused: it consumed 63783 frames/s at 48000 Hz)`, with exactly one `warn`. At the end `underrun`, `rebuffers`, `reacquires`, `render_faults` and `overrun` are all 0. From 15 s after admission every line is streaming and max |fill − target| = 0.03 ms (48 lines). From 30 s `delta_ppm` is 91.7 to 108.9 and rms −43.00 dBFS (33 lines).
* H3 (process start to the open line, server only, 3 runs): Sonic Studio 0.475 to 0.478 s.
* H4 (Realtek, 32 s with the client): `period_frames=480 ... init=IAudioClient3 at the minimum period (480)`, no `warn`, all counters 0, max |fill − target| 0.02 ms, `delta_ppm` 93.7 to 94.8, rms −43.00. Open time 0.062 to 0.067 s against 0.065 to 0.077 s for the dev base 3378c52 (3 runs each), so not slower and not checked.
* D4: the default-period check passed straight after the refused 128-frame stream closed in every open (six of six), so there is no blocker.
* Hygiene: every server used state_dir `scratchpad/hw-e96666/w-state` (checked in each `burst memory` line). No device setting was changed, and the default is still Speakers (Realtek). Every process started was stopped.

Unmet: item 7 waits for CI on the three OSes.

## [opus-worker] 2026-12-08 20:58 UTC
Gate 2 follow-ups (non-blocking findings on PR #152, head 824fa5d):

1. Stale event: `Opener::measure` now clears the shared auto-reset event (`Event::reset`, which is `ResetEvent`) before each period-check `Start` and after the post-check `Stop`. New Windows unit test `win_common::tests::event_reset_clears_a_pending_signal` (no hardware). The fake devices in `wasapi_core` cannot model the event, so the fix is covered by that test.
2. The SPEC B.1 basis for `PERIOD_CHECK_FAST` now states the ±1 period quantization: a false "fast" needs 20 ms minus one period of excess audio over 200 ms, and the event clearing is stated.
3. New `a_failed_measurement_releases_the_stream_and_fails_the_open`: a failed measure on the chain stream or on the default stream propagates the error and leaves no stream live.
4. Removed the empty duplicate `## Requirements` heading from 36d3c4 and afeb67.

Checks on A (no hardware, no workspace test while 3c5627 runs): fmt, clippy with `-D warnings` and doc with `-D warnings` pass; `cargo test -p lanmixer-audio --lib` 71 passed, 7 ignored. The H1 to H4 runs were not repeated. The change adds two `ResetEvent` calls at open and nothing in the render loop.

## [fable] 2026-12-08 20:58 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #152, head 824fa5d: APPROVE, conditional on CI. No blocking findings.

**What the reviewer re-checked:**
- **Tests:** the 9 period-check tests pass; clippy and fmt are clean.
- **Hardware logs:** `w-check.py` re-run over H2 and H4 matches the handoff.

**Checked and sound:**
- **Measurement:** `monotonic_ns` after each wait, topped-to-full writes, first wake excluded, one-sided strict bound.
- **Open order and lifetimes:** the refused stream is dropped before `open_default`, the drop order is right, and error paths `Stop` and release. No `IAudioClient` leak.
- **Real-time path:** `render_wake` and `run_render_loop` are untouched.
- **Reopen:** opens are asynchronous, so the extra 0.2 to 0.4 s does not interact with `NOTIFY_REOPEN_GAP` or the 1 s poll.
- **API:** the new types are `#[non_exhaustive]`, and SPEC §6.1, B.1 (PROVISIONAL) and OI-2 match the code.
- **Linux/macOS:** unaffected.

**Non-blocking findings:**
1. **Stale event:** both streams share one auto-reset event. A signal left by the refused stream could make the fallback check read one period high. Fixed in 3a7416d: `Event::reset()` (`ResetEvent`) runs before each period-check `Start` and after its `Stop`, with the test `event_reset_clears_a_pending_signal`. The orchestrator reviewed the diff.
2. **B.1 basis text:** now states the ±1 period quantization (3a7416d).
3. **H3/H4 open times:** they cannot be re-derived from the saved files, because process start times were not saved. Recorded only.
4. **MMCSS and FTZ/DAZ now come before the open,** so every failed attempt registers and reverts MMCSS. Harmless and documented. Recorded only.
5. **A third party holding the engine at the small period** could give `DeviceRate` every second. This is within R3 but unmeasured; noted on afeb67.
6. **Test for a failed measurement:** added in 3a7416d (`a_failed_measurement_releases_the_stream_and_fails_the_open`).
7. **H4's "from 30 s" bounds** cover only 3 telemetry lines. Recorded only.
8. **Duplicate headings** in 36d3c4 and afeb67: fixed in 3a7416d.

## [orchestrator] 2026-12-08 21:06 UTC · decision
CI green on Ubuntu and Windows for a6eb9b3 (PR #152): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok. macOS is nightly only, as before. The H1 hardware test was not re-run after 3a7416d (two ResetEvent calls at open time only) because machine A was busy with 3c5627's sims; the orchestrator re-runs H1 on Sonic Studio when A is free and files a story if it fails.

## [orchestrator] 2026-12-08 21:13 UTC · hardware-report
H1 re-run by the orchestrator after 3a7416d (e96666 head b40be86, 2026-12-08), LANMIXER_HW_DAC="Sonic Studio": wasapi_hw_dac_by_name_renders_silence passed; period_frames 480, init "IAudioClient at the default period (480; minimum 128 refused: it consumed 63855 frames/s at 48000 Hz)", 500 calls, mean interval 10.002 ms against 10.000 ms. No device setting changed; the test writes silence to the named endpoint only.
