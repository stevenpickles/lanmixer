---
title: "Triage: PR #153 Gate 2 nits (3c5627 drop re-base: pin the upper bound, the opening drop point and the spacing; SPEC omissions)"
status: "done"
rank: 480
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T21:19:06Z"
updated_at: "2026-12-12T23:04:52Z"
---
## Found by

Gate 2 of 3c5627 (PR #153), findings 1 to 3 and 5 to 7; see its review note.

## Requirements

Tests, comments and SPEC wording only; no change of behaviour: `crates/lanmixer-dsp/src/clock.rs` is not edited, and every existing `clock::` unit table prints as on dev. Checked against dev at 644bb14; all six filed items are still open (d0e2a9 and 10ae96 did not touch `offer_catch_up` or its unit tests). Gate 1 re-ran the three surviving mutants: each still passes all 98 `clock::` unit tests.

The three new tests go in `crates/lanmixer-dsp/src/clock/tests.rs` after `drop_flag_is_cleared`. Each feeds a `RenderDll::new(48_000)` by hand with `on_block(t, y)`, as `drop_flag_is_cleared` does after its generated prefix: 480-frame blocks on an exact 48 kHz line (S = 10 ms, so `pause_len` = 50 ms and `CATCH_UP_DROP_SPACINGS·S` = 15 ms) for at least 3 s, then a render gap, then the intervals given. They read the private state (`catch_up_win`, `catch_up_ref`, `catch_up_drop`, `catch_up_pause_best`, `catch_up_credit_used`, `best`). Keep the whole sequence after the window opens inside one window (under 100 ms).

1. **Upper bound of the drop re-base** (`clock.rs` about line 804, `d < CATCH_UP_DROP_SPACINGS * s`). Test `drop_point_then_a_long_interval_does_not_re_base`: a frames-lost gap (one block 300 ms after its predecessor, `y` + 480), then intervals of 10 ms (opens the window), 10 ms, 16 ms (a drop point: assert the flag), 20 ms. After the 20 ms block assert: `catch_up_win` and `catch_up_ref` are unchanged since the opening block, `catch_up_pause_best` is `None`, `catch_up_credit_used == 0`, and `catch_up_drop` is true again (the block is itself a drop point). Mutant M1: delete `&& d < CATCH_UP_DROP_SPACINGS * s` from `drop_rebase`.
2. **Window-opening drop point** (`clock.rs` about lines 823-825, `self.catch_up_drop = is_drop` in the `None` arm). Test `window_opening_drop_point_re_bases`: a 400 ms stall with continuous `Y`, five overdue blocks 300 µs apart (the window stays closed), then a block 20 ms later (it opens the window, is not a pause point and is a drop point: assert `catch_up_win == Some(t)` and the flag), then a block 10 ms later. After that block assert the re-base: `catch_up_win == Some(t)` and `catch_up_ref` at that block's `t`, `catch_up_pause_best == best` (compare `(t, x)`, as `drop_re_base_shares_the_pause_credit` does), `catch_up_credit_used == 0`, flag false. Mutant M2: remove the `else { self.catch_up_drop = is_drop; }` of the opening arm.
3. **Lower side of `CATCH_UP_DROP_SPACINGS`** (decision: a test, not a SPEC disclaimer). Test `drop_point_needs_one_and_a_half_spacings`: a frames-lost gap as in item 1, intervals of 10 ms (opens), 10 ms, then 14 ms: assert the flag is false; then 10 ms: assert `catch_up_win` unchanged (no re-base); then 16 ms: assert the flag is true. Mutant M3a: `CATCH_UP_DROP_SPACINGS = 1.1` (the 14 ms assertion fails). Mutant M3b: `= 2.0` (the 16 ms assertion fails; the upper side is already pinned by rows, this is a cheap second edge).
4. **SPEC §5.6.2, "Limit (short pause in a slow catch-up)"** (about lines 2616-2640). Figures from story 3c5627 (Gate 1 note and the PR #153 handoff); not in CI; do not re-run:
   * after "G2 480 at 9400 µs, 45 ms after 26, 0.4 s stall: 20 of 20, 78 to 139 underruns, 1 to 3 re-primes" add the 9300 µs row: 45 ms after 24, 20 of 20 seeds fail, 79 to 145 underruns, 1 to 3 re-primes;
   * before "Not a regression" add the seed-16 observation: 480 at 9000 µs with 30 ms pauses after 100 and 110 (2 s stall) keeps `Ŷ` on the line in 20 of 20 seeds (0.015 ms), but one seed (16) misses bound (b) after the 18 s catch-up: `|e_f|` 0.60 ms against 0.5 ms from +5 s, back within 0.5 ms after 8.57 s, 1 underrun. Say that it is the loop's recovery after a long catch-up, not the DLL, and that the case is not in CI.
5. **`drop_flag_is_cleared`.** Add a direct case: on a clone at the drop point call `r.dll.render_gap()` and assert `!r.dll.catch_up_drop` ("a render gap clears the flag"). Keep the existing `on_block` case and say in its comment that it cannot see a missing clear in `render_gap`: the gap block's own offer clears the flag at the top of `offer_catch_up` and cannot set it while the window is closed. Mutant M5: delete `self.catch_up_drop = false;` from `render_gap` (passes on dev today; the direct assertion must fail).
6. **Wrap.** `crates/lanmixer-dsp/tests/clock_sim/render_stall.rs:29` (94 columns) to the module doc's width (80). The SPEC lines 3c5627 left over-long (2510, 2661) are in 64c5e5 item 5's wrap commit; nothing more here.

## Acceptance

- [x] Gate 1 decision
- [x] Item 1: `drop_point_then_a_long_interval_does_not_re_base` passes and fails on M1
- [x] Item 2: `window_opening_drop_point_re_bases` passes and fails on M2
- [x] Item 3: `drop_point_needs_one_and_a_half_spacings` passes, fails on M3a (1.1) at the 14 ms assertion and on M3b (2.0) at the 16 ms assertion
- [x] Item 5: the direct `render_gap()` assertion fails on M5; the comment explains the `on_block` case
- [x] Each mutant was run once and reverted; the handoff names it with the failing assertion's message
- [x] Item 4: SPEC §5.6.2 has the G2 9300 µs row and the seed-16 observation with the figures given
- [x] Item 6: `render_stall.rs` has no doc line over 80 columns in its module doc
- [x] `git diff dev -- crates/lanmixer-dsp/src/clock.rs` shows nothing from this story; `cargo test -p lanmixer-dsp --lib clock:: -- --nocapture` prints the existing tables as on dev (only the new tests are added)
- [x] `cargo fmt --check`, clippy with `-D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked` pass; CI green

## [fable] 2026-12-12 22:39 UTC · decision
Gate 1 (Fable), 2026-12-12, against dev at 644bb14: APPROVE as rewritten. Stays on 0.2.1: unit tests, comments and SPEC wording; `clock.rs` is not edited.

Each nit against the current code: all six open. `offer_catch_up` and its unit tests are as PR #153 left them (d0e2a9 and 10ae96 changed `SlotClock` and the sims). Gate 1 re-ran the survivors on dev as temporary edits (reverted, tree clean): the upper bound removed, the opening arm's flag removed, `CATCH_UP_DROP_SPACINGS = 1.1`, and the `render_gap` clear removed each pass all 98 `clock::` unit tests.

Decisions:
* Items 1 to 3 are state tests on a hand-fed `RenderDll` with fixed intervals, not table rows: a row judges `Ŷ − Y` and these mutants do not move it enough to be told apart, which is why they survived. This also keeps every existing table byte-identical.
* Item 3: a test, not the SPEC disclaimer. One 14 ms interval pins the constant above 1.4 and one 16 ms interval pins it at or below 1.6.
* Item 5: both, the direct `render_gap()` assertion and the comment. The mutant is equivalent through `on_block` (the gap block's offer clears the flag), so the comment is needed whichever way the assertion goes.
* Item 4: the figures are quoted from 3c5627's notes and not re-measured; those cases are not in the CI sets.
* Item 6's SPEC part moves to 64c5e5 item 5 so that the PR has one wrap-only commit.

Mutant logs: orchestrator's scratchpad `g1-triage-clock-mut`. Remaining size: three state tests (about 100 lines), one assertion with a comment, two SPEC sentences, one comment line.

## [sonnet-worker] 2026-12-12 22:55 UTC · handoff
Handoff (sonnet-worker). Tests, comments and SPEC wording only; clock.rs untouched by this story. `cargo test -p lanmixer-dsp --lib clock::` passes 102 (the other new tests are listed above); no existing table changed.

Files: `crates/lanmixer-dsp/src/clock/tests.rs` (helpers `exact_line`, `feed`; tests `drop_point_then_a_long_interval_does_not_re_base`, `window_opening_drop_point_re_bases`, `drop_point_needs_one_and_a_half_spacings`; direct `render_gap()` case and comment in `drop_flag_is_cleared`), `docs/SPEC.md` §5.6.2 (G2 9300 us row, seed-16 observation, figures from 3c5627, not re-run), `crates/lanmixer-dsp/tests/clock_sim/render_stall.rs` (module doc wrapped to 80).

Mutants, each run once and reverted (failing assertion):
* M1 delete `&& d < CATCH_UP_DROP_SPACINGS * s` from `drop_rebase`: "no re-base: the window".
* M2 remove the `else { self.catch_up_drop = is_drop; }` of the opening arm: "the opening block is a drop point".
* M3a `CATCH_UP_DROP_SPACINGS = 1.1`: "14 ms is no drop point".
* M3b `= 2.0`: "16 ms is a drop point".
* M5 delete `self.catch_up_drop = false;` from `render_gap`: "a render gap clears the flag".

Unmet: CI (acceptance 10).

## [orchestrator] 2026-12-12 23:04 UTC · review
Gate 2 (Fable, PR #165): APPROVE; the reviewer re-ran the unit mutants and the release full_prelock_hold with ACQ_CLAMP halved (killed at 5.3 against 2.0); the wrap commit changes no word; clock.rs has only #[doc(hidden)]. CI green on 71e1490 (all 10 checks). Non-blocking findings filed as a3e6f1 (not on 0.2.1).
