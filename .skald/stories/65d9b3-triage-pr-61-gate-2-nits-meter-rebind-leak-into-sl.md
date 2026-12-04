---
title: "Triage: PR #61 Gate 2 nits (meter rebind leak, into_slots, test strength)"
status: "backlog"
rank: 100
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T02:56:22Z"
updated_at: "2026-12-04T15:56:28Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #61 (a34ce8, telemetry), Fable:

1. `telemetry/tests.rs:532-550`: "meters only with a render part" is untested — process the strip, publish with a stale tag, assert `meters == None` while the reading is answered.
2. `telemetry.rs:586-592`: the first meter window after a rebind can contain the previous session's audio — keep a `meter_generation` in `ControlSlot` and discard the first reading after the render part's generation changes (SPEC wording in 13ce22).
3. `slot.rs:1079`: `NetSlots::into_slots` drops `DropCounters` (malformed/unknown_session read 0 forever) — remove it or mark `#[deprecated]`.
4. `telemetry/tests.rs:312`: stress test asserts only `ok > 0` — also assert more than one distinct `k` seen (or `misses > 0`).
5. Generation-0 never-used slot reports `Some(zeros)` — document or return `None` for generation 0.
6. Add `impl From<SlotTelemetry> for RenderSample` now that both #59 and #61 are on dev (unless c2fa21 already did).

## Acceptance

- [ ] Items 1-6 applied; each new test kills its mutant; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 2, 3, 5 moved to fcf759; the rest moves to 0.2.0.
