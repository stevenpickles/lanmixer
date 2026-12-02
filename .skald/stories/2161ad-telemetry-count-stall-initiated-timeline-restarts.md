---
title: "Telemetry: count stall-initiated timeline restarts (uncounted breaks)"
status: "backlog"
rank: 210
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-02T20:47:56Z"
updated_at: "2026-12-02T20:47:56Z"
---
## Requirements

Found in 0e1b25 (Gate 2 evidence for PR #76). Some audible breaks appear in no telemetry counter.

SPEC 5.3.4 / 5.4: when a slot gets no accepted datagram for 50 ms, the network thread starts a new timeline. The stream plays out to the end of the old one, fades out and primes again: 10 ms or more of silence, after which the stream is Streaming again. SPEC 5.12 counts entries into Concealing (`underrun`), re-buffers (`rebuffers`) and timeline starts caused by a discontinuity (`timeline_reset`); this restart is none of them.

Measured (0e1b25, unmodified server, 30-70 ms stalls every 7 s): in one saved run the WAV had four silences of about 16 to 80 ms. `underrun` was 2 before the tone's end, the other counters stayed 0, and two of the silences (both about 16 ms) had no count. That the stall-initiated restart is the mechanism is inferred from the code and SPEC, not confirmed.

1. Confirm the mechanism (for example a closed-loop or ingest-level test with a sender gap of 50 to 100 ms, checking state and events block by block).
2. Count stall-initiated restarts in the per-session telemetry and the 1 Hz summary (SPEC 5.12 change: name, owner thread, publish rule).
3. Tests that a break is counted exactly once, whichever path it takes.

Not a change to the concealment behaviour itself.

## Acceptance

- [ ] Mechanism confirmed or corrected, with evidence
- [ ] SPEC 5.12 counter specified; counted exactly once per restart; shown in the summary line
- [ ] Tests for the sender-gap restart, and for an ordinary underrun and a re-buffer (no double count)
