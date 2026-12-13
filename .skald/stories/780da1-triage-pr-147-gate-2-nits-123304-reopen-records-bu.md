---
title: "Triage: PR #147 Gate 2 nits (123304 reopen records: bursty cutoff, Pauses::since test, reopen-before-stop branch)"
status: "done"
rank: 580
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T13:56:51Z"
updated_at: "2026-12-13T00:24:50Z"
---
## Found by

Gate 2 of 123304 (PR #147); details are in its review note.

## Requirements

Gate 1 (Fable, 2026-12-12), checked against `dev` at 09f5733. Part of the one-PR batch on `feature/triage-f2/foundation-nits-2`. Test code (`crates/lanmixer/tests/server_runtime.rs`, `tests/common/mod.rs`) and `CONTRIBUTING.md` only. None of these files is in PR #166. New unit tests go in `server_runtime.rs`, next to `a_sample_after_the_reopen_stamp_counts` (line 1827): `common/mod.rs` is compiled into three test binaries and holds no `#[test]`.

1. **`bursty_row` counts by the reopen stamp.** `server_runtime.rs:2522`: the "not Streaming" count uses `x.at >= 2 s`. Replace it with the reopen rule. Add a pure helper in `common/mod.rs`, `pub fn not_streaming_after_reopen<'a>(samples: impl Iterator<Item = (u64, &'a str)>, reopen_ns: u64) -> usize`, that counts the `(at_ns, state)` pairs with `after_reopen(at_ns, reopen_ns) && state != "Streaming"`; call it from `bursty_row` with `run.stamped` zipped with `run.record.samples` (they are index-parallel: `run_loss` pushes both per sample). Rename the column in the header at line 2512 from `not Streaming >= 2 s` to `not Streaming after the reopen` and keep the row's column widths in step with it.
   Test `not_streaming_counts_only_samples_after_the_reopen`: with `reopen_ns = R`: `(R − 1, "Priming")`, `(R, "Priming")`, `(R + 1, "Priming")`, `(R + 2, "Streaming")`, `(R + 3, "Concealing")` give 2; the same list with `reopen_ns = 0` gives 0.
   Mutant: drop the `after_reopen` condition in the helper (count 4, test fails).
2. **`Pauses::since`.** Test `pauses_since_keeps_the_entries_from_the_window` on a hand-made `Overshoots` with `start: Some(t0)`, `worst: 7 ms` and `breaking: [(1 s, 12 ms), (3 s, 25 ms), (5 s, 11 ms)]` (end since start, length):
   * `since(&o, Some(t0 + 2 s))`: `breaking == 2`, `stalls == 1`, `worst == Some(25 ms)` (the entry before `from` is left out);
   * `since(&o, Some(t0 + 3 s))`: the same (an entry that ends at `from` is kept);
   * `since(&o, Some(t0 + 6 s))`: `breaking == 0`, `stalls == 0`, `worst == None`, and the `REOPEN` line built from it prints `worst under 10ms`;
   * `since(&o, None)`: `breaking == 3`, `stalls == 1`, `worst == Some(7 ms)` (the record's exact worst, even though it is below every listed entry: the hand-made record makes the two sources distinguishable).
   `Pauses::text` is private: either reach the text through `reopen_line` with a record whose `sender` is that `Pauses`, or make `text` `pub`.
   Mutants: (a) `origin + *end >= f` to `> f` (second bullet fails); (b) `None => Some(o.worst)` to `None => kept.iter().max().copied()` (fourth bullet fails).
   `CONTRIBUTING.md:233-237`: the sentence says both the sender's pauses and the monitor's overshoots print `worst under 10ms` when the window has no listed pause. Correct it: the sender's record is windowed (from the request), so its worst is the worst listed pause, or `worst under 10ms` with none; the monitor's record is taken whole, so its worst is exact and always a number.
3. **Reopen read before the end of the stop.** Test `a_reopen_before_the_stop_end_prints_a_negative_time_and_no_tick`: a hand-made `ReopenRecord` with `requested = 10 ms`, a `StopDelays` whose `join + lock + flush + close` is 40 ms (build it as the literal at `server_runtime.rs:1737` does), and `reopened = Some((30 ms, 5))`. Assert `reopen_line(..)` contains `(after the stop -20ms)` and `mean host tick none`, and `record.mean_tick() == None`. Then the same record with `reopened = Some((90 ms, 4))`: contains `(after the stop 40ms)` and `mean host tick 10.0 ms`.
   Mutants: (a) in `mean_tick`, `self.after_stop_signed()?.ok()?` to `.unwrap_or_else(|d| d)` on the inner result (a tick from the negative time; the first assert fails); (b) in `after_stop`, drop the `-` in the `Err` arm.

## Acceptance

- [x] Item 1: `bursty_row` uses `not_streaming_after_reopen`; the header says `not Streaming after the reopen`; `not_streaming_counts_only_samples_after_the_reopen` fails under its mutant
- [x] Item 2: `pauses_since_keeps_the_entries_from_the_window` passes and fails under mutants (a) and (b); the CONTRIBUTING sentence distinguishes the sender's windowed worst from the monitor's exact worst
- [x] Item 3: `a_reopen_before_the_stop_end_prints_a_negative_time_and_no_tick` passes and fails under mutants (a) and (b)
- [x] `cargo test -p lanmixer --locked --test server_runtime` passes on A; `manual_device_loss_with_a_bursty_sender` (ignored) still compiles and one manual run prints the renamed column
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked`; CI green

## [fable] 2026-12-12 23:19 UTC · decision
Gate 1 (Fable): READY as written, made precise. Stays on 0.2.1: test helpers and one CONTRIBUTING sentence. Decisions: item 1 gets a pure helper so the changed count has a unit test (the table itself is printed by an ignored manual test); new tests live in `server_runtime.rs` because `common/mod.rs` is compiled into three binaries. Item 2's hand-made record sets `worst` (7 ms) below every listed entry so the windowed and the exact worst cannot be confused. No overlap with PR #166 (it has `reopen_log.rs` and `tests/skeleton.rs`, not these files). The empty first `## Requirements` heading that `skald new` left is removed.

## [sonnet-worker] 2026-12-12 23:55 UTC · handoff
Files: crates/lanmixer/tests/common/mod.rs (not_streaming_after_reopen; Pauses::text made pub), crates/lanmixer/tests/server_runtime.rs (bursty_row uses the helper over stamped zipped with samples; header "not Streaming after the reopen", row column widened to 30; three new tests), CONTRIBUTING.md (sender windowed worst vs monitor exact worst).
Mutants, all killed: helper without after_reopen (not_streaming_counts... fails); Pauses::since `>=` to `>` (pauses_since... fails, 2nd bullet); `None => kept.iter().max()` (fails, 4th bullet); mean_tick `.unwrap_or_else(|d| d)` (negative-time test fails); after_stop Err arm without `-` (fails).
Results: cargo test --workspace --locked (debug, includes server_runtime) and --release pass; clippy, fmt, doc -D warnings clean.
Unmet: acceptance 4 (ignored manual_device_loss_with_a_bursty_sender: one manual run printing the renamed column) not run, it is a long timing run; it compiles. CI green is for the PR.

## [sonnet-worker] 2026-12-12 23:59 UTC · handoff
Update (coordinator GO on A): the manual run of manual_device_loss_with_a_bursty_sender (mock/WAV on loopback, state_dir none) finished in 91 s, ok. It prints the header column "not Streaming after the reopen"; 15 runs, back after loss 1.996-2.009 s, not-Streaming-after-reopen 0 in every run, restarts 0->0, underrun 0->0 (1->1 in the 40 ms case), max |delta_ppm| 38-2000 (2000 in no-hold run 1). Doc comment of the test updated from "read 2 s or later" to "stamped after the reopen". Acceptance item 4 ticked; only "CI green" stays unticked.

## [orchestrator] 2026-12-13 00:24 UTC · review
Gate 2 (Fable, PR #169): round 1 CHANGES REQUIRED (c8af7c mutant (b) was hidden by the skip rule; 9ecba6 comment claimed a kill), fixed in a1f8a83 (kernel-based expected value on every fade frame; w_lag 30 run; N1-N5); round 2 APPROVE. Mutant (b) is now killed at w_lag 12 (1.2-2.1x tol) and w_lag 30 (about 660x). CI green on a1f8a83, all 14 checks.
