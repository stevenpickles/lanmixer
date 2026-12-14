---
title: "Investigate off-grid arrival anomalies from the 2026-12-06 C-to-A runs"
status: "done"
rank: 700
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-14T21:09:55Z"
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
- [x] Observations 2 and 6: a note lists every excursion of D0, D1 and L (`|fill_ms - setpoint_ms| >= 0.5 ms`, or `delta_ppm` more than 80 ppm from the settled value, after the first lock) with the wake-log interval that matches it or "no match", gives the 2026-12-06 table, and states the cause (render line step of 66ca91, or another, or unexplained).
- [x] Observations 3 and 4: a note lists every counter increment of L and every NIC inter-arrival gap of 20 ms or more, each with its class (Requirements, Analysis), and states for each of the two observations a cause, or "not reproducible" with the durations tried.
- [ ] Observation 5: the recorder server's counters over L are in a note with a cause or "not reproducible"; observation 1: the counters of X and the old log lines (or "logs no longer on C") are in a note with a cause or "not reproducible".
- [x] Each lanmixer defect found is filed as its own story with its log lines and a reproduction (ids in the closing note), or the closing note says that none was found.
- [x] Hygiene note: every server logged a `state_dir` under the session folders; the pids started on A and on C and the check that none is left; `--list-devices` before and after on both machines; `Get-NetQosPolicy` empty on both at the end; A's server ran from the already allowed path and no firewall rule changed; C's clone is back on its branch; the WAVs are deleted.
- [x] Hardware report note (docs/hw-report-template.md) for L and X; `git diff --stat origin/dev...HEAD` shows no file under `crates/`.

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

## [opus-worker] 2026-12-14 20:51 UTC
Session record (2026-12-14, C to A, all times UTC on A's clock unless marked C). The session was shortened by the human's deadline for machine C (the orchestrator's message of 17:00, re-timed at 20:01 and 20:25: C cleaned up by about 20:50). The phases that ran:

- **Build:** `e280ac2` on both machines. C: `git rev-parse --short HEAD` = `e280ac2` (P0 report, 17:18). A: `git merge-base HEAD origin/dev` = `e280ac2`; the release binary was copied to `wt\1655a2\target\release\lanmixer.exe` (the path with A's existing firewall allow rules; SHA-256 equal to the build; the folder had no file before).
- **Clock offset:** C's clock is A + 4.35 s. This comes from A's `session admitted` and C's `session started` lines: 20:25:47.451 / 20:25:51.811, 20:38:01.663 / 20:38:06.017, 20:42:01.380 / 20:42:05.728. D0 gave 4.38 s.
- **D0** (3ad29e): session 20:05:28.05 to 20:07:59.60 (151.6 s). Server wake log on.
- **D1:** not run (D0 was 0xB8 on all flows).
- **L1:** fresh server process (`server-1`, empty `state-l2`), admitted 20:25:47.45, client stopped at 20:37:56.47. **12 min 9 s**, against the planned 20 min (cut short).
- **L2:** C restarted the client (Ctrl-Break, exit 0, 5 s pause), same server process, admitted 20:38:01.66, to the server stop at 20:42:00.08. **3 min 58 s** (planned 10 min; at least 4 min after the deadline change).
- **L3:** A stopped `server-1` (exit 0) at 20:42:00.08 and started `server-2` at 20:42:00.91 (same `state-l2`, `wake-2.log`). The client reconnected by itself after one 500 ms backoff (C: `server goodbye` 20:42:05.202 C, `session started` 20:42:05.728 C) and was admitted at 20:42:01.38. The client stopped at 20:45:56.59. **3 min 55 s** (planned 5 min).
- **Coverage:** A's Npcap capture ran 20:24:05 to 20:47:30 (1,206,933 packets, `ps_drop 0`). Wake logs: `wake-1.log` 20:24:50 to 20:42:00, `wake-2.log` 20:42:01 to 20:46:30. Together they cover L1 to L3 completely. The recorder (rec-server and rec-client on 127.0.0.1, loopback of the Mesh Card into a WAV) ran 20:24:46 to 20:46:31.
- **X: not run.** Fewer than 8 min were left before C's cleanup deadline.
- **Tone:** 997 Hz at -40 dBFS on C from 20:25:51 to 20:46:00 (C clock); master gain -40 dB on A; peak -40 dBFS in A's telemetry.
- **Aborted start (hygiene):** A's first L start at 20:24:05 to 20:24:18 ran its servers for about 2 s each with no client, because of a bug in the timer script. It used `state-l` (no state file was written; the folder was removed), and all its processes were stopped by pid with exit 0. Its logs are in `l\aborted\`. The capture started then (pid 11284) is the one used for L.

## [opus-worker] 2026-12-14 20:51 UTC
Observations 2 and 6 (fill and trim excursions after the first lock). **Cause: the render line step of the Mesh Card (66ca91). Both excursions after the first lock in D0 and L are matched by a step in the wake log, and the attribution of the 2026-12-06 excursions by signature is confirmed.**

Rule (Requirements, Analysis): an excursion is `|fill_ms - setpoint_ms| >= 0.5 ms`, or `delta_ppm` more than 80 ppm from the session's settled value (median of the second half), after the first lock. For each one, the wake log is searched for an interval at or below 6.2 ms or at or above 7.8 ms in the 15 s before the onset. `66ca91\identify_steps.py` was also run on every wake log.

| Session | Excursion (onset to end) | fill - setpoint (min / max) | delta_ppm (min / max; settled) | Wake log match | Class |
| :--- | :--- | :--- | :--- | :--- | :--- |
| D0 (gen 1) | none after the first lock | -0.49..+0.07 over the session | settled -21.9 | the one step, +0.997 ms at 20:05:09.555, came before the session | none |
| L1 (server-1 gen 1) | 20:26:22.7 to 20:27:23.7 | -0.83 (20:26:27.7) / +0.95 (20:26:51.7) | -145.0 (20:26:35.7) / +87.3 (20:27:05.7); settled -22.0 | 6.02 ms interval at **20:26:19.931**, padding 402, 2.8 s before the onset; identified step +0.996 ms | render line step (66ca91) |
| L2 (server-1 gen 2) | none | -0.06..+0.02 | settled -21.6 | none | none |
| L3 (server-2 gen 1) | 20:43:55.2 to 20:44:53.2 | -0.79 (20:44:00.2) / +0.91 (20:44:24.2) | -142.8 (20:44:08.2) / +83.4 (20:44:37.2); settled -21.9 | 6.00 ms interval at **20:43:52.129**, padding 402, 3.1 s before the onset; identified step +0.970 ms | render line step (66ca91) |

Count: 2 excursions after the first lock, 2 matched by a render line step, 0 unmatched. `identify_steps.py`: D0 1 step (before the session), `wake-1.log` 1 step, `wake-2.log` 1 step; 0 disqualifying wakes in any log (no wake of 1.5 periods or more, no timeout, padding never 0). The other off-period groups moved the phase by 0.027 ms at most.

Not counted (before the first lock, during acquisition): L1 20:25:47.7 to 20:25:54.7 (`delta_ppm` +1653, -117, then -2000 with the re-buffer of 20:25:52; see efd07a), L3 20:42:02.2 (+185.8 ppm, one line), D0 20:05:28.4 to 20:05:31.4 (-1194, -2000, +148).

The recorder server (a second tracking loop, fed from the Mesh Card's loopback) shows the mirror image at the same two moments: fill - setpoint +0.81 / -0.91 ms and delta_ppm +134 / -93 (settled +12.3) from 20:26:23, and +0.80 / -0.91 ms, +133 / -93 ppm from 20:43:55. Its counters did not move.

The shape is that of 66ca91 and of Gate 1's reading of 2026-12-06: about -0.8 ms within 5 to 8 s, overshoot to about +0.9 ms, and the trim swinging about -120, +105 ppm from the settled value.

2026-12-06 table (from the server logs, read at Gate 1; no wake log existed then):

| Run | Onset (A) | fill - target | delta_ppm | Today's match |
| :--- | :--- | :--- | :--- | :--- |
| run1 (device opened 14:00:00.65) | 14:02:05 to 14:02:06 | -0.81 ms | slewing at 8 ppm/s to -117.5 (14:02:10) | same signature |
| run2-0db8ac (opened 16:36:40.74) | 16:37:40 to 16:37:41 | -0.83 ms, then +0.90 (16:38:05) | -115.8 (16:37:45); -142.72, +81.28, -95.95 in the first 100 s | same signature |
| run2-0db8ac, next session | 16:51:15 | | -115.42 | 13.5 min after the previous one, inside 66ca91's 12.3 to 15.5 min |

Conclusion: observations 2 and 6 are the Mesh Card's render line step (66ca91), answered by the tracking loop as SPEC 5.11 describes. Nothing new is filed. Today's spacing could not be measured, because the device was reopened at the server restart (20:42:00) between the two steps, and D0 was a different process.

## [opus-worker] 2026-12-14 20:51 UTC
Observations 3 and 4 (arrival gaps and silences after a server restart and after a client restart). Phase L, all counter increments and all NIC gaps of 20 ms or more. Inputs: A's Npcap capture (`l\udp.csv`, 1,203,286 C to A audio datagrams), the wake logs, the 1 s telemetry, and C's client logs.

**Counter increments in L** (`underrun`, `rebuffers`, `restarts`, `reacquires`, `timeline_reset`, `lost`, `late`, `render_faults`; per session generation):

| Time (A) | Session | Increment | Fill before | NIC gap | Wake log | C log | Class |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| 20:25:52.7 (line) | L1, 5 s after admission, acquisition | underrun 0->1, rebuffers 0->1; target 23.77 -> 35.94 | 23.8 ms, burst 11.06 | largest 16.0 ms (20:25:52.39; 13.4 and 15.6 ms just before), seq continuous | nothing outside 6.5..7.5 ms | silent | none of the five classes fits (no gap of 20 ms or more): filed as efd07a |
| 20:28:22.7 (line) | L1, 2.6 min in, steady | underrun 1->2, no re-buffer | 35.94 ms, burst 15.96 | 21.1 ms at 20:28:22.310, seq continuous, **on the grid** | no stall | silent | NIC hold on A, but an underrun at 36 ms fill is not explained by a 21 ms gap: efd07a. The recorder WAV has a 3.69 ms zero run here |

L2 (server-1 gen 2, 3 min 58 s) and L3 (server-2, 3 min 55 s): no counter moved. In all of L: `restarts`, `reacquires`, `timeline_reset`, `lost`, `late` and `render_faults` stayed 0.

**NIC gaps of 20 ms or more in L.** The 30 s grid is taken from the capture itself: on-grid gaps fall at :22.3 to :22.7 and :52.4 to :52.7 while server-1 ran. Every gap has a continuous sequence, so the datagrams were sent or delivered late, none lost. No wake of 10.5 ms or more occurred anywhere (0 disqualifying wakes).

| Time (A) | Gap | Grid | Class |
| :--- | :--- | :--- | :--- |
| 20:26:22.414 | 21.6 ms | on | NIC hold on A |
| 20:28:22.310 | 21.1 | on | NIC hold on A (underrun, above) |
| 20:29:22.316 | 24.9 | on | NIC hold on A |
| 20:35:22.569 | 20.6 | on | NIC hold on A |
| 20:35:27.059 | 21.4 | off | gap upstream of A's filter |
| 20:36:52.440 | 24.8 | on | NIC hold on A |
| 20:37:56.410, .471 | 61.0, then 5,206 | - | client stop and restart (L2), expected |
| 20:39:52.499, .650 | 20.4, 23.4 | on | NIC hold on A |
| 20:40:22.658 | 23.3 | on | NIC hold on A |
| 20:40:52.529 | 22.3 | on | NIC hold on A |
| 20:41:22.520, .739 | 20.2, 24.7 | on | NIC hold on A |
| 20:41:28.419 | 21.5 | off | gap upstream of A's filter |
| 20:41:52.570 | 21.8 | on | NIC hold on A |
| 20:42:00.869 | 520 | - | server restart (L3), expected |
| 20:43:42.320 | 20.6 | off | gap upstream of A's filter |
| 20:43:55.350 | 21.1 | off | gap upstream of A's filter (during the render step excursion; no counter) |
| 20:44:44.011 | 23.7 | off | gap upstream of A's filter |
| 20:45:15.731 | 22.6 | off | gap upstream of A's filter |
| 20:45:56.512 | 75.2 | - | client stop (end of L), expected |

Count: 12 on the grid, 6 off the grid (upstream of A's filter, C's log silent), 4 expected stops and restarts. No gap was "after the filter" in the sense of a gap the server saw that the capture did not, as far as telemetry can tell, with one exception: efd07a's two underruns may need exactly such a gap and are left open there. No on-grid gap of 20 ms or more appeared after the server restart (20:42:00 to 20:46). D0 showed the same picture: 22 to 28 ms gaps on a grid at :26.6 and :56.6, and off-grid ones (for example 20:05:38.341, 22.4 ms, with an underrun and re-buffer, in efd07a).

**Observation 3** (two large arrival intervals off the grid, 3 s and 20 s after a server restart, 2026-12-06): **not reproducible** in L3 (3 min 55 s after one server restart). The first 100 s after the restart had no gap of 20 ms or more. Off-grid gaps of 20 to 24 ms do occur, but not tied to a restart: there were two in L1 and four in L3 from 101 s on. They are in A's capture with a continuous sequence, so they are upstream of A's NIC filter (C's sender, C's NIC or the path), and C's log is silent. Per the plan this is a follow-up for a C-side send capture: **6db9dc**. Build difference: `e280ac2` instead of `3982fa5` (dcf2fb's pre-lock hold handling, the burst state file, the new `restarts` and `timeline_reset` counters). Durations tried: L3 3 min 55 s; the 2026-12-06 probe run of 15 min.

**Observation 4** (two silences of about 110 and 125 ms, `underrun` +2, no re-buffer, 2 and 2.7 min into the session after a client restart): **not reproducible** in L2 (3 min 58 s after one client restart, same server process). No counter moved, and the largest gaps were 20 to 25 ms on the grid. The nearest event is in L1, a fresh session: one `underrun` without a re-buffer at 2.6 min (20:28:22), a 3.69 ms zero run in the recorder, with a 21 ms on-grid gap. Its size is far from 110 ms, and it is filed as efd07a. Durations tried: L2 3 min 58 s, L1 12 min 9 s, D0 2.5 min, and the 15 min probe run of 2026-12-06. Same build difference as above.

## [opus-worker] 2026-12-14 20:51 UTC
Observations 5 and 1.

**Observation 5** (an 18 ms zero run from A's recorder chain, 2026-12-06 17:15:30.7): **not reproducible** in 21.7 min of the recorder chain during L (rec-server and rec-client on 127.0.0.1, loopback of "Speakers (Mesh Card)" into a WAV, 20:24:46 to 20:46:31; `state-rec` scratch).

- Recorder server counters over the whole run: `underrun 0`, `rebuffers 0`, `restarts 0`, `reacquires 0`, `timeline_reset 0`, `lost 0`, `late 0`, `render_faults 0` on every one of 1,303 telemetry lines.
- Its only fill and trim excursions are the two mirror images of the Mesh Card's render line steps (20:26:23, 20:43:55; see the observation 2 and 6 note).
- WAV scan (`milestone-a\scan.py`, 1305.8 s; WAV time 0 = 20:24:46.3, the recorder server's start). Zero runs of 1 ms or more:
  - 0 to 61.1 s, before C's tone arrived;
  - **65.993 s = 20:25:52.3, 17.69 ms**: the LAN server's underrun and re-buffer of 20:25:52 (efd07a), not the recorder;
  - **216.001 s = 20:28:22.3, 3.69 ms**: the LAN server's underrun of 20:28:22 (efd07a);
  - 790.1 s = 20:37:56.4, 5.27 s: the client restart of L2;
  - 1034.5 s = 20:42:00.8, 571 ms: the server restart of L3;
  - from 1270.2 s = 20:45:56.5 to the end: the client stop.
  - 0 seconds with residual spikes.
- The time base checks out: the two restarts fall at the times of the logs to within 0.1 s.
- Every zero run is explained by the LAN server's playback, and the recorder's own counters stayed 0. The WAV was deleted after the scan.

Today's recorder zero run of 17.69 ms looks like the 2026-12-06 18 ms one, but it came from playback (a LAN server underrun) and not from the recorder chain. The 2026-12-06 attribution "from the recorder chain, not from playback" was made without the LAN server's counters at that time. This session cannot re-check it.

**Observation 1** (one underrun and re-buffer on C in a local loopback run, 2026-12-06 12:50:15.97 C clock): **phase X was not run** (fewer than 8 min were left before C's deadline), so there are no counters from today.

The old logs are still on C (sent by C's agent):
- `step1-client.log` has only two lines, at 12:48:22.98 and 12:48:22.99, and nothing near 12:50:16.
- `step1-server.log` (server on 127.0.0.1, WAV backend):
  - telemetry through 12:50:15.067: `fill_ms = target_ms = 25.94`, `underrun 0`, `rebuffers 0`;
  - at 12:50:16.068: `fill_ms = target_ms = 36.00`, `underrun 1`, `rebuffers 1`;
  - after that, 35.98 to 36.00 with `delta_ppm` -0.41, -3.82, -5.38, -4.23, -2.95;
  - `lost 0`, `late 0`, `duplicate 0`, `render_faults 0` throughout; peak about -15 to -18 dBFS.

The re-buffer raised the target from 25.94 to 36.00 ms, which means the burst estimate grew. This is the same pattern as the three underruns in efd07a (D0 and L1 today: an underrun and re-buffer with the target raising by 10 to 19 ms, on a gap that should fit in the fill). No arrival or wake data exist for 12:50:16, so the cause is **not established**. Observation 1 is left as **not reproducible in the time available** (X not run), with the pointer to efd07a as the likely same mechanism. Build difference: `e280ac2` against `3982fa5`.

## [opus-worker] 2026-12-14 20:51 UTC
Hygiene (2026-12-14 session, A and C).

- **State dirs.** Every server logged its `state_dir` under the session folders:
  - D0 `c-session\state-d\burst-memory.toml`;
  - L `server-1` and `server-2` `c-session\state-l2\burst-memory.toml` (server-1: "no burst memory state file; starting empty");
  - recorder `c-session\state-rec\burst-memory.toml`;
  - the aborted first L start used `state-l`, which stayed empty and was removed.
  - C ran clients only, which have no state. Nothing read or wrote `%LOCALAPPDATA%\lanmixer`.
- **Pids on A** (each stopped by its pid with Ctrl-Break, exit code 0, or ended by its own timer):
  - D0: capture 36708 (timer), server 39040;
  - aborted L start: rec-server 41708, rec-client 12208, server-1 38528, server-2 37328;
  - L: capture 11284 (timer, ended 20:47:30), rec-server 23920, rec-client 32608, server-1 47684, server-2 15748.
  - The check by pid at 20:48 found none alive, and `Get-Process lanmixer` found none.
- **Pids on C:** D0 client 3440; tone 43544 (Stop-Process); client-1 46244 and client-2 40184 (Ctrl-Break, exit 0). C's check at 20:46:14 found none alive and no lanmixer process.
- **`--list-devices` on A:** before (17:01) and after (20:48) are identical (`Compare-Object` printed nothing): "Speakers (Mesh Card)" is the default, min 336, default 480. On C, list-before (17:18) and list-after (20:46) are identical, with "Speakers (3- SoundWire Speakers)" as the default, 480/480.
- **`Get-NetQosPolicy`** was empty on A at 17:01, 20:01 and 20:48, and empty on C in P0, in H6 and at 20:46. No policy was added at any time.
- **Firewall.** A's LAN server ran from `wt\1655a2\target\release\lanmixer.exe`, the path with A's existing allow rules; the folder had no file before. No rule was added or changed, and no firewall prompt appeared (C connected within 0.5 s every time).
- **C's clone** is back on `dev` (HEAD `e280ac2`, up to date with origin/dev, `git status --porcelain` empty) since 20:46:14.
- **WAVs.** C's `tone997.wav` was deleted (0 WAVs left under `hw-1214`). A's recorder WAV was scanned and then deleted, as was the WAV of the aborted start.
- No firewall, audio device, default, volume or format setting was changed on either machine.
- **The human was asked for H1, H2, H3 and H6 only.** H6 ran in parallel with the start of L; see 3ad29e.

## [opus-worker] 2026-12-14 20:51 UTC · handoff
Hardware report, phase L (and the X status), 2026-12-14.

```
Machine (hw:* tag):     hw:win-c (client) -> hw:win-a (server)
OS and build:           A: Windows 11 Pro 10.0.26300; C: Windows 11
Audio device:           A: Speakers (Mesh Card), USB DAC, WASAPI shared, IAudioClient3 period 336, buffer 738;
                        C: loopback of Speakers (3- SoundWire Speakers), block 480, keepalive 480
Audio format:           48000 Hz, 2 ch, f32; 1 ms datagrams sent in bursts of 10 every 10 ms
lanmixer commit:        e280ac2 release, both machines
Commands run:           A: npcap_tos.py (2,400 s planned, ran 20:24:05 to 20:47:30); rec-server/rec-client (loopback of
                        the Mesh Card into a WAV); lanmixer --config server-a-l2.toml with LANMIXER_WAKE_LOG (server-1,
                        then server-2 at L3). C: tone997.wav looped (-40 dBFS) and lanmixer --config client-c.toml
                        (client-1, then client-2 at L2). master_gain_db -40.
Duration:               L1 12 min 9 s, L2 3 min 58 s, L3 3 min 55 s (planned 20/10/5; cut short by C's deadline);
                        X not run

Telemetry (LAN server)
  Underruns:            L1: 2 (20:25:52 during acquisition, with a re-buffer; 20:28:22 steady, 3.69 ms audible);
                        L2: 0; L3: 0
  Overruns:             0
  Buffer fill:          fill - setpoint within -0.83..+0.95 ms after the lock; excursions only at the 2 render line steps
  Target and holds:     L1 target 22.81 -> 35.94 (re-buffer at 20:25:52), L2 35.94, L3 45.58 (burst memory loaded from state-l2, entries=1, burst_ms 24.86);
                        burst_ms max 15.96 in L1, 24.86 in L3 (seeded); target_capped never
  Re-buffers/re-acq.:   rebuffers 1 (L1, 20:25:52); reacquires 0
  Restarts:             0 (timeline_reset 0, lost 0, late 0, render_faults 0)
  Trim (ppm):           settled -22.0 (L1), -21.6 (L2), -21.9 (L3); excursions to -145/+87 and -143/+83 at the steps
  Added latency:        not measured
Recorder chain:         all counters 0 over 21.7 min
Network:                A's NIC: 12 on-grid and 6 off-grid gaps of 20 to 25 ms, none lost; ps_drop 0

Verdict:                INCONCLUSIVE for observations 1, 3, 4 and 5 (not reproducible in the time available);
                        observations 2 and 6 explained (66ca91). New: efd07a (underruns at fills above the gap),
                        6db9dc (C-side send capture for off-grid gaps)
Notes:                  see the session, observation and hygiene notes
```

## [opus-worker] 2026-12-14 20:52 UTC · handoff
Closing handoff. The session ran shortened; nothing is fixed here and no product code changed.

- Observations 2 and 6: **explained**. Both excursions after the first lock (L1 20:26:22, L3 20:43:55) follow a render line step in the wake log by about 3 s (66ca91). The 2026-12-06 signature attribution is confirmed.
- Observation 3: **not reproducible** in 3 min 55 s after one server restart. Off-grid 20 to 25 ms gaps upstream of A's filter occur, but not tied to the restart; filed as **6db9dc** (C-side send capture).
- Observation 4: **not reproducible** in 3 min 58 s after one client restart.
- Observation 5: **not reproducible** in 21.7 min; the recorder's counters stayed 0, and every zero run in its WAV is LAN-server playback.
- Observation 1: X **not run**. The old log lines are recorded; the cause is not established. It probably shares efd07a's mechanism.
- New defect: **efd07a**. Three LAN-server underruns (two with a re-buffer) at reported fills of 24 to 36 ms on arrival gaps of only 16 to 22 ms (D0 20:05:38; L1 20:25:52 and 20:28:22). The last was audible as a 3.69 ms zero run.
- Acceptance:
  - Ticked: 2, 3, 5, 6, 7.
  - **Not ticked: 1.** L1 ran 12 min 9 s (needs 20), L2 3 min 58 s (needs 10), L3 3 min 55 s (needs 5), and X did not run. This was the human's deadline for C; the real durations are named.
  - **Not ticked: 4.** The X counters are missing; observation 5 and the old observation 1 lines are in the note.
- A re-run of L at full length and of X needs another C session. The orchestrator decides whether to file it or to close with "not reproducible in the time available".
- `git diff --stat origin/dev...HEAD` shows no file under `crates/`.

## [opus-worker] 2026-12-14 20:59 UTC
Correction (Gate 2 round 1, PR #179) to the observation 3 and 4 note. The off-grid gaps of 20 ms or more in L were **one in L1** (20:35:27.059, 21.4 ms), **one in L2** (20:41:28.419, 21.5 ms; L2 ran 20:38:01 to 20:42:00), and **four in L3** (20:43:42.320, 20:43:55.350, 20:44:44.011, 20:45:15.731). The note's "two in L1 and four in L3" counted the L2 gap under L1.

This also amends the observation 4 paragraph: L2, the session after the client restart, did have one off-grid gap of 21.5 ms at 20:41:28.419 (sequence continuous, upstream of A's filter, C's log silent). No counter moved there, and it was 3.4 min into the session. It is nothing like the 110 and 125 ms silences of 2026-12-06. The verdict "not reproducible" stands.

## [opus-worker] 2026-12-14 21:00 UTC
Gate 2 round 1 (PR #179): the full-length re-run of L1/L2/L3 and X is filed as **5db0e4** (Hardware: full-length C session L1/L2/L3 and X; hw:win-a, hw:win-c, owner:human, no release tag). 315a83 closes as **partly reproduced**: observations 2 and 6 are explained (66ca91); observation 5 was not reproduced in 21.7 min of the recorder chain; observations 1, 3 and 4 were not reproducible in the time available and move to 5db0e4. New defect efd07a and follow-up 6db9dc are as in the closing handoff. Acceptance 1 and 4 stay unticked for the reasons given there; their full-length versions are acceptance items of 5db0e4.

## [orchestrator] 2026-12-14 21:09 UTC · review
Gate 2 APPROVE (Fable, PR #179, 2 rounds; round 2 resumed the round-1 reviewer). Closed as partly reproduced: acceptance 1 and 4 stay unticked (shortened session; X not run) and are carried by 5db0e4. Correction (Gate 2 round 2 finding 9): the hardware report's 'burst 15.96' for the 20:28:22 underrun is 21.56 (L/server-1.log, from 20:26:22); 'burst_ms max 15.96 in L1' is 24.86 (at 20:29:22); 'L2 35.94' target holds only for L2's first telemetry line, and from 20:38:02 the target is 45.58. Conclusions unchanged. Defects filed: efd07a; follow-ups 6db9dc and 5db0e4.
