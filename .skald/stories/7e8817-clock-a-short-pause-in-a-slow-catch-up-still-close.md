---
title: "Clock: a short pause in a slow catch-up, or a second pause before the first is won back, closes the post-catch-up window on a late point"
status: "ready"
rank: 670
tags: ["epic:m1-core", "lane:a-load", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T08:34:00Z"
updated_at: "2026-12-07T09:26:44Z"
---
## Requirements

Found in story 87c19f (residual limit D5, measured). After a render gap, a pause shorter than `pause_len = max(0.5·min(16·S, 0.1 s), 4.5·S)` in a catch-up that gains little per block is neither a pause point nor won back within one window: the blocks after it must gain the pause (less one spacing) plus `S/2` against the frozen reference within `W`. The window closes on a point late by the backlog left, the DLL goes Live on it, and `Ŷ` stays hundreds of ms behind the device line.

Measured (`RenderDll` alone, `clock/tests.rs` `second_pause_keeps_the_device_line`, residual rows printed and not asserted; 2 s stall, exact 48 kHz line), `Ŷ − Y` 1 s after the true end:
- 480-frame blocks at 9 ms with a 20, 30 or 45 ms pause after 100 overdue blocks: −400 to −403 ms (point again 17.1 to 17.4 s *before* the true end)
- 480 at 8 ms with a 30 or 45 ms pause: −734, −746 ms
- 128 at 1500 µs with a 20 ms pause: −1058 ms (10 ms passes)

Not a regression (fails before 87c19f too). Wide: at a 10 ms period any pause of about 2 spacings in a 1 ms/block catch-up fails. A threshold lower than `pause_len` collides with burst callbacks (see SPEC §5.6.2 *Pause*); a fix needs another discriminator (e.g. the trend of lateness across the window rather than a single reference, still O(1)). Gate 1 to choose the rule; SPEC §5.6.2 *Limit (short pause in a slow catch-up)* and B.1 to be updated.

### Added from 87c19f Gate 2 round 2 (PR #123):

1. Close second pause. A second pause of `pause_len` or more that comes before the catch-up has won back the first is refused the re-base (the gain gate: the best point has not gained half a period since the first pause re-base) and is not draining, so it closes the window on a late point. `RenderDll` alone (`second_pause_keeps_the_device_line`, residual rows), `Ŷ − Y` 1 s after the true end: 128 at 300 µs, 50 ms pauses after 200 and 210 overdue blocks −1108 ms; 256 at 300 µs, 90 ms after 100 and 110 −1107 ms; 480 at 5000 µs, 60 ms after 50 and 55 −1176 ms; 480 at 9000 µs, 70 ms after 100 and 130 −400 ms. Passing controls (asserted): the second pause after 225 or 400 (128), after 53 or 60 (480 at 1000 µs), after 170 (480 at 9000 µs).
   Tried and rejected: also re-base when the pause point's predecessor is still half a period or more behind the best point. It fixes the four rows but a device with bursts of mixed size defeats it (alternating 6 and 9 callbacks at 480 frames never has a point again at any jitter; [7,16,9] at 128 and [32] at 64 slow to 0.34 and 0.51 s, [5,8] at 480 to 0.83 s with 3 ms start jitter), because a short burst ends behind the long burst's best point, exactly like an un-won-back pause. The code of that attempt is kept in the 87c19f scratch logs (`clock.rs.option-a`). A fix needs a discriminator between "a pause not yet won back" and "a shorter burst"; the reviewer's probe `zz_g2probe2.rs` covers both.

2. Bursts at a `RENDER_GAP` interval with jitter: 5 callbacks at 960 frames (100 ms per burst) with 3 ms start jitter never recover (some burst intervals reach `RENDER_GAP`, so each is a new render gap). The device delivers audio only every 100 ms, beyond the 40 ms §6.1 accepts as a period, so this is recorded rather than required.


## Acceptance

- [ ] The residual rows of `second_pause_keeps_the_device_line` pass the same bounds as its asserted rows and are moved to the asserted set
- [ ] Bursts of 4 callbacks at 128, 480 and 960 frames still never restart the open window; every existing clock test and clock_sim table is unchanged
- [ ] SPEC §5.6.2 and Appendix B.1 updated
- [ ] The four close-second-pause rows of `second_pause_keeps_the_device_line` pass the asserted bounds, and every burst row of `burst_callbacks_leave_the_catch_up` and of the 87c19f Gate 2 probe `zz_g2probe2.rs` (mixed sizes, 3 ms start jitter) still recovers

## [agent] 2026-12-07 09:26 UTC
From Gate 2 round 3 of PR #123 (87c19f): (1) two of the five asserted two-pause controls in `second_pause_keeps_the_device_line` ("480, 1000 us, 70 ms after 50 and 53" and "...and 60") also pass on dev (draining restarts carry them), so they do not test the gain gate; say so in the comment or replace them. (2) Rewrap the overlong line in SPEC §5.6.2 *Pause* ("...alternating 5 and 8 at 480 frames, 0.31 s). Two stored points, O(1). Cost: a").
