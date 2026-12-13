---
title: "Repeat the c59652 wake-log run on A's USB DAC (Mesh Card, period 336)"
status: "ready"
rank: 900
tags: ["epic:m2-windows", "hw:win-a", "model:sonnet"]
blocked_by: ["c59652"]
created_at: "2026-12-13T00:24:08Z"
updated_at: "2026-12-13T00:24:08Z"
---
## Requirements

## Found by

Gate 1 of c59652 (Investigate common-mode fill excursions on WASAPI output (both slots at once)), 2026-12-12. The original event (2026-12-05: both slots stepped by about -0.5 ms of fill, trim swung about -100 / +60 ppm at the slew limit, no counter moved) was on "Speakers (Mesh Card)", A's USB DAC, at the 336-frame IAudioClient3 period with A's own music on the same device. The DAC is not connected to A, so c59652 runs on "Speakers (Realtek(R) Audio)" (period 480 only) and leaves one candidate cause open: something specific to the DAC, its USB path or the 336-frame period (H4 there).

## Requirements

Hardware run only; no code change expected. Needs c59652 merged (the `LANMIXER_WAKE_LOG` wake log and the analysis definitions in its Requirements 4).

1. **Human step:** connect A's USB DAC ("Mesh Card"), or say that it stays away (then close this story with that note). Same step as afeb67 (Hardware check of the e96666 period check on A's USB DAC (minimum 336) and one open line on C); do both in one session.
2. Agent, on A: repeat run R1 of c59652 (75 min: 35 min quiet, 30 min with a second no-client server opening and closing the device every minute, 10 min loaded host) with `output_device = "Mesh Card"` named directly, the same ports, scratch `state_dir`s, mock clients at -60 dBFS and `master_gain_db = -60.0` (about -120 dBFS at the DAC). No default or device setting is changed. The run is on A's speakers, so it needs the orchestrator's go, and a quiet machine ("READY FOR A").
3. Note for the run: at 336 frames the engine period is shared; a second stream opened at the default period may fail with `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED` handling or change the period (SPEC §6.1). Record what the second server's open line says.
4. Analysis and verdicts exactly as c59652 Requirements 4 (late wake = 1.5 x 336 frames = 10.5 ms).
5. If a common-mode event is reproduced with a render-side cause, file a story with the data; do not fix here.

## Acceptance

- [ ] The DAC opens with `period_frames=336`; R1 completed with the wake log, `dropped` 0; note with commit, UTC times, open lines and the per-segment tables (docs/hw-report-template.md)
- [ ] Analysis note: every common-mode event with its join, or "none" with the counts of second-stream transitions, late wakes and render line steps; verdict for H1, H2, H3 and H4 of c59652
- [ ] Decision note: no change, or the follow-up story id
- [ ] SPEC §6.1 "Measured engine periods": the DAC's wake interval and padding numbers of this run, if they differ from the S1 values there
