---
title: "Verify DSCP EF marking on the wire between C and A"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet", "release:0.2.1"]
blocked_by: ["1655a2"]
assignee: "opus-worker"
created_at: "2026-12-06T20:21:36Z"
updated_at: "2026-12-14T16:58:53Z"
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

- [ ] D0, no policy (`Get-NetQosPolicy` empty on A and C before the run): the TOS byte is recorded for C to A audio (at least 100 datagrams, Npcap on A), C to A control (at least 20 packets, Npcap on A) and A to C control (at least 20 packets, `pktmon` at C's NIC), with the packet count per TOS value; both log lines show `dscp_ef=on`.
- [ ] D1, with the `lanmixer-test` policy on C and on A (skipped, and ticked with that reason, if D0 shows `0xB8` on all three flows): the same three values from new server and client processes. Expected `0xB8` on each; a flow that is not `0xB8` is recorded and a qWAVE story is filed.
- [ ] The policy is removed on both machines before phase L starts: `Get-NetQosPolicy` shows no `lanmixer-test` on A and on C (output in the note), and `pktmon filter list` on C shows no `lanmixer-ctl` filter.
- [ ] `docs/SPEC.md` §4.D states the measured result per flow in place of "a real wire is not measured yet", and the README paragraph on `network.dscp_ef` matches it (the exact policy command if one was needed and worked). `git diff --stat origin/dev...HEAD` shows only `README.md`, `docs/SPEC.md` and `.skald/`; CI green.
- [ ] Hardware report note (docs/hw-report-template.md) on this story with the table of Requirements 7.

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
