---
title: "Follow-ups: reopen/latched-fade edge cases, plc docs, flaky mock tests"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
assignee: "opus-fu"
created_at: "2026-12-01T22:19:26Z"
updated_at: "2026-12-01T22:33:48Z"
---
## Requirements

Follow-ups from PR #54 (8cf6ce) Gate 2 and ed78ef handoff (Fable / workers):

1. `plc.rs` `on_device_open` (~513): document the invariant that the discard floor ≤ R in Streaming/Concealing (relies on the consumer applying `discard_to`); 6e253b may debug-assert it.
2. SPEC §5.6.2: a latched fade at reopen is abandoned (device discontinuity already cut output).
3. `clock.rs` ~1829: a re-acquire left pending by an earlier frozen/Concealing block is applied and counted in a latched-fade block; gate the pending apply on `!rebuffer_fade_latched` (Priming entry then cancels it), and state it in SPEC §5.6.3.
4. SPEC §5.6.2: a Priming entered by a re-buffer becomes ordinary on reopen (the held tail is stale); §5.5.3: when a final segment ends inside its first block, the event's cause is reported.
5. `crates/lanmixer-audio/tests/mock.rs` ~1155, ~1201: sleep-based wall-clock tests can starve under load; drive from an injected clock or widen margins.

## Acceptance

- [ ] Items 1-5 applied with tests where code changes; checks green

## [claude] 2026-12-01 22:30 UTC · context
Also from PR #55 (ed78ef) Gate 2: (a) run_random: assert no discard_to and unchanged pending count while a final segment is held; on FinalSegment assert inp.w >= zero_from. (b) held_final_segment liveness depends on ingest pushing at = W (ingest.rs ~716); document it or stop holding when another event is queued behind. (c) Pre-existing: an event arriving during a latched fade does not publish zero_from (plc.rs ~902 guard), so R can run past at with next-timeline frames at fading gain; publish zero_from for a front event even when a fade is latched, with a B=48 test. (d) SPEC §5.6.3 sentence: start_streaming() on a Primed plan with zero_from set is harmless (loop frozen). (e) SPEC §5.5.3 'exception ends' bullet: add 'or on a device (re)open'.

## [claude] 2026-12-01 22:33 UTC · decision
Gate 1: Fable-authored follow-ups (PR #54/#55 Gate 2); pre-reviewed. Prioritised before 6e253b because item (c) affects zero_from alignment that 6e253b asserts.
