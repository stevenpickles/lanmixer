---
title: "Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)"
status: "done"
rank: 630
tags: ["epic:m2-windows", "hw:win-a", "model:sonnet"]
blocked_by: ["c59652"]
assignee: "opus-worker"
created_at: "2026-12-13T00:24:08Z"
updated_at: "2026-12-13T16:37:54Z"
---
## Found by

Gate 1 of c59652 (Investigate common-mode fill excursions on WASAPI output (both slots at once)), 2026-12-12. The original event (2026-12-05: both slots stepped by about -0.5 ms of fill, trim swung about -100 / +60 ppm at the slew limit, no counter moved) was on "Speakers (Mesh Card)", A's USB DAC, at the 336-frame IAudioClient3 period with A's own music on the same device. The DAC was not connected to A then, so c59652 ran on "Speakers (Realtek(R) Audio)" (period 480 only) and left one candidate cause open: something specific to the DAC, its USB path or the 336-frame period (H4 there).

Result of c59652 (merged, PR #171): **not reproduced on Realtek**. R1 (75 min: 35 quiet, 30 with a second server opening and closing the endpoint every 30 s, 10 at 100 % CPU) had 450,350 wakes, none dropped, no late wake (interval max 11.76 ms against 15 ms), no render line step (envelope range 0.17 ms), no common-mode event; the largest loop response to a stream starting or stopping was 0.03 ms and 8 ppm. H1, H2 and H3 were not observed; H4 is open and is this story.

State on 2026-12-13 (Gate 1): the DAC is connected to A, shown as "Speakers (Mesh Card)", and is A's default render endpoint (engine period minimum 336, default 480). The human step "connect the DAC" is done.

## Requirements

Hardware run only. **No code change**: the PR changes `docs/SPEC.md` and `.skald/` only. The wake log (`LANMIXER_WAKE_LOG`, SPEC §6.1) is merged. The method, the analysis definitions and the verdict rules are those of c59652 (Investigate common-mode fill excursions on WASAPI output (both slots at once)), Requirements 3 and 4; read them and its notes first. Only the differences are written here.

### 1. Standing constraints (the user's approval of 2026-12-13, recorded in the Gate 1 decision note)

- The device is named in full, `Speakers (Mesh Card)`. No change to any device, default endpoint, format, network, firewall, service or Defender setting. No unplug, no PnP cycle, nothing that raises a UAC prompt.
- Level: mock clients at `level_dbfs = -60.0`, both servers at `master_gain_db = -60.0`: about **-120 dBFS** at the DAC (inaudible, below one 16-bit step). S2 has no clients and renders silence.
- Every server gets a scratch `state_dir` under `3e2d19\` of the session scratchpad; nothing reads or writes `%LOCALAPPDATA%\lanmixer`. Every process started is stopped by its own pid (Ctrl-Break through `ctrlbreak.ps1`, else kill by pid), and a check by pid at the end finds none left.
- The approval covers one pilot and **one** 75 min run, including S2 and the 10 min of full CPU load in segment L. A second run needs a new slot and the orchestrator's word.
- Nothing starts on A before the orchestrator's GO for the slot.

### 2. One worker, one exclusive slot on A: 105 min

The same worker does the A part of afeb67 (Hardware check of the e96666 period check on A's USB DAC) first, then this story, in one slot in which no other agent builds, tests or runs anything on A (the `lane:a-load` stories included).

| Slot time (min) | What | Story |
| :--- | :--- | :--- |
| before the slot | Release build, scripts and configs prepared and validated; no device opened | both |
| 0 to 15 | `--list-devices`, the hardware tests on the Mesh Card, three server opens (one 60 s run) | afeb67 |
| 15 to 25 | Pilot (5 min) and its pass check | 3e2d19 |
| 25 to 102 | R1 (75 min) and the stop | 3e2d19 |
| 102 to 105 | `--list-devices` again, the pid check, "A FREE" reported to the orchestrator | both |

- The worker goes from one step to the next without a new go when every pass criterion of the step before is met. If afeb67's A part does not find the DAC at `period_frames=336` with no fallback, or the pilot fails: stop, free the slot, report.
- The analysis, the notes and the SPEC edits are done after the slot (they do not need a quiet machine).
- The binary is the one release build of afeb67's Requirements 2 (the code of `origin/dev`; record `git merge-base HEAD origin/dev` as the code commit).

### 3. Scripts (before the slot)

Copy `run.ps1`, `ctrlbreak.ps1`, `analyze.py` and the four configs from `c59652\` of the session scratchpad to a new directory `3e2d19\` (leave `c59652\` as it is; it is the evidence of that story). If the scratchpad was cleaned, rebuild them from c59652's Requirements 3 and 4. Changes:

- `s1.toml`, `s2.toml`: `output_device = "Speakers (Mesh Card)"`; `state_dir` under `3e2d19\state-s1` and `3e2d19\state-s2`. Ports, gains and the client configs stay (56101 / 56100 / 56102, 56201 / 56200 / 56202; 997 Hz at +100 ppm, 440 Hz at -100 ppm, -60 dBFS). Check each with `--validate-config`.
- `run.ps1`: the open-line check becomes `device=Speakers \(Mesh Card\)` **and** `period_frames=336`, else abort as it does now. Add one line to `events.txt` per S2 cycle with that S2's `output device opened` line (or its error). Nothing else changes: typeperf, S2 at every full minute of 35 to 64 for 30 s, one busy loop per logical processor from 65:00 to 75:00, stop by pid.
- `analyze.py`: it takes the period from the wake log's header, so late wake = 1.5 x 336 frames = **10.5 ms**; check that no 480, 15 ms or Realtek literal is left in what it prints or thresholds on (the reverse-join list uses a 15 ms literal: make it 1.5 periods). The other definitions (E1 0.25 ms, E2 25 ppm against the 60-line median, 90 s merge, line step 0.15 ms between 5 s medians, join window -10 s to +2 s, 40 s response window) are unchanged.
- Dry check without a device: run the changed `analyze.py` on `c59652\pilot` and confirm it reproduces that pilot's numbers (30265 records, 0 late wakes, 0 steps).

### 4. Pilot (5 min)

`run.ps1 -Mode pilot`: S1 with the wake log, C1, C2, two S2 cycles. Pass, all of:

- S1's open line: `device=Speakers (Mesh Card)`, `period_frames=336`, `init=IAudioClient3 at the minimum period (336)`, `mmcss=ok`, no `consumed audio too fast` WARN.
- Both slots `state=streaming` to the end; S1 logs no WARN or ERROR.
- Wake log: 136 to 150 records per second (nominal 142.86), no `# dropped`.
- Both S2 cycles open the endpoint while S1 runs. Record each S2 open line: at 336 the engine period is shared, and an S2 that gets `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` opens at the current period (SPEC §6.1); either is fine as long as it opens and S1's `period_frames` stays 336. If S2 cannot open at all, replace it by the ignored test `wasapi_hw_dac_by_name_renders_silence` with `LANMIXER_HW_DAC="Speakers (Mesh Card)"` in a loop (5 s of silence per run), and say so in a note.
- The analysis script runs end to end on the pilot directory.

A first attempt that dies of a script fault may be repeated once inside the 10 min; after that the pilot has failed.

### 5. Run R1 (75 min, one S1 process)

`run.ps1 -Mode r1`, segments as in c59652: Q 0 to 35 (nothing else), A 35 to 65 (S2 started at every full minute, stopped 30 s later: 30 starts, 30 stops), L 65 to 75 (one busy loop per logical processor, no S2). Record the code commit, t0 and the end in UTC, the S1 open line, and what is known about other audio on A (the Mesh Card is the default endpoint, so anything A plays goes through it; if the user said they played something, it is an uncontrolled other stream and is named in the report).

Abort at once (stop everything started, keep the files, note, free the slot) if: the open line names another device or another period; S1 logs an ERROR or loses the device; the wake log shows `# dropped` in the first 5 min; the orchestrator says stop. An aborted run is not restarted in this slot.

### 6. Analysis and verdicts

Exactly c59652's Requirements 4, per segment, with late wake = 10.5 ms. In addition report the frames written per wake (how many wakes differ from 336) and the padding at wake against the S1 probe's 402 frames.

- **A common-mode event occurs in Q or A** (it did not on Realtek in the same design): H4 is supported. Give the event with its join and the H1 / H2 / H3 verdict by c59652's rules (H1: a render line step of the same sign and at least half the size in the join window; H2: a late wake and no line step; H3: render side clean). An event only in L is reported apart, as on Realtek.
- **No event**: H4 not reproduced in 75 min on the DAC. Say for H1 and H2 whether the stimulus occurred (S2 transitions, late wakes, line steps, wakes with `frames` other than 336) and the loop's largest response in the 40 s after each. The 2026-12-05 event then stays an unexplained one-off; the limits are one run and a silent second stream instead of a music player.
- Stimulus without event (for example line steps or late wakes at 336 that the loop absorbs below the thresholds): report the counts and sizes; no story unless a size reaches TH-10 (0.5 ms of fill).

### 7. Decision and follow-up

One `--kind decision` note with one of:

- **Not reproduced on the Mesh Card**: no change; this closes the investigation of the 2026-12-05 event.
- **Reproduced, render side (H1 or H2)**: file a story (`epic:m2-windows`, `model:opus`, `hw:win-a`, no release tag; the orchestrator decides the release) with the event data, the cause and the proposed change. Do not fix here. Say in the note that a second run to confirm an event seen once needs a new slot.
- **Reproduced, render side clean (H3)**: no server change; file a story for arrival-side evidence only if the event exceeds TH-10 (0.5 ms).

SPEC §6.1 "Measured engine periods": one bullet after the Realtek bullet, "Speakers (Mesh Card) on A (story `3e2d19`, the wake log of a 75 min run)", with the same per-segment table as the Realtek one (wake interval p50 / p99 / max, late wakes at 10.5 ms, timeouts, wake to write released p99 / max, padding at wake), the frames per wake, the render line rate, envelope range and steps, and one sentence on the result. afeb67 adds its own bullet before the Realtek bullet; do not edit that one here. No threshold, constant or behaviour changes.

## Acceptance

- [x] Scripts: `3e2d19\` holds the changed `run.ps1`, configs and `analyze.py`; the changed `analyze.py` reproduces the c59652 pilot numbers (30265 records, 0 late wakes, 0 steps); all four configs pass `--validate-config`. Note written before the slot.
- [x] Pilot (5 min) passed on every criterion of Requirements 4 (`period_frames=336`, 136 to 150 records per second, no `# dropped`, both S2 cycles opened, no S1 WARN or ERROR); result and both S2 open lines in a note.
- [x] R1 (75 min, segments Q, A, L) completed on `Speakers (Mesh Card)` at `period_frames=336` and about -120 dBFS with the wake log, `# dropped` absent, no abort condition; hardware report note (docs/hw-report-template.md) with the code commit, UTC start and end, the S1 open line, record count, the 30 S2 open lines summarised, the per-segment tables and the host load per segment.
- [x] Analysis note: every common-mode event with its join, or "none" with the counts of S2 transitions, late wakes (≥ 10.5 ms), render line steps and wakes with `frames` other than 336, and the loop's largest response to them; a verdict for each of H1, H2, H3 and H4.
- [x] Decision note with one of the three outcomes of Requirements 7; any follow-up story filed and named in it.
- [x] SPEC §6.1 has the Mesh Card bullet and table of Requirements 7; `git diff --stat origin/dev...HEAD` shows only `docs/SPEC.md` and `.skald/`; CI green.
- [x] Hygiene note: `--list-devices` after the run equals the one before (same endpoints, same default, same periods); every server logged a `state_dir` under `3e2d19\` (the `burst memory` line); every pid started is gone; no setting was changed; "A FREE" reported.

## [fable] 2026-12-13 14:48 UTC · decision
Gate 1 (Fable), 2026-12-13. Verdict: APPROVED WITH CHANGES; the body is rewritten (the empty duplicate Requirements heading is gone). No split and no new story. Not tagged for a release. Blocker c59652 is done (PR #171).

1. **Approval recorded.** The user approved on 2026-12-13 (through the orchestrator) that an agent runs the A parts of 3e2d19 and afeb67 on "Speakers (Mesh Card)" with near-silent output (about -120 dBFS) and no device setting change. The Mesh Card is connected, is A's default render endpoint, minimum period 336. The human step is done. The story as approved contains S2 opening and closing the device for 30 min and 10 min of full CPU load (segment L); both are kept.
2. **c59652 result taken in.** Not reproduced on Realtek: 450,350 wakes, no late wake, no render line step, no event, response to a second stream at most 0.03 ms / 8 ppm. H4 (the DAC, USB, the 336-frame period) is the only open cause, and this run is its test.
3. **One pilot and one run.** c59652 allowed two runs; here the plan is one 5 min pilot and one 75 min R1. An aborted run is not restarted in the slot, and a confirming run needs a new slot.
4. **One worker, one exclusive slot of 105 min on A**: 15 min afeb67 A part, 10 min pilot and check, 77 min R1 and stop, 3 min closing checks. The build and script preparation are before the slot; the analysis and SPEC edits after it. The worker moves from step to step without a new go when every pass criterion is met; the orchestrator gives one GO for the slot and keeps other agents (the `lane:a-load` stories too) off A.
5. **Scripts are reused, in a copy.** `c59652\run.ps1` has the Realtek name in its abort check; the copy in `3e2d19\` checks for `Speakers (Mesh Card)` and `period_frames=336`. `analyze.py` reads the period from the wake log header; its one 15 ms literal (the reverse join) becomes 1.5 periods = 10.5 ms. The copy must reproduce the c59652 pilot numbers before the slot.
6. **Numbers at 336**: 142.86 wakes per second (pilot bound 136 to 150), late wake 10.5 ms, buffer 738, padding at wake 402 in the S1 probe. The wake log ring (8192 records, drained every 100 ms) has room.
7. **S2 at a shared 336 period.** S2 uses the same open path, so it should also open at 336; if it gets the locked-period path it opens at the current period. Either is accepted; the S2 open lines are recorded. Fallback if S2 cannot open: the `wasapi_hw_dac_by_name_renders_silence` loop, as in c59652.
8. **Verdict rule for H4** added: a common-mode event in Q or A on the DAC supports H4 (none occurred on Realtek in the same design), with H1/H2/H3 by c59652's rules; none in 75 min closes the investigation as an unexplained one-off.
9. **SPEC 6.1** always gets a Mesh Card bullet and per-segment table (the old item was conditional on a difference from S1; a 75 min three-segment measurement is new data either way). It goes after the Realtek bullet; afeb67's goes before it.
10. **Other audio on A.** The Mesh Card is the default endpoint, so the user's own audio or a system sound is an uncontrolled other stream in this run. That is not a fault (the original event had A's music), but it has to be known: see the question.

## [fable] 2026-12-13 14:48 UTC · question
For the human (through the orchestrator), not blocking: the Mesh Card is A's default endpoint, so anything you play on A during the 105 min slot goes through the device under test. Either is fine for the run, but please say which: (a) you keep A silent for the slot, or (b) you play audio on A (then roughly when and what kind). With (b) the run is closer to the 2026-12-05 conditions, and the report names it as an uncontrolled second stream.

## [opus-worker] 2026-12-13 14:52 UTC
Scripts and configs, before the slot (2026-12-13; no device opened).

- Binary: one release build in the afeb67 worktree (`cargo build --release --locked -p lanmixer`), code commit `af80256` (`git merge-base HEAD origin/dev`, = `origin/dev`). Path: `scratchpad\wt\afeb67\target\release\lanmixer.exe`. The same build is used for both stories.
- `scratchpad\3e2d19\` holds copies of c59652's `run.ps1`, `ctrlbreak.ps1`, `analyze.py`, `s1.toml`, `s2.toml`, `c997.toml`, `c440.toml` (`c59652\` left as it is). Changes:
  - `s1.toml`, `s2.toml`: `output_device = "Speakers (Mesh Card)"`, `state_dir` under `3e2d19\state-s1` / `3e2d19\state-s2`. Ports, gains (-60 dB master) and the client configs (997 Hz +100 ppm, 440 Hz -100 ppm, -60 dBFS) unchanged.
  - `run.ps1`: the S1 open-line check requires `device=Speakers \(Mesh Card\)` and `period_frames=336`, else abort; each S2 cycle adds one `S2 open line (min N): ...` line to `events.txt` (the first `output device opened`, `output device failed` or ERROR line of that S2, colour codes stripped, or `none`). Nothing else changed.
  - `analyze.py`: the reverse-join list no longer filters late wakes with the 15 ms literal; the late list already holds only wakes at or above 1.5 periods, the period taken from the wake log header. It now also prints the late threshold (1.5 periods) it used. No other 480, 15 ms or Realtek literal is in what it prints or thresholds on (checked by grep); the other definitions are unchanged.
- Dry check: the changed `analyze.py` on `c59652\pilot` prints 30265 records, 0 dropped, 0 late wakes (threshold 15.00 ms there), 0 render line steps, 0 events; its output differs from the original script's only by the added threshold line.
- `--validate-config`: `ok` for all four 3e2d19 configs (and afeb67's `s1.toml`, `c997.toml`). Both `run.ps1` files parse with 0 errors.

## [opus-worker] 2026-12-13 15:04 UTC
Slot GO: the orchestrator gave the GO for the shared afeb67 + 3e2d19 exclusive slot on A at 2026-12-13T14:52:41Z (UTC, when the worker received it). afeb67's A part ran first (14:52:41Z to 14:54:56Z); this story's pilot started at 14:55:10Z.

## [opus-worker] 2026-12-13 15:04 UTC
Pilot (Requirements 4): **passed**. `run.ps1 -Mode pilot`, 2026-12-13 14:55:10Z to 15:00:18Z (t0 14:55:12.898Z), first attempt, release build of code `af80256` (the run script logs the branch head `a854f87`, the claim commit; same code).

- S1 open line: `output device opened (WASAPI shared mode) device=Speakers (Mesh Card) default=true fs_out=48000 channels=2 period_frames=336 buffer_frames=738 mix_format=32-bit float, 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3) init=IAudioClient3 at the minimum period (336) mmcss=ok`. No `consumed audio too fast` WARN; S1 logged no WARN or ERROR at all.
- Both slots `state=streaming` to the end; underrun, rebuffers, reacquires, restarts, render_faults, lost, late all 0.
- Wake log: 43,226 records, **142.86 per second** over 302.6 s, **no `# dropped`**; wake interval p50 / p99 / max 6999.6 / 7066.9 / 7679.8 µs, 0 late wakes (≥ 10.5 ms), 0 timeouts, padding 402 at every wake but the first (738, prefill), `frames` 336 at every wake but the first (0).
- S2 cycles: both opened while S1 ran, both at 336 (not the locked-period path), S1 stayed at 336:
  - min 2 (14:57:13Z): `output device opened (WASAPI shared mode) device=Speakers (Mesh Card) default=true ... period_frames=336 buffer_frames=738 ... init=IAudioClient3 at the minimum period (336) mmcss=ok`
  - min 3 (14:58:13Z): the same line.
- `analyze.py` ran end to end on `3e2d19\pilot` (output `3e2d19\pilot-analysis.txt`). Host load mean 3.8 %, max 32.9 %.
- Not a pass criterion, but recorded: the pilot already showed **one common-mode event**. At 14:56:54.878Z one wake came 6.01 ms after the previous one (1 ms early; padding still 402, `frames` 336), and the render line stepped **+0.977 ms** (largest candidate at 14:56:54.906Z), the first S2 start was 18 s later. From 14:56:55Z both slots' `fill_ms − setpoint_ms` went negative together (−0.82 / −0.79 ms at 14:57:03Z), then rang: +0.89 / +0.94 ms at 14:57:27Z, −0.51 / −0.53 at 14:57:51Z, +0.22 / +0.25 at 14:58:12Z, settled by 14:58:21Z. Trim ran at the slew rate (about 8 ppm/s) to about −120 ppm from its median on both slots. No counter moved. The reverse-join lines for the S2 start at 14:57:13Z (0.94 ms, 110 ppm) are this ringing, not an S2 response. The R1 analysis gives the verdict.

## [opus-worker] 2026-12-13 16:19 UTC
Hardware report, R1 (Requirements 5).

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro, build 10.0.26300.10253
Audio device:           Speakers (Mesh Card), USB DAC, A's default render endpoint
Audio format:           48000 Hz, 2 ch, 32-bit float (WAVE_FORMAT_EXTENSIBLE, mask 0x3); IAudioClient3 at period 336, buffer 738
lanmixer commit:        af80256 (git merge-base HEAD origin/dev), release build in the afeb67 worktree (its head a854f87 = af80256 + story files)
Commands run:           scratchpad\3e2d19\run.ps1 -Mode r1 -Bin <afeb67 worktree>\target\release\lanmixer.exe -Out scratchpad\3e2d19\r1
                        S1: lanmixer --config s1.toml (LANMIXER_WAKE_LOG=r1\wake.log), master -60 dB
                        C1: c997.toml (mock 997 Hz, -60 dBFS, +100 ppm); C2: c440.toml (mock 440 Hz, -60 dBFS, -100 ppm): about -120 dBFS at the DAC
                        S2: s2.toml (no clients, -60 dB) at every full minute 35..64 for 30 s; L: 32 busy loops (one per logical processor) 65:00..75:00
                        typeperf \Processor(_Total)\{% Processor Time, % DPC Time, % Interrupt Time} -si 1
Duration:               75 min: t0 2026-12-13T15:00:36.895Z (clients started) to 16:15:37Z; S1 started 15:00:34.802Z, stopped 16:15:38.221Z

Telemetry (both slots, all segments)
  Underruns:            0
  Overruns:             0
  Buffer fill:          |fill_ms - setpoint_ms| mean 0.031 to 0.069 ms per slot and segment, max 0.94 ms (in the events below)
  Target and holds:     slot 0 target 24.33..24.58 ms, slot 1 24.69 ms; setpoint = target; burst_ms max 12.67; target_capped never
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0; render_faults 0; lost 0; late 0
  Restarts:             0
  Trim (ppm):           slot 0 final +89.1 (client +100 ppm), slot 1 final -111.0 (client -100 ppm); excursions to about -120 ppm from the median in each event
  Added latency:        not measured (not in scope)

Verdict:                PASS as a run (no abort condition, no counter moved); the investigation result is in the analysis note
```

- **S1 open line:** `output device opened (WASAPI shared mode) device=Speakers (Mesh Card) default=true fs_out=48000 channels=2 period_frames=336 buffer_frames=738 mix_format=32-bit float, 48000 Hz, 2 channels, block align 8 (WAVE_FORMAT_EXTENSIBLE, channel mask 0x3) init=IAudioClient3 at the minimum period (336) mmcss=ok`. S1 logged no WARN or ERROR.
- **Wake log:** 643,311 records, 142.86 per second over 4503.1 s, **no `# dropped`** (none in the first 5 min, none at all).
- **S2:** 30 starts, 30 stops; all 30 S2 open lines identical apart from the time: `device=Speakers (Mesh Card) default=true ... period_frames=336 buffer_frames=738 ... init=IAudioClient3 at the minimum period (336) mmcss=ok` (the shared 336 period, not the locked-period path). No S2 logged a WARN or ERROR. S1 stayed at 336.
- The clients' only WARN lines are at the end (`server goodbye reason=Shutdown`, then `control connect failed`), from stopping S1 first, as in c59652.

Per segment (wake log; late = 1.5 periods = 10.5 ms):

| Segment | Wakes | Wake interval p50 / p99 / max (µs) | Late wakes (≥ 10.5 ms) | Timeouts | Wake to write released p99 / max (µs) | Padding at wake | Frames ≠ 336 | Host load mean / max % CPU, max % DPC, max % interrupt |
| :--- | --: | :--- | --: | --: | :--- | :--- | --: | :--- |
| Q (0-35 min, nothing else) | 300,004 | 6999.7 / 7070.5 / 8605.2 | 0 | 0 | 60.5 / 2202.0 | 402 at every wake | 0 | 3.5 / 45.0, 1.7, 1.0 |
| A (35-65, S2 every minute) | 257,147 | 6999.3 / 7121.2 / 9516.7 | 0 | 0 | 61.0 / 251.2 | 402 at every wake | 0 | 4.0 / 40.5, 0.7, 0.9 |
| L (65-75, 100 % CPU) | 85,715 | 6999.9 / 7129.5 / 9258.4 | 0 | 0 | 69.8 / 207.3 | 402 at every wake | 0 | 99.9 / 100.0, 0.7, 0.9 |

(445 records outside the segments, before t0 and after 75:00: the first record has padding 738 and frames 0, the prefill; all others 402 and 336.) The padding at wake equals the S1 probe's 402 frames.

Other audio on A: the Mesh Card is A's default endpoint, so anything A played went through the device under test. The user was told this and was **not asked to keep A silent**; whether anything played is not known. Nothing in the data shows a second stream: padding was 402 at every wake and no event is joined to anything but a render line step. During the slot a new render endpoint, "DELL U3225QE (NVIDIA High Definition Audio)", became active (it is in the listing after the run and not in the one before); the worker did not cause it.

Files: `scratchpad\3e2d19\r1\` (events.txt, s1.log, wake.log, load.csv, s2-*.log, c*.log), `r1-analysis.txt`, `r1-steps-detail.txt`, `r1-rates.txt`.

## [opus-worker] 2026-12-13 16:19 UTC
Analysis (Requirements 6; c59652 Requirements 4 with late wake = 10.5 ms; `analyze.py` output in `scratchpad\3e2d19\r1-analysis.txt`).

**Common-mode events: 6 in R1** (telemetry lines analysed 4,471, from 15:01:07Z), plus 1 in the pilot. **Every one is joined to a render line step, and every render line step gives one.**

| Onset (UTC) | Seg | Render line step in join window | Wake at the step | Peak fill − setpoint, slot 0 / 1 | First trough, slot 0 | Trim dev, slot 0 / 1 | Duration | S2 / late / load > 50 % in window |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | --: | :--- |
| 15:02:12.117 | Q | −1.000 ms at 15:02:13.215 (a +1 ms pulse: early wake 15:02:10.337, taken back 15:02:13.173) | 6.000 ms, then 7.996 ms | −0.48 / −0.49 ms | −0.48 at 15:02:13 | −104 / −107 ppm | 37 s | none / none / none |
| 15:14:49.118 | Q | −1.000 ms at 15:14:50.814 (pulse: early 15:14:47.202, back 15:14:50.822) | 6.008, then 8.010 ms | −0.56 / −0.56 | −0.56 at 15:14:51 | −102 / −101 | 36 s | none |
| 15:27:12.119 | Q | +0.993 ms at 15:27:10.439 | 5.973 ms | +0.94 / +0.90 | −0.83 at 15:27:18 | −120 / −124 | 90 s | none |
| 15:39:32.116 | A | +0.993 ms at 15:39:29.984 | 5.987 ms | +0.91 / +0.90 | −0.79 at 15:39:37 | −120 / −120 | 80 s | none (S2 stopped 15:39:07, next start 15:39:37) |
| 15:53:03.118 | A | +0.995 ms at 15:53:01.456 | 5.964 ms | +0.91 / +0.90 | −0.78 at 15:53:08 | −121 / −119 | 93 s | none (S2 start 15:52:37, stop 15:53:07) |
| 16:08:33.117 | L | +0.999 ms at 16:08:29.847 | 5.994 ms | +0.90 / +0.93 | −0.76 at 16:08:38 | −124 / −123 | 92 s | none / none / 100 % (all of L) |
| pilot 14:56:56.121 | P | +0.977 ms at 14:56:54.906 | 6.010 ms | +0.89 / +0.94 | −0.82 at 14:57:02 | −120 / −122 | 83 s | none |

- **Mechanism.** At each step one wake came 1 ms early (about 6.0 ms after the one before instead of 7.0 ms), with padding still 402 and 336 frames written: the endpoint took one extra USB packet (48 frames = 1.000 ms at 48 kHz) at once. The server's render reads the slots one packet early, so both slots' fill drops by about 1 ms together, and the tracking loop answers at the 8 ppm/s slew: a trough of about −0.8 ms, an overshoot of about +0.9 ms 30 s after the step, settled after 80 to 93 s. This is the designed §5.6.3 response to a fill step of about 1 ms (the SPEC model gives +106 / −74 ppm and 55 s to ±8 ppm for 0.9 ms). In two cases (15:02, 15:14) a late wake (8.0 ms) took the packet back 2.8 s and 3.6 s later; the fill moved only −0.48 / −0.56 ms, with an overshoot of +0.33 / +0.29 ms. The analysis script's step finder keeps the largest candidate per 5 s cluster, so it lists these as −1.000 ms; the start of each pulse is the +1 ms early wake. **The pulse shape matches the 2026-12-05 event** (both slots about −0.5 ms, trim about −100 / +60 ppm).
- **Steps:** +1 ms every 12.3 to 15.5 min (6 in 75 min of R1, 1 in the 5 min pilot), in Q, A and L alike. Between steps the render line ran at a steady 48,000.58 to 48,000.59 frames/s on QPC (+12.2 ppm; `r1-rates.txt`); the whole-run least-squares rate is 48,000.648 frames/s with an envelope range of 1.76 to 3.08 ms. The four lasting steps add 4 ms in 75 min (about 1 ms per 12.5 min, about 1.3 ppm), which looks like one packet slipped whenever two clocks that differ by about 1.3 ppm drift a packet apart. That is an interpretation, not a measurement of the driver.
- **No other stimulus mattered:** 0 late wakes (≥ 10.5 ms) in all 643,311 wakes (max interval 9.52 ms), 0 timeouts, 0 wakes with padding 0, 0 wakes with `frames` ≠ 336 (except the prefill). The 60 S2 transitions: largest response in the 40 s after each was 0.01 to 0.03 ms and 3 to 16 ppm, except where the window overlapped a step's event (15:39:07 to 15:40:37 and 15:52:36 to 15:54:07, the same 0.78 to 0.91 ms / 110 to 121 ppm as the events; no S2 transition lay in an event's join window of −10 s to +2 s). Full CPU load (L) changed nothing (max interval 9.26 ms, callback p99 69.8 µs).
- Single-slot excursion lines: 53, all within an event or the 90 s after it (one slot crosses 0.25 ms or 25 ppm a line before the other); none elsewhere.
- Counters: no underrun, overrun, rebuffer, reacquire, restart, render fault, lost or late on either slot.

**Verdicts**

- **H1 (render line step) — ruled in** for all 7 events: each has a render line step of 1 ms in its join window, at least the size of the fill step and in the direction that explains it (the endpoint took 48 frames early, so the fill dropped).
- **H2 (late wake, no line step) — ruled out:** no late wake at all on the DAC at 336.
- **H3 (render side clean) — ruled out:** the render side is not clean in any event window.
- **H4 (something specific to the DAC, its USB path or the 336-frame period) — supported:** events in Q, A and L on the Mesh Card; none on Realtek in the same design (c59652: 0 steps, 0 events in 75 min). The steps are a property of this endpoint (USB packet slips), not of a second stream or host load.
- The stimulus reaches TH-10 (peak |fill − setpoint| 0.94 ms > 0.5 ms) and TH-7 (trim −120 ppm), for 1.5 min every 12 to 15 min.

Limits: one run on one DAC. Whether it is the period (336), the USB path or this DAC's driver is not separated (a run at 480 on the same DAC would separate the period); a run to confirm needs a new slot.

## [opus-worker] 2026-12-13 16:19 UTC · decision
Decision (Requirements 7): **Reproduced, render side (H1).** The 2026-12-05 common-mode event is a render line step on "Speakers (Mesh Card)": the endpoint occasionally takes one extra USB packet (48 frames, 1 ms) at once, about every 12 to 15 min, sometimes taking it back after about 3 s. The tracking loop answers it as designed (§5.6.3 slewed response), so both slots' fill swing about −0.8 / +0.9 ms with the trim at about −120 ppm for 80 to 93 s (−0.5 ms and about −105 ppm for the short pulses, which is the 2026-12-05 shape). No underrun or other counter moved. Seen 7 times in 80 min (pilot and R1), in all segments, never on Realtek.

Filed **66ca91** (USB DAC render line slips one 48-frame packet every 12 to 15 min; tracking loop answers with a 1 ms fill transient): `epic:m2-windows`, `model:opus`, `hw:win-a`, no release tag (the orchestrator decides the release). It holds the event data, the cause and the options (accept and document; detect a render-side phase step and re-phase instead of slewing; a clock-model change). Nothing is fixed here.

The event was seen 7 times in this one run, so a confirming second run is not needed to establish it; any further run on the Mesh Card (for example at 480 to separate the period from the USB path, or to check a change from 66ca91) needs a new slot and the orchestrator's word.

No threshold, constant or behaviour changes in this story; SPEC §6.1 gets the Mesh Card measurement only.

## [opus-worker] 2026-12-13 16:19 UTC
Hygiene (slot of 2026-12-13, GO 14:52:41Z, "A FREE" sent at 16:16Z; shared with afeb67).

- `--list-devices` (read-only) before (14:52:41Z) and after (16:15:47Z): `Speakers (Mesh Card)` is the default (`*`) in both, 48000 Hz 2 ch f32, engine period default 480, fundamental 1, min 336, max 480, with the same id; `Speakers (Realtek(R) Audio)` the same in both (480 only). One difference: the list after the run also has `DELL U3225QE (NVIDIA High Definition Audio)` (480 only), an endpoint that became active during the slot (a monitor's HDMI audio; the worker did not cause it, it is not the default, and nothing opened it). Same endpoints otherwise, same default, same periods. Files `scratchpad\afeb67\list-before.txt`, `scratchpad\3e2d19\list-after.txt`.
- State: every server logged a `state_dir` under `3e2d19\`: pilot S1 `no burst memory state file; starting empty path=.../scratchpad/3e2d19/state-s1\burst-memory.toml`; R1 S1 `burst memory loaded path=.../scratchpad/3e2d19/state-s1\burst-memory.toml entries=2`; all 32 S2 instances (2 pilot, 30 R1) `.../scratchpad/3e2d19/state-s2\burst-memory.toml`. Nothing touched `%LOCALAPPDATA%\lanmixer`.
- Processes: 76 pids started across the slot (afeb67: 4 servers/clients; pilot: typeperf, S1, 2 clients, 2 S2; R1: typeperf, S1, 2 clients, 30 S2, 32 busy loops), each stopped by its own pid (Ctrl-Break helper, busy loops and typeperf by Kill). A check by pid at 16:16:01Z found **0 of 76 alive**. The `cargo test` hardware runs were foreground commands that ended.
- No device, default endpoint, format, network, firewall, service or Defender setting was changed; no unplug, PnP cycle or UAC prompt. Only the Mesh Card was opened, by name; no test opened "default".

## [opus-worker] 2026-12-13 16:19 UTC · handoff
Handoff (opus-worker). Hardware run done in the shared slot of 2026-12-13 (GO 14:52:41Z, A FREE 16:16Z); no abort.

- Files changed: `docs/SPEC.md` (§6.1 "Measured engine periods": the Mesh Card bullet and per-segment table after the Realtek bullet), `.skald/` (this story; new story `66ca91`). No code change. `git diff --stat origin/dev...HEAD`: only those two paths.
- Code commit measured: `af80256` (= `origin/dev`), one release build shared with afeb67.
- Pilot passed (period 336, 142.86 records/s, no drop, both S2 at 336, no S1 WARN/ERROR). R1 ran 75 min (t0 15:00:36.9Z) with 643,311 wakes, none dropped, 0 late wakes at 10.5 ms, 0 timeouts, padding 402 at every wake, 336 frames at every wake, 30/30 S2 opens at 336.
- **Result: reproduced, render side (H1); H4 supported.** 6 common-mode events in R1 (+1 in the pilot), each joined to a 1 ms (48-frame, one USB packet) render line step 12 to 15 min apart, in Q, A and L alike; fill about −0.8 / +0.9 ms, trim about −120 ppm, 80 to 93 s; no counter moved. Follow-up filed: `66ca91` (ready, `epic:m2-windows`, `model:opus`, `hw:win-a`, no release tag).
- Acceptance 1 to 5 and 7 ticked. **Acceptance 6** (SPEC bullet; diff only SPEC and `.skald/`; CI green): the SPEC part is done and the diff checked; CI has not run (not pushed), so it is left for Gate 2.
- Q1 (will A be silent): not answered by the user; they were told audio on A goes through the device under test and were not asked to keep A silent. The data show no second stream (padding 402 at every wake); recorded in the hardware report. Scripts and raw data: `scratchpad\3e2d19\`.

## [opus-worker] 2026-12-13 16:29 UTC
Correction after Gate 2 (PR #175, CHANGES REQUIRED), 2026-12-13. Text only, no new run. It corrects the analysis, decision and handoff notes above; those are left as written.

1. **No step was taken back.** All six R1 steps and the pilot step are lasting +1 ms steps. Against a 48,000.588 frames/s line the R1 phase is a staircase 7.1 → 8.1 → 9.1 → 10.1 → 11.1 → 12.1 → 13.1 ms (10 s medians; the reviewer's 7.11 → 8.10 → 9.11 → 10.13 → 11.09 → 12.10 → 13.09). The two I called "pulses" (15:02, 15:14) **toggled** before they held. At 15:02:10.337 +1 ms; 2.8 s later back; then toggling until 15:02:33.157 (115 wake intervals off 7 ms: 58 of about 6 ms, 57 of about 8 ms), +1 ms from then on. At 15:14:47.202 +1 ms; back after 3.6 s; +1 ms again from about +7.6 s; toggling until 15:15:09.853 (91 intervals: 46 early, 45 late). My check looked only ±6 s around the step and `analyze.py` keeps one candidate per 5 s cluster, which hid the return. So "four lasting steps add 4 ms" is wrong: **six lasting steps add 6 ms** in 75 min (about 1.3 ppm).
2. The smaller response at those two (−0.48 / −0.56 ms, about −105 ppm, about 37 s) comes from the step arriving twice and partly cancelling the ringing; it is not a separate "pulse" shape. "Matches the 2026-12-05 event" is weakened: that event is of the same kind; whether it was a toggling step is not known.
3. **Not the designed response.** The §5.6.3 model gives, for a 0.9 ms step, a raw fill trough of −0.49 ms, +106 / −74 ppm and 55 s to ±8 ppm. Measured for 1 ms at the render side: overshoot +0.90 to +0.94 ms, trim swings about 120–124 / 103–108 / 72–78 / 40–51 ppm, back within ±8 ppm 86 to 96 s after the step. 66ca91 now requires a `clock_sim` or model run of a 1.0 ms render-side step before option 1 (accept and document) can be chosen.
4. Other wording: a step is "a wake 1.00 ms early (5.96 to 6.01 ms) with padding unchanged", a step of "1 ms (48 frames, the size of one USB packet)", not "exactly one USB packet" or "took 48 frames at once". "Late wake" means ≥ 10.5 ms only; the 8 ms intervals are toggles. Spacing 12.3 to 15.5 min. The rate between steps was 48,000.58 to 48,000.59 frames/s in Q and A and 48,000.54 after the 16:08 step (last 7 min, full load). In both S1 processes the first step came about 100 s after the open (pilot 104 s, R1 95 s).
5. The verdicts stand: H1 ruled in (7 of 7 events have a +1 ms render line step in the join window), H2 and H3 ruled out, H4 supported. The decision ("Reproduced, render side (H1)", follow-up 66ca91) stands.

Changed: SPEC §6.1 Mesh Card bullet (steps lasting, toggling, the measured wake, rates per segment, the trim swings in both directions); 66ca91's body (the corrections above, the detector must cope with tens of toggles over about 20 s, the clock_sim precondition for option 1, the first step about 100 s after open; the empty `## Requirements` heading before `## Found by` removed).

## [orchestrator] 2026-12-13 16:37 UTC · review
Gate 2 (Fable, PR #175): round 1 CHANGES REQUIRED (blocking: the two "pulses taken back" were lasting steps that toggled for about 20 s first; analyze.py's 5 s clustering hid the return), plus seven non-blocking text findings. All fixed in a4f552a; round 2 APPROVE. The reviewer reproduced the per-segment table, step times, toggle counts (115 and 91 intervals) and trim extrema with its own scripts. H1 ruled in, H2/H3 out, H4 supported. CI green (10 checks). Remaining nit not acted on: two rewritten SPEC lines run past the wrap width.
