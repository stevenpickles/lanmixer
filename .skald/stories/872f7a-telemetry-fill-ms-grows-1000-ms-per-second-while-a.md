---
title: "Telemetry fill_ms grows 1000 ms per second while a client is idle"
status: "backlog"
rank: 590
tags: ["epic:m1-core", "triage"]
blocked_by: []
created_at: "2026-12-13T21:47:48Z"
updated_at: "2026-12-13T21:47:53Z"
---
## Requirements

Seen in the machine A hardware session of 2026-12-13 (story c7b228, pair l: WAV server, loopback client on the Mesh Card; build origin/dev 96eedbd). The Mesh Card was unplugged for 96 s, and the client sent no audio for that time. Meanwhile the server kept client 0 in `state=idle`, and its 1 Hz telemetry `fill_ms` grew by 1000 ms every second: 433.77 at 19:39:57.76Z up to 95435.07 at 19:41:32.76Z. At the return it dropped to 19.86 (state=priming) and then 73.15 (streaming). `target_ms`, `setpoint_ms` and `burst_ms` stayed frozen. No counter moved, and nothing was audible or wrong in the stream.

It looks as if the reported fill counts the missing time while no packets arrive, rather than the audio actually buffered. This is cosmetic, but it misleads anyone who reads the telemetry, and log analysis that takes a max fill over a whole log must skip idle lines.

Evidence: the session's scratch run folder (`main-l-server.log`, lines from 19:39:57 to 19:41:34).

Decide: what `fill_ms` should mean in `state=idle` (for example the buffered audio, 0, or omitted), and whether SPEC's telemetry description says so.

## Acceptance

- [ ] Cause found in the server's telemetry snapshot code, with the meaning of `fill_ms` in `state=idle` decided and written in SPEC
- [ ] `fill_ms` in `state=idle` follows that meaning; a unit test covers a client that stops sending for longer than a few seconds
