---
title: "Harden server runtime tests (tone test under load, untested mutants)"
status: "ready"
rank: 650
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["eaf952"]
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-02T15:11:12Z"
---
## Requirements

Follow-ups from PR #74 (0a9415, server runtime) Gate 2 round 2 (Fable). Do before 9e8f77 is judged.

1. Harden `raw_socket_session_writes_the_tone_to_the_wav`: it fails under host load (5/5 with 32 busy loops, 5/8 during a parallel build; 0/17 quiet) because the 3 s run sits inside acquisition. Gate on telemetry (lock / steady delta), count loud time, bound the whole-run pitch by the clamp.
2. Windows: the Ctrl-C-during-bind wiring is untested there (mutants "bind_with_stop ignores the stop" and "run_cli does not pass the stop" survive). Add a Windows-capable test of the StopSignal path, not the OS signal.
3. Flooder test: the "overflow closes gracefully instead of at once" mutant survives; pin it.
4. Test the read cap and the 2 s send deadline (mutants survive today), and that B2 does not throttle the loop (a "count and sleep 1 ms" mutant survives).
5. Cap closing connections at about 64 (N4); final drop after 200 ms can lose the goodbye on Windows (N7) - fix or document.

## Acceptance

- [ ] Items 1-5 applied; each named mutant fails; tone test passes under 16 and 32 busy loops (report counts); checks green
