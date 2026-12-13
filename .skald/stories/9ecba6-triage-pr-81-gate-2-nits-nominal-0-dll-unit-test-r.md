---
title: "Triage: PR #81 Gate 2 nits (nominal-0 DLL, unit test reach, mock drift limit)"
status: "done"
rank: 520
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-03T13:12:15Z"
updated_at: "2026-12-13T00:22:00Z"
---
## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Test and comment changes only; no behaviour change.

1. **Nominal-0 arrival DLL: comment only.** `crates/lanmixer-dsp/src/clock.rs`, `ArrivalClock::new`, at `dll: Dll::arrival(0)` (line 1294): add a comment that says the nominal rate 0 is a placeholder for an unbound clock; that with the rate bound a loop step at nominal 0 would pin `r = 0` and re-initialise on every step; and why no step can run there: a generation change sets `reinit_latch` in `on_pre`, so the generation's first timeline start is `TimelineAction::Reinit` with `pre.fs_in`, and `on_post` measures only after a write. No `debug_assert!` (the constructor is called with 0 on purpose, and an assert in the step would be a panic path on the network thread in debug builds). No code change.
2. **Extend the 139eac unit test.** `crates/lanmixer-dsp/src/clock/tests.rs`, `late_seed_first_step_stays_within_the_rate_bound`: the loop ends at `d.points() < 3`, so only the first two loop steps are checked. Run it to `d.points() < 6` (five loop steps, through the following windows) with the same two checks at every step (`|r − fs| ≤ fs·DLL_RATE_BOUND` and `|Ŵ error| ≤ one burst`). Update the comment and the `no second loop step` message. If a later step fails the `Ŵ` check, do not loosen it: stop and report the spacing, step and values in the handoff.
   Mutant: in `Dll`'s loop step, apply the clamp only when `self.n == 2` (first step only). Report whether this test alone kills it (run only this test). `rate_bound_holds_for_any_error` kills it already, so a survivor here is recorded, not fixed.
3. **Mock drift limit: closed, no change.** `client.mock.drift_ppm` stays −1000 to +1000 (`config.rs:686`, `lanmixer-audio/src/mock.rs:270,329`). SPEC §5.6.2 (rate bound bullet, from 839bba) already says offsets beyond ±1000 ppm against the server clock are unsupported and gives the fill bias (0.23 ms at +1050 ppm). The mock is a test source, the range is a documented config contract (SPEC §3.3 row), and narrowing it or widening the bound is a behaviour change with no user. `mock.rs` and `config.rs` are also in PR #166.

## Acceptance

- [x] Item 1: the comment is at `Dll::arrival(0)` in `ArrivalClock::new`; `git diff` shows no code change in `clock.rs` outside comments
- [x] Item 2: `late_seed_first_step_stays_within_the_rate_bound` runs five loop steps per spacing and passes; the handoff says whether the `n == 2`-only clamp mutant fails it
- [x] `cargo test -p lanmixer-dsp --locked --lib clock` passes in debug and release

## [fable] 2026-12-12 23:16 UTC · decision
Gate 1 (Fable): READY, trimmed. Stays on 0.2.1 (a comment and one test loop bound). Item 1: comment, not debug_assert: `ArrivalClock::new` builds the DLL with 0 on purpose, and the first timeline start of a generation is always Reinit with `pre.fs_in` (`reinit_latch`, `timeline_action`), checked in the code. Item 2: kept, five loop steps. Item 3 closed with no change: SPEC 5.6.2 already documents offsets beyond the bound as unsupported with the measured bias; the mock range is a config contract and both files are in PR #166.

## [sonnet-worker] 2026-12-12 23:31 UTC · handoff
Files: crates/lanmixer-dsp/src/clock.rs (comment at Dll::arrival(0) in ArrivalClock::new, no code change), crates/lanmixer-dsp/src/clock/tests.rs (late_seed_first_step_stays_within_the_rate_bound now runs to d.points() < 6, five loop steps per spacing, same two checks each step; message updated).
Results: clock tests pass debug and release; the late-seed test passes for all three spacings.
Mutant (clamp only when self.n == 2): SURVIVES the late-seed test alone (passes); rate_bound_holds_for_any_error kills it (FAILED). Recorded, not fixed, as the story says.
Item 3 closed, no change. Nothing unmet.

## [sonnet-worker] 2026-12-13 00:13 UTC · handoff
Gate 2 fix: the late-seed test comment no longer claims it catches a first-step-only clamp (it does not; rate_bound_holds_for_any_error kills it); clock.rs comment at Dll::arrival(0) re-wrapped. Comments only.

## [orchestrator] 2026-12-13 00:21 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
