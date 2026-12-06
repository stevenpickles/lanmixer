---
title: "Investigate off-grid arrival anomalies from the 2026-12-06 C-to-A runs"
status: "backlog"
rank: 320
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T15:52:05Z"
updated_at: "2026-12-06T18:39:07Z"
---
## Requirements

Open observations from the 2026-12-06 hardware runs (story `534d97` step 2 and the `c11f29` investigation), recorded by `c11f29` and not fixed there. Investigate each, decide whether it is a lanmixer defect, and file fixes as separate stories.

1. A single underrun on C in a local run with music, at 12:50:15.97 (C clock), off the 30 s hold grid of A's NIC.
2. A dip of about 1 ms in the filtered fill estimate on A at 14:01:58, off the 30 s grid, which the tracking loop answered at its 8 ppm/s slew down to -133 ppm. Gate 1 of `c11f29` read it as the arrival DLL's response to a step in the delay floor.
3. Two large arrival intervals in session 2 off the 30 s grid: 14:11:21 (before the first lock) and 14:11:38.
4. Step 3 of the 0db8ac run: two silences of about 110 and 125 ms at 16:52:36 and 16:53:19 (see the context note).
5. An 18 ms zero run at 17:15:30.7 from A's recorder chain in the probe run.
6. delta_ppm excursions of up to 120 ppm from the settled value in the first 100 s after the first lock (0db8ac sessions 1 and 2: -142.72 at 16:37:49, +81.28 at 16:38:17, -95.95 at 16:38:40, -115.42 at 16:51:15).

Evidence: the orchestrator scratchpad `milestone-a\` (server-a.prev.log, server-a.log, s1c.txt; for observations 4 and 6 `milestone-a\run2-0db8ac\`; for 5 `probe\run3\`) and the notes on `534d97`, `c11f29` and `0db8ac`.

## Acceptance

- [ ] Each observation has a written cause (or "not reproducible" with what was tried) in a note
- [ ] Any lanmixer defect found is filed as its own story with a reproduction

## [claude] 2026-12-06 17:31 UTC · context
From the 0db8ac run (2026-12-06, build 3982fa5): in the session after a client restart, A played silences of 3.7 + 108.7 ms at 16:52:36.28 and 3.7 + 122.7 ms at 16:53:19.42 (A clock), underrun +2 each, no re-buffer, burst_ms unchanged at 30.66 (the interval was not recorded as a burst, so it spanned a Gap, Reset or stall), fill and target 48.1 ms around them. No NIC capture ran then. A 15 min probe run with an Npcap capture on A (orchestrator scratchpad `probe\run3\`) saw no arrival gap above 40 ms and no such silence. Next time, run the capture (`probe\npcap_frames.py`, filter `udp and src host <client address> and dst port 55100`) for the whole run, and log why an interval is invalid.

## [claude] 2026-12-06 18:39 UTC · context
Test link record (from the 534d97 and 0db8ac runs, 2026-12-06): both machines were wired. A (server) used its "LAN (10 GbE)" adapter (Marvell AQtion driver 3.1.10.0; EEE on, flow control Rx & Tx, adaptive interrupt moderation, RSC on). C (client) used "Ethernet 5", a CalDigit Thunderbolt 10G adapter (Marvell driver 3.2.1.0) at 10 Gbps full duplex on the Private profile (EEE on, adaptive interrupt moderation, flow control Rx & Tx). Both on the same /24 behind one gateway; no NTP on either machine.
