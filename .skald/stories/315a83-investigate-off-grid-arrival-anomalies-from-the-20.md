---
title: "Investigate off-grid arrival anomalies from the 2026-12-06 C-to-A runs"
status: "in_progress"
rank: 20
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-14T16:59:04Z"
---
## Requirements

Open observations from the 2026-12-06 hardware runs (story `534d97` step 2, the `c11f29` investigation and the `0db8ac` milestone run), recorded there and not fixed. Give each a cause, or "not reproducible" with what was tried, and file any lanmixer defect as its own story. **Nothing is fixed here**, and no product code changes: the PR changes `.skald/` only (plus the `README.md` and `docs/SPEC.md` edits of 3ad29e on the same branch).

Rewritten at Gate 1 on 2026-12-14. The work is one hardware session with C on that day (phases L and X of the session plan below; D0 and D1 belong to 3ad29e but their logs are used here too), followed by desk analysis on A.

### The observations

1. A single underrun and re-buffer on C in a **local** run with music (client loopback to a WAV server on 127.0.0.1), at 12:50:15.97 (C clock), 2026-12-06.
2. A dip of about 1 ms in the filtered fill estimate on A at 14:01:58, which the tracking loop answered at its 8 ppm/s slew down to -133 ppm.
3. Two large arrival intervals in the session after a server restart, off the 30 s grid of A's NIC holds: 14:11:21 (before the first lock) and 14:11:38.
4. Step 3 of the 0db8ac run (the session after a client restart, same server process): two silences of about 110 and 125 ms at 16:52:36 and 16:53:19, underrun +2 each, no re-buffer, `burst_ms` unchanged (see the context note).
5. An 18 ms zero run at 17:15:30.7 that came from A's recorder chain (a loopback client on the Mesh Card into a local WAV server), not from playback.
6. `delta_ppm` excursions of up to 120 ppm from the settled value in the first 100 s after the first lock (0db8ac: -142.72 at 16:37:49, +81.28 at 16:38:17, -95.95 at 16:38:40, and -115.42 at 16:51:15 in the next session).

Evidence from 2026-12-06: the orchestrator scratchpad `milestone-a\` (`run1\` for the 14:00 run, `run2-0db8ac\` for the 16:36 run, `server-a.log` for the 17:03 probe run), `probe\run3\` (the NIC capture of the probe run), and the notes on `534d97`, `c11f29` and `0db8ac`.

### What Gate 1 found in the old logs (to be confirmed, not yet a conclusion)

Observations 2 and 6 have the signature of the Mesh Card's render line step (story 66ca91, found on 2026-12-13: the DAC's render line steps by one 48-frame USB packet, 1 ms, every 12.3 to 15.5 min; `fill_ms - setpoint_ms` goes to about -0.8 ms within 6 to 8 s, overshoots to about +0.9 ms, and the trim swings to about -120, +106, -75 ppm):

- `run1\server-a.prev.log` (device opened 14:00:00.65): `fill_ms - target_ms` falls to -0.81 ms at 14:02:05 to 14:02:06 with `delta_ppm` slewing 8 ppm/s to -117.5 at 14:02:10. No counter moves.
- `run2-0db8ac\server-a.prev.log` (device opened 16:36:40.74): -0.83 ms at 16:37:40 to 16:37:41, +0.90 ms at 16:38:05, `delta_ppm` -115.8 at 16:37:45. The next excursion of this process, 16:51:15, is about 13.5 min later, inside the 12.3 to 15.5 min spacing.

Neither run had a wake log, so this is an attribution by signature. The session confirms or refutes it with `LANMIXER_WAKE_LOG` (a step is one wake about 1 ms early, an interval of about 6 ms, with the padding unchanged).

Observations 1 and 5 are the same kind of chain (a loopback client into a local WAV server on one machine) on C and on A. Observations 3 and 4 need a NIC capture during a session after a client restart and after a server restart.

### What has changed since 2026-12-06

The build is `e280ac2`, not `3982fa5`: the pre-lock hold handling (dcf2fb), the burst state file (9c2f1b) and the telemetry counters `restarts` and `timeline_reset` are new. A run that does not reproduce an observation says so with this difference named. The 2026-12-06 binaries are not re-run.

### Session plan (shared with 3ad29e and with afeb67 acceptance 8)

Machines: A is the server (192.168.1.31, adapter "LAN (10 GbE)", output "Speakers (Mesh Card)"); C is the client ("Ethernet 5" at 10 GbE; its address `<C_IP>` on the same /24 is reported by the C agent). A's agents and C's agent exchange text only, through the orchestrator on A. Times are UTC. Neither machine has NTP: the offset of C's clock is taken in every session from A's `session admitted` line and C's `session started` line.

Standing rules (the user's, 2026-12-14):

- Nothing changes a firewall, audio device, default device or format setting. The only setting change is the `lanmixer-test` QoS policy of 3ad29e, added and removed by the human.
- Every server uses a scratch `state_dir` (the client has no state). Nothing reads or writes `%LOCALAPPDATA%\lanmixer`.
- Every process is stopped by the agent that started it, by pid: Ctrl-Break through the scratchpad's `milestone-a\ctrlbreak.ps1` (A sends its 12 lines of text to C), else kill by pid. A check by pid at the end finds none left.
- The human is asked for nothing beyond H1 to H8.

Folders: on A `<scratchpad>\c-session\`; on C `C:\lanmixer-smoke\hw-1214\` (the folder family used on 2026-12-06). All logs are written with `NO_COLOR=1`, processes hidden, stderr to a log file.

**Firewall on A, without a change.** A's inbound allow rules are per program path. Gate 1 read them: they exist (TCP and UDP, Private and Public) for `<scratchpad>\wt\1655a2\target\release\lanmixer.exe`, a path that no longer exists. The A agent creates that folder and copies the `e280ac2` release binary there; the LAN server runs from that path. No rule is added or changed and no file is overwritten. If C cannot connect within 10 s in D0, stop and tell the human; do not answer a firewall prompt.

**P0. Preflight (no lanmixer process; about 15 min, mostly the builds)**

- A agent: `cargo build --release --locked` in the worktree (code commit = `git merge-base HEAD origin/dev` = `e280ac2`); copy the binary as above. Save `lanmixer --list-devices` ("Speakers (Mesh Card)" is the default, engine period minimum 336, default 480; else stop). `Get-NetQosPolicy` empty. `Get-Process lanmixer` finds none. Write and `--validate-config` the configs. Prepare `npcap_tos.py` (3ad29e, Requirements 2) and test it for 5 s.
- C agent: `git status` must be clean (else ask the human; never stash or discard); note the current branch; `git fetch origin`; `git checkout --detach e280ac2`; `git rev-parse --short HEAD` prints `e280ac2`; `cargo build --release --locked`. Read-only checks: the IPv4 address and link speed of "Ethernet 5"; `ping -n 3 192.168.1.31`; `Get-Process lanmixer` finds none; `target\release\lanmixer.exe --list-devices --config <client config>` saved, with the name of the default render endpoint (marked `*`) and its engine periods. Write and validate the three configs. Generate `tone997.wav` (48 kHz, 16-bit, stereo, 997 Hz at -40 dBFS, exactly 10 s so that it loops on a whole number of cycles). Look for the 2026-12-06 logs in `C:\lanmixer-smoke\` (`step1-server.log`, `step1-client.log`) and send every line within 5 s of 12:50:15.97.

Configs (the values not listed are defaults; `max_target_ms` and `target_latency_ms` are not set, as on 2026-12-06):

```toml
# A: server-a.toml (D0, D1 with state-d; L with state-l, both empty at the start)
role = "server"
[network]
bind_ip = "192.168.1.31"
control_port = 55101
audio_port = 55100
mdns_enabled = false
dscp_ef = true
[server]
output_backend = "wasapi"
output_device = "Speakers (Mesh Card)"
master_gain_db = -40.0
state_dir = '<scratchpad>\c-session\state-d'

# C: client-c.toml
role = "client"
[network]
bind_ip = "<C_IP>"
server_addr = "192.168.1.31:55101"
dscp_ef = true
[client]
name = "win-c"
packet_duration_ms = 1.0
capture_mode = "loopback"
capture_device = "<full name of C's default render endpoint from --list-devices>"
reconnect_backoff_ms = 500
```

The recorder on A (phase L only) is `milestone-a\rec-server.toml` and `rec-client.toml` with the device named in full, a scratch `state_dir` and the WAV in `c-session\L\`. The local pair on C (phase X) is a server on 127.0.0.1 (`output_backend = "wav"`, WAV and `state_dir` in `C:\lanmixer-smoke\hw-1214\local\`) and the client config above with `bind_ip = "127.0.0.1"` and `server_addr = "127.0.0.1:55101"`.

Level: C's tone is -40 dBFS and A's `master_gain_db` is -40, so A's DAC gets about -80 dBFS. The tone is audible on C at a low level. Loopback on C is captured before the endpoint volume and mute (S1 probe, 2026-12-04), so the human may mute C's speakers; the agents change no volume. The tone is played by a hidden PowerShell process that the C agent starts (`System.Media.SoundPlayer`, `PlayLooping()`), stopped by pid.

**D0 and D1 (3ad29e; about 4 and 6 min).** As 3ad29e Requirements 4 and 5. In both, A's server runs with `LANMIXER_WAKE_LOG` set, and the session lasts 150 s after `session admitted`, so each gives one more "first 100 s after the first lock" for observation 6. No tone, no recorder. The first client start on C gives afeb67 acceptance 8.

**L. Long C to A run, no QoS policy (37 min; the human is idle)**

Starts only after `Get-NetQosPolicy` shows no policy on both machines. The server uses the empty `state-l`, so the first session is unseeded, as on 2026-12-06.

- A agent, in this order: Npcap capture for 2,400 s into `L\udp.csv` (filter `host <C_IP> and (udp port 55100 or tcp port 55101)`, with the lanmixer sequence number of each datagram as a column; see `crates/lanmixer-protocol/src/packet.rs`); the recorder server and client; the LAN server with `LANMIXER_WAKE_LOG=L\wake-1.log`.
- C agent: start the tone, then the client.
- L1, 20 min from `session admitted`: steady session.
- L2, 10 min: the C agent stops the client (Ctrl-Break, exit code 0), waits 5 s and starts it again; same server process. This is the condition of observation 4 (its silences came 2 and 2.7 min into such a session).
- L3, 5 min: the A agent stops the LAN server and starts it again at once (`wake-2.log`, same `state-l`); the client reconnects by itself. This is the condition of observation 3 (3 s and 20 s after a restart).
- Stop: C the client and the tone; A the server, then the recorder client and server.

**X. Local run on C (8 min; A idle).** Server and client on 127.0.0.1 on C. Tone for 3 min, no tone for 30 s, tone again to 8 min (the 2026-12-06 step 1 pattern). Stop the client, then the server; both exit 0. The C agent reports the counters, then deletes the WAV.

**End.** Both agents: no process of the session is left (by pid); `--list-devices` equals the P0 listing; `Get-NetQosPolicy` empty. C: `git switch` back to the branch noted in P0; the WAVs deleted. A: the recorder WAV is scanned and then deleted.

**Human steps.** The paste blocks for H2 to H7 are given by the agents at the time, with the paths filled in.

- H1 (C, before P0): start the Claude Code session in C's lanmixer clone with Remote Control, and approve the C agent's permission prompts as they come.
- H2 (C, before D0): open one elevated PowerShell and keep it open. Paste: `Get-NetQosPolicy` (expect nothing); `pktmon filter list` (expect none, else stop and say so); `pktmon filter add lanmixer-ctl -t TCP -i 192.168.1.31 -p 55101`; `pktmon start --capture --comp nics --pkt-size 64 --file-name C:\lanmixer-smoke\hw-1214\dscp\c-d0.etl`.
- H3 (C, after D0): paste `pktmon stop` and `pktmon etl2txt C:\lanmixer-smoke\hw-1214\dscp\c-d0.etl --out C:\lanmixer-smoke\hw-1214\dscp\c-d0.txt --verbose --hex`.
- H4 (C, only if D1 runs): paste the `New-NetQosPolicy` command of 3ad29e, then `pktmon start` as in H2 with `c-d1.etl`.
- H5 (A, only if D1 runs): open an elevated PowerShell on A and paste the same `New-NetQosPolicy` command.
- H6 (C, after D1, or after D0 if D1 is skipped): paste `pktmon stop` and the `etl2txt` line for `c-d1` (if D1 ran); `pktmon filter remove`; `Remove-NetQosPolicy -Name lanmixer-test -Confirm:$false` (if added); `Get-NetQosPolicy`; `pktmon filter list` (both expect nothing). Close the window.
- H7 (A, only if H5 was done): paste `Remove-NetQosPolicy -Name lanmixer-test -Confirm:$false` and `Get-NetQosPolicy` (expect nothing). Close the window.
- H8 (both, during L and X, about 45 min): leave both PCs alone: no playback, no heavy use, no sleep. Nothing else is asked.

**What C sends to A (text, small).** Per session: the `capture opened` line, the `session started` and `session ended` lines, every WARN and ERROR line, the start and stop times and exit codes; for D0 and D1 the table of packet count per direction and TOS byte from the `pktmon` text; for X the server's first and last telemetry lines and every telemetry line on which a counter changed; the P0 answers. No WAV and no capture file leaves C.

### Analysis (A, after the session)

For each telemetry line and each event, use A's clock; convert C's times with the measured offset.

- **Observations 2 and 6.** In D0, D1 and L, list every excursion after the first lock of a session: `|fill_ms - setpoint_ms| >= 0.5 ms`, or `delta_ppm` more than 80 ppm from the session's settled value. For each, search the wake log for a wake interval at or below 6.2 ms or at or above 7.8 ms in the 15 s before the onset. A match with the padding unchanged is a render line step (66ca91). An excursion with no match is checked against the NIC capture (a step in the smallest inter-arrival delay) and against `target_ms` changes. State the count of each kind, and give the table of the 2026-12-06 excursions with the signature values above.
- **Observations 3 and 4.** List every increment of `underrun`, `rebuffers`, `restarts`, `reacquires`, `timeline_reset`, `lost`, `late` and `render_faults` in L, and every inter-arrival gap of 20 ms or more in `L\udp.csv`. For each: is it on the 30 s grid (the grid's phase is taken from the gaps of the capture itself); is the sequence continuous across the gap (sent late) or not (lost); is there a wake interval of 10.5 ms or more within 1 s (a render stall); what C's client log has at that time. The classes are: NIC hold on A (on the grid), a gap upstream of A's NIC filter (off the grid, in the capture), a gap after the filter (not in the capture but seen by the server), a render stall, none of these.
- **Observation 5.** The recorder server's counters over L. An increment is reported with its time and what the LAN server's wake log shows then. The recorder WAV is scanned with `milestone-a\scan.py` for zero runs of 1 ms or more inside the tone; the scan is supporting evidence only (it is blind while anything else plays on A).
- **Observation 1.** The counters of X, and the old C log lines around 12:50:15.97 if they still exist.
- An observation that does not recur is closed as "not reproducible" with the durations tried (L1 20 min, L2 10 min, L3 5 min, X 8 min, and the 15 min probe run of 2026-12-06) and the build difference.
- Each lanmixer defect found becomes a story with the log lines and the reproduction; nothing is fixed here. If a gap is upstream of A's filter and C's log is silent, the follow-up is a story for a C-side send capture, not more work here.

## Acceptance

- [ ] The session ran on `e280ac2` on both machines (both `git rev-parse` values in the note) with phases L1 (at least 20 min), L2 (at least 10 min after a client restart, same server process) and L3 (at least 5 min after a server restart), and A's Npcap capture and wake log covered all three; phase X ran at least 8 min on C. A phase that was cut short is named with its real duration.
- [ ] Observations 2 and 6: a note lists every excursion of D0, D1 and L (`|fill_ms - setpoint_ms| >= 0.5 ms`, or `delta_ppm` more than 80 ppm from the settled value, after the first lock) with the wake-log interval that matches it or "no match", gives the 2026-12-06 table, and states the cause (render line step of 66ca91, or another, or unexplained).
- [ ] Observations 3 and 4: a note lists every counter increment of L and every NIC inter-arrival gap of 20 ms or more, each with its class (Requirements, Analysis), and states for each of the two observations a cause, or "not reproducible" with the durations tried.
- [ ] Observation 5: the recorder server's counters over L are in a note with a cause or "not reproducible"; observation 1: the counters of X and the old log lines (or "logs no longer on C") are in a note with a cause or "not reproducible".
- [ ] Each lanmixer defect found is filed as its own story with its log lines and a reproduction (ids in the closing note), or the closing note says that none was found.
- [ ] Hygiene note: every server logged a `state_dir` under the session folders; the pids started on A and on C and the check that none is left; `--list-devices` before and after on both machines; `Get-NetQosPolicy` empty on both at the end; A's server ran from the already allowed path and no firewall rule changed; C's clone is back on its branch; the WAVs are deleted.
- [ ] Hardware report note (docs/hw-report-template.md) for L and X; `git diff --stat origin/dev...HEAD` shows no file under `crates/`.

## [claude] 2026-12-06 17:31 UTC · context
From the 0db8ac run (2026-12-06, build 3982fa5): in the session after a client restart, A played silences of 3.7 + 108.7 ms at 16:52:36.28 and 3.7 + 122.7 ms at 16:53:19.42 (A clock), underrun +2 each, no re-buffer, burst_ms unchanged at 30.66 (the interval was not recorded as a burst, so it spanned a Gap, Reset or stall), fill and target 48.1 ms around them. No NIC capture ran then. A 15 min probe run with an Npcap capture on A (orchestrator scratchpad `probe\run3\`) saw no arrival gap above 40 ms and no such silence. Next time, run the capture (`probe\npcap_frames.py`, filter `udp and src host <client address> and dst port 55100`) for the whole run, and log why an interval is invalid.

## [claude] 2026-12-06 18:39 UTC · context
Test link record (from the 534d97 and 0db8ac runs, 2026-12-06): both machines were wired. A (server) used its "LAN (10 GbE)" adapter (Marvell AQtion driver 3.1.10.0; EEE on, flow control Rx & Tx, adaptive interrupt moderation, RSC on). C (client) used "Ethernet 5", a CalDigit Thunderbolt 10G adapter (Marvell driver 3.2.1.0) at 10 Gbps full duplex on the Private profile (EEE on, adaptive interrupt moderation, flow control Rx & Tx). Both on the same /24 behind one gateway; no NTP on either machine.

## [fable] 2026-12-14 16:37 UTC · decision
Gate 1 (Fable), 2026-12-14. Verdict: APPROVED WITH CHANGES; Requirements and Acceptance are rewritten, the story is moved from backlog to ready and tagged `model:opus` (it keeps `release:0.2.1`). **No split**: one session can cover all six observations, because two are likely explained by evidence that already exists and the other four fit one run.

1. **Observations 2 and 6 probably have a known cause.** The 2026-12-06 server logs show the signature of the Mesh Card's render line step (66ca91, found 2026-12-13): `fill_ms - target_ms` to -0.81 ms and the trim slewing to about -117 ppm at 14:02 (run 1), and -0.83 ms, +0.90 ms and -115.8 ppm at 16:37 to 16:38 (run 2), with the next excursion about 13.5 min later. I read the logs at Gate 1; the numbers are in Requirements. It is an attribution by signature (no wake log existed then), so the session records `LANMIXER_WAKE_LOG` in every phase to confirm or refute it.
2. **The reproduction run is 45 min, human idle:** L1 20 min (fresh, unseeded server), L2 10 min after a client restart on the same server process (the condition of observation 4), L3 5 min after a server restart (the condition of observation 3), then X, 8 min of a local loopback-to-WAV run on C (observation 1). With D0 and D1 of 3ad29e before it the whole session is about 60 min after the builds.
3. **Captures and telemetry:** A's Npcap capture of every datagram with its sequence number for all of L, the server's wake log, the 1 s telemetry lines (which now carry `restarts` and `timeline_reset`), and C's client log. Each counter increment and each arrival gap of 20 ms or more is put in one of five classes (Requirements, Analysis).
4. **The recorder chain on A runs during L.** It was running on 2026-12-06, so it is part of the conditions; its own counters answer observation 5 without a separate A-only story. Its WAV scan is supporting evidence only.
5. **A quiet tone on C (-40 dBFS) and -40 dB master gain on A** (about -80 dBFS at A's DAC). It keeps a real stream on C's endpoint, as in the runs being reproduced. The human may mute C's speakers: the S1 probe showed that loopback on C is taken before volume and mute. Counters, not listening, decide.
6. **Not a like-for-like re-run.** The build is `e280ac2`, not `3982fa5`; dcf2fb and the burst state file changed the pre-lock and reconnect behaviour. "Not reproducible" must name that. The old binaries are not re-run.
7. **A's firewall is not changed.** Its inbound allow rules are per program path. The session's server binary is copied to `<scratchpad>\wt\1655a2\target\release\lanmixer.exe`, a path that already has allow rules and no file. This reuses an approval the user gave for an earlier lanmixer build; the orchestrator should tell the human before the session. The alternative is a firewall prompt, which the standing rules exclude.
8. **Limits accepted:** 37 min may not reproduce an event seen twice in 3.5 min once and not at all in 15 min; the story then closes with "not reproducible". There is no capture on C's send side during L (it would need an elevated 40 min `pktmon` run); a gap upstream of A's NIC filter with a silent C log becomes a follow-up story.
9. The session plan in this story is the one plan for 3ad29e (D0, D1) and afeb67 acceptance 8 (the first client start). 1a0079 is not part of it.
