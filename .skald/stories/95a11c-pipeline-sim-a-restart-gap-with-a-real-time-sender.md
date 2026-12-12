---
title: "pipeline_sim: a restart gap with a real-time sender and no backlog (7fd335 Gate 2: exercise the priming term)"
status: "done"
rank: 510
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T14:08:02Z"
updated_at: "2026-12-12T23:50:57Z"
---
## Found by

Gate 2 of 7fd335 (PR #148), finding 2. `restart_gap_is_within_the_priming_bound` passes the old limit (`cause + 30 ms`) in every case. Each hold releases its backlog as one burst, so Priming refills at once, and removing T, U or the n term from `bound_ms` fails nothing. The test reproduces none of the eight over-old-limit restart records (for example batch run 241: 130 ms against 99.7 ms).

## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. **Not part of the foundation-nits batch: its own worker and PR.** It needs a new impairment in the pipeline_sim harness and a measurement whose outcome is open. Test code only, in `crates/lanmixer-dsp/tests/pipeline_sim/`; no file is shared with the batch or with PR #166.

Background: every case of `restart_gap.rs` uses a network hold, which releases the held datagrams as one burst, so Priming refills in one block and the priming term of the bound (`n·(P + U + T + P + 2·W)`) is never needed. A sender that resumes in real time after datagrams were lost must fill to `T` at the rate of the stream.

1. **A drop window in the harness.** `harness.rs`: add to `PipeConfig` a field `drop: Option<DropWindow>` with `DropWindow { from_ns: u64, to_ns: u64 }` (arrival time; every datagram with `from_ns <= d.t_ns < to_ns` is lost), applied where `lost` is computed (line 393) through the existing loss path (`pt.losses`, `lost_ranges`), in addition to `pc.impair`. Do not add an `Impair` variant: that enum is matched exhaustively in `checks.rs` and `tables.rs`. Every existing `PipeConfig` literal gets `drop: None` (`checks.rs` ×4, `prelock_chain.rs`, `restart_gap.rs`). Record in `PipeTrace` the arrival times of the last datagram delivered before the window and the first delivered after it (`drop_applied: Option<(u64, u64)>`).
2. **The case.** `restart_gap.rs`: `Case` gets `drop_ms: Option<f64>` (a window that starts at `JUDGED_S`). New case `(vi) 58 ms lost after a raise, sender in real time`: `raise: true`, `holds: &[]`, `drop_ms: Some(58.0)`. `measure` takes the judged span and the cause from the applied window when the case has no judged hold: `from`/`to` are the two recorded arrivals and `cause_ms = max(50, (to − from) in ms)`. The five existing cases must measure exactly as before (their rows in the printed table do not change; compare before and after).
3. **What to assert**, in a new test `a_real_time_restart_needs_the_priming_term` (`main.rs`, beside `restart_gap_is_within_the_priming_bound`, default set, not ignored), with the margin table printed first:
   * the first lock came before the window; the counters gained are exact (expected `(underrun, restarts, rebuffers) = (0, 1, 0)`; write in what the deterministic run gives);
   * `n >= 1`;
   * `silence_ms > cause_ms + 30.0` (above the old limit; this is what "removing the n term fails the case" means: `bound_ms(cause, 0, T, U)` is that old limit);
   * `silence_ms <= bound_ms(cause_ms, n, t_ms, u_ms)`.
   Also print, without asserting, the bound with `T` removed and with `U` removed and whether the silence passes each, so the next reader sees which terms this case needs.
   **Stop conditions.** If the run gives no restart in Streaming (`restarts` does not rise), try 70 ms and 100 ms windows and a window at a target raised further (two raising holds); if none gives `silence > cause + 30`, or if any gives `silence > bound`, do not tune the asserts or the bound: stop, put the table in a handoff note and move the story to review with a `--kind question` note. A silence above the bound is a finding about `tone_gap_limit` and gets its own story.
4. **The formula is written twice** (`restart_gap::bound_ms` in f64 ms; `tone_gap_limit` in `crates/lanmixer/tests/server_runtime.rs:385` in `Duration`). Pin that they agree with shared vectors, not shared code (the two are tests of different crates): add `bound_ms_matches_the_tone_gap_limit_vectors` to `main.rs` asserting the vectors `tone_gap_limit_needs_a_stall` asserts (`server_runtime.rs:1377-1410`), within 1e-9 ms: `(cause 50, n 0, T 73, U 50) → 80`; `(930, 0, 73, 50) → 960`; `(50, 1, 22, 3) → 115`; `(69.7, 1, 71.7, 48.0) → 229.4`; `(50, 2, 22, 3) → 230`. Add one line to the doc comment of each function naming the other and its vector test. `server_runtime.rs` gets that comment line only.
   Mutants in `bound_ms`: (a) drop `u_ms` from `priming`; (b) `(n − 1.0) * 50.0` to `n * 50.0`; (c) drop `.max(floor)`. (a) and (b) must fail the vector test. (c) is an equivalent mutant for non-negative `T` and `U` (the priming term is at least 40 ms, above the 30 ms floor, for every `n ≥ 1`); record that, and add no vector for it.
5. Update the module docs of `restart_gap.rs` ("What the cases show") with case (vi) and its measured numbers.

## Acceptance

- [x] `PipeConfig::drop` exists and loses every datagram that arrives in the window; the five existing restart-gap rows are unchanged (table before and after in the handoff)
- [x] Case (vi) exists; `a_real_time_restart_needs_the_priming_term` prints the margin table and asserts the exact counters, `n >= 1`, `silence > cause + 30 ms` and `silence <= bound`; or the story stopped at a stop condition with the table and a question note
- [x] `bound_ms_matches_the_tone_gap_limit_vectors` passes and fails under mutants (a) and (b); both doc comments name the other function
- [x] The default `pipeline_sim` set passes in release (`cargo test -p lanmixer-dsp --release --locked --test pipeline_sim`), with its run time before and after in the handoff (the new case adds one 36 s simulated run)
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked`; CI green

## [fable] 2026-12-12 23:19 UTC · decision
Gate 1 (Fable): READY, as its own story with its own worker and PR; it does not fit the nit batch. Reasons: it adds an impairment to the pipeline_sim harness (a `PipeConfig` field, six literals, the trace), generalises `restart_gap::measure` away from holds, and its central number is not known yet (the Gate 2 reviewer expects about T + 30 ms of silence; it must be measured, and a result above the bound would be a finding, not a nit). Stays on 0.2.1: test code only, and it is the evidence for a bound that shipped in 7fd335. Decisions: a `drop` field rather than an `Impair` variant (the enum is matched exhaustively in the checks and tables); the two copies of the formula are pinned by shared vectors, since they are tests of two crates and a shared function would have to live in lanmixer-testkit for five lines; "removing the n term fails" is asserted as `silence > cause + 30 ms`. Stop conditions are in requirement 3: the worker does not tune the bound. Files are disjoint from the batch (780da1 edits `lanmixer/tests/server_runtime.rs`; this story adds one comment line there, at `tone_gap_limit`'s docs) so the two PRs can run in parallel. If the model for this story is reconsidered: sonnet is enough for the harness work; the judgement is in the stop conditions.

## [sonnet-worker] 2026-12-12 23:35 UTC · handoff
(Rewritten by the orchestrator after Gate 2: the original text here was another story's handoff, pasted by mistake.)
Files: `crates/lanmixer-dsp/tests/pipeline_sim/` (harness.rs: `DropWindow`, `PipeConfig::drop`, `PipeTrace::drop_applied`; restart_gap.rs: case (vi), `measure` from the applied window, `bound_ms` doc; main.rs: `bound_ms_matches_the_tone_gap_limit_vectors`; checks.rs and prelock_chain.rs: `drop: None`), and the `tone_gap_limit` doc comment in `crates/lanmixer/tests/server_runtime.rs`.
Table: rows (i) to (v) print identically before and after (sorted diff of the full `--nocapture` output shows only the wider name column, row (vi) and the new test). Row (vi): gap 69.7 ms, counters (1, 1, 0), n 1, T 71.7, U 48.0, silence 80 ms at 30.051 s, bound 229.5 ms. Outputs: scratchpad `wt/95a11c-before.txt` and `wt/95a11c-after.txt`.
Run time (default pipeline_sim set, release): 3.23 s before (10 passed), 2.55 s after (11 passed); Gate 2 reran 3.25 s and 2.33 s.
Mutants in `bound_ms`: (a) drop `u_ms` fails the vector test (112, want 115); (b) `n * 50` fails (165); (c) drop `.max(floor)` passes, equivalent; extra, drop `t_ms`, fails (93).
Unmet: `a_real_time_restart_needs_the_priming_term` not written (requirement 3 stop condition).
Checks: fmt, clippy -D warnings, doc -D warnings, cargo test --workspace --locked green.

## [sonnet-worker] 2026-12-12 23:35 UTC · question
Stopped at the stop condition of requirement 3; nothing tuned. Case (vi) as specified (58 ms window after a raise) gives a restart in Streaming (n = 1) but silence 80 ms, NOT above cause + 30 ms (99.7 ms), so `a_real_time_restart_needs_the_priming_term` was not written. Variants tried (seed 1, release):

| drop ms | gap (cause) ms | +underrun | +restarts | +rebuffers | n | T | U | silence | cause+30 | bound |
|---|---|---|---|---|---|---|---|---|---|---|
| 58 | 69.7 | 1 | 1 | 0 | 1 | 71.7 | 48.0 | 80 | 99.7 | 229.5 |
| 70 | 79.9 | 1 | 0 | 0 | 0 | 71.7 | 48.0 | 90 | 109.9 | 109.9 |
| 100 | 119.7 | 1 | 0 | 0 | 0 | 71.7 | 48.0 | 130 | 149.7 | 149.7 |
| 58, two raising holds | same as 58 | | | | | | | | | |
| 70 / 100, two raising holds | same as above | | | | | | | | | |

The stream underruns (fill 71.7 ms, gap 69.7 ms plus jitter) and re-primes from a real-time sender in about cause + 10 ms, so the priming term (T + U + ...) is not exercised: the 58 ms case restarts, but Priming is short because the ring still holds audio. Question for Fable: what impairment (a longer drop with an end-of-timeline restart at higher fill, or a raised target above ~100 ms) would make a real-time refill to T observable, or should the evidence for the n term stay with batch run 241 only? The two raising holds do not raise T further (still 71.7 ms). Kept: the harness drop window, case (vi) in the table with its measured counters (1, 1, 0), module docs, the vector test and doc lines.

## [orchestrator] 2026-12-12 23:36 UTC · decision
Answers Q1 [sonnet-worker] 2026-12-12 23:35 UTC · Stopped at the stop condition of requirement 3; nothing tuned. Case (vi) as specified (58 ms window after a raise) gives a restart in Streaming (n = 1) but silence 80 ms, NOT above cause + 30 ms (99.7 ms), so `a_real_time_restart_needs_the_priming_term` was not written. Variants tried (seed 1, release):
Orchestrator: accept the stop as the outcome. A real-time sender re-primes in about cause + 10 ms (case vi: 80 ms silence for a 69.7 ms window, n = 1), so the priming term is not exercised by any drop window in the sim. The n-term evidence stays with the a71b96/be2d1b batch records (run 241). No further impairment search for 0.2.1; case (vi) stays in the table as the real-time-sender row, and the vector test pins the formula copies.

## [orchestrator] 2026-12-12 23:41 UTC · decision
Correction after Gate 2. (1) The question note's "Priming is short because the ring still holds audio" does not match the data: in all three windows the silence starts at 30.051 s and ends about 61 ms after the first datagram after the window, so priming at the stream's rate costs about T - 10 ms. Silence is cause + 10 ms because the buffer plays for about 50 ms of the cause. (2) The orchestrator answer's "not exercised by any drop window in the sim" is wider than the evidence: three windows at one fill (71.7 ms) were tried; a loss starting at a fill well below T was not. (3) 7fd335 Gate 2 finding 2 stays open: case (vi) lands on run 241's inputs (cause 69.7, n 1, T 71.7, U 48.0) and gives 80 ms where the record had 130 ms, so the sim does not reproduce the record's extra 50 ms. The `tone_gap_limit` doc now says the n-term evidence is the loaded batch records only. A low-fill drop case is left for a later story if wanted.

## [orchestrator] 2026-12-12 23:50 UTC · review
Gate 2 (Fable, PR #167): round 1 CHANGES REQUIRED (the handoff note held another story's text; doc nits), fixed in 46e8f00; round 2 APPROVE. CI green on 46e8f00, all 10 checks (doc -D warnings and workspace tests). Follow-up 6c6b70 (a low-fill drop case, not on 0.2.1) keeps 7fd335 Gate 2 finding 2 open.
