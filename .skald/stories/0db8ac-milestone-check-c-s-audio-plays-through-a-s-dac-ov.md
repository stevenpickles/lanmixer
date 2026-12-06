---
title: "Milestone check: C's audio plays through A's DAC over the LAN"
status: "ready"
rank: 490
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human", "release:0.2.0"]
blocked_by: ["534d97", "9e27ae", "c11f29"]
created_at: "2026-12-04T15:57:17Z"
updated_at: "2026-12-06T15:13:09Z"
---
## Requirements

The 0.2.0 milestone check, run by the human: sound from Computer C plays through A's DAC via lanmixer over the LAN, mixed with A's own audio.

Setup: A runs `lanmixer` as server (`output_backend = "wasapi"`, `output_device` = the DAC, `bind_ip` = A's LAN address; Windows firewall allows the control TCP and audio UDP ports). C runs `lanmixer` as client (`capture_mode = "loopback"`, `server_addr` = A's address and control port). The orchestrator prepares both configs and a step-by-step guide.

## Acceptance

Pass rule (human decision 2026-12-06): after the first hold ever seen for a client, zero dropouts and zero re-acquires for the rest of the run. The memory of that hold lives in the server process (c11f29 D8), so "ever seen" restarts when the server is restarted. `server.max_target_ms` and `server.target_latency_ms` are not set on A. The run is agent-driven (997 Hz tone from C; A's DAC output recorded by a loopback client on A and gap-scanned); a hold is a server-side `burst_ms` above 15 ms.

- [ ] Step 1, first session, tone for at least 10 minutes: at most one underrun and at most one re-buffer, both at the first hold of the session, and at most one zero run in the recording, shorter than 100 ms, at that time. From then to the end of the step `underrun` and `rebuffers` do not change and the recording has no zero run of 1 ms or more. `reacquires`, `render_faults`, `lost` and `late` are 0 for the whole step. If no hold occurs, every counter is 0
- [ ] Step 2, silence 30 s then tone again, without restarting lanmixer: no counter changes; the recording has the tone, the silence and the tone, with no other zero run
- [ ] Step 3, the client on C is stopped and started again (same server process): the first telemetry line of the new session with `state=streaming` shows `burst_ms` at or above the last `burst_ms` of the previous session; over at least 3 minutes of tone `underrun`, `rebuffers`, `reacquires`, `render_faults`, `lost` and `late` are all 0, and the recording has no zero run of 1 ms or more after the session's first audible frame; C's client exits 0
- [ ] Step 4, the server on A is restarted: the client reconnects within the backoff cap and audio resumes. In the new server process the rule of step 1 applies again (at most one underrun, one re-buffer and one zero run shorter than 100 ms, at its first hold; `reacquires` 0), followed by at least 3 minutes with no counter change and no zero run
- [ ] A plays its own audio during part of step 1 and both are heard mixed (or seen in the recording)
- [ ] The hello shows `capture_block_frames = 480`; Ctrl-C (or Ctrl-Break when started without a console) on C exits 0
- [ ] Telemetry reported per step: `underrun`, `rebuffers`, `reacquires`, `render_faults`, `lost`, `late`, the range of `target_ms`, `setpoint_ms` and `burst_ms`, `target_capped` (expected false), and the final `delta_ppm` and `fill_ms`; `delta_ppm` stays within 80 ppm of its settled value after the first lock of each session
- [ ] Report pasted as a note (hw:win-a, hw:win-c) with the docs/hw-report-template.md header

## [claude] 2026-12-06 14:47 UTC · decision
Human decision 2026-12-06: the C-to-A acceptance of 534d97 (step 2: 10 minutes without dropouts or clicks; pause and resume without restart; C's slot telemetry after warm-up with underrun, rebuffers, reacquires, render_faults, lost and late all 0; `capture_block_frames = 480`; reconnect within the backoff cap after a server restart; clean exit on C) moves into this story. It is rerun after c11f29. First attempt (2026-12-06, 7eab378): C side passed, A side failed with 4 dropouts and 11 re-acquires from a 30 s NIC hold on A; see the notes on 534d97. The run can be agent-driven (human decision 2026-12-06: the agents run the tests, a generated tone instead of music; the human need not listen); A's Mesh Card output is recorded by a loopback client on A and gap-scanned.

## [claude] 2026-12-06 15:13 UTC · decision
Acceptance replaced from the c11f29 Gate 1 (2026-12-06) to match the human's pass rule: after the first hold ever seen for a client (per server process), zero dropouts and zero re-acquires. Agent-driven run; the steps are now first session, pause and resume, client restart (memory), server restart.
