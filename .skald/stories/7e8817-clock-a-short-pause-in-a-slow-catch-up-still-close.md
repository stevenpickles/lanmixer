---
title: "Clock: a short pause in a slow catch-up still closes the post-catch-up window on a late point"
status: "ready"
rank: 670
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T08:34:00Z"
updated_at: "2026-12-07T08:34:00Z"
---
## Requirements

Found in story 87c19f (residual limit D5, measured). After a render gap, a pause shorter than `pause_len = max(0.5·min(16·S, 0.1 s), 4.5·S)` in a catch-up that gains little per block is neither a pause point nor won back within one window: the blocks after it must gain the pause (less one spacing) plus `S/2` against the frozen reference within `W`. The window closes on a point late by the backlog left, the DLL goes Live on it, and `Ŷ` stays hundreds of ms behind the device line.

Measured (`RenderDll` alone, `clock/tests.rs` `second_pause_keeps_the_device_line`, residual rows printed and not asserted; 2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end:
- 480-frame blocks at 9 ms with a 20, 30 or 45 ms pause after 100 overdue blocks: −400 to −403 ms (point again 17.1 to 17.4 s *before* the true end)
- 480 at 8 ms with a 30 or 45 ms pause: −734, −746 ms
- 128 at 1500 µs with a 20 ms pause: −1058 ms (10 ms passes)

Not a regression (fails before 87c19f too). Wide: at a 10 ms period any pause of about 2 spacings in a 1 ms/block catch-up fails. A threshold lower than `pause_len` collides with burst callbacks (see SPEC §5.6.2 *Pause*); a fix needs another discriminator (e.g. the trend of lateness across the window rather than a single reference, still O(1)). Gate 1 to choose the rule; SPEC §5.6.2 *Limit (short pause in a slow catch-up)* and B.1 to be updated.

## Acceptance

- [ ] The residual rows of `second_pause_keeps_the_device_line` pass the same bounds as its asserted rows and are moved to the asserted set
- [ ] Bursts of 4 callbacks at 128, 480 and 960 frames still never restart the open window; every existing clock test and clock_sim table is unchanged
- [ ] SPEC §5.6.2 and Appendix B.1 updated
