---
title: "Follow-ups: reopen/latched-fade edge cases, plc docs, flaky mock tests"
status: "backlog"
rank: 70
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
created_at: "2026-12-01T22:19:26Z"
updated_at: "2026-12-01T22:19:26Z"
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
