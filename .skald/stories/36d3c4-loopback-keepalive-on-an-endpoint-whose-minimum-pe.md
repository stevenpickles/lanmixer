---
title: "Loopback keepalive on an endpoint whose minimum period over-consumes (Sonic Studio): measure, then reuse the e96666 period check"
status: "done"
rank: 380
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["e96666"]
assignee: "opus-worker"
created_at: "2026-12-08T20:34:23Z"
updated_at: "2026-12-09T01:30:43Z"
---
## Found by

Gate 1 of e96666 (2026-12-08). On A, "Speakers (Sonic Studio Virtual Mixer)" advertises a minimum engine period of 128 frames, and a render stream opened at that period has frames taken at 64,000 per second (a 128-frame packet every 2 ms) while the endpoint plays at 48 kHz (S1 probe, 10 s: +333,333 ppm against the wake time, `IAudioClock::GetPosition` −28 ppm). At the default period (480) the same endpoint is at −1 ppm. e96666 adds a consumption check and a default-period fallback to the server's playback open only.

The loopback capture's silent keepalive (`crates/lanmixer-audio/src/win_capture.rs`, thread `lanmixer-wasapi-keepalive`) opens its render stream through the same `init_shared_event`, at the minimum period (SPEC §6.2), and the loopback packet size follows the keepalive's period. What a client captures from such an endpoint is not measured: the packets may arrive at 128 frames per 2 ms (64,000 frames/s on a 48 kHz stream), which the packetizer and the server's arrival DLL (±1000 ppm) cannot carry.

## Requirements

Rewritten at Gate 1 (2026-12-08, fable) against dev 904d94d, which has e96666's playback check and 95f520's default follow. The "measure, then decide" form is cut: the capture is known to run fast (the 95f520 H1 note below: fill runaway to 912 ms in 5 s, `lost` 4858 in 25.7 s; e96666 measured the render side at 64,000 frames/s). Only the exact rate is open (63,800 or 71,800 frames/s by the datagram estimate), and it does not change the fix. One direct measurement is kept as the "before" number.

1. **Direct measurement before any code change** (A, agent-run, about 25 s; opens a silent render stream and a loopback on the named endpoint, changes no default and no device setting, starts no server). On the branch base:
   `LANMIXER_HW_LOOPBACK="Sonic Studio" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_loopback_keeps_delivering_and_reopens`
   (the variable is `LANMIXER_HW_LOOPBACK`, `win_capture.rs` tests; `LANMIXER_HW_DAC` is the playback tests'). The test counts the frames the callback received in 20 s and prints `opened: ...` and `calls N, frames N (...), period-sized N, ...` before its assertions. Expected: it fails at "About real time" (`frames` within 5 % of 960,000). Record both printed lines and the frames per second (`frames / 20`) in a hardware note. **Stop rule:** if the test passes (the capture is within 5 % of 48 kHz), write a `--kind blocker` note with the output and change no code; the premise is then wrong and Gate 1 is repeated.
2. **The keepalive opens through e96666's check.** In `crates/lanmixer-audio/src/win_capture.rs`, `open_keepalive` opens its render stream with `wasapi_core::open_checked` through a `PeriodOpener` implementation for the keepalive:
   * `open_chain`: today's open (`init_shared_event(&device, 0, &accept_any)`, `SetEventHandle`, `GetService`, `GetBufferSize`, the `AUDCLNT_BUFFERFLAGS_SILENT` prefill).
   * `open_default`: `win_common::init_default_period` with `InitPath::DefaultAfterFast`, then the same finish.
   * `period`: from `SharedStream` (`period_frames`, `default_frames`, `InitPath::Minimum`) and the mix format's rate.
   * `measure`: the sequence of requirement 3, with `KeepaliveDevice` (silent frames, no sample written) as the device.
   The bound and window are `PERIOD_CHECK_FAST` (+10 %) and `PERIOD_CHECK_WINDOW_NS` (200 ms) as they are; no new constant. MMCSS is registered on the keepalive thread before the open (as `win_playback::open_stream` does), so the check wakes as the loop will. The check runs on the keepalive thread before `Start(keepalive)` and before `ready` is sent; the capture thread initializes the loopback only after that, as now, so `OpenInfo::period_frames` (the engine period read with the keepalive running) is the period in use. `render_wake`, `run_render_loop` and `run_capture_loop` are not changed.
3. **No second copy.** Reused as they are: `open_checked`, `measure_consumption`, `Consumption::is_fast`, `Refused`, `StreamPeriod`, `PeriodOpener`, `InitPath::DefaultAfterFast`, `init_default_period`. The start/measure/stop sequence now in `win_playback.rs` `Opener::measure` (event reset, `Start`, `measure_consumption`, `Stop` even after a failed wake, event reset, `Reset`, prefill; the resets are e96666 Gate 2 finding 1) moves into one `pub(crate)` function in `win_common.rs` that both openers call, with the device and the prefill supplied by the caller. Playback behaviour must not change.
4. **Reporting.**
   * `KeepaliveInfo` gets `pub refused_period: Option<RefusedPeriod>` (the existing `win_playback::RefusedPeriod`, not a new type; `KeepaliveInfo` is `#[non_exhaustive]`). `KeepaliveInfo::init` then reads as the playback's, for example `IAudioClient at the default period (480; minimum 128 refused: it consumed 64000 frames/s at 48000 Hz)`.
   * `crates/lanmixer/src/client/mod.rs` `open_loopback`: after the `capture opened` line, when `keepalive.refused_period` is set, one WARN with the device, `refused_period_frames`, `refused_minimum`, `consumed_fps`, `fs_in` and `keepalive_period_frames` (the server's line in `server/runtime.rs` is the model). It is logged at every open that takes the fallback (re-opens included).
   * When the default period runs fast too, `open_checked` returns `AudioError::DeviceRate` naming the endpoint by its friendly name (pass `endpoint.name` from `open_stream` to `Keepalive::start`; the keepalive has only the ID today). `Keepalive::start` keeps the variant: the error from `WasapiCapture::open` is `AudioError::DeviceRate` with the "silent keepalive render stream (SPEC §6.2) failed to open" prefix (today's `wrap` turns every error into `Io`; other errors stay as they are). Put the mapping in a function a unit test can call. The client retries it like any open error (SPEC §6.2, fc1f21: at once, 1 s, then every 5 s); no client change for that.
5. **Real-time rules** (PLAN §6 item 11): the check runs at open, before the keepalive loop and before the capture callback exists; nothing is added to a per-wake path.
6. **SPEC and docs.**
   * §6.2 "Silent render keepalive" bullet: the keepalive opens with the §6.1 period chain and consumption check (minimum period; the default period when the minimum, or the locked period, runs fast; the capture open fails when the default runs fast too and is retried as a capture open error); loopback packets follow the period the keepalive ends at; the open takes about 0.2 s longer on an endpoint whose minimum is below its default (A's DAC, 336) and about 0.4 s when the fallback is taken, re-opens and default follows included.
   * §6.2 "Measured loopback behaviour": Sonic Studio on A, before (requirement 1's rate at 128 frames, and the 95f520 H1 server-side numbers) and after (H2, H3 below).
   * §6.2 limits: the check judges the keepalive's render stream, not the captured rate; it runs only at open; another application's stream holding the engine at a fast period is not cured by it.
   * Appendix B.1 rows `PERIOD_CHECK_WINDOW` and `PERIOD_CHECK_FAST`: say they apply to the keepalive too (story `36d3c4`). §6.1's Sonic Studio note: a pointer to §6.2.
   * `win_capture.rs` module docs (the keepalive paragraph and the `KeepaliveInfo` field docs), `win_playback.rs` `RefusedPeriod` doc (used by both).
   * A `## Changelog` section in this story (user-visible: loopback capture of such an endpoint now streams at the right rate).

Out of scope: a check on the capture side (measuring loopback frames), remembering a refused period between opens, C (every endpoint on C has minimum = default = 480, so nothing is measured there and no C step is needed).

## Acceptance

Code and tests (CI):

- [x] `open_keepalive` opens through `wasapi_core::open_checked`; in non-test code `open_checked(` has exactly two callers (`win_playback.rs`, `win_capture.rs`) and `measure_consumption(` exactly one, the shared function in `win_common.rs` (shown by `grep -n` output in the handoff note).
- [x] The existing unit tests pass unchanged: `period_check_passes_at_the_nominal_rate`, `period_check_flags_128_frames_every_2_ms`, `period_check_bound_is_ten_percent`, `period_check_ignores_the_first_wake_and_a_slow_device`, `open_falls_back_to_the_default_period_when_the_minimum_runs_fast`, `open_fails_when_the_default_period_runs_fast_too`, `a_stream_at_the_default_period_or_above_is_not_checked`, `default_after_fast_init_path_text`, `event_reset_clears_a_pending_signal`.
- [x] New unit test `keepalive_open_error_keeps_device_rate` (`win_capture.rs`): a `DeviceRate` from the keepalive open stays `AudioError::DeviceRate`, its text has the keepalive prefix and the original text; an `Os` error still becomes the `Io` text as before.
- [x] `KeepaliveInfo::refused_period` exists with type `Option<RefusedPeriod>` (the `win_playback` type); the client's WARN is in `open_loopback` with the fields of requirement 4.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked` pass; CI green on Ubuntu and Windows.
- [x] SPEC §6.2 (keepalive bullet, measured note, limits), Appendix B.1 rows, §6.1 pointer, module docs and the `## Changelog` section are updated as requirement 6 says.

Hardware on A (agent-run; names the endpoint directly, changes no default and no device setting; outputs in a `hardware report` note with the commit):

- [x] H0 (before the change): requirement 1's run on the branch base; the `opened:` and `calls ...` lines and the frames per second are recorded. It fails at "About real time" (else the stop rule applies).
- [x] H1: `LANMIXER_HW_LOOPBACK="Sonic Studio" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_loopback` passes (all three tests). In `wasapi_hw_loopback_keeps_delivering_and_reopens`: `period_frames: 480`, `keepalive.period_frames: 480`, `keepalive.refused_period` = `Some` with `period_frames: 128`, `minimum: true` and `consumed_fps` between 57,600 and 70,400; `frames` within 5 % of 960,000 (the test's own assertion).
- [x] H2 (Realtek half): once with `LANMIXER_HW_LOOPBACK="Realtek"` (480 = default, not checked): passes with `refused_period: None`.
- [ ] H2 (Mesh Card half, moved to afeb67 by the Gate 2 decision; the DAC is not connected to A): the same command with `LANMIXER_HW_LOOPBACK="Mesh Card"` (minimum 336 below default 480: checked, passes): all three pass, `keepalive.period_frames: 336`, `keepalive.refused_period: None`, `period_frames: 336`. And once with `LANMIXER_HW_LOOPBACK="Realtek"` (480 = default, not checked): passes with `refused_period: None`.
- [x] H3: 60 s end to end. Server: `output_backend = "wav"`, `bind_ip = "127.0.0.1"`, ports other than the defaults, `mdns_enabled = false`, a scratch `state_dir` (never `%LOCALAPPDATA%\lanmixer`; the `burst memory` log line shows the path). Client: `capture_mode = "loopback"`, `capture_device = "Sonic Studio"`, `packet_duration_ms = 1.0`. (`hw-95f520/server.toml` and `client-b.toml` in the session scratchpad are the model.) The client's open line has `capture_block_frames=480`, `keepalive_period_frames=480` and `keepalive_init` naming the refused 128 and its rate, followed by the WARN. In the server's telemetry rows from 15 s after the client's open line to the end: `state=streaming`, `lost`, `late`, `overrun`, `underrun`, `rebuffers`, `restarts` and `timeline_reset` do not increase, `|fill_ms − target_ms|` ≤ 0.5 ms, `|delta_ppm|` ≤ 100. Client datagrams per second over the run are 1,000 ± 1 % (the server's received count or the client's sent count over its session time).
- [x] H4 (the shared function did not change playback): `LANMIXER_HW_DAC="Sonic Studio" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_dac_by_name_renders_silence` passes with `period_frames: 480` and `refused_period` 128, as in e96666 H1.
- [x] H5: the time from the client's process start to its `capture opened` line on Sonic Studio is below 1.5 s (3 runs, recorded).

## Changelog

Loopback capture of an endpoint that consumes audio too fast at its smallest period (such as Sonic Studio Virtual Mixer) now streams at the right rate: the client's silent keepalive measures its stream when it opens and falls back to the endpoint's default period, with a warning in the client log.

## [opus-worker] 2026-12-08 21:45 UTC
Measured during 95f520 H1 (hw:win-a, 2026-12-08, commit d41cada, release; orchestrator-run under the human's Q1 answer on 95f520). A loopback client with `capture_device = "default"` followed the default to Speakers (Sonic Studio Virtual Mixer) and captured it for 25.7 s (21:42:32.511Z to 21:42:58.196Z); server on the WAV backend at 48 kHz, 1 ms packets, nothing playing (keepalive silence only).

* Open line: capture_block_frames=128, buffer_frames=4800, keepalive_period_frames=128, keepalive_buffer_frames=280, keepalive_init=IAudioClient3 (the keepalive at the endpoint's minimum period).
* Captured rate, estimated: the client sent 90,917 datagrams in its 78.17 s session; the 52.47 s on Realtek at 1,000 datagrams/s (arm b measured 999.8/s) leave about 38,450 datagrams in the 25.7 s leg, 1,496/s; a 128-frame block splits into 3 datagrams at 1 ms (48+48+32), so about 63,800 frames/s, +33 % over 48 kHz. This matches e96666's render-side 64,000 frames/s at 128 frames: the loopback delivers what the over-consuming render engine consumes.
* Server slot (one row per second): fill rose 44.5 -> 98.8 -> 150 -> 422 -> 686 -> 912 ms in the first 5 s, then swung between -1334 and +912 ms for the rest of the leg; lost 0 -> 79 -> 847 -> ... -> 4858 at the end; late 0; underrun 0; delta_ppm -23 .. +32 (the loop cannot absorb +33 %).
* Back on Realtek (480 frames) the slot was Streaming at 44.5 ms within 1.3 s, no underrun in the last 15 s.
Logs: session scratchpad `hw-95f520/h1a-client.log`, `h1a-server.log`.

## [orchestrator] 2026-12-08 21:51 UTC · decision
From 95f520's Gate 2 (finding 6): the 63,800 frames/s estimate for the loopback on Sonic Studio at 128 frames assumes 3 datagrams per 128-frame block (48+48+32). With plain 48-frame datagrams the same count (about 1,496/s) would be about 71,800 frames/s. Measure the capture rate directly here. Also during that leg the server counted rebuffers 0 to 3 and restarts 0 to 5 (h1a-server.log).

## [fable] 2026-12-09 00:57 UTC · decision
Gate 1 (2026-12-08, dev 904d94d): APPROVE with the Requirements and Acceptance rewritten. No split, no question for the human. One PR, A only; C is not needed (every endpoint on C has minimum = default = 480, so the check never runs there).

Decisions:
* D1. The "measure, then either close or fix" form is cut to one direct measurement plus the fix. The 95f520 H1 note already shows the capture is unusable at 128 frames (fill to 912 ms in 5 s, `lost` 4858 in 25.7 s) and e96666 measured the render side at 64,000 frames/s; the only open number is the exact rate (63,800 or 71,800 frames/s by datagram count, the orchestrator's note), and both are far above the +10 % bound and lead to the same fix. The "runs at nominal rate, no code change" branch is replaced by a stop rule (blocker note, no code) if the measurement contradicts the premise. The pre-fix 60 s client run is dropped: 95f520 H1 is that run.
* D2. The direct measurement is the existing hardware test `wasapi_hw_loopback_keeps_delivering_and_reopens`, which counts the frames the capture callback receives in 20 s and prints them before asserting ±5 % of real time. It is expected to fail on the base and pass after the fix, so the same instrument gives before and after. The story text named the wrong variable: the loopback tests read `LANMIXER_HW_LOOPBACK`, not `LANMIXER_HW_DAC`.
* D3. "No second copy" is made checkable: `open_checked` gets its second caller, and the Start/measure/Stop/Reset sequence of `win_playback` `Opener::measure` (with the event resets of e96666 Gate 2 finding 1) moves to one shared function in `win_common.rs` instead of being copied for the keepalive. Because that touches the playback open, e96666's H1 playback test on Sonic Studio is re-run (H4).
* D4. `KeepaliveInfo::refused_period` reuses `win_playback::RefusedPeriod`; the client logs one WARN per open that takes the fallback, modelled on the server's.
* D5. When the default period runs fast too, the capture open fails with `AudioError::DeviceRate` (variant kept through `Keepalive::start`, which today flattens every keepalive error to `Io`) and the client's ordinary re-open schedule retries it. Streaming at a wrong rate is worse than no stream.
* D6. The keepalive's `PeriodOpener` is COM code and is not unit-tested with a fake; the generic order is already covered by e96666's fake-opener tests, which must pass unchanged. The keepalive's use of it is verified by the caller count and by H1 to H3 on hardware. The original "unit tests cover the keepalive's use of the check with the fake device" is replaced by that and by one unit test of the error mapping.
* D7. End-to-end bounds (H3) come from the Realtek control leg of 95f520 H1 arm b (fill within 0.03 ms of target, `delta_ppm` 2 to 12, all counters still): `|fill − target|` ≤ 0.5 ms and `|delta_ppm|` ≤ 100 from 15 s, counters not increasing. The earlier "`delta_ppm` within ±30 of the capture clock's offset" had no measured reference.
* D8. Known limit, recorded in SPEC and not solved here: the check judges the keepalive's own render stream at open. If another application holds the endpoint's engine at a fast period, the default-period stream may measure fast (the open fails and is retried) or may not; no evidence of such a case exists, so no story is filed.
* D9. Cost accepted: each loopback open on an endpoint whose minimum is below its default (A's DAC at 336 included) takes about 0.2 s longer, 0.4 s with the fallback; this also applies to 95f520's default-follow re-opens. `OPEN_TIMEOUT` (10 s) is unaffected.

Machine effects of the hardware steps, for the orchestrator: silent shared-mode render streams and loopback captures on "Sonic Studio", "Mesh Card" and "Realtek" by name (nothing audible, no default or setting changed); one local server on the WAV backend with scratch `state_dir` and non-default ports. H2 on "Mesh Card" lowers that endpoint's shared engine period to 336 for about 30 s (and about 10 s after), which does not interrupt audio playing on it.

## [opus-worker] 2026-12-09 01:00 UTC
H0 (A, 2026-12-09, branch base 72da1cd = dev 904d94d + Gate 1/claim; before any code change). Command:
`LANMIXER_HW_LOOPBACK="Sonic Studio" cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture wasapi_hw_loopback_keeps_delivering_and_reopens`

Printed (abridged `opened:` debug output):
`opened: name "Speakers (Sonic Studio Virtual Mixer)", 32-bit float 48000 Hz 2 ch, period_frames: 128, buffer_frames: 4800, keepalive: KeepaliveInfo { period_frames: 128, buffer_frames: 280, init: "IAudioClient3 at the minimum period (128)", mmcss: Ok }`
`calls 10001, frames 1280128 (26.669 s), period-sized 10001, max gap 3.667 ms, discontinuities 1, stop 11.2668ms, per second [501, 500, 500, 500, 499, 501, 500, 500, 499, 501, 500, 499, 501, 500, 500, 500, 499, 501, 500, 499, 1, 0]`

Result: FAILED at "About real time" (`1280128 frames in 20 s at 48000 Hz`), as expected. Capture rate 1,280,128 / 20 = 64,006 frames/s (500 callbacks/s of 128 frames, +33.3 % over 48 kHz), matching e96666's render-side 64,000 and the 63,800 datagram estimate (3 datagrams per 128-frame block), not 71,800. Premise holds; stop rule not triggered. No default or device setting changed, no server started.

## [opus-worker] 2026-12-09 01:12 UTC
Hardware H1-H5 (A, 2026-12-09 01:09-01:12 UTC, commit 3cb58cd, release). Endpoints by name; no default or device setting changed. Logs: session scratchpad `hw-36d3c4/` (h1.log, h2-MeshCard.log, h2-Realtek.log, h4.log, h3-*/h5r*-* logs, analyze.py).

* H1 `LANMIXER_HW_LOOPBACK="Sonic Studio" ... wasapi_hw_loopback` (run with `--test-threads=1`; the tests share a mutex anyway): 3 passed. keeps_delivering_and_reopens: `period_frames: 480`, `keepalive.period_frames: 480`, `keepalive.init` "IAudioClient at the default period (480; minimum 128 refused: it consumed 63848 frames/s at 48000 Hz)", `refused_period: Some { period_frames: 128, minimum: true, consumed_fps: 63848 }`; `calls 2001, frames 960480 (20.010 s), period-sized 2001, max gap 11.793 ms`, 100 calls/s (H0 was 1,280,128 frames, 500 calls/s). per_wake_path: refused 128 at 63803 frames/s, period 480. open_and_drop: opened in 439.7 ms.
* H2 "Mesh Card": NOT PRESENT on A (`DeviceNotFound`; active render endpoints: "Speakers (Sonic Studio Virtual Mixer)", "Speakers (Realtek(R) Audio)"; also absent from Get-PnpDevice AudioEndpoint). Recorded, not a failure; the 336-checked-and-passes leg is not run. "Realtek": 3 passed, `init: "IAudioClient3 at the minimum period (480)"`, `refused_period: None`, period 480, 960,480 frames in 20 s, open_and_drop opened in 21.2 ms (not checked).
* H4 `LANMIXER_HW_DAC="Sonic Studio" ... wasapi_hw_dac_by_name_renders_silence`: passed, `period_frames: 480`, `refused_period: Some { 128, minimum: true, consumed_fps: 63864 }`, 501 calls, mean interval 10.000 ms.
* H3 60 s (server wav, 127.0.0.1, ports 55131/55130, mdns off, state_dir scratchpad `hw-36d3c4\state`; `burst memory` line shows that path; client loopback "Sonic Studio", 1 ms packets): open line `capture_block_frames=480 ... keepalive_period_frames=480 keepalive_buffer_frames=1056 keepalive_init=IAudioClient at the default period (480; minimum 128 refused: it consumed 63627 frames/s at 48000 Hz)`, then the WARN (`refused_period_frames=128 refused_minimum=true consumed_fps=63627 fs_in=48000 keepalive_period_frames=480`). Server telemetry from +15 s (46 rows): `state=streaming` throughout; lost, late, overrun, underrun, rebuffers, restarts, timeline_reset (and reacquires, render_faults) 0 and flat; max `|fill_ms − target_ms|` 0.040 ms; `delta_ppm` −6.2 to +5.2. Client `datagrams_sent=61503` over 61.514 s session = 999.8/s (−0.02 %). Clean goodbye, exit codes 0.
* H5 process start (the run script's "started client" line, logged after Start-Process returned; the client's first log line follows 40 ms later) to `capture opened`: 0.482, 0.484, 0.480 s (< 1.5 s). The open itself (device watch line to capture opened) 0.44 s. Refused rates in those opens: 63627, 63983, 63823.
* State dirs: `%LOCALAPPDATA%\lanmixer` did not exist before or after. Scratch `hw-36d3c4\state` empty before, `burst-memory.toml` (61 bytes) after. Only processes this run started were stopped (Ctrl-Break, exit 0).

## [opus-worker] 2026-12-09 01:13 UTC · handoff
Handoff (opus-worker). Commits 3cb58cd (code, SPEC, H0 note, Changelog) and the notes/ticks commit after it. Not pushed.

Files changed:
* crates/lanmixer-audio/src/win_common.rs: new pub(crate) `check_consumption` (event reset, Start, measure_consumption, Stop even after a failed wake, event reset, Reset, caller's prefill) and `prefill_silence` (moved from win_playback).
* crates/lanmixer-audio/src/win_playback.rs: `Opener::measure` calls `check_consumption`; `RefusedPeriod` doc names both users; module docs.
* crates/lanmixer-audio/src/win_capture.rs: `KeepaliveOpener` (PeriodOpener: open_chain = init_shared_event + finish, open_default = init_default_period with InitPath::DefaultAfterFast, period from SharedStream, measure = check_consumption with KeepaliveDevice); `open_keepalive(id, name)` registers MMCSS first and calls `open_checked`; `KeepaliveInfo::refused_period: Option<RefusedPeriod>`; `Keepalive::start(id, name, fault)`; `keepalive_open_error` keeps DeviceRate (other errors Io as before); KeepaliveDevice holds client/render/event refs. render_wake / run_render_loop / run_capture_loop untouched.
* crates/lanmixer/src/client/mod.rs: WARN after `capture opened` when `keepalive.refused_period` is set (device, refused_period_frames, refused_minimum, consumed_fps, fs_in, keepalive_period_frames).
* docs/SPEC.md: §6.2 keepalive bullet, limits bullet, Sonic Studio before/after measured note; §6.1 pointer; B.1 PERIOD_CHECK_WINDOW/FAST rows.

Acceptance 1, non-test callers (grep -rn over crates, doc comments and the wasapi_core period_check_tests module at lines 2786+ excluded):
```
./lanmixer-audio/src/win_capture.rs:682:    let (s, refused) = open_checked(&mut opener, name)?;
./lanmixer-audio/src/win_common.rs:694:    let measured = measure_consumption(device, params, &mut now, PERIOD_CHECK_WINDOW_NS);
./lanmixer-audio/src/win_playback.rs:618:    let (s, refused) = open_checked(&mut opener, &endpoint.name)?;
```

Tests: new `keepalive_open_error_keeps_device_rate`; the nine named existing tests pass unchanged. Local (Windows, A): cargo fmt --all --check, cargo clippy --workspace --all-targets --locked -D warnings, cargo test --workspace --locked (all ok), RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps: green.

Hardware (numbers in the H0 and H1-H5 notes): H0 64,006 frames/s on the base (fails, premise holds). H1 3/3 pass, 960,480 frames in 20 s, refused 128 at 63,848. H2 Realtek pass, refused None; Mesh Card not present on A. H3 60 s: all counters 0, |fill−target| ≤ 0.040 ms, delta_ppm −6.2..+5.2, 999.8 datagrams/s. H4 pass (refused 128 at 63,864, period 480). H5 0.482/0.484/0.480 s.

Unmet / for the orchestrator:
* Acceptance 5: CI on Ubuntu and Windows not run (not pushed). Linux build not compiled locally; all changes are in cfg(windows) modules or the cfg(windows) `open_loopback`.
* Acceptance 9: the Mesh Card leg could not run (endpoint absent on A today); the Realtek leg passes. So a keepalive whose minimum is below its default and passes the check (the 336 case) is not exercised on hardware in this story; the fake-opener unit test `period_check_passes_at_the_nominal_rate` and e96666's tests cover that branch of open_checked. Decide whether to accept or run it when the Mesh Card is connected.
* Small text change: the prefill error call names are now the shared "IAudioRenderClient::GetBuffer(prefill)" for the keepalive too (were "(keepalive prefill)").

## [orchestrator] 2026-12-09 01:22 UTC · review
Gate 2 (Fable, PR #156 at fe3e99d): APPROVE, no blocking findings. Every H1 to H5 number matches the logs in the hardware folder; CI green on all 10 checks.

Decision (orchestrator): acceptance H2 is split. The Realtek half is met. The Mesh Card half moves to afeb67 (same DAC, same session, needs the same connection); an acceptance item is added there. Orchestrator fixes from the non-blocking findings: SPEC §6.2 marks the DAC's 336-frame packet and the 0.2 s cost as not yet measured with the check (afeb67) and gives the measured 0.44 s fallback open; the `PeriodOpener` doc names the keepalive as the second real implementor. To triage: H0 had no raw log kept in the hardware folder (the figure is self-consistent with H1's refused rates; future before-runs keep their log), and SPEC §6.2 still says "an `IAudioClient3` render stream" where after the fallback it is `IAudioClient`.

## [orchestrator] 2026-12-09 01:30 UTC
CI green on e24feed (all 10 checks, Ubuntu and Windows). The H2 Mesh Card half stays unticked here by decision; it is now an acceptance item on afeb67.
