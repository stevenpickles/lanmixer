---
title: "Hardware check of the e96666 period check on A's USB DAC (minimum 336) and one open line on C"
status: "done"
rank: 710
tags: ["epic:m2-windows", "hw:win-c", "model:sonnet"]
blocked_by: ["e96666"]
assignee: "opus-worker"
created_at: "2026-12-08T20:34:24Z"
updated_at: "2026-12-14T21:10:06Z"
---
## Found by

Gate 1 of e96666 (2026-12-08). e96666 adds a consumption check to the server's WASAPI playback open: a stream opened below the engine's default period is measured for 200 ms, and an endpoint that takes frames more than 10 % too fast is reopened at the default period. On A it could be run only on Sonic Studio (minimum 128, faulty) and Realtek (minimum = default = 480, never checked). A's USB DAC ("Mesh Card", minimum 336, default 480) was not connected that day; S1 (`f69926`) measured it healthy at 336 (wake interval p99 7.3 ms).

State on 2026-12-13 (Gate 1): the DAC is connected to A, shown as "Speakers (Mesh Card)", and is A's default render endpoint (engine period minimum 336, default 480). The human step "connect the DAC" is done. 36d3c4 moved the Mesh Card half of its loopback check here (acceptance 4).

## Requirements

Hardware run only. **No code change**: the PR changes `docs/SPEC.md` and `.skald/` only. If a run shows a defect, file a story with the numbers and stop (Requirements 6).

The A part is run by one worker in one exclusive slot on A, together with 3e2d19 (Repeat the c59652 wake-log run on A's USB DAC): this story's A part first (about 15 min), then 3e2d19's pilot and run. The whole slot is 105 min; the plan is in 3e2d19, Requirements 2. The C part (Requirements 5) is a later step and does not block the PR.

### 1. Standing constraints (the user's approval of 2026-12-13, recorded in the Gate 1 decision note)

- The device is named in full, `Speakers (Mesh Card)`, in every config and environment variable. No change to any device, default endpoint, format, network, firewall, service or Defender setting. No unplug, no PnP cycle, nothing that raises a UAC prompt.
- Level: the hardware tests render digital silence. The server run uses a mock client at `level_dbfs = -60.0` and `master_gain_db = -60.0`, about **-120 dBFS** at the endpoint (the c59652 method; inaudible, below one 16-bit step). The fill and counter checks do not need an audible level; the -40 dBFS of the first version of this story is withdrawn.
- Every server gets a scratch `state_dir` under the session scratchpad (`afeb67\`); nothing reads or writes `%LOCALAPPDATA%\lanmixer`. Every process started is stopped by its own pid (Ctrl-Break through `c59652\ctrlbreak.ps1`, else kill by pid), and a check by pid at the end finds none left.
- The loopback tests capture whatever plays on the Mesh Card at that moment (it is A's default endpoint). They count frames only and store nothing.
- Nothing starts on A before the orchestrator's GO for the slot.

### 2. Before the slot (no device opened)

- One release build of the code on this branch (it is `origin/dev` plus story and SPEC edits; record `git merge-base HEAD origin/dev` as the code commit): `cargo build --release --locked -p lanmixer` and `cargo test -p lanmixer-audio --release --locked --lib --no-run`. 3e2d19 uses the same `lanmixer.exe`.
- Configs and a short run script in `afeb67\` of the scratchpad, modelled on `c59652\run.ps1` (`Start-Lm`, `Stop-Own`) and `c59652\s1.toml` / `c997.toml`: server on 127.0.0.1, control 56101, audio 56100, `api_bind = "127.0.0.1:56102"`, `mdns_enabled = false`, `dscp_ef = false`, `output_backend = "wasapi"`, `output_device = "Speakers (Mesh Card)"`, `master_gain_db = -60.0`, scratch `state_dir`; one mock client, 997 Hz, `level_dbfs = -60.0`, `drift_ppm = 100.0`. Check both with `--validate-config`.

### 3. A, step 1: read-only listing and the hardware tests (about 3 min)

- `lanmixer --list-devices` (read-only), saved to a file: "Speakers (Mesh Card)" present with engine period minimum 336 and default 480; note which endpoint is the default. If the Mesh Card is absent or its minimum is not 336: stop, do nothing else, report.
- Playback, `LANMIXER_HW_DAC="Speakers (Mesh Card)"`:
  `cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture --test-threads=1 wasapi_hw_dac_by_name_renders_silence wasapi_hw_wake_trace_writes_a_log wasapi_hw_per_wake_path_does_not_allocate`
- Loopback, `LANMIXER_HW_LOOPBACK="Speakers (Mesh Card)"`:
  `cargo test -p lanmixer-audio --release --locked --lib -- --ignored --nocapture --test-threads=1 wasapi_hw_loopback`
- The tests are named one by one so that no test opens "default" (`wasapi_hw_default_endpoint_renders_silence` and `wasapi_hw_device_watch_registers` are not run: the approval is for the Mesh Card by name).

### 4. A, step 2: server runs (about 5 min)

- Run 1 (60 s of telemetry after the client is admitted): the server with `LANMIXER_WAKE_LOG=<scratch>\afeb67\run1\wake.log`, then the mock client. Stop the client, then the server.
- Runs 2 and 3: the server alone for 5 s each, for the open duration.
- Open duration, as in e96666 H3: from the run script's "started" line (logged when `Start-Process` returned) to the time stamp of the `output device opened` line, for each of the three runs.
- Measured rate at 336: a passing check logs no rate (only a refused period is logged, `wasapi_core::open_checked`), so the rate comes from run 1's wake log: the sum of `frames` after the first record divided by the time from the first to the last `t_wake_ns` (or the least-squares rate that `c59652\analyze.py` prints). Also report from that log: wake interval p50 / p99 / max, padding at wake (median, min, max), wakes with `frames` other than 336, timeouts, `# dropped`.

### 5. C, in the combined C session of 2026-12-14 (Gate 1 of that day; the SPEC PR is merged and does not wait for it)

Every endpoint on C has minimum = default = 480, so no consumption check may run there. The line comes from the first client start of the session (phase D0 of the session plan in 315a83, "Session plan"); nothing is run for this story alone.

- Build on C: `e280ac2` (`origin/dev`), `cargo build --release --locked`. The C agent first saves `target\release\lanmixer.exe --list-devices --config C:\lanmixer-smoke\hw-1214\client-c.toml` (read-only): the default render endpoint (marked `*`) with engine period minimum 480 and default 480. `client-c.toml` names that endpoint in full as `capture_device`, with `capture_mode = "loopback"`.
- The command on C, in PowerShell from the root of the clone (the process is hidden, stderr goes to the log, and it is stopped later by its pid with Ctrl-Break):

  ```powershell
  $env:NO_COLOR = '1'
  $p = Start-Process -FilePath .\target\release\lanmixer.exe -ArgumentList '--config','C:\lanmixer-smoke\hw-1214\client-c.toml' -WindowStyle Hidden -PassThru -RedirectStandardError C:\lanmixer-smoke\hw-1214\d0\client.log -RedirectStandardOutput C:\lanmixer-smoke\hw-1214\d0\client.out
  $p.Id
  ```

  and, after the session has ended:

  ```powershell
  Select-String -Path C:\lanmixer-smoke\hw-1214\d0\client.log -Pattern 'capture opened|consumed audio too fast|WARN|ERROR'
  ```

- Expected: exactly one `capture opened (WASAPI loopback with silent keepalive)` line, with `capture_block_frames=480`, `keepalive_period_frames=480` and a `keepalive_init` that names no refused period; no `loopback keepalive: the endpoint consumed audio too fast` WARN anywhere in the log.
- The C agent sends the matching lines as text. C has no access to this repository's Skald state, so the A-side agent pastes the lines into a note on this story (with C's device listing line and the commit), ticks acceptance 8, and the story is closed with a story-file-only commit on the session branch.
- If the line shows another keepalive period, or the WARN appears: record the lines, file a story (`epic:m2-windows`, `model:opus`, no release tag), leave acceptance 8 unticked, and go on with the session (the other stories do not depend on it).

### 6. Outcomes and limits

- If the DAC falls back to the default period (the `output device consumed audio too fast at its smaller period` WARN, or `init` naming a refused period), if the rate of Requirements 4 is outside the acceptance bound, or if a hardware test fails: record the lines and numbers in a note, file a story (`epic:m2-windows`, `model:opus`, no release tag) with them, **do not fix here**, and tell the orchestrator before 3e2d19's pilot starts (its run needs the DAC at 336).
- The 2026-12-08 orchestrator note (another client holding the engine at a small period may make the fallback stream run fast too) is **not checked here**: the fallback is taken only on an endpoint that fails the check, and the Mesh Card is expected to pass. It stays a stated limit (SPEC §6.2 "Limits of the keepalive check"); see the Gate 1 decision note.
- SPEC edits (acceptance 5). §6.1 "Measured engine periods": one bullet directly after the Sonic Studio bullet (before the Realtek bullet; 3e2d19 adds its own after the Realtek bullet, so the two PRs do not touch the same lines): "Speakers (Mesh Card) on A (story `afeb67`)" with the check result (passes at 336, no fallback), the measured rate, the three open durations, and the buffer size. In the "Consumption check at open" bullet the "about 0.2 s longer" stays as it is unless the measurement contradicts it; then give the measured value. §6.2: replace both "not yet measured, afeb67" notes with the measured loopback packet size and keepalive open duration on A's DAC with the check.

## Acceptance

- [x] A, listing: `--list-devices` output saved before and after the A part; both show "Speakers (Mesh Card)" with engine period minimum 336 and default 480, and the same default endpoint (no setting changed).
- [x] A, playback tests: `wasapi_hw_dac_by_name_renders_silence`, `wasapi_hw_wake_trace_writes_a_log` and `wasapi_hw_per_wake_path_does_not_allocate` pass with `LANMIXER_HW_DAC="Speakers (Mesh Card)"`; the printed `OpenInfo` has `period_frames: 336` and an `init` of "IAudioClient3 at the minimum period (336)" with no refused period; the wake trace test reports 136 to 150 records per second and no `# dropped`. Output in a note.
- [x] A, server runs: in all three runs the open line has `device=Speakers (Mesh Card)`, `period_frames=336` and `init=IAudioClient3 at the minimum period (336)`, and no `consumed audio too fast` WARN follows; the three open durations are recorded and each is below 1.0 s.
- [x] A, run 1 (60 s, one mock client at -60 dBFS, master -60 dB): `underrun`, `rebuffers`, `reacquires` and `render_faults` are 0, `state=streaming`, and `|fill_ms − target_ms|` ≤ 1.0 on every telemetry line from 15 s after the first `state=streaming` line; the wake log has no `# dropped`, and its measured rate is within 47,900 to 48,100 frames/s. Hardware report (docs/hw-report-template.md) in a note, with the wake interval and padding numbers of Requirements 4.
- [x] A, loopback on the DAC (moved from 36d3c4 H2): the three `wasapi_hw_loopback*` tests pass with `LANMIXER_HW_LOOPBACK="Speakers (Mesh Card)"`, with `period_frames: 336`, `keepalive.period_frames: 336`, `keepalive.refused_period: None`; the open duration printed by `wasapi_hw_loopback_open_and_drop_without_start` is recorded.
- [x] SPEC §6.1 has the Mesh Card bullet of Requirements 6 (check result, measured rate at 336, open durations) and §6.2 has the measured values in place of both "not yet measured, afeb67" notes; `git diff --stat origin/dev...HEAD` shows only `docs/SPEC.md` and `.skald/`; CI green.
- [x] Hygiene note: every server logged a `state_dir` under the scratchpad (the `burst memory` line); the pids started and the check that none is left; no setting was changed.
- [x] C (the 2026-12-14 C session, build `e280ac2`; ticked by the A-side agent from the lines C's agent sends): the log of the first client start has exactly one `capture opened (WASAPI loopback with silent keepalive)` line, with `keepalive_period_frames=480`, on C's default render endpoint named in full (engine period minimum 480 and default 480 in the saved `--list-devices` output), and no `consumed audio too fast` WARN. The lines are in a note.

How the A worker leaves the story: items 1 to 7 ticked (or a story filed per Requirements 6), a handoff note that says "A part done; acceptance 8 waits for C", and the story moved to Review for Gate 2 of the SPEC PR (the warning about one unchecked item is expected). After the merge the orchestrator does **not** move it to Done: it moves it back to Ready and removes the `hw:win-a` tag, so it shows as a C-only item. At the C session the C agent sends the lines as text, the A-side agent records them in a note and ticks item 8 (Requirements 5, rewritten at Gate 1 on 2026-12-14), and the story is closed with a story-file-only commit.

## [orchestrator] 2026-12-08 20:58 UTC · decision
From e96666's Gate 2 (finding 5): if another client holds the engine at the small period, the fallback `IAudioClient::Initialize` stream may also run fast, giving `DeviceRate` on every 1 s retry until that client leaves. It is unmeasured; check it here if a device and a holding client are available.

## [fable] 2026-12-13 14:48 UTC · decision
Gate 1 (Fable), 2026-12-13. Verdict: APPROVED WITH CHANGES; Requirements and Acceptance are rewritten. No split and no new story. Not tagged for a release.

1. **Approval recorded.** The user approved on 2026-12-13 (through the orchestrator) that an agent runs the A parts of afeb67 and 3e2d19 on "Speakers (Mesh Card)" with near-silent output and no device setting change. The Mesh Card is connected, is A's default render endpoint, minimum period 336. The human step "connect the DAC" is done.
2. **Level: about -120 dBFS, not -40.** The server run uses a mock client at -60 dBFS and master gain -60 dB (the c59652 method). The fill and counter checks do not depend on level (no silence gate). The hardware tests render digital silence.
3. **Tests are named one by one.** The old command (`... wasapi_hw`) also runs `wasapi_hw_default_endpoint_renders_silence` and `wasapi_hw_device_watch_registers`, which open "default". The approval is for the Mesh Card by name, so those two are left out; the three DAC tests and the three loopback tests are run with the full device name.
4. **"Measured rate at 336" comes from the wake log.** Checked in the code: a passing consumption check logs no rate (only a refused period carries `consumed_fps`). So run 1 of the server sets `LANMIXER_WAKE_LOG` and the rate is frames written over time from that log; bound 47,900 to 48,100 frames/s (0.2 %; the check's own bound is 10 %). No code change to log the passing rate: not needed for this check.
5. **Open duration** is defined as in e96666 H3 (the script's "started" line to the `output device opened` line), three opens, each below 1.0 s; expected about 0.3 s (0.06 to 0.08 s on Realtek plus the 0.2 s window). For loopback it is the time printed by `wasapi_hw_loopback_open_and_drop_without_start`.
6. **The 2026-12-08 note** (a client holding the engine at a small period may make the fallback stream run fast) is not checked here. The fallback runs only on an endpoint that fails the check; the Mesh Card measured healthy at 336, so there is nothing to observe on it. It would need Sonic Studio and a holding client, which is outside the approval. It stays a stated limit in SPEC 6.2; no story filed. The orchestrator may file one if Sonic Studio runs are wanted.
7. **One worker, one slot.** The A part here takes the first 15 min of a 105 min exclusive slot shared with 3e2d19 (plan in 3e2d19, Requirements 2). If the DAC does not open at 336 without fallback, the worker stops before 3e2d19's pilot.
8. **C item stays open.** Acceptance 8 is for the next C session. The A worker ticks 1 to 7, hands off and moves to Review; after the SPEC PR merges the orchestrator moves the story back to Ready and removes `hw:win-a` instead of closing it; the C agent ticks 8 and the story closes with a story-only commit.
9. **SPEC placement.** This story's Mesh Card bullet in 6.1 goes before the Realtek bullet, 3e2d19's after it, so the two PRs do not conflict.
10. The loopback tests capture what plays on the Mesh Card (the default endpoint) and keep only counts; noted in Requirements 1.

## [opus-worker] 2026-12-13 15:04 UTC
Slot GO: the orchestrator gave the GO for the shared afeb67 + 3e2d19 exclusive slot on A at 2026-12-13T14:52:41Z (UTC, when the worker received it). The A part of this story ran first, from 14:52:41Z to 14:54:56Z.

## [opus-worker] 2026-12-13 15:04 UTC
A part: hardware tests and listing (2026-12-13, release build of code commit `af80256` = `origin/dev`, `--test-threads=1`, tests named one by one, no test opened "default").

**Listing before (14:52:41Z, `lanmixer --list-devices`, read-only):** `* Speakers (Mesh Card)` (the `*` marks the default endpoint), 48000 Hz 2 ch f32, engine period default 480, fundamental 1, min 336, max 480. Also `Speakers (Realtek(R) Audio)` (480 only). The listing after the slot is in the hygiene note.

**Playback, `LANMIXER_HW_DAC="Speakers (Mesh Card)"`** (14:52:47Z to 14:53:03Z): 3 passed, 0 failed, 14.56 s.
- All three opens: `name: "Speakers (Mesh Card)"`, `is_default: true`, 48000 Hz 2 ch, `period_frames: 336`, `buffer_frames: 738`, `init: "IAudioClient3 at the minimum period (336)"`, `mmcss: Ok(())`, `refused_period: None`.
- `wasapi_hw_dac_by_name_renders_silence`: ok; 715 calls, 240,240 frames, mean interval 7.006 ms (period 7.000 ms).
- `wasapi_hw_wake_trace_writes_a_log`: ok; `wake_log: Some(Ok(()))`, header `# open ... device="Speakers (Mesh Card)" fs=48000 period_frames=336 buffer_frames=738`; 715 records over 4.998 s, 142.86 per second (nominal 142.86), 0 timeouts, no `# dropped`.
- `wasapi_hw_per_wake_path_does_not_allocate`: ok.

**Loopback, `LANMIXER_HW_LOOPBACK="Speakers (Mesh Card)"`** (14:53:07Z to 14:53:31Z): 3 passed, 0 failed, 23.18 s.
- `wasapi_hw_loopback_keeps_delivering_and_reopens`: ok. Capture `period_frames: 336`, `buffer_frames: 4800`; keepalive `period_frames: 336`, `buffer_frames: 738`, `init: "IAudioClient3 at the minimum period (336)"`, `refused_period: None`. 2,858 calls, 960,288 frames in 20.006 s, all 2,858 packets period-sized (336), max gap 8.001 ms, 1 discontinuity (the first packet; the test asserts it is flagged), stop 12.16 ms, 142 to 143 packets per second.
- `wasapi_hw_loopback_open_and_drop_without_start`: ok, **opened in 222.2 ms** (loopback open with the keepalive check).
- `wasapi_hw_loopback_per_wake_path_does_not_allocate`: ok (keepalive 336, `refused_period: None`); 100,800 frames in 320 blocks over 300 wakes.
- These tests captured whatever played on the Mesh Card; they count frames only and stored nothing.

Raw output: `scratchpad\afeb67\hw-playback.txt`, `hw-loopback.txt`, `list-before.txt`.

## [opus-worker] 2026-12-13 15:04 UTC
Hardware report, server runs (A part, Requirements 4).

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro, build 10.0.26300.10253
Audio device:           Speakers (Mesh Card), USB DAC, A's default render endpoint
Audio format:           48000 Hz, 2 ch, 32-bit float (WAVE_FORMAT_EXTENSIBLE, mask 0x3); IAudioClient3 at period 336, buffer 738
lanmixer commit:        af80256 (git merge-base HEAD origin/dev), release build
Commands run:           scratchpad\afeb67\run.ps1 -Bin <worktree>\target\release\lanmixer.exe
                        run 1: lanmixer --config s1.toml (LANMIXER_WAKE_LOG=afeb67\run1\wake.log), then
                               lanmixer --config c997.toml (mock, 997 Hz, -60 dBFS, +100 ppm); master_gain_db -60
                               (about -120 dBFS at the DAC); 61 s after admission; client stopped, then server
                        runs 2, 3: the server alone for 5 s each
Duration:               run 1: 63.7 s (14:53:36Z to 14:54:40Z); runs 2 and 3: 6 s each

Telemetry (run 1, 62 telemetry lines with the client)
  Underruns:            0
  Overruns:             0
  Buffer fill:          fill 22.99 to 24.79 ms; |fill_ms - target_ms| <= 0.010 ms on every line from 15 s after the first state=streaming line (46 lines)
  Target and holds:     target_ms 23.62..24.75; setpoint_ms 23.62..24.75; burst_ms max 11.52; target_capped never
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0; render_faults 0; state=streaming on every line
  Restarts:             0
  Trim (ppm):           delta_ppm final +88.5, range +86.1..+91.8 from 15 s (client +100 ppm)
  Added latency:        not measured (not in scope)

Verdict:                PASS
```

**Open lines** (all three identical apart from the time): `output device opened (WASAPI shared mode) device=Speakers (Mesh Card) default=true fs_out=48000 channels=2 period_frames=336 buffer_frames=738 mix_format=32-bit float, 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3) init=IAudioClient3 at the minimum period (336) mmcss=ok`. No WARN or ERROR in any of the three server logs (no `consumed audio too fast`).

**Open durations** (run script's "started" line, logged when `Start-Process` returned, to the `output device opened` time stamp): run 1 **0.264 s**, run 2 **0.258 s**, run 3 **0.256 s**; each below 1.0 s, as expected (0.06 to 0.08 s on Realtek plus the 0.2 s window). "About 0.2 s longer" in SPEC §6.1 stands.

**Run 1 wake log** (`afeb67\run1\wake.log`): one stream, header `device="Speakers (Mesh Card)" fs=48000 period_frames=336 buffer_frames=738`; 9,097 records over 63.670 s = 142.86 per second; no `# dropped` line.
- Measured rate at 336: **48,001.5 frames/s** (sum of `frames` after the first record over first to last `t_wake_ns`); least squares 48,000.6 frames/s. Inside 47,900 to 48,100.
- Wake interval p50 / p99 / max: 6999.8 / 7062.0 / 7415.6 µs; no wake at or above 1.5 periods (10.5 ms); timeouts 0.
- Padding at wake: median 402, min 402, max 738. The only record with padding other than 402 is the first (padding 738, the prefilled buffer, `frames` 0); it is also the only record with `frames` other than 336.
- Wake to write released: p99 37.2 µs, max 98.6 µs.

**Check result:** the consumption check passes at 336 on the Mesh Card; no fallback; nothing to file under Requirements 6.

State: every server used `state_dir` `scratchpad\afeb67\state` (burst memory lines: run 1 `no burst memory state file; starting empty path=...scratchpad/afeb67/state\burst-memory.toml`, runs 2 and 3 `burst memory loaded path=...scratchpad/afeb67/state\burst-memory.toml entries=1`).

The user was not asked to keep A silent during the slot; anything A played went through the device under test. It does not affect these checks (no silence gate; counters and fill only).

## [opus-worker] 2026-12-13 16:20 UTC
Hygiene (A part, 2026-12-13 14:52:41Z to 14:54:56Z, in the slot shared with 3e2d19).

- State: every server logged a `state_dir` under the scratchpad: run 1 `no burst memory state file; starting empty path=.../scratchpad/afeb67/state\burst-memory.toml`, runs 2 and 3 `burst memory loaded path=.../scratchpad/afeb67/state\burst-memory.toml entries=1`. Nothing touched `%LOCALAPPDATA%\lanmixer`.
- Processes: run 1 server pid 48236, client pid 37456, run 2 server 33300, run 3 server 42748, each stopped by its pid with Ctrl-Break (exit code 0). The run script's own check found 0 left at 14:54:56Z, and the check of all 76 pids of the slot at 16:16:01Z found none alive. The hardware tests were foreground `cargo test` runs that ended.
- `--list-devices` before (14:52:41Z) and after the slot (16:15:47Z): "Speakers (Mesh Card)" is the default in both, minimum 336, default 480, same id; Realtek unchanged. The only difference is a new endpoint, "DELL U3225QE (NVIDIA High Definition Audio)", that became active during the slot (a monitor's HDMI audio; not caused by the worker, not the default, not opened). Files `scratchpad\afeb67\list-before.txt`, `list-after.txt`.
- No device, default endpoint, format, network, firewall, service or Defender setting was changed; no unplug, PnP cycle or UAC prompt. Only the Mesh Card was opened, by its full name; `wasapi_hw_default_endpoint_renders_silence` and `wasapi_hw_device_watch_registers` were not run.
- The user was not asked to keep A silent during the slot.

## [opus-worker] 2026-12-13 16:20 UTC · handoff
A part done; acceptance 8 waits for C.

- Files changed: `docs/SPEC.md` only, plus `.skald/`. In §6.1, the Mesh Card bullet goes before the Realtek bullet (check passes at 336, no fallback; rate 48,001.5 frames/s, least squares 48,000.6; opens 0.264 / 0.258 / 0.256 s; buffer 738). In §6.2, both "not yet measured, afeb67" notes are replaced (loopback packets 336 frames with the check; loopback open with the keepalive check 0.22 s). "About 0.2 s longer" in the §6.1 consumption-check bullet stays: the measured opens are about 0.19 s longer than Realtek's. No code change.
- Code measured: `af80256` (= `origin/dev`), release build.
- Results: 3/3 playback tests and 3/3 loopback tests passed on "Speakers (Mesh Card)" (`period_frames: 336`, `init` "IAudioClient3 at the minimum period (336)", `refused_period: None`; wake trace 142.86 records/s, no drop; keepalive 336). All 3 server opens were at 336 with no WARN. Run 1: counters 0, `|fill − target|` ≤ 0.010 ms from 15 s, rate inside 47,900 to 48,100, wake p99 7.06 ms, padding 402.
- Acceptance 1 to 5 and 7 ticked. Acceptance 6 (SPEC done; `git diff --stat origin/dev...HEAD` shows only `docs/SPEC.md` and `.skald/`) waits for CI, since nothing is pushed. Acceptance 8 is the C item for the next C session; per the Gate 1 note the orchestrator moves this story back to Ready and removes `hw:win-a` after the merge.
- Related: in the same slot 3e2d19 found that this DAC slips one 48-frame USB packet every 12 to 15 min (story `66ca91`). The 64 s run 1 here had no slip. That does not change the period-check result.

## [opus-worker] 2026-12-13 16:29 UTC
Gate 2 (PR #174, APPROVE), non-blocking item fixed, 2026-12-13, text only: the SPEC §6.1 Mesh Card bullet now leads with the least-squares rate, **48,000.6 frames/s** (it agrees with 3e2d19's 48,000.59 between steps). The 48,001.5 of the report above comes from counting from the first wake: the first interval after the prefill was 5.84 ms (then 6.99 ms), which adds about 56 frames over 64 s; counted from the second record the rate is 48,000.6 as well. Both are inside the 47,900 to 48,100 bound, so acceptance 4 stands.

## [orchestrator] 2026-12-13 16:36 UTC · review
Gate 2 (Fable, PR #174): APPROVE after round 2. The reviewer recomputed every number from the raw logs; round 1's one finding (lead with the least-squares 48,000.6 frames/s) is fixed in 5521555. CI green (10 checks). The A part is done; per Gate 1 the story goes back to ready without `hw:win-a` and closes when acceptance 8 is recorded at the next C session.

## [fable] 2026-12-14 16:37 UTC · decision
Gate 1 (Fable), 2026-12-14, for acceptance 8 only (items 1 to 7 are done and merged). Verdict: APPROVED WITH CHANGES; Requirements 5 and acceptance 8 are rewritten. No split.

1. The line is taken from the first client start of today's combined C session (phase D0 of the plan in 315a83); nothing runs for this story alone.
2. The exact command on C is in Requirements 5: the client from the `e280ac2` release build with `client-c.toml` (loopback, C's default render endpoint named in full), stderr to `C:\lanmixer-smoke\hw-1214\d0\client.log`, then one `Select-String` for `capture opened|consumed audio too fast|WARN|ERROR`.
3. Acceptance 8 now also asks for `--list-devices` on C (read-only) showing minimum 480 and default 480 for that endpoint, so that "no check may run" is shown and not assumed, and for exactly one `capture opened` line.
4. C's agent cannot reach this repository's Skald state. It sends the lines as text; the A-side agent records the note and ticks the item. The earlier text had the C agent do both.
5. A different period or the WARN is recorded and filed as a story; it does not stop the session.

## [opus-worker] 2026-12-14 20:51 UTC
Acceptance 8 (C, 2026-12-14 combined session, phase D0, first client start). Build `e280ac2` on C (`git rev-parse --short HEAD` = e280ac2, `cargo build --release --locked` OK). Lines sent by C's agent as text:

C `--list-devices --config C:\lanmixer-smoke\hw-1214\client-c.toml` (17:18 UTC, read-only; list-after at 20:46 identical): render endpoints DELL U2720Q, DELL U3225QE, `* Speakers (3- SoundWire Speakers)` [default], Headphones (5- Shure MV7); all 48000 Hz 2 ch 32-bit float, engine period 480 (10.000 ms) default/fundamental/min/max.

`client-c.toml`: `capture_mode = "loopback"`, `capture_device = "Speakers (3- SoundWire Speakers)"`.

`Select-String` on `d0\client.log` (`capture opened|consumed audio too fast|WARN|ERROR` and more): exactly one `capture opened` line, no `consumed audio too fast`, no WARN, no ERROR:

```
2026-12-14T20:05:32.407074Z INFO lanmixer::client: capture opened (WASAPI loopback with silent keepalive) device=Speakers (3- SoundWire Speakers) default=false fs_in=48000 channels=2 mix_format=32-bit float, 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3) downmix=false capture_block_frames=480 buffer_frames=4800 mmcss=ok keepalive_period_frames=480 keepalive_buffer_frames=1056 keepalive_init=IAudioClient3 at the minimum period (480) keepalive_mmcss=ok
2026-12-14T20:05:32.425014Z INFO lanmixer::client::session: session started client_id=0 session_id=3074504362 udp_port=55100 server_sample_rate=48000 heartbeat_interval_ms=1000 sender_priority=ok capture_priority=none dscp_ef=on
2026-12-14T20:08:03.973052Z INFO lanmixer::client::session: session ended session_id=3074504362 datagrams_sent=151353 send_errors=0 dropped_frames=0 capture_faults=0 capture_reopens=0 capture_default_follows=0 capture_open_failures=0 format_updates=0
```

`keepalive_period_frames=480`, `capture_block_frames=480` and `keepalive_init` name no refused period; the client exited 0 after Ctrl-Break. Acceptance 8 is met.

One oddity, recorded and not filed: this D0 line says `default=false`, while the two later client starts of the session (20:25:51 and 20:38:06, phase L of 315a83) log `default=true` for the same endpoint. The listings before (17:18) and after (20:46) both mark it as the default. C changed no setting. Whether the default endpoint was briefly another one at 20:05 is not known. It does not affect the keepalive result: the endpoint was opened by name.

## [orchestrator] 2026-12-14 21:09 UTC · review
Gate 2 APPROVE (Fable, PR #179). Item 8 met from C's first client start on e280ac2 (lines in the note). All acceptance items now ticked. The D0 default=false vs later default=true oddity is in triage story d5de59.
