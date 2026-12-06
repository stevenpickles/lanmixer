---
title: "Remove the unrequested Streaming re-buffer path after 0db8ac"
status: "backlog"
rank: 340
tags: ["epic:m2-windows"]
blocked_by: ["0db8ac"]
created_at: "2026-12-06T15:52:06Z"
updated_at: "2026-12-06T16:15:07Z"
---
## Requirements

Since `c11f29` (D4, D12) the clock never requests a re-buffer in Streaming; the PLC's Streaming re-buffer path (fade-out, latched re-buffer fade, final segment after a re-buffer entered from Streaming) is reachable only through the renderer test hook `SlotRenderer::request_rebuffer`. Once the hardware rerun `0db8ac` has passed with the `c11f29` rules, remove the unrequested Streaming path, the test hook and the tests that only exist for it, or record why it stays.

## Acceptance

- [ ] Decision recorded (remove, or keep with a reason)
- [ ] If removed: `PlcCore` handles a re-buffer request only in Concealing; SPEC §5.5.2/§5.5.3 updated; TH-14 and final-segment tests for the Concealing path still pass

## [opus-worker] 2026-12-06 16:15 UTC
Also from Gate 2 of PR #91 (c11f29), not added there: a capped burst-step clock_sim run (the 480 to 1024 step with max_target_ms set, including a cap below the new period floor) to show how the held cap floor and the Concealing re-buffer behave across a real size change. Add it with this story or file it separately.
