---
title: "Follow-ups: reopen/latched-fade edge cases, plc docs, flaky mock tests"
status: "done"
rank: 230
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
assignee: "opus-fu"
released: "0.1.0"
created_at: "2026-12-01T22:19:26Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Follow-ups from PR #54 (8cf6ce) Gate 2 and ed78ef handoff (Fable / workers):

1. `plc.rs` `on_device_open` (~513): document the invariant that the discard floor ≤ R in Streaming/Concealing (relies on the consumer applying `discard_to`); 6e253b may debug-assert it.
2. SPEC §5.6.2: a latched fade at reopen is abandoned (device discontinuity already cut output).
3. `clock.rs` ~1829: a re-acquire left pending by an earlier frozen/Concealing block is applied and counted in a latched-fade block; gate the pending apply on `!rebuffer_fade_latched` (Priming entry then cancels it), and state it in SPEC §5.6.3.
4. SPEC §5.6.2: a Priming entered by a re-buffer becomes ordinary on reopen (the held tail is stale); §5.5.3: when a final segment ends inside its first block, the event's cause is reported.
5. `crates/lanmixer-audio/tests/mock.rs` ~1155, ~1201: sleep-based wall-clock tests can starve under load; drive from an injected clock or widen margins.

## Acceptance

- [x] Items 1-5 applied with tests where code changes; checks green

## [claude] 2026-12-01 22:30 UTC · context
Also from PR #55 (ed78ef) Gate 2: (a) run_random: assert no discard_to and unchanged pending count while a final segment is held; on FinalSegment assert inp.w >= zero_from. (b) held_final_segment liveness depends on ingest pushing at = W (ingest.rs ~716); document it or stop holding when another event is queued behind. (c) Pre-existing: an event arriving during a latched fade does not publish zero_from (plc.rs ~902 guard), so R can run past at with next-timeline frames at fading gain; publish zero_from for a front event even when a fade is latched, with a B=48 test. (d) SPEC §5.6.3 sentence: start_streaming() on a Primed plan with zero_from set is harmless (loop frozen). (e) SPEC §5.5.3 'exception ends' bullet: add 'or on a device (re)open'.

## [claude] 2026-12-01 22:33 UTC · decision
Gate 1: Fable-authored follow-ups (PR #54/#55 Gate 2); pre-reviewed. Prioritised before 6e253b because item (c) affects zero_from alignment that 6e253b asserts.

## [opus-fu] 2026-12-01 22:45 UTC · handoff
Done: items 1-5 and Gate 2 context (a)-(e).
(c) plc.rs stream(): while a watermark or re-buffer fade is latched, zero_from is now published for the front event (zero_from.or(front_at)); the latched fade keeps its timing. New B=48 test event_during_a_latched_fade_publishes_zero_from (Rebuffer and Conceal latches; EOS at = R + 12, R runs 36 past at) fails on the old code (zero_from None). run_random gained: render_frames > 0 with a front event => zero_from == front at (also fails on old code), plus (a): no discard_to / unchanged pending count while a final segment is held, inp.w >= zero_from on FinalSegment.
3: clock.rs post_block applies a pending re-acquire only when !rebuffer_fade_latched; test pending_reacquire_is_not_applied_in_a_latched_rebuffer_fade (fails on old code). Change is local to post_block (no fresh_head touch).
1/(b): docs on on_device_open (floor <= R invariant) and held_final_segment (liveness relies on ingest at <= published W).
SPEC: 5.5.3 (latched-fade zero_from sentence; first-block cause; exception ends on device reopen), 5.6.2 (latched fade abandoned at reopen; re-buffered Priming becomes ordinary), 5.6.3 (pending re-acquire gated; Primed exit with a pending final segment). Did not touch 5.6.4, 5.11, B.1.
5: mock.rs wall-clock tests now poll for their condition (30 s bound) instead of fixed sleeps; the block-count upper bound is derived from elapsed time (driver never fires early), so it holds under load. Wall-clock pacing kept, since that is what they test.
Verify: fmt, clippy -D warnings, test debug+release, doc -D warnings, all --locked; LANMIXER_PLC_SEED 0,3,7,11,12,13,99,1234,2026,31337,55555,271828,424242,8675309,987654321,3735928559,u64::MAX pass. cargo-mutants is not installed; manual mutants on both fixes (negate/remove guard, && -> ||) are all caught except zero_from.or(front_at) -> front_at, which is equivalent (a Front latch already holds the same at).

## [fable] 2026-12-01 23:01 UTC · decision
Gate 2 (Fable): APPROVE. zero_from fix correct for every latch/front combination; run_random invariant sound; clock gate correct; mock tests still meaningful; 5/7 mutants killed (2 equivalent or near-equivalent). Non-blocking: 017cf5.
