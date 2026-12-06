---
title: "Milestone check: C's audio plays through A's DAC over the LAN"
status: "done"
rank: 60
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "owner:human", "release:0.2.0"]
blocked_by: ["534d97", "9e27ae", "c11f29"]
released: "0.2.0"
created_at: "2026-12-04T15:57:17Z"
updated_at: "2026-12-06T18:28:00Z"
---
## Requirements

The 0.2.0 milestone check, run by the human: sound from Computer C plays through A's DAC via lanmixer over the LAN, mixed with A's own audio.

Setup: A runs `lanmixer` as server (`output_backend = "wasapi"`, `output_device` = the DAC, `bind_ip` = A's LAN address; Windows firewall allows the control TCP and audio UDP ports). C runs `lanmixer` as client (`capture_mode = "loopback"`, `server_addr` = A's address and control port). The orchestrator prepares both configs and a step-by-step guide.

## Acceptance

Pass rule (human decision 2026-12-06): after the first hold ever seen for a client, zero dropouts and zero re-acquires for the rest of the run. The memory of that hold lives in the server process (c11f29 D8), so "ever seen" restarts when the server is restarted. `server.max_target_ms` and `server.target_latency_ms` are not set on A. The run is agent-driven (997 Hz tone from C; A's DAC output recorded by a loopback client on A and gap-scanned); a hold is a server-side `burst_ms` above 15 ms.

- [x] (Met in substance, human decision 2026-12-06: 2 underruns, both before the first lock at the first hold) Step 1, first session, tone for at least 10 minutes: at most one underrun and at most one re-buffer, both at the first hold of the session, and at most one zero run in the recording, shorter than 100 ms, at that time. From then to the end of the step `underrun` and `rebuffers` do not change and the recording has no zero run of 1 ms or more. `reacquires`, `render_faults`, `lost` and `late` are 0 for the whole step. If no hold occurs, every counter is 0
- [x] Step 2, silence 30 s then tone again, without restarting lanmixer: no counter changes; the recording has the tone, the silence and the tone, with no other zero run
- [x] (Accepted with a known issue, human decision 2026-12-06; see the notes) Step 3, the client on C is stopped and started again (same server process): the first telemetry line of the new session with `state=streaming` shows `burst_ms` at or above the last `burst_ms` of the previous session; over at least 3 minutes of tone `underrun`, `rebuffers`, `reacquires`, `render_faults`, `lost` and `late` are all 0, and the recording has no zero run of 1 ms or more after the session's first audible frame; C's client exits 0
- [x] (Met in substance, human decision 2026-12-06: 3 underruns and three zero runs of 10.7, 3.7 and 3.7 ms, all before the first lock at the first hold) Step 4, the server on A is restarted: the client reconnects within the backoff cap and audio resumes. In the new server process the rule of step 1 applies again (at most one underrun, one re-buffer and one zero run shorter than 100 ms, at its first hold; `reacquires` 0), followed by at least 3 minutes with no counter change and no zero run
- [x] A plays its own audio during part of step 1 and both are heard mixed (or seen in the recording)
- [x] The hello shows `capture_block_frames = 480`; Ctrl-C (or Ctrl-Break when started without a console) on C exits 0
- [x] (Reported; the 80 ppm clause is not met in sessions 1 and 2, see the report; accepted by the human on 2026-12-06) Telemetry reported per step: `underrun`, `rebuffers`, `reacquires`, `render_faults`, `lost`, `late`, the range of `target_ms`, `setpoint_ms` and `burst_ms`, `target_capped` (expected false), and the final `delta_ppm` and `fill_ms`; `delta_ppm` stays within 80 ppm of its settled value after the first lock of each session
- [x] Report pasted as a note (hw:win-a, hw:win-c) with the docs/hw-report-template.md header

## [claude] 2026-12-06 14:47 UTC · decision
Human decision 2026-12-06: the C-to-A acceptance of 534d97 (step 2: 10 minutes without dropouts or clicks; pause and resume without restart; C's slot telemetry after warm-up with underrun, rebuffers, reacquires, render_faults, lost and late all 0; `capture_block_frames = 480`; reconnect within the backoff cap after a server restart; clean exit on C) moves into this story. It is rerun after c11f29. First attempt (2026-12-06, 7eab378): C side passed, A side failed with 4 dropouts and 11 re-acquires from a 30 s NIC hold on A; see the notes on 534d97. The run can be agent-driven (human decision 2026-12-06: the agents run the tests, a generated tone instead of music; the human need not listen); A's Mesh Card output is recorded by a loopback client on A and gap-scanned.

## [claude] 2026-12-06 15:13 UTC · decision
Acceptance replaced from the c11f29 Gate 1 (2026-12-06) to match the human's pass rule: after the first hold ever seen for a client (per server process), zero dropouts and zero re-acquires. Agent-driven run; the steps are now first session, pause and resume, client restart (memory), server restart.

## [claude] 2026-12-06 17:31 UTC · context
Hardware report for the 0.2.0 milestone check (hw:win-a, hw:win-c), written by the orchestrator from A's logs, recordings and NIC capture and from the C agent's reports (cross-session messages, 2026-12-06). Times are UTC on A's clock; C's clock is about 1 s behind.

```
Machine (hw:* tag):     hw:win-a (server, Speakers (Mesh Card)); hw:win-c (client, Speakers (3- SoundWire Speakers))
OS and build:           Windows 11 Pro, build 26300 (A and C)
Audio device:           A: Mesh Card, 48 kHz float32 stereo, period 336, buffer 738, MMCSS ok; C: loopback 48 kHz float32 stereo, block 480, keepalive IAudioClient3 at 480
lanmixer commit:        3982fa5 (dev after PR #91), cargo build --release --locked, on A and C
Commands run:           agent-driven: hidden processes with stderr to log, stopped by console Ctrl-Break; C plays a 997 Hz sine at -20 dBFS; A records its Mesh Card output with a local loopback client to a WAV and gap-scans it
Duration:               run 1 (the four 0db8ac steps) 16:36:40-16:59:20; probe run 17:03:56-17:20:10
Telemetry:              see per step below; reacquires, render_faults, late and target_capped were 0/false throughout; lost 0 except 20 in the probe run's first 4 s
Verdict:                milestone reached by human decision (2026-12-06). By the letter of the acceptance: step 3 fails (two long silences, unexplained, not reproduced); steps 1 and 4 exceed "at most one underrun" (2 and 3, all before the first lock, at the first hold; step 4 has three zero runs of 10.7, 3.7 and 3.7 ms); delta_ppm left the 80 ppm band after the first lock in sessions 1 and 2; overruns 0; added latency not measured
```

Run 1 (0db8ac steps):
- Step 1, first session (tone 16:37:03-16:48:03, A's own 440 Hz tone 16:42:00-16:43:01 mixed in): underrun 2 at 16:37:00, before the first lock and before C's tone started, so no zero run in the tone; the target rose to 43.60 ms (burst 22.88). Then no counter change to the end of step 2. No zero run in the tone. delta_ppm settled about -21 to -24.
- Step 2 (silence 16:48:04-16:48:33, tone to 16:50:34): no counter change; the recording has the tone, the silence and the tone with no other zero run.
- Step 3 (client restart on C at 16:50:33; new session admitted 16:50:39.70): the first streaming line shows burst_ms 27.41 (at or above the previous session's last value), target 48.12 ms: the session started covered. But underrun 2 at 16:52:36 and 2 more at 16:53:19, with zero runs of 3.7 + 108.7 ms and 3.7 + 122.7 ms; no re-buffer, burst_ms stayed 30.66 (the interval was treated as a stall, not recorded as a burst), fill and target 48.1 ms before and after. FAIL by the strict rule. No NIC capture ran during this run.
- Step 4 (server restart 16:54:24.6; new process listening 16:54:25.84; C reconnected 530 ms after goodbye; restart gap 563.7 ms in the recording): underrun 3 at 16:54:28 before the first lock, zero runs of 10.7, 3.7 and 3.7 ms; target 43.08 ms. Then 4 min 20 s with no counter change and no zero run.
- C: `capture_block_frames=480`; session lines `dropped_frames=0 send_errors=0` (the final 20640 is the discard during the 530 ms disconnect); both Ctrl-Break exits code 0.
- Telemetry per session (A's log; setpoint_ms equalled target_ms on every line; overrun 0):
  - Session 1 (steps 1 and 2): target_ms 22.75 to 43.60 (43.60 from 16:37:00); burst_ms 10.03 to 27.41; final fill_ms 43.60, delta_ppm -25.33. After the trim left the ±2000 ppm clamp at 16:37:09, delta_ppm swung to -142.72 (16:37:49), +81.28 (16:38:17) and -95.95 (16:38:40) before settling: up to 120 ppm from the settled value, outside the 80 ppm bound of the telemetry item.
  - Session 2 (step 3): target_ms 48.12 throughout; burst_ms 27.41 to 30.66 (from 16:51:07); final fill_ms 48.13, delta_ppm -20.56; delta_ppm range -115.42 (16:51:15) to +49.95: 95 ppm from the settled value, outside the 80 ppm bound.
  - Session 3 (step 4): target_ms 22.98 to 43.08 (43.08 from 16:54:28); burst_ms 10.27 to 27.36; final fill_ms 43.09, delta_ppm -20.96; one line at +79.34 (16:54:38) as the trim left the clamp, then within 80 ppm.
- Step timing notes: the step 2 silence was 29 s; the step 4 restart command ran at 16:54:24.6, the old server shut down at 16:54:25.38, the new one listened at 16:54:25.84 and admitted C at 16:54:25.91.

Probe run (one steady 15 min session with a NIC capture on A and pings): 906,974 datagrams from C captured at A's NIC filter, inter-arrival gaps: < 5 ms 816,807; 5-12 ms 88,810; 12-20 ms 1,249; 20-40 ms 107; none above 40 ms. Server: underrun 3 and lost 20 within 17:04:17-17:04:34 (first lock and first hold; one audible 17.7 ms zero run at 17:04:33.8), target 51.56 ms (burst 30.85); then 14 min 50 s with no counter change. A further 18 ms zero run at 17:15:30.7 came from A's recorder chain (the recorder's own underrun), not from playback. C: pings to the gateway 461,826 with 0 timeouts, max 27.3 ms; C's send loop had no stall of 10 ms or more; client exit 0, `dropped_frames=0`.

Open findings (story 315a83): the two long silences of step 3 (an interval classified as a stall of about 150 ms, cause unknown, not reproduced in 15 min with a NIC capture), dropouts before the first lock (dcf2fb), and the recorder's own underrun; and delta_ppm excursions of up to 120 ppm in the first 100 s after the first lock (sessions 1 and 2).

## [claude] 2026-12-06 17:31 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-06): the milestone is reached; tag 0.2.0. Steps 1, 2 and 4 meet the pass rule in substance; step 3's two long silences (about 110 and 125 ms at 16:52:36 and 16:53:19) are recorded as an unexplained, unreproduced known issue for 0.2.1 (story 315a83), with the NIC-capture setup kept for the next run. The items below are ticked on that basis; step 3 is ticked as "accepted with a known issue".

## [claude] 2026-12-06 17:50 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-06), after the PR #92 Gate 2 (Fable) found the report understated the misses: accepted as part of the milestone and recorded as known issues for 0.2.1 (315a83): delta_ppm excursions up to 120 ppm (about 0.2 cents) from the settled value in the first 100 s after the first lock in sessions 1 and 2 (telemetry item's 80 ppm clause), and 2 and 3 underruns (instead of at most 1) at the first hold before the first lock in steps 1 and 4. The report's Verdict, per-session telemetry and the item prefixes were corrected accordingly.
