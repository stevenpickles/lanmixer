---
title: "Triage: PR #112 Gate 2 nits (vacuous full run, Priming-phase stall, SPEC wording)"
status: "backlog"
rank: 380
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T04:14:37Z"
updated_at: "2026-12-07T04:14:37Z"
---
## Requirements

Non-blocking findings from the PR #112 (9a7ea3, pre-lock render-stall run) Gate 2, 2026-12-07:
1. `crates/lanmixer-dsp/tests/clock_sim/main.rs` about 222-253: `full_prelock_render_stall` pushes bounds only when `m.judged`, and only the default test asserts `judged`. If the no-stall lock ever came earlier than a stall offset (earliest today 3.40 s), cases would silently stop being asserted while SPEC says "460 runs, all judged". Assert in the full test that every asserted case has all runs judged.
2. A render stall during Priming is unmeasured. A probe at −0.04 s from the first Primed block placed the stall before the first render block (a late render start, not a stall), so it was inconclusive. Add a correctly placed Priming-phase stall case (printed or asserted), or a late-render-start run, and record the result.
3. SPEC §7 M1 item 5: the printed-only 2 s catch-up case missed bound (d) in 1 of 20 seeds (0.417 ms); say so in one clause. Optionally add "(frames-lost backlog: 709261)" to the §5.6.3 bullet.

## Acceptance

- [ ] The full test asserts every asserted case is judged in all seeds; the test fails if one is not (checked once by a temporary patch).
- [ ] A Priming-phase stall case exists, with its numbers in a note; if it fails a bound, a story is filed.
- [ ] SPEC §7 M1 item 5 states the 2 s catch-up (d) miss; §5.6.3 points to 709261 for frames-lost.
- [ ] Existing clock_sim tables are unchanged; fmt, clippy -D warnings, tests pass; clock-sim CI green.
