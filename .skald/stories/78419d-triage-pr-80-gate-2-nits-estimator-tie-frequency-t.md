---
title: "Triage: PR #80 Gate 2 nits (estimator tie, frequency tolerance, CI filter)"
status: "done"
rank: 560
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-03T05:48:31Z"
updated_at: "2026-12-13T00:13:36Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #80 (9d54f9 (End-to-end drift test over real UDP (opposing client drift))), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Item numbers are the original ones. Test utility only.

Closed, nothing to do:

* Item 2 (tighten the ±20 ppm frequency check): `FREQUENCY_TOLERANCE_PPM` stays 20. The gate already bounds the trim (`TRIM_TOLERANCE_PPM` 16), no failure has pointed at this bound, and tightening a threshold of a timing-sensitive CI test without such a failure only adds a way to fail.
* Item 3 (trim margin 8.12 ppm against 16): a watch item, no change asked. The retry lines are visible in CI (`RETRY` and the `skeleton retry` warning).
* Item 4, second half (`--skip two_clients_track_opposing_drift` is a substring match): the same CI step greps for the exact count ("19 passed; 0 failed; 0 ignored"), so a future test that the substring also skips fails the step. No change.

To do (`crates/lanmixer-testkit/src/analysis.rs`):

1. **`tone_frequency_hz` panics with a misleading message on an exact tie.** The strongest bin `k` comes from `max_by`, which returns the last of equal maxima, so a tone exactly between two bins gives `power[k - 1] == power[k]`, and `assert!(b > a && b > c, "... not a local maximum (the tone is at or beyond the edge of the search range)")` fires although the tone is inside the range.
   * Move the three-point step into a private function `fn parabola_offset(a: f64, b: f64, c: f64) -> f64` (linear powers in, offset in bins out) that holds the assert and the log-parabola vertex. It accepts a tie with **one** neighbour: the condition becomes `b >= a && b >= c && (b > a || b > c)`; the message is unchanged. The denominator `a - 2b + c` (in logs) is then still negative, and the offset of a tie is exactly ∓0.5.
   * `tone_frequency_hz` calls it; its doc comment says that a tie with one neighbour is a tone half-way between two bins.
   * Unit tests: `parabola_offset_of_a_tie_is_half_a_bin`: `parabola_offset(1.0, 1.0, 0.25) == -0.5` and `parabola_offset(0.25, 1.0, 1.0) == 0.5`, and a symmetric peak `(0.5, 1.0, 0.5)` gives 0.0; `parabola_offset_of_a_plateau_panics` (`#[should_panic(expected = "not a local maximum")]`): `(1.0, 1.0, 1.0)`. Mutants: (a) restore `b > a && b > c` (the tie test panics); (b) `b >= a && b >= c` alone (the plateau test does not panic). The existing `tone_frequency_*` tests pass unchanged.
4. **Cosmetic:** a blank line before `#[test]` of `sine_fit_singular_panics`.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1: `cargo test --locked -p lanmixer-testkit --lib` passes with the two new tests; mutants (a) and (b) each fail one (messages in the handoff); no existing `tone_frequency_*` test changed
- [x] Item 4: the blank line is there (`cargo fmt --all --check` passes)
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Items 1 and 4 (blank line) stay on 0.2.1 (test utility only). Size: very small, about 25 lines.

1. Item 1 valid: `max_by` returns the last of equal maxima, so a half-bin tone gives `a == b` and the strict assert fires with the "edge of the search range" message. An exact tie cannot be built from a signal reliably, so the three-point step moves to a private `parabola_offset` that unit tests can reach. A tie with one neighbour gives exactly ∓0.5; a plateau still panics. Two mutants.
2. Item 2 closed: no change to `FREQUENCY_TOLERANCE_PPM` without a failure that points at it.
3. Item 3 closed: a watch item; the retries are visible in CI.
4. Item 4: the blank line stays in; the `--skip` substring is closed, because the step's exact pass count already fails if a new test is skipped by accident.

## [sonnet-worker] 2026-12-12 23:38 UTC · handoff
Files: crates/lanmixer-testkit/src/analysis.rs only. New private parabola_offset(a, b, c) holds the assert (b >= a && b >= c && (b > a || b > c)) and the log-parabola vertex; tone_frequency_hz calls it, and its doc says a tie with one neighbour is a tone half-way between two bins. New tests parabola_offset_of_a_tie_is_half_a_bin ((1,1,.25) == -0.5, (.25,1,1) == 0.5, (.5,1,.5) == 0.0, exact) and parabola_offset_of_a_plateau_panics. Blank line before sine_fit_singular_panics's #[test]. The 46 testkit lib tests pass; the existing tone_frequency_* tests are unchanged and pass.
Deviation: the assert message cannot carry nominal and search_hz any more (the function takes only a, b, c). It is now "the strongest bin is not a local maximum (the tone is at or beyond the edge of the search range)"; the phrase "not a local maximum" that tone_frequency_outside_the_search_range_panics expects is kept.
Mutants (reverted, only the intended diff remains):
(a) b > a && b > c: parabola_offset_of_a_tie_is_half_a_bin fails: "the strongest bin is not a local maximum (the tone is at or beyond the edge of the search range)".
(b) b >= a && b >= c: parabola_offset_of_a_plateau_panics fails: "test did not panic as expected" (should panic ... FAILED).
Unmet: nothing; workspace checks are ticked on the PR head.

## [orchestrator] 2026-12-13 00:13 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
