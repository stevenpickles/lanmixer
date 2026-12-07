---
title: "Tests: a long callback is one render DLL point (192 kHz); unit test of the retry gate's early miss (PR #109 triage)"
status: "done"
rank: 170
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["eb7b19"]
assignee: "agent"
created_at: "2026-12-07T07:09:43Z"
updated_at: "2026-12-07T09:02:25Z"
---
## Requirements

Split from 9d75c4 at its Gate 1 (2026-12-07, against `dev` ddaf13b): items 2 and 3 of the PR #109 Gate 2 findings (a00397, render-gap rule). Test code only. Item 1 (the catch-up end test in `clock.rs`) stays on 9d75c4. Nothing under `crates/*/src` and nothing in SPEC changes.

1. **A long callback is one render DLL point (192 kHz variant).**
   - Where: `crates/lanmixer-dsp/tests/mixer.rs`, a new test beside `long_callbacks_split_and_short_ones_work` (which stays as it is).
   - Why: the existing test checks `last_measurement() == Some(t)`, which would also hold if `Mixer::process` called `RenderDll::on_block` once per sub-block. At 48 kHz its 2.2 × `MIXER_MAX_BLOCK` callback lasts 188 ms, which is a render gap since a00397 (`RENDER_GAP_NS`, 100 ms), so that test no longer steps the loop either.
   - New test `long_callback_is_one_render_dll_point_at_192k`:
     - `World::new(1, 192_000, 2, 1920)`, one admitted sender, 300 ms of 10 ms callbacks, then 20 callbacks of `2 * MIXER_MAX_BLOCK + MIXER_MAX_BLOCK / 5` frames (16 896 frames, 88 ms: below the render gap, so on the ordinary path), then 1 s of 10 ms callbacks.
     - A reference `RenderDll::new(192_000)` in the test is fed `on_block(cb.t_ns, cb.start as u64)` once for every entry of `w.cbs` (the callback's timestamp and the output frames before it). After every long callback, and at the end, the mixer's `render_dll().dll()` equals the reference in `points()`, `age_s()`, `spacing_s()`, `rate()`, `last_measurement()` and `eval(t)`, compared exactly (the same arithmetic on the same inputs).
     - During the long callbacks the phase stays `DllPhase::Live` (never `CatchUp`), `points()` grows by at least 5 over the 20 of them (the loop steps: with `S` near 88 ms a window closes on every second callback), `frames_rendered()` grows by 16 896 per callback, and `render_faults` stays 0.
     - If the mixer changes its render DLL by anything other than `on_block` in this scenario, so that exact equality cannot hold, say so in a decision note and compare what can be compared; do not weaken silently.
   - The test must be able to fail: see acceptance 2.
2. **The retry gate's early miss gets a deterministic test.**
   - Where: `crates/lanmixer/tests/skeleton.rs`, `gate()` (about lines 495 to 526 on ddaf13b), `Stalls`, `stall_fits`, and the unit tests of section 6 beside `stalls_end_before_the_gate_deadline`.
   - Background: the hotfix of PR #113 made `gate()` end an attempt as a miss when a repeated stall no longer fits before the deadline (`return Some(false)`), so that the attempt cannot run stall-free and open its own gate (dev CI 47742685721: "gate 101.0 s after the injected stall"). No run has taken that branch: in every run on A and on CI the last stall was injected 109 to 111 s after both slots streamed, and the 120 s deadline came before the next one was due. The branch needs a due time between 113 s and 120 s into the gate, which depends on when both slots first stream.
   - Change: move the decision into a pure helper, for example
     `enum StallStep { Inject, Skip, Miss }` and `fn stall_step(elapsed: Duration, st: &Stalls) -> StallStep`: `Inject` if `stall_fits(elapsed, st.len)`; otherwise `Miss` if `st.every.is_some()`, else `Skip`. `gate()` calls it where it calls `stall_fits` today and keeps its three printed lines (`inject: ...`, `inject: skipped, ...`, `gate: repeated stalls no longer fit; the attempt ends as a miss`) and its behaviour. The `Stalls` value of the retry test becomes a named constant (for example `REPEATED_STALLS`) so that the unit test uses the value the test runs with.
   - Unit test `repeated_stalls_that_no_longer_fit_end_the_attempt` (plain `#[test]`):
     - with `REPEATED_STALLS`: `Inject` at 0 s and at the last fitting instant (`GATE_DEADLINE - INJECTED_STALL - STALL_END_MARGIN`), `Miss` 1 ms later and at 119 s;
     - with `ONE_STALL`: `Inject` at the last fitting instant, `Skip` 1 ms later (a single stall that does not fit is skipped and the attempt goes on);
     - the invariant that makes both ends safe: `STALL_EVERY` and `INJECTED_STALL + STALL_END_MARGIN` are each shorter than `GATE_PAIRS` seconds, the least time a gate needs after a stall (so neither the stretch between two stalls nor the stretch from the last fitting stall to the deadline can hold a clean run).
   - Workflow counts: the new plain `#[test]` raises the first skeleton step's expected count by 1 in `.github/workflows/ci.yml` and `.github/workflows/macos-nightly.yml`, with the number word in the comment above each. eb7b19 changes the same lines (12 to 13) and blocks this story, so this one goes from 13 to 14; if the count on `dev` differs, add 1 to what is there.
   - Runs on A (acceptance 5) are timing runs: they must not overlap with a load batch (clock-sim, pipeline-sim, busy-loop runs) or with another timing run on A. Ask the orchestrator for a free slot before starting them.

No human step; machine C is not needed.

## Acceptance

- [x] `long_callback_is_one_render_dll_point_at_192k` passes (`cargo test -p lanmixer-dsp --test mixer`), with the reference comparison, the `Live` phase, the growth of `points()` and the frame count as in requirement 1.
- [x] Mutation check, recorded in the handoff note and not committed: with `self.dll.on_block(t_ns, self.y)` moved into the sub-block loop of `Mixer::process` (`crates/lanmixer-dsp/src/mixer.rs`), the new test fails; the note quotes the failing assertion.
- [x] `gate()` decides through the pure helper, prints the same three lines as before, and the retry test uses the named `Stalls` constant.
- [x] `repeated_stalls_that_no_longer_fit_end_the_attempt` passes with the cases and the invariant of requirement 2.
- [x] On A, release, with no load batch or other timing run on A, 3 times in a row: `cargo test --release -p lanmixer --test skeleton -- --ignored --exact two_clients_recover_after_a_render_stall two_clients_retry_after_a_render_stall --test-threads=1 --nocapture` gives `2 passed`. The handoff note gives, per run, the `RETRY` line of the retry test and whether `repeated stalls no longer fit` was printed (it need not be).
- [x] Both workflows expect one more test in the first skeleton step, and the comments say so.
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass. The diff touches only `crates/lanmixer-dsp/tests/mixer.rs`, `crates/lanmixer/tests/skeleton.rs`, the two workflow files and `.skald/`.
- [x] CI is green on the PR (for the orchestrator, after the PR is open).

## [fable] 2026-12-07 07:10 UTC · decision
Gate 1 (Fable, 2026-12-07, against dev ddaf13b; filed from the Gate 1 of 9d75c4): APPROVE to start once eb7b19 has merged. Sonnet, one PR, test code only, A alone, agent-run.

Decisions:

1. **The 192 kHz test compares against a reference `RenderDll`.** "Steps the loop once" cannot be read from a counter alone: the loop steps when a window closes, not on every block. Feeding a second `RenderDll` one point per callback and requiring equal state shows exactly that the mixer offers one point per callback, at the callback's timestamp and with the frames before it. The mutation check in acceptance 2 shows that the test can fail.
2. **The early miss gets a unit test, not a forced run.** The branch is reached only when a stall falls due between 113 s and 120 s into the gate, which depends on start-up timing. A pure helper makes the rule testable in every `cargo test`; the three runs on A only confirm that the refactored `gate()` still behaves (both render-stall tests use it).
3. **History.** The notes on 9d75c4 of 04:13, 04:22 and 06:42 UTC (2026-12-07) describe the hotfix (PR #113), why CI did not exercise it, and the 3 of 3 retry runs on A at 911a76e in which the early-miss line was not printed.
4. **Blocked by eb7b19** only to keep two edits of `skeleton.rs` and of the workflow count lines from colliding, and to keep their timing runs on A apart.

## [sonnet-worker] 2026-12-07 08:32 UTC
Progress (Sonnet 5.5): code done, waiting for the A timing slot (acceptance 5 not run).
Mutation check (not committed): with `self.dll.on_block(t_ns, self.y)` moved into the sub-block loop of Mixer::process, `long_callback_is_one_render_dll_point_at_192k` fails: "assertion `left == right` failed: spacing after long callback 0 / left: Some(0.009025) / right: Some(0.01)" (crates/lanmixer-dsp/tests/mixer.rs). Reverted.
Unmutated: 192k test passes; fmt, clippy -D warnings, doc -D warnings, cargo test --workspace green. Workflows 13 -> 14 (ci.yml, macos-nightly.yml), `\` continuations unchanged (14 and 1 lines before and after).

## [sonnet-worker] 2026-12-07 08:44 UTC · handoff
Handoff (Sonnet 5.5). Commit 124a32a plus this note.
Files: crates/lanmixer-dsp/tests/mixer.rs (new long_callback_is_one_render_dll_point_at_192k, reference RenderDll compared exactly; Live phase, points growth >= 5, frames +16896 per callback, render_faults 0), crates/lanmixer/tests/skeleton.rs (StallStep, stall_step, REPEATED_STALLS, unit test repeated_stalls_that_no_longer_fit_end_the_attempt; gate() prints the same three lines), .github/workflows/ci.yml and macos-nightly.yml (13 -> 14, "fourteen"; `\` continuations unchanged).
Mutation check (not committed): on_block moved into the sub-block loop -> new test fails: "spacing after long callback 0 / left: Some(0.009025) / right: Some(0.01)".
Checks: fmt, clippy -D warnings, doc -D warnings, cargo test --workspace green. Debug skeleton non-ignored: 13 passed (incl. the new one), so CI release run with --skip of 3 gives 14.
Acceptance 5, on A alone (nothing else running), release, 3 of 3 `2 passed`:
 run 1 (193.8 s): RETRY two_clients_retry_after_a_render_stall: gate missed after 120.008272s; render-side stall: a WAV driver file write took 2000.5 ms ending 62.0 s in. Early-miss line NOT printed.
 run 2 (193.8 s): RETRY ... gate missed after 119.9969243s; ... took 2000.6 ms ending 81.0 s in. "gate: repeated stalls no longer fit; the attempt ends as a miss" printed.
 run 3 (188.8 s): RETRY ... gate missed after 113.9935762s; ... took 2000.5 ms ending 95.0 s in. Early-miss line printed.
So the early-miss branch was taken for the first time in a real run (runs 2 and 3), and the attempt ended as a miss and the retry passed.
Unmet: acceptance 8 (CI on the PR) is for the orchestrator.

## [fable] 2026-12-07 08:47 UTC · review
Gate 2 (Fable, fresh reviewer), PR #121 at 11503b7: APPROVE, no blocking findings. `gate()` behaviour is unchanged (same decisions via `stall_step`, the three printed lines untouched); `REPEATED_STALLS` equals the old inline value. The count of 14 is right after the dev merge (17 tests, 3 skipped); the workflow `\` continuations are intact. The reviewer re-ran the mutation (on_block in the sub-block loop): the 192 kHz test fails at mixer.rs:654 while the old long-callback test still passes. Local: fmt, clippy clean; mixer 19 passed; debug skeleton 13 passed, 4 ignored. Item 5's figures (early misses at 113.99 and 119.997 s) fit the story's predicted window. Finding 1 (non-blocking): the comment above the second invariant overstated what it proves (it bounds the shortest tail after the last fitting stall; the early miss handles longer ones). Reworded by the orchestrator.

## [agent] 2026-12-07 09:02 UTC
Item 8: CI run 47783724761 on deb9a29 green on all 10 checks after one re-run of `check (windows-latest)`, which first failed on the pre-existing flaky mock test `wav_sink_driver_records_its_delays_by_kind` (a 241.6 ms host write before the injection; filed as 2de70b). Both skeleton jobs passed with the count of 14.
