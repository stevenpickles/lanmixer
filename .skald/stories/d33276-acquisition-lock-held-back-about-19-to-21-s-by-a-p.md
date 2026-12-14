---
title: "Acquisition lock held back about 19 to 21 s by a periodic 1 ms wake (sawtooth) on 1 ms-frame devices"
status: "backlog"
rank: 600
tags: ["epic:m2-windows", "triage"]
blocked_by: []
created_at: "2026-12-14T14:58:39Z"
updated_at: "2026-12-14T14:58:39Z"
---
## Requirements

On a device whose render or capture period is not a whole number of 1 ms USB frames, acquisition locks late. The Mesh Card on A runs at 44.1 kHz with a 309-frame period (7.0068 ms). Its wake log shows the period wrapping by 1 ms every 147 periods: one wake about 1 ms long every 1.02 s, a periodic sawtooth.

On machine A on 2026-12-14 (20b6ac rerun), every acquisition at 44.1 kHz locked 25.0 to 26.0 s after first Streaming. TH-6 allows 15 s.
- n#1 and n#2 (WASAPI render on the Mesh Card): lock 25.0 s, settle +24.2 and +21.2 s.
- L2 and L3 (loopback capture of the Mesh Card): lock 26.0 s, settle +26.7 s.

At 48 kHz (7.000 ms, whole frames) the same paths locked 6.0 to 9.0 s after first Streaming (b1, b3, L0). One 48 kHz cold start, b2, was hit by 1 ms render-line steps during acquisition (8 off-period wakes inside it). Its lock is about 24 to 30 s, inferred from the slew, and it settled at +93.2 s.

Two observations from the rerun:
- On L2 and L3 the last pre-lock `target_ms` change is at +5.7 s and +7.7 s, and the lock still comes at +26.7 s. So the criterion itself holds lock back for about 19 to 21 s.
- On n#1 the last target rise is at +20.2 s and the lock follows about 5 s later; n#2 has rises up to +16.2 s. A late rise restarts the hold (SPEC 5.6.3).

The reviewer's hypothesis, unverified: Ïƒ_r decays about as t^-1.5 while the 1 ms sawtooth keeps Ïƒ_e up.

Work, in this order:
1. A `clock_sim` case with a 7.007 ms period on 1 ms frames (the 1 ms wrap every 147 periods), on both the render and the capture side. Use it to find which term blocks the lock: the lock statistic, the error average |Ä“|, or the pre-lock target rises.
2. The fix, with no regression in the TH-6 lock-time matrix (Appendix B.1 "TH-6 lock time").
3. The TH-6 check at 44.1 kHz on A.

Remove the SPEC 5.11 known-limit paragraph and its Appendix B.1 row when this and the capture re-prime story are both done.

## Found by

20b6ac (Lock/settle later than 15 s after a rate change to 44.1 kHz on the Mesh Card (A)): the hardware report note of 2026-12-14 and its Gate 2 correction note. The user decided 2026-12-14 to accept this as a known limit for 0.2.1 and fix it later.

## Acceptance

- [ ] A `clock_sim` case with a 7.007 ms period on 1 ms frames reproduces a late lock (over 15 s), and the blocking term is named with numbers
- [ ] Fix in the acquisition lock criterion (or whichever term the case names); the case locks within TH-6, and the TH-6 lock-time matrix shows no regression
- [ ] On A at 44.1 kHz (Mesh Card), pair n and pair l cold starts lock within 15 s of first Streaming and meet the settle rule (hardware report note)
- [ ] SPEC 5.6.3 and the 5.11 known-limit paragraph and Appendix B.1 row updated
