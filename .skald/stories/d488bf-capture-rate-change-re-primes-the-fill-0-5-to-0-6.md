---
title: "Capture rate change re-primes the fill 0.5 to 0.6 ms above target at 44.1 kHz; tracking takes 22 to 24 s to work it off"
status: "backlog"
rank: 610
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "triage"]
blocked_by: []
created_at: "2026-12-14T14:58:39Z"
updated_at: "2026-12-14T15:04:45Z"
---
## Requirements

When the capture side changes rate within a session (a format update, SPEC 5.6.3), the slot re-primes and resumes in tracking with the last locked trim. At 44.1 kHz the re-prime puts the fill above the target, and the slew-limited tracking loop (8 ppm/s) then takes 22 to 24 s to work it off. The settle rule asks for 15 s.

Measured on machine A on 2026-12-14 (20b6ac rerun; pair l: WAV server, loopback client of the Mesh Card), from clean 150 s pre-windows:
- L1 (48 -> 44.1 kHz): the first row after "format_update accepted" has fill 23.83 ms against target 23.33 ms (+0.50 ms). `delta_ppm` then moves exactly 8.00 ppm per line: up 6 lines, down 11, up 5. Settle +22.5 s.
- L1' (48 -> 44.1 kHz, the repeat): fill 24.73 against 24.10 ms (+0.63 ms); up 6, down 12, up 5. Settle +24.0 s.
- H3-l (44.1 -> 48 kHz, the control): fill 23.92 against 23.88 ms (+0.04 ms). Settle +0.8 s, which meets the rule.

No lock is involved: the path stays in tracking. This is separate from the acquisition lock story filed with it.

Candidate cause, unverified (Gate 2 review of 20b6ac): the arrival DLL re-initialises at a format update. Appendix B.1 ("Arrival DLL at a timeline start") describes a re-phase seed error (below 0.6 ms with probability 0.99 at the jitter budget) that is worked off at the 8 ppm/s slew.

Work, in this order:
1. Find where the offset comes from at the re-prime: the priming target for the new `fs_in`, the resampler's group delay or look-ahead at 44.1 kHz, or the partial block at the switch.
2. Fix it at the re-prime, so that the fill starts within about 0.1 ms of the target.
3. A simulation case: a capture rate change 48 -> 44.1 kHz in tracking.
4. The check on A.

## Found by

20b6ac (Lock/settle later than 15 s after a rate change to 44.1 kHz on the Mesh Card (A)): the hardware report note of 2026-12-14 and its Gate 2 correction note. The user decided 2026-12-14 to accept this as a known limit for 0.2.1 and fix it later.

## Acceptance

- [ ] Cause of the +0.5 to +0.6 ms re-prime fill offset at 44.1 kHz found and stated with numbers
- [ ] A simulation case for a 48 -> 44.1 kHz capture rate change in tracking reproduces, before the fix, the re-prime offset of about +0.5 ms and the late settle (over 15 s)
- [ ] Fix at the re-prime: at the first Streaming telemetry row after a capture format update the fill is within 0.1 ms of the target, and the simulation case meets the settle rule (settle within 15 s)
- [ ] On A (Mesh Card, pair l), a rate change 48 -> 44.1 kHz from a clean pre-window meets the settle rule (hardware report note)
- [ ] SPEC 5.6.3 and the 5.11 known-limit paragraph and Appendix B.1 row updated
