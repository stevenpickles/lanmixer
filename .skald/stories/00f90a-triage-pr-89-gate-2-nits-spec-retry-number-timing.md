---
title: "Triage: PR #89 Gate 2 nits (SPEC retry number, timing wording, parts tests)"
status: "done"
rank: 510
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-04T18:23:58Z"
updated_at: "2026-12-13T00:11:04Z"
---
## Requirements

Non-blocking items from the Gate 2 review of PR #89 (8fb7d1 (Flaky skeleton test: ingest part missing at first streaming sample (stopped_clients_free_their_slots)), Fable, 2026-12-04), as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Item numbers are the original ones. Docs, comments and tests only; no behaviour change.

Closed, nothing to do:

* Original nit 1 (the `tone_session` limit): applied in 8fb7d1's Done commit.
* Item 6: e00bda's story text already says "2 failures in 2 loaded loops" (its Gate 1 decision 8).

To do:

1. **SPEC §5.12, "Tags and absent parts"** (`docs/SPEC.md`, the sentence "spin only (no sleep, no lock) and bounded (16384 retries in the implementation)"): drop the number and name the constant instead: "bounded (`TELEMETRY_READ_RETRIES` in `lanmixer-dsp/src/telemetry.rs`)". No other SPEC text changes.
2. **Timings are typical** (`crates/lanmixer-dsp/src/telemetry.rs`, module doc, the paragraph "The reader is the control thread..."): "a few hundred microseconds" becomes a typical figure: about 0.3 ms on the machine measured, and more where `spin_loop` is slower. The doc of `TELEMETRY_READ_RETRIES` already says "on the machine measured"; add there that the per-attempt cost (about 20 ns) differs between CPUs. Do not change the constant.
3. **"At most two parts" is not a bound** (same module doc paragraph): reword. Two threads write cells, one cell at a time, so a sample of every slot typically spins the full bound for at most two parts; it is not a hard bound, because a writer that is preempted mid-write again and again can be caught in a different cell at each read, up to 2 x `max_clients` parts times the spin.
4. **`until_parts` unit tests** (`crates/lanmixer/tests/telemetry_parts.rs`; `common::parts::until_parts` itself is not changed). Add a helper that takes the `ready` closure (the existing `run` fixes it to `streaming`, which is false without a render part and so hides the render-part condition), and three tests:
   * `an_absent_render_part_is_waited_out`: samples (render absent, ingest present), (both present), (both present), with `ready = |_| true`: the result is the second sample with both parts, and one sample is left. Mutant: remove `t.render.is_some() &&` from the condition in `until_parts`.
   * `ready_false_at_the_limit_fails_as_not_ready`: two samples with both parts, `ready = |_| false`: `Err` whose text contains "the render part present, the ingest part present, ready false", and no sample is left. Mutant: remove `&& ready(&t)` from the condition.
   * `a_render_part_absent_until_the_limit_is_named`: two samples (render absent, ingest present), `ready = |_| true`: `Err` whose text contains "the render part absent, the ingest part present" and not "counters". Mutant: the message prints `part(true)` for the render part.
5. **Comment in `crates/lanmixer/tests/skeleton.rs`**, function `mix`, the comment that starts "Each slot must have published a render part": add that the rule also covers the first two samples of a session, which is safe because both writers publish within one block or one datagram (about 10 ms) of the bind and the samples are 1 s apart. Comment only.

Overlap: PR #166 changes `skeleton.rs` near `LIMIT_RETRY_TEST`, `Children` and `binaries_reach_a_streaming_summary`, and `docs/SPEC.md` in §3, §5.1 and the §6 tables; none of those is near items 1 or 5. Touch no other line of either file.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1: `grep -n "16384" docs/SPEC.md` prints nothing, and §5.12 names `TELEMETRY_READ_RETRIES`
- [x] Items 2 and 3: the module doc of `telemetry.rs` no longer says "at most two parts" as a bound, gives the worst case (2 x `max_clients` parts) and calls the timings typical; `TELEMETRY_READ_RETRIES` is still 16_384
- [x] Item 4: `cargo test --locked -p lanmixer --test telemetry_parts` passes with the three new tests (6 tests in all); each of the three mutants fails its test (messages in the handoff)
- [x] Item 5: the comment is in `mix`; `git diff dev -- crates/lanmixer/tests/skeleton.rs` shows comment lines only for this story
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Stays on 0.2.1 (docs, comments and tests only). Size: small, about 60 lines.

1. Item 1 valid: SPEC §5.12 still says "16384 retries in the implementation"; it is the only 16384 in SPEC.md.
2. Items 2 and 3 valid in part: the constant's doc already says "on the machine measured"; the module doc still says "a few hundred microseconds" and "at most two parts" without a qualifier.
3. Item 4 valid and made precise: the existing tests fix `ready` to `streaming`, which is false without a render part, so neither the render-part condition nor the `ready` condition of `until_parts` is pinned today. Three named tests, each with its mutant.
4. Item 5 valid: comment only, in `mix`.
5. Item 6 stale: e00bda's text was corrected at its own Gate 1.
6. Overlap with PR #166 (`skeleton.rs`, `SPEC.md`): different regions; the story says which lines may be touched.

## [sonnet-worker] 2026-12-12 23:29 UTC · handoff
Files: docs/SPEC.md (5.12 names TELEMETRY_READ_RETRIES; no 16384 left), crates/lanmixer-dsp/src/telemetry.rs (module doc: typical 0.3 ms, "typically ... at most two parts", worst case 2 x max_clients parts; constant doc: per-attempt cost differs between CPUs; constant still 16_384), crates/lanmixer/tests/telemetry_parts.rs (helper run_ready; run uses it; 3 new tests, 6 in all), crates/lanmixer/tests/skeleton.rs (comment in mix only).
Results: cargo test --locked -p lanmixer --test telemetry_parts: 6 passed.
Mutants (each reverted, git diff clean for common/parts.rs):
(a) remove `t.render.is_some() &&`: an_absent_render_part_is_waited_out fails: "assertion left == right failed left: (None, Some(IngestCounters{..0})) right: (Some(RenderSample{..}), Some(..))" (a_render_part_absent_until_the_limit_is_named also fails: "no render part before the limit: SlotTelemetrySnapshot{.. render: None ..}").
(b) remove `&& ready(&t)`: ready_false_at_the_limit_fails_as_not_ready fails: "both parts, never ready: SlotTelemetrySnapshot { slot_state: Active, generation: 7, ingest: Some(..), render: Some(..) }" (an Ok where Err was expected).
(c) message prints part(true) for render: a_render_part_absent_until_the_limit_is_named fails on the contains assertion: "slot 0: no sample with both parts before the limit; the last (gen 7) had the render part present, the ingest part present, ready true".
Unmet: nothing; the workspace-wide checks are ticked on the PR head.

## [orchestrator] 2026-12-13 00:10 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
