---
title: "render_faults and PLC dropped counters saturate instead of wrapping"
status: "done"
rank: 140
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-03T03:26:19Z"
updated_at: "2026-12-07T07:06:30Z"
---
## Requirements

SPEC §5.12 is normative: "Counters are u64 and wrap; differences use
wrapping subtraction." The ingest counters (`ingest.rs`) and, since
`fcf759` item 8, `underrun` and `rebuffers` (`render.rs`,
`SlotRenderer::render`) use `wrapping_add`. Two render-side counters
still saturate. Make them wrap, so every §5.12 counter source follows one
rule and the publisher's wrapping baseline subtraction
(`telemetry.rs`) stays exact past the wrap.

Change these five sites in `crates/lanmixer-dsp` to `wrapping_add`, and
nothing else:

1. `src/render.rs`, `SlotRenderer::fault`: `render_faults`.
2. `src/render.rs`, `SlotRenderer::oversized`: `render_faults`.
3. `src/render.rs`, `GapList::push` (the `None` arm): `dropped`.
4. `src/plc.rs`, `PlcCore::push_event` (pending buffer full): `dropped`.
5. `src/render.rs`, `SlotRenderer::telemetry`: the sum
   `self.plc.dropped_events().saturating_add(self.gaps.dropped)` that
   becomes `pending_overflow`. The sum of two wrapping counters is itself
   a wrapping counter only if the addition wraps.

Put one short comment at the sites (as at the `underrun` line: "Counters
wrap (§5.12); a u64 cannot reach the wrap in practice").

Out of scope, leave as they are: every other `saturating_add` in
`render.rs` and `plc.rs`. Those are positions and times (`t`, `r`,
`ring_pos`, fade and gap deadlines), not §5.12 counters, and saturation
is their intended behaviour. `ingest.rs` `late_run` is a run length, not
a counter. `clock.rs` `reacquires` is never incremented (`c11f29`).

No behaviour change is observable in practice (a u64 cannot reach the
limit), so there is no SPEC change and no `## Changelog` section. SPEC
§5.12 already states the rule; do not edit it. The doc comments on
`SlotTelemetry::pending_overflow` / `render_faults` and
`PlcCore::dropped_events` need no change unless they say "saturating"
(they do not today).

Real-time rules (PLAN §6 item 11): all five sites run on the render
thread. `wrapping_add` is branch-free integer arithmetic; add no
allocation, lock or call.

Tests are in-module (`#[cfg(test)] mod tests` of `render.rs` and
`plc.rs`), so they can preset the private fields to `u64::MAX`.

### Original report

Found while doing fcf759 (Correctness fixes from the 0.1.0 triage stories) item 8 (which made `underrun`/`rebuffers` wrap, SPEC §5.12: counters wrap). In `crates/lanmixer-dsp/src/render.rs` the `render_faults` counter (two sites, `saturating_add(1)`) and the gap `dropped` counter (`saturating_add(1)`, feeding `pending_overflow` together with `plc.dropped_events()` via `saturating_add`) saturate rather than wrap. Hardening only: a u64 cannot reach the limit in practice, and the telemetry deltas are wrapping. Decide whether to switch them to `wrapping_add` for consistency with §5.12, or document that saturation is equivalent here.

## Acceptance

- [x] The five sites listed in Requirements use `wrapping_add`; `git diff dev -- crates/lanmixer-dsp/src/render.rs crates/lanmixer-dsp/src/plc.rs` shows no other non-test change besides the comments
- [x] New test `render_faults_wrap_at_u64_max` in `render.rs`: with `render_faults` preset to `u64::MAX`, one ASRC fault (as forced in `forced_seek_backward_is_a_silent_counted_fault_then_a_reset`) gives `telemetry().render_faults == 0`; preset to `u64::MAX` again, one block longer than `max_block` gives 0 as well (both sites covered)
- [x] New test `gap_list_dropped_wraps_at_u64_max` in `render.rs`: a full `GapList` with `dropped = u64::MAX` and one more `push` gives `dropped == 0`
- [x] New test `pending_overflow_sum_wraps` in `render.rs`: with `gaps.dropped = u64::MAX` and one dropped PLC event (`plc.dropped_events() == 1`), `telemetry().pending_overflow == 0`
- [x] New test `dropped_events_wrap_at_u64_max` in `plc.rs`: with `dropped = u64::MAX` and a full pending buffer, one more `push_event` gives `dropped_events() == 0`
- [x] Each new test fails when its site is put back to `saturating_add` (checked once by hand; say so in the handoff note)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; the no-alloc tests of `lanmixer-dsp` still pass

## [fable] 2026-12-07 06:46 UTC · decision
Gate 1 (Fable): APPROVE, ready for a worker. No split; one small PR.

Decisions:
1. Switch to `wrapping_add` rather than documenting saturation as equivalent. SPEC §5.12 says counters wrap and differences use wrapping subtraction; the ingest counters and `underrun`/`rebuffers` already wrap. One rule for every counter source is simpler than an exception with a justification, and a saturated source would make the publisher's wrapping baseline delta wrong past the limit (unreachable in practice, so this is consistency only).
2. Scope is five sites, checked against dev at 8277d17: `SlotRenderer::fault`, `SlotRenderer::oversized`, `GapList::push`, `PlcCore::push_event`, and the `pending_overflow` sum in `SlotRenderer::telemetry`. The story text named only the `render.rs` sites; `PlcCore.dropped` in `plc.rs` saturates too and feeds the same counter, so it is included.
3. All other `saturating_add` uses in `render.rs`/`plc.rs` are positions and deadlines and stay saturating. No other §5.12 counter source saturates (`ingest.rs` counters wrap; `late_run` is a run length; `reacquires` is never incremented).
4. No SPEC change and no changelog: §5.12 already states the rule and nothing user-visible changes.
5. Tag `model:sonnet`: mechanical change with a fixed list of sites and named tests. No hardware.
6. RT: the sites are on the render thread; `wrapping_add` adds no allocation, lock or call.

## [sonnet-worker] 2026-12-07 06:58 UTC · handoff
Handoff. Changed: crates/lanmixer-dsp/src/render.rs (SlotRenderer::fault, ::oversized, GapList::push, pending_overflow sum now wrapping_add, each with the "Counters wrap (§5.12)" comment) and src/plc.rs (PlcCore::push_event dropped). No other non-test change; no SPEC change.
Tests added: render_faults_wrap_at_u64_max (both sites), gap_list_dropped_wraps_at_u64_max, pending_overflow_sum_wraps (render.rs); dropped_events_wrap_at_u64_max (plc.rs).
Mutation check done once by hand: with the sites put back to saturating_add all four new tests fail; restored, all pass.
Results: cargo fmt --check, clippy -D warnings, cargo test --workspace (all suites ok, no-alloc tests included), cargo doc -D warnings all green on Windows. Nothing unmet.

## [fable] 2026-12-07 07:05 UTC · review
Gate 2 (Fable, fresh reviewer), PR #116: APPROVE, no blocking findings. Diff touches exactly the five counter sites (render.rs GapList::push, pending_overflow sum, SlotRenderer::fault, SlotRenderer::oversized; plc.rs PlcCore::push_event); all position and deadline saturating_add uses are unchanged. The telemetry publisher uses wrapping_sub, so deltas stay exact across a wrap (deltas_wrap_with_a_baseline_near_u64_max). Each new test presets u64::MAX, proves its path ran and asserts 0, so a saturating site would fail it (checked by reading; the worker's handoff records the hand-run revert check). `cargo test -p lanmixer-dsp` passes locally (222 lib tests). Non-blocking: skeleton.rs about lines 980-982 takes test-side counter deltas with plain `-` instead of wrapping_sub (pre-existing, out of scope; added to f181a5). Merge waits for ci-ok.
