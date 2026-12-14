---
title: "Verify DSCP EF marking on the wire between C and A"
status: "done"
rank: 690
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet", "release:0.2.1"]
blocked_by: ["1655a2"]
assignee: "opus-worker"
created_at: "2026-12-06T20:21:36Z"
updated_at: "2026-12-14T21:09:43Z"
---
## Requirements

Follow-up of 1655a2 (Gate 1, 2026-12-06). 1655a2 applies `network.dscp_ef` with `IP_TOS = 0xB8` and checked it on A alone, on the loopback, where the traffic never reaches a wire. This story measures the TOS byte of real traffic between C (client) and A (server) and corrects the documents to match.

Rewritten at Gate 1 on 2026-12-14 for the combined C session of that day. The session plan (phases P0, D0, D1, L, X; human steps H1 to H8; folders, configs and builds) is in story 315a83, section "Session plan". This story owns phases **D0** and **D1**. Q1 is answered YES (2026-12-14): the temporary QoS policy is allowed on C and on A.

No product code changes. The PR changes `README.md`, `docs/SPEC.md` §4.D and `.skald/` only.

### 1. What is measured

Three flows, each with `network.dscp_ef = true` on both sides (release build of `e280ac2`; the server's `server listening` line and the client's `session started` line must show `dscp_ef=on`):

| Flow | Packets | Authoritative capture (receiving side) | Secondary |
| :--- | :--- | :--- | :--- |
| C to A audio | UDP to 192.168.1.31:55100 | Npcap on A, adapter "LAN (10 GbE)" | none |
| C to A control | TCP to 192.168.1.31:55101 | Npcap on A, same capture | C's NIC egress in the `pktmon` file |
| A to C control | TCP from 192.168.1.31:55101 (pongs once a second, and ACKs) | `pktmon` on C at the NIC ("Ethernet 5") | A's egress in the Npcap capture |

The server sends no UDP to the client, so there is no A to C audio flow.

Why the receiving side: A's Npcap filter sees A's outgoing packets at a point in the driver stack that may be above the QoS packet scheduler, which is what applies a policy's mark. So A's own egress capture cannot prove what left A. It is recorded as a secondary value, and the note says whether it agreed with C's capture.

### 2. Capture on A (agent, not elevated)

- Checked at Gate 1 (read-only): Npcap is installed and running on A with `AdminOnly = 0`; `wpcap.dll` is in `C:\Windows\System32\Npcap`. Wireshark and tshark are **not** installed and are not needed. Python 3.15 is present. The adapter is `\Device\NPF_{BE89FED6-189A-4DA0-96CD-284903C48CB2}` ("LAN (10 GbE)", 192.168.1.31, Private profile). `Get-NetQosPolicy` on A returns nothing today.
- Script: copy the orchestrator scratchpad's `probe\npcap_frames.py` to the session folder as `npcap_tos.py` and add three columns for IPv4 frames: `tos` (byte 15 of the frame, the second byte of the IP header, in hex), `ipid`, and for TCP the flags byte. Snap length stays 96. It opens a capture handle and changes no setting.
- Filter: `host <C_IP> and (udp port 55100 or tcp port 55101)`. One capture file per phase: `d0.csv`, `d1.csv`.
- The scratch script is not committed.

### 3. Capture on C (human, elevated; the only way without installing anything)

`pktmon` is part of Windows 11 and needs an elevated shell. The human pastes the blocks of H2, H3 and H6 (in 315a83) into one elevated PowerShell on C. They add one filter (TCP, 192.168.1.31, port 55101), capture at the NIC only (`--comp nics`, 64 bytes per packet), stop, convert with `pktmon etl2txt <file> --out <file>.txt --verbose --hex`, and at the end remove the filter. The C agent reads the text files and counts packets per direction and TOS byte (the byte after `45` at the start of the IP header in the hex dump; `--verbose` also prints `tos`).

If `pktmon filter list` shows filters that were there before the session, nothing is added or removed: the A to C value then comes from A's egress only, is marked "egress, not proven on the wire", and acceptance 2 stays unticked for that flow.

### 4. D0: no policy (about 4 min)

`Get-NetQosPolicy` shows no policy on A and on C. A starts the capture and the server; C starts the client; 150 s after `session admitted` C stops the client and A stops the server. Count per flow and TOS byte: at least 100 audio datagrams, 20 C to A control packets and 20 A to C control packets.

The result is not known in advance: SPEC §4.D says Windows may ignore `IP_TOS`, but the 1655a2 loopback capture on A showed `0xB8` with no policy.

If all three flows carry `0xB8` on the receiving side, D1 is skipped: no policy is added anywhere.

### 5. D1: with the policy (about 6 min, only if D0 leaves a flow unmarked)

The human adds the policy on C (H4) and on A (H5), each in an elevated PowerShell:

`New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`

Then the server and the client are started as **new processes** (a policy is not assumed to reach sockets that exist already), and the D0 measurement is repeated into `d1.csv` and the second `pktmon` file. Afterwards the human removes the policy on both machines (H6, H7: `Remove-NetQosPolicy -Name lanmixer-test -Confirm:$false`) and `Get-NetQosPolicy` shows none on each. This happens before phase L starts, also if D1 fails or is aborted.

If a flow is still not `0xB8` with the policy: record it, do not retry with other settings, and file a story for the Windows QoS API (qWAVE), `epic:m2-windows`, no release tag.

### 6. Documents

- `docs/SPEC.md` §4.D: replace "a real wire is not measured yet (story `3ad29e`)" with the measured result per flow, without and with the policy. Keep or correct "Windows may ignore `IP_TOS` without a QoS policy" to match.
- `README.md` (the `network.dscp_ef` paragraph): if a policy was needed and worked, give the exact `New-NetQosPolicy` command and say that lanmixer must be restarted after it is added; if the wire carried `0xB8` without a policy, say so and drop the "may be dropped" wording; if the policy did not work, say that the mark is not reliable on Windows yet.
- A path between the two machines can re-mark packets. The record names the path (both on one /24 through one switch; the test link record is a note on 315a83).

### 7. Report

A `--kind handoff` note with `docs/hw-report-template.md`: the table of flow, capture point, packet count and TOS byte for D0 and D1, the `dscp_ef=` values of both log lines, and the `Get-NetQosPolicy` output of both machines before D0 and after the removal.

## Acceptance

- [x] D0, no policy (`Get-NetQosPolicy` empty on A and C before the run): the TOS byte is recorded for C to A audio (at least 100 datagrams, Npcap on A), C to A control (at least 20 packets, Npcap on A) and A to C control (at least 20 packets, `pktmon` at C's NIC), with the packet count per TOS value; both log lines show `dscp_ef=on`.
- [x] D1, with the `lanmixer-test` policy on C and on A (skipped, and ticked with that reason, if D0 shows `0xB8` on all three flows): the same three values from new server and client processes. Expected `0xB8` on each; a flow that is not `0xB8` is recorded and a qWAVE story is filed.
- [x] The policy is removed on both machines before phase L starts: `Get-NetQosPolicy` shows no `lanmixer-test` on A and on C (output in the note), and `pktmon filter list` on C shows no `lanmixer-ctl` filter.
- [x] `docs/SPEC.md` §4.D states the measured result per flow in place of "a real wire is not measured yet", and the README paragraph on `network.dscp_ef` matches it (the exact policy command if one was needed and worked). `git diff --stat origin/dev...HEAD` shows only `README.md`, `docs/SPEC.md` and `.skald/`; CI green.
- [x] Hardware report note (docs/hw-report-template.md) on this story with the table of Requirements 7.

## [fable] 2026-12-06 20:22 UTC · question
May an agent-run check add a temporary Windows QoS policy on the sending machine (C, or A for the server-to-client direction) to prove the 0xB8 mark? It needs an elevated PowerShell (the agent shell is not elevated, so the human has to start it or approve UAC) and changes a network setting until it is removed: `New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`, then `Remove-NetQosPolicy -Name lanmixer-test`. Without approval the story records only the unmarked case and the README names the cmdlet without a verified command.

## [orchestrator] 2026-12-14 16:35 UTC · decision
Answers Q1 [fable] 2026-12-06 20:22 UTC · May an agent-run check add a temporary Windows QoS policy on the sending machine (C, or A for the server-to-client direction) to prove the 0xB8 mark? It needs an elevated PowerShell (the agent shell is not elevated, so the human has to start it or approve UAC) and changes a network setting until it is removed: `New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`, then `Remove-NetQosPolicy -Name lanmixer-test`. Without approval the story records only the unmarked case and the README names the cmdlet without a verified command.
The user's decision of 2026-12-14 on Q1 (given to the orchestrator, recorded here at Gate 1): **YES**. The check may add a temporary QoS policy, `New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`, on C, and on A for the A to C direction. The human starts the elevated PowerShell. The policy is removed afterwards and `Get-NetQosPolicy` must confirm that none is left.

## [fable] 2026-12-14 16:37 UTC · decision
Gate 1 (Fable), 2026-12-14. Verdict: APPROVED WITH CHANGES; Requirements and Acceptance are rewritten for the combined C session of today. No split. Q1 is answered YES (the orchestrator's answer above quotes the user).

1. **Capture on the receiving side for every flow.** C to A audio and C to A control are read from an Npcap capture on A. A to C control is read on C, not on A: A's Npcap filter may sit above the QoS packet scheduler that applies a policy's mark, so A's own egress capture cannot prove what left A. A's egress value is still recorded as a secondary value.
2. **Capture on C is `pktmon`, in the elevated PowerShell the human opens anyway.** It is built into Windows 11, so nothing is installed on C. It needs elevation, which the agent shell on C does not have; the human pastes three short blocks (H2, H3, H6 in 315a83). The capture is at the NIC only, 64 bytes per packet, one TCP filter, removed at the end. If C already has `pktmon` filters, none is touched and the A to C value stays "egress only, not proven".
3. **Tools on A, checked read-only today:** Npcap is installed and running with `AdminOnly = 0`; Wireshark and tshark are not installed and are not needed; the 2026-12-06 script `probe\npcap_frames.py` is extended by a TOS column in the session folder (not committed). `Get-NetQosPolicy` on A is empty.
4. **There is no A to C audio flow.** The server sends no UDP to the client (checked in the code), so three flows are measured, as the old acceptance said.
5. **D1 is conditional.** If all three flows carry `0xB8` without a policy, no policy is added (the old Requirements 2 rule is kept). Otherwise the policy goes on both machines at once, and the server and client are restarted so that their sockets are created under it.
6. **Exact acceptance:** at least 100 audio datagrams, 20 control packets each way, a packet count per TOS value, `dscp_ef=on` in both log lines, and the policy and the `pktmon` filter gone before the long run of 315a83 starts.
7. **Documents:** SPEC §4.D and the README paragraph are corrected to the measured result in this story's PR (docs and `.skald/` only). A flow that stays unmarked with the policy becomes a qWAVE story, not a fix here.
8. `blocked_by: 1655a2` is done; nothing blocks the session.

## [opus-worker] 2026-12-14 20:51 UTC · handoff
Hardware report, D0 (2026-12-14, combined C session). D1 was not run, because D0 showed 0xB8 on all three flows without a policy (Requirements 4).

```
Machine (hw:* tag):     hw:win-c (client, sender) -> hw:win-a (server, receiver)
OS and build:           A: Windows 11 Pro 10.0.26300; C: Windows 11 (not recorded in detail)
Audio device:           A: Speakers (Mesh Card), period 336; C: loopback of Speakers (3- SoundWire Speakers)
Audio format:           48000 Hz, 2 ch, f32; 1 ms datagrams (48 frames)
lanmixer commit:        e280ac2, release build, on both machines (C: git rev-parse --short HEAD = e280ac2;
                        A: git merge-base HEAD origin/dev = e280ac2, binary copied to the firewall-allowed path
                        wt\1655a2\target\release\lanmixer.exe, SHA-256 equal to the build)
Commands run:           A: npcap_tos.py on "LAN (10 GbE)" (NPF_{BE89FED6-...}); lanmixer --config server-a-d.toml
                        (dscp_ef = true, LANMIXER_WAKE_LOG). C: lanmixer --config client-c.toml (dscp_ef = true);
                        pktmon (human, elevated): filter lanmixer-ctl TCP 192.168.1.31:55101, --comp nics --pkt-size 64
Duration:               D0 session 20:05:28.05 to 20:07:59.60 UTC (A clock), 151.6 s
Path:                   C 192.168.1.30/24 ("Ethernet 5", 10 Gbps) and A 192.168.1.31/24 ("LAN (10 GbE)", 10 Gbps),
                        one /24 through one switch, no router in between

Flow              Capture point (authoritative)            Packets   TOS
C->A audio (UDP)  Npcap on A, D0                           151,353   0xB8: 151,353 (= client datagrams_sent)
C->A control(TCP) pktmon at C's NIC (Tx), D0                   310   0xB8: 310 (310 unique IP ids)
                  Npcap on A, phase L (same build, no policy) 2,428  0xB8: 2,428
A->C control(TCP) pktmon at C's NIC (Rx), D0                   156   0xB8: 156 (156 unique IP ids)
                  secondary: Npcap on A (egress), phase L    1,219   0xB8: 1,219 (agrees with C)

Log lines:              A `server listening ... dscp_ef=on` (20:01:52.443);
                        C `session started ... dscp_ef=on` (20:05:32.425 C clock)
Get-NetQosPolicy:       A empty before D0 (20:01:50) and at the end (20:48); C empty in P0, in H6
                        (`Get-NetQosPolicy` printed nothing) and at C's cleanup (20:46). No policy was ever added.
pktmon filters:         C: "Packet Filters: None" before ours was added (H2); after H6 "Packet Filters: None".

Verdict:                PASS. On this path Windows 11 sends IP_TOS 0xB8 with no QoS policy on all three flows.
Notes:                  see the next note
```

## [opus-worker] 2026-12-14 20:51 UTC
D0 notes and deviations from the plan (2026-12-14).

- **C->A control on A's capture came from phase L, not D0.** A's D0 capture was started with `Start-Process`, which split the filter at its spaces, so it ran as `udp` only (151,353 audio datagrams, no TCP). D0's C->A control value is therefore C's NIC egress (pktmon, 310 packets, all 0xB8). The receiving-side value comes from the phase L capture on A (filter `host 192.168.1.30 and (udp port 55100 or tcp port 55101)`, correctly quoted): 2,428 C->A control packets, all 0xB8. The conditions were the same (same build, same configs, no policy on either machine). Acceptance 1 is ticked on that basis.
- **D1 was skipped.** D0 showed 0xB8 on all three flows. H4, H5 and H7 were not needed; no QoS policy was added on either machine at any time.
- **H6 timing.** The human ran H6 (`pktmon filter remove`; `Get-NetQosPolicy` printed nothing; `pktmon filter list` showed "Packet Filters: None") in parallel with the start of phase L, not strictly before it. C's L client was admitted at 20:25:47.45 UTC (A clock), and the orchestrator sent the L block at about 20:25:40. The pktmon capture itself had stopped at H3 after D0. Only the removal of the filter definition overlapped. No policy ever existed. Acceptance 3 is left unticked because "before phase L starts" is not proven; the reviewer decides.
- pktmon times on C are local (UTC-5). C's text file had 466 TCP lines, all on the 55101 connection.
- Recorded in the docs: SPEC §4.D and the README `network.dscp_ef` paragraph state the measured result. Windows sent 0xB8 without a policy on this path, so no policy command is given as required. The README keeps a pointer to `New-NetQosPolicy` for paths or Windows setups that strip the mark; that case was not measured.

## [opus-worker] 2026-12-14 20:51 UTC · handoff
Handoff: D0 done, D1 skipped (all three flows 0xB8 without a policy).

- Files changed: `docs/SPEC.md` §4.D (the measured result per flow replaces "a real wire is not measured yet"; the "Windows may ignore `IP_TOS` without a QoS policy" warning is replaced by the measurement and its limits) and the §3 example comment; `README.md` (the `network.dscp_ef` paragraph: marked without a policy on Windows 11, switches may re-mark). No code. No policy command is given in the README, because none was needed or tested.
- Acceptance: 1 ticked. C to A control on A's NIC comes from the phase L capture (same conditions); see the note. 2 ticked: skipped because D0 was 0xB8 on all three flows. 3 **not ticked**: no policy was ever added and the filter was removed, but H6 ran in parallel with the start of L, not provably before it. 4 not ticked until CI runs: `git diff --stat origin/dev...HEAD` shows only `README.md`, `docs/SPEC.md` and `.skald/`. 5 ticked.

## [opus-worker] 2026-12-14 20:59 UTC
Correction (Gate 2 round 1, PR #179) to the D0 notes. The README does **not** keep a pointer to `New-NetQosPolicy`: the README diff removed it. Only SPEC §4.D names the policy (`New-NetQosPolicy ... -DSCPAction 46`, "not needed and not tested").

In the same round, SPEC §4.D and the README were narrowed to the evidence:
- A's build is 10.0.26300; C's build was not recorded.
- The 2,428 C to A control packets at A's NIC come from the phase L capture of 315a83, not from D0.
- The SPEC §3 example comment was restored to "best effort; Windows may need a QoS policy", because it must match `config/server.example.toml` (test `server_example_matches_spec`). The stale wording elsewhere is filed as a triage story.

## [opus-worker] 2026-12-14 20:59 UTC
Acceptance 3 ticked (Gate 2 round 1, PR #179, on the reviewer's reading). No QoS policy existed on either machine at any time (Get-NetQosPolicy empty on A at 17:01, 20:01 and 20:48, and on C in P0, in H6 and at 20:46). The pktmon capture stopped at H3, right after D0. Only the removal of the idle lanmixer-ctl filter definition (H6: 'Removed all filters'; then 'Packet Filters: None') overlapped the start of L at about 20:25:40 to 20:25:47. An idle filter definition does not capture or mark packets, so it could not affect L.

## [orchestrator] 2026-12-14 21:09 UTC · review
Gate 2 APPROVE (Fable, PR #179, 2 rounds; round 2 resumed the round-1 reviewer, not a fresh context). Acceptance 4 ticked: CI green on bc10fb3 (10 checks, both check jobs); diff outside .skald/ is README.md and docs/SPEC.md only. Round-1 findings 1, 4, 6, 7 verified fixed. Stale DSCP wording elsewhere is in triage story d5de59.
