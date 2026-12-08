---
title: "Remove the unrequested Streaming re-buffer path after 0db8ac"
status: "backlog"
rank: 340
tags: ["epic:m2-windows"]
blocked_by: ["0db8ac"]
created_at: "2026-12-06T15:52:06Z"
updated_at: "2026-12-08T13:00:28Z"
---
## Requirements

Since `c11f29` (D4, D12) the clock never requests a re-buffer in Streaming; the PLC's Streaming re-buffer path (fade-out, latched re-buffer fade, final segment after a re-buffer entered from Streaming) is reachable only through the renderer test hook `SlotRenderer::request_rebuffer`. Once the hardware rerun `0db8ac` has passed with the `c11f29` rules, remove the unrequested Streaming path, the test hook and the tests that only exist for it, or record why it stays.

## Acceptance

- [ ] Decision recorded (remove, or keep with a reason)
- [ ] If removed: `PlcCore` handles a re-buffer request only in Concealing; SPEC §5.5.2/§5.5.3 updated; TH-14 and final-segment tests for the Concealing path still pass

## [opus-worker] 2026-12-06 16:15 UTC
Also from Gate 2 of PR #91 (c11f29), not added there: a capped burst-step clock_sim run (the 480 to 1024 step with max_target_ms set, including a cap below the new period floor) to show how the held cap floor and the Concealing re-buffer behave across a real size change. Add it with this story or file it separately.

## [orchestrator] 2026-12-07 15:08 UTC
From 2161ad Gate 2 round 2: when this story removes the underrun-then-re-buffer path, tighten `late_burst_with_a_reset_below_the_debt_counts_one_underrun` (render_scenarios) to also assert `rebuffers == 0` across its hold sweep (30 and 35 ms holds give (1, 1, 0) today).

## [fable] 2026-12-08 13:00 UTC
From 709261 Gate 1 (Fable, 2026-12-08): 709261 (fill bound after the first lock) makes the clock request a re-buffer in Streaming again (a filtered fill error above 10 ms held for 0.5 s), through the PLC's existing Streaming path. If 709261 merges, that path is requested and must stay; what is left of this story is the test hook SlotRenderer::request_rebuffer and the capped burst-step run of the note above.
