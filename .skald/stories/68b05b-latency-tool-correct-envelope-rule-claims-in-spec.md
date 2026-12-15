---
title: "Latency tool: correct envelope-rule claims in SPEC and docs; Gate 2 follow-ups from 1a0079"
status: "backlog"
rank: 620
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-15T02:34:05Z"
updated_at: "2026-12-15T02:34:05Z"
---
## Requirements

Follow-ups from Gate 2 round 2 of 1a0079 (PR #180, Fable). None changes a 1a0079 result.

1. `docs/SPEC.md` §7 M2 (the envelope-rule paragraph) and the module docs of `crates/lanmixer-testkit/src/latency.rs` (top of file and at `TimelineFit::envelope_ns`) overstate the rule. Measured by the reviewer: steps of ±0.3 ms or more strictly inside 10 to 90 % of the run are always caught (0 misses in 144,000 runs); ±0.15 ms escaped in up to 1.3 % and ±0.2 ms in up to 1.5 % of runs; a negative step in the first tenth or a positive step in the last tenth escapes almost always (opposite signs are caught). The docs must say this instead of "±0.15 ms and more are caught" and "a step in the first or last 5 % can escape".
2. Test gap: removing the final `drift.abs() <= MAX_DRIFT` check in `fit_offset` leaves all tests green. Add a peer with drift between 1.05e-3 and 1.2e-3 (passes the window filter) that must give no fit.
3. `crates/lanmixer/examples/latency.rs`: the `oversize` counter is unreachable with the 64 KiB buffer but is printed. Remove it from the output, or label it "always 0 with this buffer".
4. The listen first-request wait (120 s, then 10 s) and the discontinuity baseline taken at `begin_quiet` are untested Windows-only code. Move the idle decision into a small pure function with a test.
5. The envelope rule also flags curvature: about 1.3 ppm of oscillator wander over a 600 s run bows the line by 0.1 ms and invalidates it. Note this in SPEC §7 M2 and the `--duration` help.
