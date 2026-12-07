---
title: "Clock: recover from render stalls before first lock"
status: "backlog"
rank: 190
tags: ["epic:m1-core", "model:opus", "release:0.2.1"]
blocked_by: ["a00397"]
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-07T01:45:34Z"
---
## Requirements

Found during PR #74 Gate 2 round 2 (Fable). A render-side stall before first lock can prevent the loop from ever locking: in one 20 s run with three sender stalls the pre-lock target ratcheted up to 56 ms, delta stayed pinned at the 2000 ppm clamp, and the loop never locked (SPEC 5.6.3: before first lock the target only ratchets up, there is no re-buffer, and Kp saturates the clamp at about 0.43 ms of error). With the normal-priority wall-clock mock driver, host load wakes the driver 20-115 ms late. Real devices with MMCSS priority (1655a2) will see far fewer such stalls, but the loop should recover.

Design and specify recovery from a pre-lock render stall (for example, allow a re-prime before first lock when the fill error stays beyond a bound for a stated time, or let the target fall before lock), validate it in the closed-loop simulation (clock_sim / pipeline_sim), and keep the zero-re-acquire and rebuffer rules for loss-free runs.

## Acceptance

- [ ] Design note plus SPEC changes; clock_sim scenario with pre-lock render stalls that locks within TH-6-style bounds; no regression of the existing matrices

## [fable] 2026-12-07 01:45 UTC · context
From a00397's Gate 1 (Fable, 2026-12-07): blocked by a00397, which adds a render-gap rule to the render DLL (gaps of 100 ms or more). The 20 to 115 ms late wakes described here are below that bound and the mechanism here (pre-lock target ratchet, acquisition at the clamp) is separate, but re-measure the premise on the fixed DLL before designing; a00397's clock_sim render-stall generator can place the stall before the first lock. 709261 covers the same question after the first lock.
