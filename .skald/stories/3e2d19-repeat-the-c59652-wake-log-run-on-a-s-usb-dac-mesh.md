---
title: "Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "model:sonnet"]
blocked_by: ["c59652"]
assignee: "opus-worker"
created_at: "2026-12-13T00:24:08Z"
updated_at: "2026-12-13T14:50:13Z"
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

- [ ] Scripts: `3e2d19\` holds the changed `run.ps1`, configs and `analyze.py`; the changed `analyze.py` reproduces the c59652 pilot numbers (30265 records, 0 late wakes, 0 steps); all four configs pass `--validate-config`. Note written before the slot.
- [ ] Pilot (5 min) passed on every criterion of Requirements 4 (`period_frames=336`, 136 to 150 records per second, no `# dropped`, both S2 cycles opened, no S1 WARN or ERROR); result and both S2 open lines in a note.
- [ ] R1 (75 min, segments Q, A, L) completed on `Speakers (Mesh Card)` at `period_frames=336` and about -120 dBFS with the wake log, `# dropped` absent, no abort condition; hardware report note (docs/hw-report-template.md) with the code commit, UTC start and end, the S1 open line, record count, the 30 S2 open lines summarised, the per-segment tables and the host load per segment.
- [ ] Analysis note: every common-mode event with its join, or "none" with the counts of S2 transitions, late wakes (≥ 10.5 ms), render line steps and wakes with `frames` other than 336, and the loop's largest response to them; a verdict for each of H1, H2, H3 and H4.
- [ ] Decision note with one of the three outcomes of Requirements 7; any follow-up story filed and named in it.
- [ ] SPEC §6.1 has the Mesh Card bullet and table of Requirements 7; `git diff --stat origin/dev...HEAD` shows only `docs/SPEC.md` and `.skald/`; CI green.
- [ ] Hygiene note: `--list-devices` after the run equals the one before (same endpoints, same default, same periods); every server logged a `state_dir` under `3e2d19\` (the `burst memory` line); every pid started is gone; no setting was changed; "A FREE" reported.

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
