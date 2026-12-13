---
title: "Tone test: whole-run checks trust counted breaks and miss one dropped frame; measure, then tighten (5fdf58 items 1, 3, 6)"
status: "backlog"
rank: 510
tags: ["epic:m1-foundation", "model:opus"]
blocked_by: []
created_at: "2026-12-12T23:13:37Z"
updated_at: "2026-12-12T23:21:11Z"
---
## Requirements

From 5fdf58 items 1, 3 and 6 (Gate 2 of PR #76), taken off 0.2.1 at Gate 1 on 2026-12-12: each tightens a timing-sensitive check of `raw_socket_session_writes_the_tone_to_the_wav` (`crates/lanmixer/tests/server_runtime.rs`, `tone_session`), and none has the run data yet that would show the tighter bound holds on unloaded A and on CI.

1. **Counted breaks need no cause.** The whole-run checks allow one gap per counted break (`gaps.len() <= breaks + events`) and never ask why a break was counted. On a quiet host a defect that underruns often is caught only by the gate (the +0.3 % ratio mutant of PR #76 counted 134 underruns). Candidate rule: with no stall record (`events == 0`, no monitor overshoot and no sender pause of `BREAKING_STALL` or more), `breaks` must be 0 after the first Streaming sample.
2. **One dropped frame outside the judged 3 s.** The whole-run phase check uses the 2000 ppm acquisition clamp (`clamp` = 0.0209 cycles per 10 ms window); a single dropped or repeated frame is 0.0208 cycles and passes. Only the judged 3 s have the 0.003-cycle bound. A tighter whole-run bound is possible once the samples say when the loop is locked (the telemetry lock flag story).
3. **Steady pitch bound.** `pitch_ppm.abs() <= TRACKING_CLAMP_PPM` (500 ppm) adds nothing to the gate; about 150 ppm would.

Before any bound changes: tabulate, from the `STALLS` and `steady after` lines of at least 20 unloaded runs on A and of the CI logs available, the counters with no stall record, the largest whole-run phase step in full windows after the first lock, and the steady pitch. A bound is tightened only with a margin of 2 x over that data; otherwise the item is closed with the table.

## Acceptance

- [ ] Gate 1 has settled the rules from the data requirement above and replaced this list with testable items, each with the mutant it must fail (the +0.3 % ratio mutant for item 1; one dropped frame at a fixed time outside the judged window for item 2)

## [fable] 2026-12-12 23:21 UTC
Filed at Gate 1 of 5fdf58 (Fable, 2026-12-12): items 1, 3, 6 taken off 0.2.1 (tighter bounds in a timing-sensitive test, no run data yet). The exact whole-run bound of item 2 here is easier once f2ad66 (lock flag) exists; not a hard blocker.
