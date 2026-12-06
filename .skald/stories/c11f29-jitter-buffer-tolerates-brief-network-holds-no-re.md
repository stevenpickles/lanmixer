---
title: "Jitter buffer tolerates brief network holds (no re-buffer or re-acquire on one late burst)"
status: "ready"
rank: 510
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-06T14:46:52Z"
updated_at: "2026-12-06T14:46:52Z"
---
## Requirements

Human decision 2026-12-06: fix lanmixer's jitter-buffer adaptation in 0.2.0 so brief network holds do not become audible faults. Found in the 534d97 step 2 run (C to A over the LAN); evidence and analysis are in the notes on 534d97 and in the orchestrator's investigation (files under the orchestrator scratchpad `milestone-a\` and `probe\`).

Observed: A's NIC receive path holds packets 10-20 ms for about 0.5 s every 30 s (independent of lanmixer). The ring held about 18-29 ms at the time, 9-19 ms above W_low, yet A played four dropouts (17.7-24.7 ms) and 11 re-acquires (±2000 ppm for 2-4 s) in 10 minutes. Only one was a real underrun.

Design defects to fix (SPEC first, then code; the investigation found the code matches the SPEC):
- Size-change rule (SPEC §5.6.4, `crates/lanmixer-dsp/src/clock.rs` about line 1094): a single interval above 1.5x the period is read as a burst-size change (excess = 0, 2 ms head). A single late gap is jitter; only a change in the typical period is a size change.
- Re-buffer predicate (SPEC §5.5.2, clock.rs about 1769-1777): fires on a jitter-driven target rise after the late burst has already landed, inserting a guaranteed gap while the ring still has data. Re-buffer only when the ring actually runs dry (Concealing) or on a confirmed size change; otherwise let the target rise be filled by the rate loop.
- Burst window and fall (SPEC §5.6.x, `BURST_WINDOW_NS` clock.rs:130, `FALL_HOLD_S` clock.rs:151, re-acquire on fall clock.rs 1820-1832): a 10 s window plus a 20 s fall hold makes every 30 s disturbance cause a rise and a fall; each fall re-acquires at acquisition gains. Hold observed bursts much longer (about 60-120 s, or a decay) and let a fall drain at the tracking slew without a re-acquire.

Also record (do not necessarily fix): the single underrun on C in a local run with music (12:50:15.97 C clock, 2026-12-06), off the 30 s grid; and the unexplained point that the implied 26 ms gap at 14:02:43 did not underrun.

## Acceptance

To be written at Gate 1.
