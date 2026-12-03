---
title: "Triage: PR #81 Gate 2 nits (nominal-0 DLL, unit test reach, mock drift limit)"
status: "backlog"
rank: 270
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-03T13:12:15Z"
updated_at: "2026-12-03T13:12:15Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #81 (139eac), Fable. The SPEC items (offsets beyond the bound, the B.1 rationale and target name) went to 839bba.

1. `crates/lanmixer-dsp/src/clock.rs:887`: `ArrivalClock` builds `Dll::arrival(0)`. With the rate clamp, a step at nominal 0 pins `r = 0` and re-initialises forever (before the clamp it recovered). Believed unreachable (a generation's first write is a timeline start, which re-initialises with the real `fs_in`); add `debug_assert!(nominal > 0)` or a comment.
2. `clock/tests.rs:52`: unit test (a) exits at `points() < 3`, so "through the next window" is checked only to the second loop step. Extend it.
3. `client.mock.drift_ppm` allows ±1000 ppm (`config.rs:616`), exactly on the DLL rate bound; a few tens of ppm between machines pushes the arrival rate past it, giving a constant fill bias (0.23 ms at +1050 ppm, 0.95 ms at ±1200). Consider narrowing the mock limit or widening the bound.

## Acceptance

- [ ] Each item fixed, or closed with a recorded reason
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
