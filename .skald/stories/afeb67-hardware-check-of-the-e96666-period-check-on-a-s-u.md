---
title: "Hardware check of the e96666 period check on A's USB DAC (minimum 336) and one open line on C"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet"]
blocked_by: ["e96666"]
assignee: "opus-worker"
created_at: "2026-12-08T20:34:24Z"
updated_at: "2026-12-13T14:49:47Z"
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

### 5. C, at the next session there (a later step; the PR does not wait for it)

Every endpoint on C has minimum = default = 480, so no check may run. Record the client's `capture opened (WASAPI loopback with silent keepalive)` line of one run (or the selftest's open line): `keepalive_period_frames=480`, and no `loopback keepalive: the endpoint consumed audio too fast` WARN after it.

### 6. Outcomes and limits

- If the DAC falls back to the default period (the `output device consumed audio too fast at its smaller period` WARN, or `init` naming a refused period), if the rate of Requirements 4 is outside the acceptance bound, or if a hardware test fails: record the lines and numbers in a note, file a story (`epic:m2-windows`, `model:opus`, no release tag) with them, **do not fix here**, and tell the orchestrator before 3e2d19's pilot starts (its run needs the DAC at 336).
- The 2026-12-08 orchestrator note (another client holding the engine at a small period may make the fallback stream run fast too) is **not checked here**: the fallback is taken only on an endpoint that fails the check, and the Mesh Card is expected to pass. It stays a stated limit (SPEC §6.2 "Limits of the keepalive check"); see the Gate 1 decision note.
- SPEC edits (acceptance 5). §6.1 "Measured engine periods": one bullet directly after the Sonic Studio bullet (before the Realtek bullet; 3e2d19 adds its own after the Realtek bullet, so the two PRs do not touch the same lines): "Speakers (Mesh Card) on A (story `afeb67`)" with the check result (passes at 336, no fallback), the measured rate, the three open durations, and the buffer size. In the "Consumption check at open" bullet the "about 0.2 s longer" stays as it is unless the measurement contradicts it; then give the measured value. §6.2: replace both "not yet measured, afeb67" notes with the measured loopback packet size and keepalive open duration on A's DAC with the check.

## Acceptance

- [ ] A, listing: `--list-devices` output saved before and after the A part; both show "Speakers (Mesh Card)" with engine period minimum 336 and default 480, and the same default endpoint (no setting changed).
- [ ] A, playback tests: `wasapi_hw_dac_by_name_renders_silence`, `wasapi_hw_wake_trace_writes_a_log` and `wasapi_hw_per_wake_path_does_not_allocate` pass with `LANMIXER_HW_DAC="Speakers (Mesh Card)"`; the printed `OpenInfo` has `period_frames: 336` and an `init` of "IAudioClient3 at the minimum period (336)" with no refused period; the wake trace test reports 136 to 150 records per second and no `# dropped`. Output in a note.
- [ ] A, server runs: in all three runs the open line has `device=Speakers (Mesh Card)`, `period_frames=336` and `init=IAudioClient3 at the minimum period (336)`, and no `consumed audio too fast` WARN follows; the three open durations are recorded and each is below 1.0 s.
- [ ] A, run 1 (60 s, one mock client at -60 dBFS, master -60 dB): `underrun`, `rebuffers`, `reacquires` and `render_faults` are 0, `state=streaming`, and `|fill_ms − target_ms|` ≤ 1.0 on every telemetry line from 15 s after the first `state=streaming` line; the wake log has no `# dropped`, and its measured rate is within 47,900 to 48,100 frames/s. Hardware report (docs/hw-report-template.md) in a note, with the wake interval and padding numbers of Requirements 4.
- [ ] A, loopback on the DAC (moved from 36d3c4 H2): the three `wasapi_hw_loopback*` tests pass with `LANMIXER_HW_LOOPBACK="Speakers (Mesh Card)"`, with `period_frames: 336`, `keepalive.period_frames: 336`, `keepalive.refused_period: None`; the open duration printed by `wasapi_hw_loopback_open_and_drop_without_start` is recorded.
- [ ] SPEC §6.1 has the Mesh Card bullet of Requirements 6 (check result, measured rate at 336, open durations) and §6.2 has the measured values in place of both "not yet measured, afeb67" notes; `git diff --stat origin/dev...HEAD` shows only `docs/SPEC.md` and `.skald/`; CI green.
- [ ] Hygiene note: every server logged a `state_dir` under the scratchpad (the `burst memory` line); the pids started and the check that none is left; no setting was changed.
- [ ] C (next C session; does not block the PR and is not ticked by the A worker): one `capture opened` line recorded with `keepalive_period_frames=480` and no `consumed audio too fast` WARN.

How the A worker leaves the story: items 1 to 7 ticked (or a story filed per Requirements 6), a handoff note that says "A part done; acceptance 8 waits for C", and the story moved to Review for Gate 2 of the SPEC PR (the warning about one unchecked item is expected). After the merge the orchestrator does **not** move it to Done: it moves it back to Ready and removes the `hw:win-a` tag, so it shows as a C-only item. The agent of the next C session records the line in a note, ticks item 8, and the story is closed with a story-file-only commit.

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
