---
title: "Arrival holds with the mock client on a busy A (one underrun and re-buffer per run): find the late thread, elevate the mock capture driver if it is the one"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-06T21:11:00Z"
updated_at: "2026-12-08T17:43:56Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-08) against `dev` at 3f338a4; the evidence and decisions D1-D8 are in the Gate 1 notes below. The original report (1655a2 smoke on A, 2026-12-06) is kept at the end of this body.

What is known (D1-D4):

- The event is an **arrival hold after the first lock**: one interval between accepted datagrams of 19.7 to 32.7 ms, against 10.3 to 10.5 ms normally (the mock client's 10 ms blocks), 66 to 109 s into the stream, with the loop in tracking. The fill was 26.2 to 28.4 ms, of which only about 1 ms is margin over the largest burst seen (SPEC §5.6.4, `floor_frames`), so the fill fell below the low watermark: one `underrun`, then, because `burst_ms` and so the target had risen, one re-buffer from Concealing (§5.5.2). That is the specified answer to the first hold larger than any the session or the burst memory has seen (§5.6.5: "the first hold after that may cost one dropout"). No lanmixer rule misbehaved, and no rule change is asked for here.
- It is not the pre-lock regime of dcf2fb (Hold before the first lock on an unseeded session) and not the fill-bound re-prime of 709261 (which re-primes on a backlog and never fired in these runs).
- It came with other work on A: 4 holds in 897 s of unflooded 5 min runs on 2026-12-06 while another worker's tests ran. On 2026-12-08 there was none in 1333 s: 727 s on an idle A (709261's five runs, `burst_ms` at most 12.84 ms) and 606 s in the Gate 1 run (`burst_ms` at most 12.34 ms), during which another agent's `cargo` and one single-threaded `clock_sim` test ran (CPU 16 % on average). So a light load does not cause it; whether an all-core load does is M1.
- Not known: which thread was late. The server's network thread and the client's sender thread run at MMCSS "Pro Audio" since 1655a2 (and the v0.2.0 binary, without that, showed the same). The mock capture's wall-clock driver thread (`lanmixer-mock-audio`, `crates/lanmixer-audio/src/mock/engine.rs`, `wall_thread`) runs at normal priority and sleeps in slices of at most 2 ms, so a busy host can keep it off a core for tens of ms. A real capture (`win_capture.rs`) runs at MMCSS. If the mock driver is the late thread, the hold is an artifact of the test rig, and every hardware smoke on A that uses the mock client is exposed to whatever else runs on A.

This story measures that, and fixes the rig if the measurement says so. One worker, one PR at most, A alone, no human step.

M1. Measure (before any code). Release build of `dev`. Server on A: `output_backend = "wasapi"`, the output device that is present (the Mesh Card is not on A this week; "Realtek" is fine: arrival intervals are measured on the network thread and do not depend on the output device), `state_dir = "none"` (the user's burst memory file must not be written), `bind_ip` = A's LAN address. One client on A: `capture_mode = "mock"`, 997 Hz at -60 dBFS, `packet_duration_ms = 1.0`. INFO logging. The Gate 1 configs and scripts are in the scratchpad (`g1-e89c32-36c322\hw\`: `server.toml`, `client.toml`, `run.ps1`, `lm.ps1`, `ctrlbreak.ps1`) and may be copied. During every run, sample the process list every 10 s for `cargo`, `rustc` and test binaries, as `run.ps1` does. A **hold** below is a telemetry row whose `burst_ms` is more than 5 ms above the previous row's.
- Idle arm: 2 runs of 10 min with no such process seen. A run in which one appears is repeated (at most twice); if A cannot be had idle, say so and report the runs as they are.
- Loaded arm (ask the orchestrator for the exclusive `lane:a-load` slot): 3 runs of 5 min, with 32 `bash -c 'while :; do :; done'` loops (the 495628 method) started 20 s after the stream starts and stopped at the end.
- Attribution arm, only if the loaded arm shows a hold in at least 2 of its 3 runs: the loaded arm again, 3 runs with the client process at priority class High and 3 runs with the server process at High instead (`(Get-Process -Id <pid>).PriorityClass = 'High'` right after the start; it applies to that process only and ends with it; nothing on the machine is changed).
- Report per run: duration, `burst_ms` first and largest, each hold (time into the stream, size), `underrun`, `rebuffers`, `lost`, `late`, and the processes seen.

M2. Decide from M1 and record it as a `--kind decision` note:
- (a) No hold in the idle arm and none in the loaded arm: the 2026-12-06 events are not reproducible with CPU load alone. No code. Close with the numbers.
- (b) A hold in the idle arm: the event is live on an idle A. No code here; file a story with the numbers and stop.
- (c) Holds under load that go away with the client at High (at most 1 hold in those 3 runs, and fewer than with the server at High): the client side is late, which with the sender at MMCSS means the mock driver. Do R1.
- (d) Holds under load that go away with the server at High, or with neither: no code here; file a story for that side with the numbers.

R1. Only in case (c): elevate the mock capture driver when the client runtime uses it.
- `MockCaptureParams` gets a field `elevate: bool`, default `false`. With `true` and wall-clock pacing, the driver thread calls `lanmixer_audio::thread_priority::elevate_current_thread()` before its loop and keeps the guard until the thread ends. A failure is not fatal. Virtual pacing ignores the flag. No other mock stream (the WAV sink, the mock playback) changes, and every existing test keeps the default, so no test timing changes.
- The client runtime (`crates/lanmixer/src/client/mod.rs`, the `capture_mode = "mock"` opener) sets `elevate: true`.
- SPEC §3.6 (test backends): one sentence that the client's mock capture driver runs at the same elevated priority as a real capture thread (§5.1), so a mock client stands in for one on a busy host. Module docs of `mock.rs` and `client/mod.rs`.
- Run the loaded arm again with the change.

Out of scope: any change to the jitter-buffer, target or re-buffer rules; the pre-lock regime (dcf2fb); the junk-datagram flood of 1655a2 S4 (D6: its hold is the same first-hold response and was accepted at the 1655a2 Gate 2); the Mesh Card (3d1352).

## Acceptance

- [ ] M1 numbers recorded in a note with `docs/hw-report-template.md`: idle arm (2 runs of 10 min), loaded arm (3 runs of 5 min), and the attribution arm if it ran; the logs kept in the scratchpad and named in the note
- [ ] The M2 case (a, b, c or d) recorded as a decision note with the numbers that select it; in case (b) or (d) the follow-up story's id is in the note
- [ ] Case (c) only: `mock_capture_elevate_flag_keeps_delivery` (`crates/lanmixer-audio/tests/mock.rs`): a wall-clock `MockCapture` with `elevate: true` delivers at least 20 blocks in 400 ms with the same timestamps rule as without; the default stays `false` (asserted)
- [ ] Case (c) only: the loaded arm with the change, 3 runs of 5 min: no hold in at least 2 of 3 runs, and fewer holds in total than the loaded arm without it; `underrun` and `rebuffers` reported
- [ ] Case (c) only: SPEC §3.6 and the module docs updated; `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on A; CI green on the PR
- [ ] Cases (a), (b), (d): no code change; the PR carries only this story's notes (and the new story, if any)

## Original report (2026-12-06)

Found in the 1655a2 (Network thread priority (MMCSS) and DSCP EF marking) smoke on A (2026-12-06): a server on A (WASAPI, "Speakers (Realtek(R) Audio)", the Mesh Card was absent) with one `capture_mode = "mock"` client on A over A's LAN address shows **one underrun and one rebuffer** in most runs, 44 to 112 s after the stream starts, with `lost=0`, `late=0`, `dropped_frames=0`, `send_errors=0`. The fill steps from about 26-28 ms to 35-56 ms and `burst_ms` doubles at the same second (an arrival hold of about 13-20 ms). The v0.2.0 release binary shows the same: 1 of 1 five-minute runs and 2 of 3 two-minute runs. Other local UDP traffic (another worker's tests) was running on A at the same time.

Find the cause: an arrival hold on A (scheduler, timer, the other load) or a jitter-buffer rule (compare dcf2fb (Hold before the first lock on an unseeded session), which covers holds before the first lock). Logs: the 1655a2 smoke context note has the run tags and numbers.

- From the 1655a2 Gate 2 (2026-12-06): a 10 s junk-datagram flood (about 100k/s) on the audio port provokes one rebuffer in about 2 of 3 runs, on both v0.2.0 and the 1655a2 binary (all inside the flood window). The two 1655a2 S1 holds were larger (25.4, 32.7 ms) than the v0.2.0 one (19.7 ms): compare hold sizes on an idle A.

## [fable] 2026-12-08 14:20 UTC
Gate 1 evidence (Fable, 2026-12-08). Read from the logs of earlier runs, plus one new run on A (the short reproduction the orchestrator allowed for deciding scope; it changed nothing on the machine).

Earlier runs, all on A, server WASAPI on "Speakers (Realtek(R) Audio)", one mock client on A's LAN address (scratchpad `smoke-1655a2\`, `hw-06af49\`, `hw-709261\`; a hold = a 1 Hz telemetry row whose `burst_ms` is more than 5 ms above the previous row's):

| date, runs | stream time | holds (time into the stream, new `burst_ms`) | `underrun` / `rebuffers` | other work on A |
| :-- | --: | :-- | :-- | :-- |
| 12-06, s1 (1655a2 binary) | 299 s | +103 s 25.41; +194 s 34.30 | 1 / 1 (the second hold was inside the raised target) | another worker's tests |
| 12-06, s1b (1655a2 binary) | 298 s | +109 s 32.73 | 1 / 1 | same |
| 12-06, b020 (v0.2.0) | 299 s | +66 s 19.68 | 1 / 1 | same |
| 12-06, s3off, s3tcp x2, 06af49 smoke and rate | 59, 29, 29, 76, 56 s | none | 0 / 0 | same |
| 12-06, six flood runs (S4) | 118-120 s each | one of 19.66-26.40 ms within about 5 s of the flood's start (+40 s) in 5 runs; s4r3 had 20.19 at +9 s and nothing at the flood | 1 / 1 in 4 runs, 0 / 0 in 2 | same, plus the flood |
| 12-08, 709261 r1-r3, d1, d2 | 169, 169, 169, 109, 111 s | none (`burst_ms` at most 12.84) | 0 / 0 (the `rebuffers` there are 709261's own re-primes) | none (idle, checked by that worker) |

At each 12-06 hold the loop was locked and in tracking (`delta_ppm` within a few ppm, 60 s and more after the first lock), `lost=0`, `late=0`, fill 26.2-28.4 ms, target one burst plus the low watermark plus 1 ms. Example (s1b): `burst_ms` 12.76 -> 32.73, fill 26.20 -> 56.47 ms, `underrun` 0 -> 1 and `rebuffers` 0 -> 1 in the same second.

New run (i1), 2026-12-08 14:08:57-14:19:03 UTC, agent, no human step:

```
Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro, 10.0.26300
Audio device:           Speakers (Realtek(R) Audio), default endpoint, WASAPI shared (the Mesh Card is not on A: --list-devices shows Realtek and Sonic Studio Virtual Mixer)
Audio format:           48000 Hz, 2 ch, f32; period 480 frames
lanmixer commit:        7eadd6f release (709261's branch build, scratchpad\hw-709261\rule.exe)
Commands run:           rule.exe --config server.toml / client.toml (scratchpad\g1-e89c32-36c322\hw\run.ps1 -Tag i1 -Secs 600); state_dir = "none"; ports 55321/55320; mock 997 Hz at -60 dBFS, packet_duration_ms 1.0
Duration:               606 s of Streaming

Telemetry
  Underruns:            0
  Overruns:             0
  Buffer fill:          26.3-28.2 ms (target 26.29, then 28.12 from +5 s)
  Target and holds:     target 26.29-28.12 ms; burst_ms 10.2 at the start, 12.34 largest (the 600 s window covers the run); no hold; target_capped never
  Re-buffers/re-acq.:   0 / 0
  Restarts:             0
  Trim (ppm):           within ±10 ppm from 30 s on
  Added latency:        not measured

Verdict:                PASS (no hold), but not an idle run
Notes:                  No cargo, rustc or test process ran when I checked before the start (CPU 16-21 %). From the first 10 s sample on, another agent's work ran: `cargo` in 45 of 60 samples, one `clock_sim` test binary in 32, `pipeline_sim` in 1, `rustc` in 1. Total CPU 16.2 % on average, 42.9 % at most (about one to three cores busy). lost=0, late=0, no WARN or ERROR line, both processes exited 0 on Ctrl-Break.
```

Reading: 4 holds in 897 s of unflooded 5 min runs on 12-06 (about one per 224 s) against none in 1333 s on 12-08 (727 s idle, 606 s under a light load). At the 12-06 rate, 1333 s without one has a probability of about 0.3 %. So the holds belong to what ran on A on 12-06 (the note there says another worker's local UDP tests; the load was not recorded), not to lanmixer on a quiet machine, and a light single-test load is not enough to cause them.

## [fable] 2026-12-08 14:20 UTC · decision
Gate 1 verdict (Fable, 2026-12-08): PASS after rescope. The story stays open as a small measurement story with one conditional code change. One worker (Opus), A alone, agent-only, at most one PR. Retitled; tags `hw:win-a`, `model:opus`, `lane:a-load` added. No split, no new story, no question for the human.

- D1. What the event is. Not a defect of a lanmixer rule. Each 12-06 event is one arrival hold of 19.7-32.7 ms after the first lock; the fill then crosses the low watermark (the target keeps only about 1 ms over the largest burst seen, SPEC §5.6.4 `floor_frames`), which counts `underrun`, and the raised target re-buffers from Concealing, which counts `rebuffers` (§5.5.2, "one silence, two counts", §5.12). SPEC §5.6.5 names this cost ("the first hold after that may cost one dropout"), the human chose the 600 s window and the cross-session memory for it on 2026-12-06 (c11f29), and since 9c2f1b the memory survives a restart. No rule change is asked for.
- D2. Is it still live? As "one re-buffer per run on A": no. It did not recur in 1333 s on 2026-12-08 (evidence note above), 727 s of it on an idle A. As an open cause: yes, in one respect. The late thread on 12-06 was not identified, and the only normal-priority thread in the datagram path is the mock capture's wall-clock driver (`lanmixer-mock-audio`); the sender and the network thread are at MMCSS, and a real capture thread is too. If that is the late thread, every mock-client smoke on A is exposed to other agents' work on A, which is how this project runs. That is worth one short measurement and, if confirmed, a three-line fix in the rig.
- D3. What settles it: M1's three arms. Idle (2 x 10 min) against all-core load (3 x 5 min, 32 busy loops, the 495628 method), then, only if the load produces holds, the same load with the client process, then the server process, at priority class High. The four outcomes and what each means are M2 (a) to (d). Only (c) leads to code (R1: an `elevate` flag on the mock capture, set by the client runtime, default off so no existing test's timing changes).
- D4. Not merged into dcf2fb: that story is the pre-lock regime on an unseeded session (the acquisition loop at its 2000 ppm clamp, TH-6 missed); these holds are 60 s and more after the first lock, in tracking, and cost one dropout with no pitch excursion. Not merged into 709261 either: its fill-bound re-prime answers a backlog (fill far above the setpoint) and counts `rebuffers` without an `underrun`; in 709261's runs on A it fired only at the injected suspensions. Telling the two apart in a log: a 36c322 event is `underrun` +1 and `rebuffers` +1 in the same second with `burst_ms` stepping up; a fill-bound re-prime is `rebuffers` +1 alone with `burst_ms` unchanged.
- D5. Not closed outright at this gate: the rule side is settled by reading the logs (D1), but "the host under load" is an inference from two days with different, unrecorded loads. If the orchestrator prefers to close now, the evidence note above is the record and nothing else depends on this story; the cost of closing is only that mock-client smokes on a busy A stay unexplained when they show one underrun.
- D6. The 1655a2 S4 flood (a hold of 19.7-26.4 ms within 5 s of the flood's start in 5 of 6 runs, both binaries) is dropped from this story. It is the same first-hold response to a hold the flood causes, and it was judged at the 1655a2 Gate 2 (session kept, telemetry kept, at most one dropout; trusted LAN, SPEC §1.3). Comparing hold sizes between the two binaries on an idle A (the old last bullet) is moot: an idle A shows no hold with either.
- D7. The Mesh Card condition of the old acceptance is dropped: arrival intervals are measured on the network thread and do not depend on the output device, and the Mesh Card is not on A this week. Its own smoke is 3d1352.
- D8. Hardware rules: every run is agent-only and changes nothing on the machine (`state_dir = "none"`, a per-process priority class that ends with the process). The loaded arm needs the exclusive `lane:a-load` slot, about 45 min with the attribution arm. I ran one 10 min run for this gate (evidence note); it was meant as an idle run and another agent's tests started with it, so it counts as a light-load run and M1's idle arm is still to do.

Rubric: every acceptance item is a recorded run with a stated bound, a named test or a command. Nothing here touches a real-time thread except R1's one call before the mock driver's loop (the same call the sender thread makes).

## [orchestrator] 2026-12-08 17:43 UTC · decision
Human answer (orchestrator session, 2026-12-08): run the 45 min check ("Run the 45 min check (Recommended)").
