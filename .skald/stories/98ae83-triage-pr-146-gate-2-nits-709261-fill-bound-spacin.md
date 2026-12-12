---
title: "Triage: PR #146 Gate 2 nits (709261 fill bound: spacing latch, reopen state, spacing row, SPEC limit 2)"
status: "done"
rank: 460
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T13:48:52Z"
updated_at: "2026-12-12T23:03:59Z"
---
## Found by

Gate 2 of 709261 (PR #146); the findings are in its review note.

## Requirements

Tests and SPEC wording only: no change to `crates/lanmixer-dsp/src/clock.rs`, and every `clock_sim` and `pipeline_sim` log is identical to dev. Checked against dev at 644bb14 (after d0e2a9 and 10ae96 merged). The numbering is the filed one.

1. **Moved to story aa865c, off 0.2.1.** The latch for a fill-bound request whose fade ends after the hold cleared (B < F) changes `pre_block`/`post_block` in the render path. Still real on dev, and since d0e2a9 it applies to the pre-lock backlog bound too (`Scratch::fill_bound = fill_bound || backlog`, `clock.rs` about line 2489, read at about 2510). Do not touch it here.
2. **Pin that the spacing survives an output device (re)open** (assert; do not reset, which would change behaviour and contradict SPEC §5.6.3 "in the generation"). `SlotClock::on_device_open` (`clock.rs` about line 2306) leaves `reprimed` and `since_reprime_s` alone and no test reads them.
   * New unit test `fill_bound_spacing_survives_a_device_open` in `crates/lanmixer-dsp/src/clock/tests.rs`, next to `fill_bound_requests_are_spaced`: lock a `Rig`, `off = ms48(50.0)`, `stream_until_request`, apply it (`block(Priming, Some(Cause::Rebuffer), true, false)`, `applied = t() − 10 ms`), then `clock.on_device_open(48_000)` and `render.on_device_open(48_000)`, a `Cause::Reset` Priming block and `prime()`. The slot is now not locked, `off` is still +50 ms and the ring is on the reading (`ring_dev = 0`), so the pre-lock backlog bound's hold runs. Assert: `fill_bound_hold_s() == 0.0` right after the open; the next request comes `FILL_REPRIME_SPACING_S ..= FILL_REPRIME_SPACING_S + 0.02` s after `applied` (the window `prelock_backlog_shares_the_spacing` uses); `rebuffer_rule() == Some(RebufferRule::PrelockBacklog)`; the hold was long reached (`fill_bound_hold_s() > 5.0`).
   * Mutant M2: add `self.reprimed = false;` to `SlotClock::on_device_open`. It passes all 98 `clock::` unit tests on dev today (Gate 1 ran it); the new test must fail on it (the request then comes about 0.5 s after the Primed block).
   * SPEC §5.6.3, "Request" bullet, after "(no limit before the first one)": one clause saying that an output device (re)open sets `over = 0` but does not restart the spacing, which is per generation.
3. **Closed as stale; nothing to do.** "The error clears and returns within 10 s" is pinned since d0e2a9: `prelock_backlog_shares_the_spacing` (second half: the error clears, the loop locks, a +50 ms step returns before the spacing has passed, the request comes 10.00 to 10.02 s after the applied block) and the Primed block of `fill_bound_requests_are_spaced` (where `e_f` restarts from 0). Gate 1's mutant, `self.reprimed = false` in the `over` reset arm of `post_block`, fails both tests (`tests.rs:3977` and `:4428`). The fresh hold after a clear is pinned by `fill_bound_ramp_and_frozen_blocks_do_not_count`.
4. **SPEC §5.6.3 Limits (2), one sentence**, placed before "Measured cost (story `10ae96`": a single stale reading does not fire the rule. Content: a Primed block that is followed at once by a `Reset` to Priming updates the loop once with a fill 0.82 to 7.5 s old; in five slow catch-up cases of `clock_sim` (2 s stall caught up at 4900, 5000 and 8000 µs, the last also with one and two 70 ms pauses) that gave a one-block `|e_f|` peak of 8.2 to 74.4 ms, `over` reached at most 0.01 s against the 0.5 s hold, and `(d) rebuffers == 0` is asserted on those cases. Say that the figures are from story `709261`'s Gate 2 probe, taken before story `3c5627`, and are not printed by the sim. Do not re-measure and do not add a sim column.

Wrap the new SPEC lines at the surrounding paragraph's width (at most 78 columns).

## Acceptance

- [x] Gate 1 decision
- [x] Item 2: `fill_bound_spacing_survives_a_device_open` passes on the branch and fails on mutant M2 (`self.reprimed = false;` added to `SlotClock::on_device_open`; run once, reverted, the failing assertion quoted in the handoff)
- [x] Item 2: SPEC §5.6.3 "Request" has the device (re)open clause
- [x] Item 4: SPEC §5.6.3 Limits (2) has the stale-fill sentence with the figures and their source as given
- [x] `git diff dev -- crates/lanmixer-dsp/src/clock.rs` is empty for this story's items; the `clock_sim` and `pipeline_sim` default sets pass
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked` pass
- [x] CI green

## [fable] 2026-12-12 22:39 UTC · decision
Gate 1 (Fable), 2026-12-12, against dev at 644bb14 (d0e2a9 and 10ae96 merged): APPROVE as rewritten. Stays on 0.2.1 as tests and SPEC wording only.

Each nit against the current code:
1. Latch (B < F): still real, and wider since d0e2a9 (the pre-lock backlog bound shares `Scratch::fill_bound`, and its unfiltered `e` clears more easily than `e_f`). It is a behaviour change in the render path, so it is split to aa865c (model:opus, no release tag). The window is 1 to 3 blocks at B < 96 frames, or the length of a fade timed to a known end of timeline; the cost is one re-prime not spaced by 10 s.
2. Device open: still unpinned. Decision: assert, do not reset. SPEC §5.6.3 says the spacing is per generation, a reset would be a behaviour change, and the cost of keeping it is at most a 10 s wait for a second re-prime after a reopen. Mutant `self.reprimed = false;` in `on_device_open` passes all 98 `clock::` unit tests today. One SPEC clause makes the rule explicit.
3. Clear-and-return row: stale, closed. d0e2a9's `prelock_backlog_shares_the_spacing` pins it; the mutant that forgets the spacing when the hold resets fails that test and `fill_bound_requests_are_spaced`.
4. SPEC Limits (2): still missing (10ae96 extended the limit but did not name the stale-fill Primed block). Kept as one sentence that cites the Gate 2 probe and says it predates 3c5627; no re-measurement, since the sim does not print the peak.

Mutants were run by Gate 1 as temporary edits on the worktree, reverted (tree clean); logs in the orchestrator's scratchpad `g1-triage-clock-mut`.

Remaining size: one unit test (about 40 lines) and two SPEC sentences.

## [sonnet-worker] 2026-12-12 22:54 UTC · handoff
Handoff (sonnet-worker). Tests and SPEC wording only; `git diff 7dfccba HEAD -- crates/lanmixer-dsp/src/clock.rs` has no 98ae83 change.

Files: `crates/lanmixer-dsp/src/clock/tests.rs` (new `fill_bound_spacing_survives_a_device_open`, after `fill_bound_requests_are_spaced`), `docs/SPEC.md` §5.6.3 (Request bullet: a device (re)open sets `over` to 0 but does not restart the spacing; Limits (2): the stale-fill sentence with the 709261 Gate 2 probe figures, noting they predate 3c5627 and are not printed by the sim).

Mutant M2 (`self.reprimed = false;` in `SlotClock::on_device_open`), run once and reverted: the new test fails with "request 0.53 s after the block that applied the first". On the branch it passes.

Checks: fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` (lanmixer-dsp lib 263 passed, clock_sim default 27 passed / 9 ignored, pipeline_sim default 10 passed / 11 ignored) all pass. Unmet: CI not run (acceptance 7).

## [orchestrator] 2026-12-12 23:03 UTC · review
Gate 2 (Fable, PR #165): APPROVE; the reviewer re-ran the unit mutants and the release full_prelock_hold with ACQ_CLAMP halved (killed at 5.3 against 2.0); the wrap commit changes no word; clock.rs has only #[doc(hidden)]. CI green on 71e1490 (all 10 checks). Non-blocking findings filed as a3e6f1 (not on 0.2.1).
