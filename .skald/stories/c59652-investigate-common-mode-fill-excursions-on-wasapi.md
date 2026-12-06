---
title: "Investigate common-mode fill excursions on WASAPI output (both slots at once)"
status: "ready"
rank: 500
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["9e27ae"]
created_at: "2026-12-05T14:00:24Z"
updated_at: "2026-12-05T14:00:24Z"
---
## Requirements

Found in the 9e27ae pre-merge smoke on A (2026-12-05, commit 23b8db6, release build). Setup: WASAPI output to "Speakers (Mesh Card)" (48 kHz, 2 ch, float, IAudioClient3 period 336, buffer 738), two local mock clients (997 Hz at +100 ppm, 440 Hz at -100 ppm, -30 dBFS), A's own music playing through the same device.

What happened: at 13:40:00 UTC, about 1 min 40 s into the run, both slots moved together:
- fill - target went to -0.41 / -0.43 ms (13:40:00), -0.51 / -0.53 ms (13:40:01), -0.40 / -0.44 ms (13:40:02), then -0.3 ms around 13:40:09 and +0.3 ms from 13:40:24 to 13:40:29;
- delta_ppm moved about -40 ppm on both (997 Hz: +90.2 at 1 min, +53.2 at 2 min; 440 Hz: -110.8 at 1 min, -140.7 at 2 min) and was back within 8 ppm of the settled values (+91.5 / -108.4, sd 1.7) by 13:40:48 / 13:40:38;
- no counter moved (underrun, rebuffers, reacquires, render_faults, lost, late all 0), nothing was heard, no WARN or ERROR was logged.
Otherwise the run had mean |fill - target| 0.018 / 0.016 ms. The 0.53 ms value exceeded the 9e27ae smoke criterion (fill within 0.5 ms of target); the orchestrator accepted it there as a one-off (decision note on 9e27ae).

Because both slots shifted at the same moment by the same amount, the cause is on the server side: the render wake timing (the wake-up timestamps of SPEC §5.6.2, OI-3), the DAC clock, or a host-level stall. The cause is unknown; it was not reproduced.

Investigate:
- Reproduce with longer runs on A (for example 1 h), logging per-wake data from the render thread without breaking the real-time rules (a preallocated ring drained off the audio thread): wake time, padding, frames written, and the gap since the previous wake.
- Correlate excursions with render-wake gaps, padding anomalies, other audio streams starting or stopping on the device (A's own audio), and system events.
- Decide whether the clock loop needs a change (for example robustness to a single late wake), the render path needs one (for example the padding policy, D5), or nothing does. Record the result in SPEC §5.6 / §6.1 if behaviour or thresholds change.

Data: the server log and analysis script from the 9e27ae smoke were in the orchestrator's scratchpad (smoke-9e27ae); the numbers above are the extract.

## Acceptance

- [ ] At least one reproduction attempt of 1 h or more on A with per-wake render logging; result (reproduced or not, how often) in a note
- [ ] Root cause stated, or the candidate causes ruled in or out with data
- [ ] A fix with a test, or a documented decision that no change is needed (SPEC updated if behaviour or thresholds change)
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
