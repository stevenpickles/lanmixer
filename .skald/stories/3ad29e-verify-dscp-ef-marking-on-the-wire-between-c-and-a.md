---
title: "Verify DSCP EF marking on the wire between C and A"
status: "ready"
rank: 560
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:sonnet", "release:0.2.1"]
blocked_by: ["1655a2"]
created_at: "2026-12-06T20:21:36Z"
updated_at: "2026-12-06T20:22:02Z"
---
## Requirements

Follow-up of 1655a2 (Gate 1, 2026-12-06). 1655a2 applies `network.dscp_ef` with `IP_TOS = 0xB8` and checks on A alone, where client and server share one machine and the traffic never reaches a wire. This story checks the mark on real traffic between C and A.

1. With C as client and A as server (release build that contains 1655a2, `dscp_ef = true` on both), capture on A (Npcap is installed; `AdminOnly=0`) at least 100 audio datagrams from C and the control packets in both directions. Record the TOS byte of each direction.
2. Without a QoS policy the result is not known in advance: SPEC §4.D says Windows may ignore `IP_TOS`, but the 1655a2 S3 capture on A's loopback showed `0xB8` with no policy (corrected at Gate 1 of 47e5b3, 2026-12-12; the earlier text expected `0x00`). Record what is seen, `0x00` or `0xB8`, per direction. If the wire carries `0xB8` without a policy, correct README and SPEC §4.D to say so and skip item 3.
3. Only if the human approves Q1: on the sending machine, in an elevated PowerShell, add a temporary policy (`New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`), repeat the capture, expect `0xB8`, then remove it (`Remove-NetQosPolicy -Name lanmixer-test`). If it works, put the exact command into the README section that 1655a2 added.
4. Report as a `--kind handoff` note with `docs/hw-report-template.md`.

No code change is expected. If the mark never appears even with a policy, file a story for the Windows QoS API (qWAVE) instead of fixing it here.

## Acceptance

- [ ] TOS byte recorded for C to A audio, C to A control and A to C control, without a QoS policy
- [ ] If Q1 is approved: the same three values with the temporary policy, the policy removed afterwards (`Get-NetQosPolicy` shows none), and the README command confirmed or corrected
- [ ] Hardware report note on this story

## [fable] 2026-12-06 20:22 UTC · question
May an agent-run check add a temporary Windows QoS policy on the sending machine (C, or A for the server-to-client direction) to prove the 0xB8 mark? It needs an elevated PowerShell (the agent shell is not elevated, so the human has to start it or approve UAC) and changes a network setting until it is removed: `New-NetQosPolicy -Name lanmixer-test -AppPathNameMatchCondition lanmixer.exe -DSCPAction 46 -NetworkProfile All`, then `Remove-NetQosPolicy -Name lanmixer-test`. Without approval the story records only the unmarked case and the README names the cmdlet without a verified command.
