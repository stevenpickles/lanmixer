---
title: "Triage: PR #60 Gate 2 nits (slot stress/interleaving test strength, strip-at-Bind wording)"
status: "backlog"
rank: 90
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-02T02:28:31Z"
updated_at: "2026-12-02T20:49:38Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #60 (891428, slot lifecycle), Fable:

1. `tests/slot_stress.rs`: add a device-closed phase (valve) and strip loads in every gate state; consider a larger `CYCLES` (stress currently misses torn-snapshot, untagged-strip and valve mutants).
2. `slot/tests.rs:735`: bound the `while prog.step()` loop and assert (a `>` valve mutant hangs it).
3. `slot/tests.rs:853-855`: record step indices so a free that precedes its ack fails; assert `all.len() == 177_100` at ~833.
4. Add an interleaving test for device closed with the render thread running (c2fa21's 10 ms service loop).
5. Correct "`strip()` is guaranteed Some at Bind" (handoff, `slot/tests.rs:804-806`, `slot_stress.rs:135`): false on the valve path (free + re-admit between `gate()` and `strip()`).
6. Consider cache-line padding of `SlotShared` (network- vs control-written words) — coordinate with a34ce8. Fix `ControlSlots::is_empty` doc.

## Acceptance

- [ ] Items 1-5 applied (6 optional); each new test kills the mutant it targets; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.
