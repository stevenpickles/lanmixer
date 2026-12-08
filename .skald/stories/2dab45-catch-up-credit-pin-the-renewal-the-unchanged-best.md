---
title: "Catch-up credit: pin the renewal, the unchanged best point and the limit of 1 in unit tests (7e8817 Gate 2)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T20:20:36Z"
updated_at: "2026-12-08T12:30:59Z"
---
## Background

Gate 2 of 7e8817 (PR #137) found, by mutation, three behaviours of the catch-up pause credit that no unit test pins (all 79 `clock` tests pass with each mutation), plus one dead branch and a thin margin. Gate 1 of this story (2026-12-07, `dev` at a220101) checked each against the code; line numbers below are from that commit.

The code is `Dll::offer_catch_up` in `crates/lanmixer-dsp/src/clock.rs` (lines 711-789); the tests are in `crates/lanmixer-dsp/src/clock/tests.rs`. The state is `catch_up_pause_best` (the best point at the last pause re-base the gain test allowed) and `catch_up_credit_used` (re-bases on credit since then).

The three mutations:

* (a) no renewal: delete `self.catch_up_credit_used = 0;` at `clock.rs:768` (the open-window branch, after `self.catch_up_pause_best = self.best;`).
* (b) best point set on credit: in the open-window branch (`clock.rs:764-766`), a re-base on credit also does `self.catch_up_pause_best = self.best;`.
* (c) `CATCH_UP_PAUSE_CREDIT` = 2 (`clock.rs:135`).

## Requirements

Tests and comments only, plus the removal of one unreachable arm. No change of behaviour: every existing row of every `clock` unit table prints the same values as on `dev`.

* R1 (renewal) and R2 (best point unchanged on credit). One new unit test, `pause_credit_is_renewed_only_by_a_gain_re_base`, in `clock/tests.rs` beside `pause_credit_state_is_cleared`, asserting on the DLL's fields as that test does. Generator: `gap_blocks_with(48_000.0, 128, 2000 * MS, pauses(300, &[(200, 50), (210, 50), (k3, 50)]))` with `k3` after both pauses are won back and the best point has gained half a period (260 is the Gate 1 estimate: each 50 ms pause costs about 21 overdue blocks at 300 µs; the worker confirms it or moves it and says so in the handoff). Feed the blocks one at a time and assert:
  1. after the first pause point (the first gain-test re-base): `catch_up_pause_best` is `Some`, `catch_up_credit_used == 0`; keep that point as `pb0`;
  2. at the block where `catch_up_credit_used` becomes 1 (the second pause, on credit): `catch_up_pause_best` still equals `pb0` in `t` and `x` (kills (b)), and `catch_up_ref` is that block's point;
  3. at the third pause point: `catch_up_pause_best` has moved (`t` later than `pb0.t`), so it is a gain-test re-base and not a draining restart, and `catch_up_credit_used == 0` (kills (a));
  4. the phase is still `CatchUp` at each of these blocks (the window has not closed in between).
  A fourth pause in the generator (a behavioural row "pause, close pause, later pause, close pause") is not required; the worker may add one if it costs only the array length of `Comeback::CatchUpPauses`, with every existing row unchanged.
* R3 (limit of 1). One new unit test, `third_close_pause_gets_no_second_credit`, on the two three-pause residual rows of `second_pause_keeps_the_device_line` (128 frames, 300 µs, 50 ms after 200, 205 and 210; 480 frames, 9000 µs, 70 ms after 100, 120 and 140): at the third pause point `catch_up_credit_used` is the literal 1 (not the constant) and `catch_up_ref` is not that block's point (no re-base). With (c) the third pause re-bases on credit and the count is 2. This pins the SPEC §5.6.2 *Limit (third pause)* bullet, so no SPEC line "not pinned by a test" is needed. The residual rows stay printed, not asserted.
* R4 (dead arm). Remove the `if on_credit { self.catch_up_credit_used += 1; }` arm at `clock.rs:745-746` (the window-not-open branch), leaving `if pause { self.catch_up_pause_best = self.best; self.catch_up_credit_used = 0; }`, with a comment giving the invariant. Gate 1 checked it: `on_credit` needs `catch_up_pause_best` to be `Some`; it is set only at 748 (together with `catch_up_win = Some` at 741) and at 767 (inside `Some(ws)`), and every place that sets `catch_up_win = None` (542, 568, 779, and `reinit` through `Self::new`) clears it; `shift` only moves it. So in the `None` branch `catch_up_pause_best` is `None`, `gained` is true and `on_credit` is false. No `debug_assert!` (a panic on the render path aborts the process, SPEC §5.1).
* R5 (margin note). Gate 1 read the saved Gate 2 probe logs (`g2-7e8817/probe-mut.log` and `probe2-mut.log` in the orchestrator's scratchpad; "mut" is the 7e8817 branch, "base" is `dev` before it). They do not agree with the review's sentence "at jitter up to 5 ms branch max 0.594 s":
  * probe 1 (jitter 0 to 5 ms): the latest is `[16, 13, 8]` at 256 frames, 5 ms jitter, 0.5939 s (base 0.4972 s at 5 ms);
  * probe 2 (jitter 0.5 to 20 ms) has `[21, 7, 16, 17]` at 128 frames, 5 ms jitter, at 0.6335 s on both base and branch: over the 0.6 s bound of `MIXED_BURST_AGAIN_S`, at 5 ms, and not a change of 7e8817.
  Gate 1 could not run anything, so the worker measures both patterns with `mixed_burst_run` on `dev` and:
  1. prints them in `mixed_bursts_leave_the_catch_up` as two margin rows after the 40 (printed, not asserted, not counted in `rows`);
  2. states in the test's doc comment (and the `MIXED_BURST_AGAIN_S` doc) the measured values, that the bound holds for the 40 rows only, and that a later re-base path (story 3c5627) must re-check the margin on these two rows;
  3. if `[21, 7, 16, 17]` at 128 frames and 5 ms is indeed above 0.594 s, corrects the sentence in SPEC §5.6.2 *Credit* ("the latest 0.594 s after the gap block at jitter up to 5 ms (+0.33 s at most)") to the measured figures, saying which were the same before 7e8817. If it measures differently from the log, the handoff says so and the SPEC stays.
* No other file changes. No `clock_sim` or `pipeline_sim` run is needed (the only code change removes an unreachable arm); the unit tables are the evidence.
* Machine A is running be2d1b's exclusive loaded batch: the worker does not build or run tests until the orchestrator says the batch has ended. Reading and editing are fine before that.

## Acceptance
- [x] Gate 1 decision
- [ ] `pause_credit_is_renewed_only_by_a_gain_re_base` exists with the four assertions of R1/R2 and passes
- [ ] `third_close_pause_gets_no_second_credit` exists (R3) and passes on both rows
- [ ] Mutation (a) applied alone makes `pause_credit_is_renewed_only_by_a_gain_re_base` fail; (b) alone makes it fail at assertion 2; (c) alone makes `third_close_pause_gets_no_second_credit` fail. Each was run (`cargo test -p lanmixer-dsp --lib clock`), reverted, and the failing test and assertion are named in the handoff
- [ ] R4: the unreachable arm is gone, the invariant is in a comment
- [ ] R5: the two margin rows are printed with their measured values, the doc comments carry the note, and SPEC §5.6.2 is corrected or the handoff says why not
- [ ] `cargo test -p lanmixer-dsp --lib clock -- --nocapture` before and after: every row that existed before prints the same values (diff of the two logs shows additions only: the two margin rows and the new tests)
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked` and `cargo test --workspace --locked` pass on A, run after be2d1b's batch has ended
- [ ] CI green on Ubuntu and Windows

## [fable] 2026-12-07 22:06 UTC · decision
Gate 1 verdict: APPROVE, no split (`dev` at a220101: `clock.rs` `offer_catch_up` and its state, `clock/tests.rs` from `second_pause_keeps_the_device_line` to `pause_credit_state_is_cleared`, SPEC §5.6.2 *Credit* and the *Limit* bullets, 7e8817's notes and the Gate 2 probe logs in `g2-7e8817/` read; nothing built or run, machine A is in be2d1b's exclusive batch). Sonnet stays; no `lane:` tag (unit tests of `lanmixer-dsp` only).

Decisions:
* D1, R1 and R2 are one state test, not a table row. Mutation (b) has no cheap behavioural signature (Gate 2 found none in 79 tests and about 3,800 probe patterns), so the fields are asserted, as `pause_credit_state_is_cleared` does; the same run then pins the renewal for free. A four-pause behavioural row is optional.
* D2, R3 is a test, not a SPEC disclaimer: the third close pause on the two existing three-pause residual rows must not re-base and the count must be the literal 1. That is the SPEC *Limit (third pause)* bullet. Whoever changes the credit on purpose changes this test with it.
* D3, R4: remove the arm, do not keep it with a comment. The invariant (`catch_up_pause_best` is `Some` only while the window is open) was checked at every assignment; it is stated in the body. No `debug_assert!`.
* D4, R5 is widened. The saved probe 2 log has `[21, 7, 16, 17]` at 128 frames with 5 ms jitter at 0.6335 s on base and branch alike, which contradicts "at jitter up to 5 ms branch max 0.594 s" in the Gate 2 review and in SPEC §5.6.2 (probe 1's maximum is 0.5939 s; probe 2 also contains 5 ms rows). This is a reading of a log, not a run: the worker measures both patterns, prints them as margin rows, and corrects the SPEC sentence if the figure holds. It is not a regression of 7e8817 (same on base) and the 40 asserted rows are not affected.
* D5, 3c5627 is now blocked by this story: it adds a re-base path to the same function, and these tests and the margin rows should be on `dev` before it starts. 3c5627 has not started.
* D6, builds wait for the end of be2d1b's batch; it is a requirement line and an acceptance condition.

No question for the human.
