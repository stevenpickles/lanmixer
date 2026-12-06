---
title: "Milestone check: C's audio plays through A's DAC over the LAN"
status: "ready"
rank: 490
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human", "release:0.2.0"]
blocked_by: ["534d97", "9e27ae", "c11f29"]
created_at: "2026-12-04T15:57:17Z"
updated_at: "2026-12-06T14:47:04Z"
---
## Requirements

The 0.2.0 milestone check, run by the human: sound from Computer C plays through A's DAC via lanmixer over the LAN, mixed with A's own audio.

Setup: A runs `lanmixer` as server (`output_backend = "wasapi"`, `output_device` = the DAC, `bind_ip` = A's LAN address; Windows firewall allows the control TCP and audio UDP ports). C runs `lanmixer` as client (`capture_mode = "loopback"`, `server_addr` = A's address and control port). The orchestrator prepares both configs and a step-by-step guide.

## Acceptance

- [ ] C plays music; it is heard clearly from A's DAC for at least 10 minutes, with no audible dropouts, clicks or pitch drift
- [ ] A plays its own audio at the same time and both are heard mixed
- [ ] Stopping music on C (silence) and restarting it works without restarting lanmixer
- [ ] Server telemetry over the run: report underrun, rebuffers, reacquires, render_faults, lost/late counts and the final delta_ppm and fill_ms
- [ ] Restarting the server: the client reconnects within the backoff cap and audio resumes
- [ ] Report pasted as a note (hw:win-a, hw:win-c) with the docs/hw-report-template.md header

## [claude] 2026-12-06 14:47 UTC · decision
Human decision 2026-12-06: the C-to-A acceptance of 534d97 (step 2: 10 minutes without dropouts or clicks; pause and resume without restart; C's slot telemetry after warm-up with underrun, rebuffers, reacquires, render_faults, lost and late all 0; `capture_block_frames = 480`; reconnect within the backoff cap after a server restart; clean exit on C) moves into this story. It is rerun after c11f29. First attempt (2026-12-06, 7eab378): C side passed, A side failed with 4 dropouts and 11 re-acquires from a 30 s NIC hold on A; see the notes on 534d97. The run can be agent-driven (human decision 2026-12-06: the agents run the tests, a generated tone instead of music; the human need not listen); A's Mesh Card output is recorded by a loopback client on A and gap-scanned.
