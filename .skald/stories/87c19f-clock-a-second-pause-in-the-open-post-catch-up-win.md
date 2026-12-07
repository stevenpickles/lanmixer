---
title: "Clock: a second pause in the open post-catch-up window closes it on a late point (PR #118 Gate 2)"
status: "ready"
rank: 670
tags: ["epic:m1-core", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T07:44:28Z"
updated_at: "2026-12-07T07:44:28Z"
---
## Requirements

Gate 2 of PR #118 (story 9d75c4), finding 1, with findings 3 and 4 and two nits. In `crates/lanmixer-dsp/src/clock.rs` (about lines 622-634), a pause at least one window long (`min(16·S, 0.1 s)`) but under `RENDER_GAP` (100 ms), arriving while the post-catch-up window is already open, closes the window on a late point: the point after the pause is not half a period less late than the reference, and it comes a window or more after the start. Not a regression (the a00397 rule fails it too); SPEC §5.6.2 now states it as a second limit.

Reviewer's probe (`RenderDll` alone, exact line, 2 s stall), `Ŷ − Y` 1 s after the true end:
- 480-frame blocks, 9 ms uniform catch-up, one 70 ms pause after 100 blocks: −378 ms
- 480, 6 ms uniform, one 96 ms pause after 100: −527 ms
- 128, 300 µs, 5 ms pause after 200, 50 ms pause after 400: −391 ms
- 128, 1500 µs uniform, one 50 ms pause after 300: −476 ms
- 256, 300 µs, 5 ms pause after 100, 90 ms pause after 200: −362 ms
Controls that pass: 128 at 300 µs with a single 50 ms pause; 480 at 1 ms with 6 and 30 ms pauses; 480 at 9 ms uniform.

1. Fix: a point in an open window that follows its predecessor by the window length or more must not close the window (restart the window there, or an equivalent the sims support; decision note if different).
2. Tests: unit rows for the five probe cases; irregular sim cases (a small render block with two pauses; 480 at 8000 µs with a 70 ms pause) in `full_render_stall_irregular`.
3. `paired_callbacks_leave_the_catch_up`: also assert the window never restarts after it opens for the pair pattern (Gate 2 finding 3).
4. `render_stall.rs` about lines 391-398: label the printed irregular-case TH-11 occupancy as the peak of whole seconds after the instant, or track it from the instant (finding 4).
5. Nits: `Dll::shift` (about clock.rs:457-465) moves `best` but not `catch_up_ref`; shift it too or comment why it is unreachable. Consider moving the 9d75c4 figures out of the long B.1 "Render gap" row.
6. SPEC §5.6.2 "Limit (second pause)" and the B.1 row: remove the limit (or restate it) with the measured numbers.

## Acceptance

- [ ] The five probe cases fail before the fix (numbers in the handoff) and pass after it, with `Ŷ` within the existing bounds 1 s after the true end
- [ ] `full_render_stall_irregular` with the new cases passes all bounds; `full_render_stall` and the other clock_sim / pipeline_sim logs are identical to the base apart from the new cases
- [ ] Items 3-5 done
- [ ] SPEC §5.6.2 and B.1 updated
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace` pass; CI green with the new cases in the clock-sim logs
