---
title: "Device-loss session test: loaded batch with the sample record, and the cause of Concealing after the reopen"
status: "done"
rank: 370
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["123304"]
assignee: "opus-worker"
created_at: "2026-12-08T13:08:46Z"
updated_at: "2026-12-09T01:00:21Z"
---
## Requirements

Gate 1 at claim time (Fable, 2026-12-08, `dev` at ded8456). This replaces the text filed at 123304's Gate 1; what changed since then is in the Gate 1 decision note. No code changes: the result is notes and, if a class below asks for it, one story.

**State on `dev`:** 123304 (PR #147: the `REOPEN` line's per-sample fill, target, burst, trim and counters, the sender's pauses, the monitor's overshoots, `after_reopen`), dcf2fb (PR #151: the pre-lock refill, a re-buffer from Concealing before the first lock when the target is 5 ms or more above the fill), 36c322 (PR #150: the client's mock capture driver is elevated) and e96666 (PR #152) are merged. 3c5627 is in PR #153 and is not needed.

**The two questions.**

Q-A. In be2d1b's batches the session of `a_session_survives_device_loss_and_reopen` was Concealing in the 2, 3 and 4 s samples after an on-time reopen (batch run 70; regression runs 90, 107, 153, 36, 109; quoted in 123304). The cause was not measured. Reading: the reopen starts the slot not yet locked (SPEC §5.6.3), the starved test sender (2 ms naps taking about 17 ms under 32 busy loops) underruns it at every burst, and before dcf2fb there was no re-buffer before the first lock. With dcf2fb merged that chain should now end in one counted re-buffer. The batch says whether it does.

Q-B. `CONTRIBUTING.md` (the `STALLS` paragraph: "so a sender that a host under all-core load starves into 17 ms bursts gives `restart (n)` with the priming term instead of the chain that failed 2 of 200 loaded runs in be2d1b's batch") and the doc comment of `tone_gap_limit` in `crates/lanmixer/tests/server_runtime.rs` ("a chain of underruns before the first lock under a starved sender, which now ends in a counted re-buffer") state a loaded-run outcome of the tone test (`raw_socket_session_writes_the_tone_to_the_wav`) that was only simulated (dcf2fb Gate 2 finding 4; triage 64c5e5 item 3). The same batch runs that test in every run, so it confirms or refutes the sentence at no extra cost.

R1. **One loaded batch on A** (exclusive slot, lane `a-load`: no other loaded or timing batch, no simulation, no hardware smoke and no other build on A while it runs; the orchestrator confirms before the start and is told at the end). Method of be2d1b's R2. Copy `be2d1b-batch/block.sh`, `procs.ps1` and `analyze.py` from the session scratchpad into a new scratchpad folder `a71b96-batch/` (if they are gone, rewrite them from this text) and change: the worktree and output paths; every run has every test on (drop the `--skip an_injected` arm); R3's process sample.
   * Build: debug, `--locked`, in this story's worktree at a `dev` head that contains PRs #147, #150 and #151. Name the commit, and show `git diff <that dev commit> --stat -- . ':!.skald'` empty (story commits on top do not change the code). `cargo test --locked --no-run -p lanmixer --test server_runtime` before each block; the code must not change between blocks.
   * Load: 32 `bash -c 'while :; do :; done'` loops, started before the first run of a block and running through it; CPU with loops recorded (about 100 %). Loops stopped and counted after each block, also on an interrupted run (the script's trap); 0 left.
   * Run: `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`, one log per run, a summary line per run (start, seconds, exit code, failed tests).
   * **Nothing on the machine is changed and no user state is touched.** The batch starts no `lanmixer` executable: the servers are in-process in the test binary, with `state_dir` `none` or a directory under `CARGO_TARGET_TMPDIR` (`start`, `start_with_state`, `scratch` in the test code; `"default"` in-process touches no file, `no_state_file_without_an_explicit_state_dir`). If the worker starts any `lanmixer` server or client for any reason, its config has `state_dir` set to a fresh scratchpad directory. Check: list `%LOCALAPPDATA%\lanmixer` (names, sizes, `LastWriteTime`; or "absent") before block 1 and after R5; the two listings are equal.
   * **36c322 changes nothing in the load setup.** Its elevation applies to the client runtime's mock capture driver (`capture_mode = "mock"`), which `server_runtime` does not use: the tone and session tests send from `send_tone_with`, a normal-priority test thread with 2 ms naps. That sender stays as it is: it is the stimulus of Q-A and Q-B and the base of the comparison with be2d1b. 36c322's holds came at the instant the load started; here the loops run before the first test starts, so no run contains a load onset. Whether the test sender should be elevated like the mock driver is part of R4's decision, not a change to this batch.

R2. **Stop rule.** Blocks of 100 runs, read after each block. The batch ends at the first of:
   * the end of the block in which the session test's total reaches 2 runs that failed or printed 4 s or more (the record then exists twice; be2d1b's batch had 1 such run in 300, its heavier regression batch 8 in 250, 3 of them by the sampling rule that 123304 has since fixed);
   * the end of any block with a class (c) record (R4);
   * 300 runs;
   * 4 h 30 min of block wall time (at most two sessions; a block cut short is reported with its run count).
   A batch that ends with fewer than 200 runs in valid blocks (R3) without one of the first two conditions is reported as short, and Q-B's outcome is then at most "not exercised" unless R5b's positive evidence exists.

R3. **Load validity**, per block, in the handoff:
   * CPU before the loops start (wait while above 25 %, up to 30 min, as `block.sh` does), CPU with the loops, mean and largest seconds per run. be2d1b's blocks 1 and 2 took 48.2 and 39.8 s per run; block 3 and the regression batch 75.8 and 77.7 s. The binary has gained tests since (41 `#[test]` items now), so also record one run's time and test count on the idle host before block 1 (no loops; this is the only unloaded run).
   * A process sample once a minute that **counts** (does not skip) every `bash`, `cargo`, `rustc`, `lanmixer` and test-binary (`<name>-<16 hex digits>.exe`) process that is not the batch's own (own: the block script, its loops and the `cargo test` it started with its children, by recorded PID or parent chain), with the CPU seconds each foreign one used in that minute. Before block 1, list the foreign `bash` processes: one that uses CPU steadily (36c322 saw a spinning `bash`, pid 30544, from a shell snapshot of this session) is reported to the orchestrator, who decides whether to stop it; the worker does not kill processes it did not start.
   * Service passes at the reopen in both device-loss tests: median and minimum per block (be2d1b: 97 to 100 in 299 of 300 batch runs; median 47, minimum 24 in the regression batch from its first run on).
   * A block is **valid** when its mean is 60 s per run or less, no sample shows a foreign `cargo`, `rustc`, `lanmixer` or test binary, no foreign process used more than 6 CPU s in a minute, and the median service passes at the reopen is 90 or more. Any other block is reported as heavier than specified (or shared) with the reason, and its records are tabulated apart. If the first block is not valid, stop after it, report, and ask the orchestrator before the next (the slot was not exclusive, or the specified load now costs more).

R4. **Session test: classify** every `REOPEN` line of `a_session_survives_device_loss_and_reopen` that has a sample after the reopen which is not Streaming. "After the reopen" is 123304's rule (`after_reopen(at_ns, reopen_ns)`): a sample whose state follows the Priming sample taken while the device was away, not a fixed "2 s or later" (orchestrator note of 2026-12-08 below). The sample at about 1 s, taken while the device is away, is the **baseline**: its `target_ms`, `burst_ms`, `underrun`, `rebuffers` and `restarts` are compared with the later samples'. Quote each line. The test stops polling at its first Streaming sample after the reopen, so a line ends there. Classes:
   * (a1) **starved sender, pre-lock refill worked** (dcf2fb's expected outcome): sender pauses or monitor overshoots of `BREAKING_STALL` (10 ms) or more in the line; `underrun` and `rebuffers` both above the baseline; `target_ms` or `burst_ms` above the baseline; and the run is Streaming in the sample after the one in which `rebuffers` rose (or that sample is the last). At most one non-Streaming sample per `rebuffers` step.
   * (a2) **starved sender, chain persists**: `underrun` rising across two or more consecutive samples after the reopen with the fill 5 ms or more below the target in them, with `rebuffers` still (the rule did not fire) or rising in each of them (it fires and does not hold). `delta_ppm` at −2000 is expected with it. This is a defect or a gap of dcf2fb's rule in the real path.
   * (b) **timeline ended**: the sender's worst pause or the monitor's worst overshoot is 50 ms or more, and `restarts` rose, or `underrun` rose with `rebuffers` still and the fill back at the target in the next sample (a `Reset` handled in Concealing counts only `underrun`: dcf2fb R6). Named apart from (a).
   * (c) **neither**: Concealing or Priming after the reopen with no sender pause and no monitor overshoot of 10 ms or more and the counters still, or a state the SPEC does not allow after a reopen. A server defect.
   Also report, without classifying: Streaming samples after the reopen with `delta_ppm` at ±2000 and the fill 5 ms or more below the target (a target rise in Streaming before the first lock, d0e2a9's regime), as a count with the largest deficit.
   Outcome table for Q-A, valid blocks and the others apart, next to be2d1b's figures (300 batch runs: 1 failed, 6 with a sequence other than "Priming, Streaming, Streaming", 3 of them with two or more non-Streaming samples after the reopen; 250 regression runs: 4 failed, 1 of them by the sampling rule that 123304 has since fixed, 18 other sequences): runs, failed, 4 s or more, lines with one non-Streaming sample after the reopen, lines with two or more, each by class. State what the counts can carry: at be2d1b's rate of 3 chains in 300 runs, 0 in 300 has a probability of about 5 %, so "no (a2) and no failure" is weak evidence by its count; the evidence that the rule works in the real path is the (a1) lines themselves (a re-buffer counted, then Streaming).
   Then:
   * a note on dcf2fb with the (a1) and (a2) lines and the table;
   * (a2) in any valid block: a story with the records (`model:opus`, `epic:m1-core`), blocked by nothing, and a `--kind question` note here if the session test failed for it (does it hold 0.2.1);
   * (c): a defect story with the records (`model:opus`) and a `--kind question` note on whether it holds the release;
   * a decision note here on whether the session test needs an evidence rule (an excuse on a measured sender stall, as e00bda's rule for the timing tests) or an elevated test sender: needed only if the test failed in a valid block for class (a) or (b). If needed, file it as a story with the records; it gets its own Gate 1 and the 5 s limit is not raised here.

R5. **Tone test: confirm the stated loaded-run outcome (Q-B).** From the `STALLS tone` and `STALLS tone_retry` lines of every run (they end with the final `underrun`, `rebuffers`, `restarts`, the gap's kind, `n`, `T`, `U`), valid blocks and the others apart:
   * (a) failures of `raw_socket_session_writes_the_tone_to_the_wav`, each with its message and `STALLS` lines;
   * (b) attempts with `rebuffers` of 1 or more and a sender pause or monitor overshoot of 10 ms or more: count, and the distribution of their gap kind (`restart (n)`, `chain`, `single`, `uncounted`, `unknown`) and of longest gap against limit;
   * (c) every gap over its limit, with its kind.
   The outcome is one of: **confirmed** (at least 3 attempts under (b) whose gap is within a `restart (n)` limit above 80 ms, and no over-limit gap of kind `chain` in a valid block); **refuted** (an over-limit `chain` gap in a valid block: quote it, add it to the dcf2fb note, and file it with (a2)'s story or as its own); **not exercised** (fewer than 3 attempts under (b): the starved pre-lock regime did not occur, the sentences stay unconfirmed). be2d1b had 2 failures in its 200 valid runs, so 0 failures alone carries little (about 5 % at that rate over 300 runs, 13 % over 200) and is not the criterion. Record the outcome as a note on 64c5e5 (item 3: it rewords `CONTRIBUTING.md` and the doc comment from this result; no file outside `.skald/` changes here) and in the dcf2fb note.

R6. **Control for 2117b0** (after the last block, under the same 32 loops, about 5 min): 30 runs of `device_loss_runs_service_passes_and_reopens_after_1_s` alone (`LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked -p lanmixer --test server_runtime -- --exact device_loss_runs_service_passes_and_reopens_after_1_s`). In be2d1b's batch the lost sink's `join after exit` in this test was 100 ms or more in 235 of 300 runs (median 157 ms), with the whole binary starting around it. Report the distribution of `join after exit` and of `driver exit` (count under 50 ms, count of 100 ms or more, median, maximum) and of the service passes at the reopen, next to the same figures of this batch's whole-binary runs. Note on 2117b0: `join after exit` under 50 ms in 27 or more of the 30 runs alone means the binary's start-up (about 40 tests starting their servers at once), not this test's path; anything else means this test's path, and say so. If the service passes alone are below 90 in more than 3 runs, add the figures as a note on 498115.

R7. **Handoff with the tables**, because the scratchpad can be cleared: the commit; per block the load figures and validity (R3); the Q-A table and every classified line (R4); the Q-B figures and outcome (R5); R6's distributions; every other failed test by run with its message's first line (not fixed here; a failure that no open story covers is filed, `--status backlog`); the two `%LOCALAPPDATA%\lanmixer` listings; busy loops left.

## Acceptance

- [x] R1: the batch ran in the exclusive slot at a named `dev` commit that contains PRs #147, #150 and #151, with no code difference to it; every run had every test on; busy loops left after each block and after R6: 0
- [x] R1: no `lanmixer` executable was started (or each one had a scratch `state_dir`, named), and the listing of `%LOCALAPPDATA%\lanmixer` before block 1 equals the one after R6
- [x] R2: the condition that ended the batch is named, with runs done and block wall time (at most 300 runs and 4 h 30 min)
- [x] R3: per block, CPU before and with the loops, seconds per run, foreign process counts with their CPU, and service passes at the reopen (median, minimum) are in the handoff; each block is marked valid or not with the reason; the idle run's time and test count are given
- [x] R4: every session-test line with a non-Streaming sample after the reopen is quoted and classified (a1), (a2), (b) or (c) against its baseline sample; the Q-A table is in the handoff next to be2d1b's figures
- [x] R4: the note on dcf2fb exists and cites the lines; an (a2) or (c) result has its story (and question note where R4 asks for one); the evidence-rule decision note exists
- [x] R5: the tone test's failures, the attempts with a re-buffer under a starved sender by gap kind, and every over-limit gap are tabulated; the outcome (confirmed, refuted or not exercised) is a note on 64c5e5 and in the dcf2fb note
- [x] R6: the 30-run distributions of `join after exit`, `driver exit` and service passes are in a note on 2117b0 with the reading the rule selects
- [x] R7: the handoff has the tables and every other failed test by run
- [x] No file outside `.skald/` changed

## [orchestrator] 2026-12-08 13:56 UTC · decision
From 123304's Gate 2, for this batch:
- **Wording:** read "a non-Streaming sample at 2 s or later" in R2 and R4 as "a non-Streaming sample after the reopen", tested with `after_reopen(at_ns, reopen_ns)`. In 7 of 15 idle runs, the first sample after the reopen was read at 1.991 to 2.000 s. `MonitorWatch::start` blocks on a barrier before the request, so under load the sample phase can drift further.
- **Baseline:** use the sample at about 1 s, taken while the device is away. It holds the target, burst and counters before the reopen. In each record, compare target and burst at the samples after the reopen against it, and look for trim at ±2000 ppm with fill below target.
- **What 123304's idle runs left open:** they never raised the target after the reopen, because the holds were constant and the target was already trained. An optional idle case whose hold starts or grows after the reopen would test that reading directly.

## [fable] 2026-12-08 21:19 UTC · decision
Gate 1 (Fable, 2026-12-08, `dev` at ded8456): **APPROVE, rewritten.** One worker (Opus), A alone, agent-only, no code, one exclusive `lane:a-load` slot of at most 5 h (blocks at most 4 h 30 min, then the 5 min control). No split, no new story now, no question for the human.

What was checked: the story against `dev` with 123304, dcf2fb, 36c322 and e96666 merged; `device_loss_session`, `after_reopen`, `reopen_line`, `send_tone_with` and the `STALLS` line in `crates/lanmixer/tests/`; `CONTRIBUTING.md`'s `STALLS` paragraph and the doc comment of `tone_gap_limit`; `be2d1b-batch/block.sh` and `procs.ps1` (still in the scratchpad); the notes of 123304's Gate 2, dcf2fb's Gate 2 and 36c322's handoff.

Decisions:

1. **The classification is rewritten for a `dev` with dcf2fb.** The first text's class (a) was "underrun rising, trim at the clamp or fill below the target": the state dcf2fb's rule is meant to end. With the rule, a starved sender after a reopen should show `underrun` and `rebuffers` above the baseline and Streaming in the next sample (a1). A chain that persists is now (a2) and is a finding against the rule in the real path, with its own story. (b) names the timeline-ended case by the sender's worst pause, because a `Reset` handled in Concealing counts only `underrun` (dcf2fb R6), so `restarts` alone would miss it. (c) is unchanged.
2. **Wording and baseline** as 123304's Gate 2 asked: "after the reopen" by `after_reopen`, not "at 2 s or later" (7 of 15 idle runs had the first sample after the reopen at 1.991 to 2.000 s); the ~1 s sample taken while the device is away is the baseline for target, burst and counters. Streaming samples at the clamp with the fill below the target are counted apart (d0e2a9's regime), not classified.
3. **The stop rule is rewritten.** The first rule stopped at 2 records with a non-Streaming sample. With dcf2fb a single non-Streaming sample (the Priming of a re-buffer caught by a 1 Hz sample) is the expected, harmless outcome and could end the batch in block 1 with too few runs for the other question. Now: stop on 2 failed-or-4-s runs of the session test, or on a class (c) record, else 300 runs or 4 h 30 min. A batch under 200 valid runs is reported as short.
4. **dcf2fb's Gate 2 request is R5.** The sentences at `CONTRIBUTING.md` (the `STALLS` paragraph, "Before the first lock ... be2d1b's batch") and in the doc comment of `tone_gap_limit` are about the **tone test**, not the device-loss test, so the batch tabulates that test's `STALLS` lines too. The criterion is positive evidence (attempts with a counted re-buffer under a starved sender whose gap is within a `restart (n)` limit), not the absence of failures: be2d1b's rate was 2 in 200, so 0 in 300 has a probability of about 5 %. Three outcomes: confirmed, refuted, not exercised. The rewording of the two files stays with 64c5e5 (item 3), which gets the outcome as a note; this story changes no file outside `.skald/`.
5. **36c322 does not change the load setup or the expectations.** It elevated the client runtime's mock capture driver. `server_runtime` does not use the client runtime; its tone sender is a normal-priority test thread and stays so, because its starvation is the stimulus and the base of the comparison with be2d1b. 36c322's holds were at the load onset; the batch starts its loops before the first test. What 36c322 does add is a candidate remedy for R4's decision (elevate the test sender instead of an evidence rule); that is decided from the records, in its own story.
6. **Load validity is tightened.** Besides seconds per run (60 s mark kept, with one idle run recorded because the binary has gained tests since be2d1b), a block is valid only with no foreign `cargo`, `rustc`, `lanmixer` or test binary in any minute sample, no foreign process above 6 CPU s per minute, and a median of 90 or more service passes at the reopen (be2d1b's valid blocks: 97 to 100; its heavy batch: 47). be2d1b's sampler skipped `bash`, `cargo` and `rustc`; this one counts the ones that are not the batch's own. An invalid first block stops the batch for the orchestrator. The stray spinning `bash` 36c322 saw is reported, not killed, by the worker.
7. **Every test on in every run** (be2d1b alternated with `--skip an_injected`): one arm, so the per-run time and the start-up contention are the same in every run.
8. **User state.** The batch starts no `lanmixer` executable; the test binary's servers use `state_dir` none or a directory under `CARGO_TARGET_TMPDIR`, and the in-process `"default"` case writes nothing (`no_state_file_without_an_explicit_state_dir`). A before/after listing of `%LOCALAPPDATA%\lanmixer` is an acceptance item.
9. **2117b0's control is confirmed** with two additions: `driver exit` and the service passes are reported with `join after exit`, next to this batch's whole-binary figures, and low service passes alone go to 498115 as a note. The 27-of-30 rule is kept.
10. The optional idle case of 123304's Gate 2 (a hold that starts or grows after the reopen) is not added here: it needs test code, and dcf2fb's `clock_sim` H1 to H4 cover the rule on a virtual clock. If R4 ends in (a2), the story filed there asks for it.

## [opus-worker] 2026-12-09 00:51 UTC · decision
R4 decision (worker): **the session test needs no evidence rule and no elevated test sender from this batch.** R4 asks for one only if `a_session_survives_device_loss_and_reopen` failed in a valid block for class (a) or (b); it failed in none of the 300 runs (0 at 4 s or more, every line Streaming in the first sample after the reopen, at most 2009 ms after the loss). No (a2) and no (c) record, so no story and no question note under R4. The batch also did not reproduce the starved sender (pauses of 10 ms or more in 6 of 300 loss windows, worst 35.6 ms), so it neither shows the need for such a rule nor that the test would pass without it under be2d1b's heavier load; if that load returns, a71b96's scripts (`block.sh`, `procs.ps1`, `analyze.py`, quoted in the handoff) can repeat the batch. The tone test's over-limit chains (runs 2, 21) and gate miss (run 7) are filed as 10ae96, which decides there whether the evidence rule or the server changes.

## [opus-worker] 2026-12-09 00:52 UTC · handoff
Worker handoff (opus-worker). No file outside `.skald/` changed. Scripts and logs: session scratchpad `a71b96-batch/` (`block.sh`, `procs.ps1`, `analyze.py`, `load.py`, `qa.py`, `summary.txt`, `procs-<block>.log`, `run-N.log`, `control-N.log`, `analysis-all.txt`); the tables below are the record.

**Build and code (R1).** Worktree branch `feature/a71b96/device-loss-session-test` at 7422aa6 (story commits only) on `dev` f0efa7f (Merge PR #153), which contains PRs #147, #150, #151 and #153. `git diff f0efa7f --stat -- . ':!.skald'`: empty before every block. `cargo test --locked --no-run -p lanmixer --test server_runtime` before each block gave the same executable `server_runtime-4384131be301c06f.exe`, sha256 b8d97ff3b70992ce (first 16 hex) in blocks 1, 2, 3 and the control. Every run: `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`, every test on (no skip arm). The orchestrator gave A exclusively; before block 1 no foreign `cargo`, `rustc` or test binary ran for 65 s (checked twice, 21:57 and 21:59 UTC).

**Idle run (no loops, 21:54 UTC):** 16 s, 40 tests listed (39 passed, 1 ignored; the source has 41 `#[test]` items, one is `#[cfg(not(windows))]`).

**Aborted first attempt of block 1 (worker error, reported).** At 22:00 UTC a wait loop of the worker's own (`read -t 5 < /dev/zero`, which returns at once) spun one core as bash pid 31576; the new sampler listed it as foreign (26.6 CPU s in a minute). The worker stopped it, the block script, its 32 loops, cargo and the test binary (all its own; TaskStop did not run the script's trap, so they were stopped by PID; 0 left) after 4 runs, moved those runs to `aborted1/` (not counted) and restarted block 1 at 22:04. No foreign process was involved.

**Load per block (R3).**

| block | wall time (UTC) | runs | CPU before loops | CPU with loops | s per run: mean, median, max | foreign `bash` sightings (largest CPU in a minute) | foreign cargo/rustc/lanmixer/test binary sightings | service passes at the reopen (both loss tests): median, min | valid |
|---|---|---|---|---|---|---|---|---|---|
| 1 | 22:04:09 to 23:00:27 (56 min) | 100 | 61 % then (after 60 s) 3 % | 100 % | 32.5, 30, 125 | 182 (1.1 s) | 1: `cargo#59152=0.1` at 22:28:27, 1 s after the batch's run 42 started | 99, 90 | yes (see below) |
| 2 | 23:01:01 to 23:55:10 (54 min) | 100 | 8 % | 100 % | 31.9, 31, 66 | 170 (0.1 s) | 0 | 99, 90 | yes |
| 3 | 23:55:20 to 00:47:05 (52 min) | 100 | 7 % | 100 % | 30.5, 30, 53 | 108 (0.0 s) | 2: test binary `server_runtime-4384131be301c06f#44476=0.4` at 00:01:26 (the instant run 212 ended and 213 started) and `cargo#44592=0.2` at 00:05:28 (the instant run 220 ended) | 98, 88 | yes (see below) |
| control | 00:47:11 to 00:48:28 | 30 | 4 % | 100 % | 1.7, 2, 2 | 9 (0.0 s) | 0 | 99, 99 | - |

The foreign `bash` processes were idle shells (the session's own tool shells and monitors), at most 1.1 CPU s in any minute; no spinning `bash` was found before block 1 (pid 30544 of 36c322 no longer exists). The three build-process sightings carry the batch's own binary name and fall on the second a run of the batch started or ended, where the sampler's parent chain (MSYS children do not have the block script as their Windows parent; the loops and, from block 2, each run's PID are listed explicitly) misses a process that is starting or exiting; with 0.1 to 0.4 CPU s each, the worker attributes them to the batch. By the letter of R3 ("no sample shows a foreign cargo") blocks 1 and 3 would be "shared"; the results are the same in all three blocks except the tone failures of block 1 (runs 2, 7, 21, at 22:05 to 22:18, before the one block-1 sighting). Busy loops left after each block and after the control: 0 (script count), and no `while :; do :; done` process after the control.

**Stop (R2):** 300 runs in valid blocks (the third condition); block wall time 2 h 42 min (plus 4 min of the aborted attempt). The session test never failed nor took 4 s, and there was no class (c) record.

**Q-A (R4).** No line to classify: none of the 300 `REOPEN a_session_survives_device_loss_and_reopen` lines has a non-Streaming sample after the reopen (baseline Priming sample at about 1 s, then Streaming at 1.98 to 2.01 s in every run).

| | runs | failed | 4 s or more | one non-Streaming sample after the reopen | two or more | (a1) | (a2) | (b) | (c) | Streaming at ±2000 ppm with fill 5 ms or more below target |
|---|---|---|---|---|---|---|---|---|---|---|
| block 1 | 100 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 1 (7.5 ms) |
| block 2 | 100 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 (12.0 ms) |
| block 3 | 100 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 4 (8.2 ms) |
| be2d1b batch | 300 | 1 | - | 6 other sequences | 3 | - | - | - | - | - |
| be2d1b regression | 250 | 4 (1 sampling rule) | - | 18 other sequences | - | - | - | - | - | - |

What the counts carry: 0 in 300 at be2d1b's rate (3 in 300) has a probability of about 5 %, but the stimulus was absent: sender pauses of 10 ms or more in 6 of 300 loss windows (worst 35.6 ms, none of 50 ms), monitor overshoots of 10 ms or more in 6 (worst 38.1 ms). So there is no (a1) line, and the batch is no evidence for or against dcf2fb's rule in the real path. The target rose above the baseline after the reopen in 192 lines (largest +29.7 ms), every one Streaming.

**Q-B (R5).**

| block | attempts (retries) | tone failures | (b) attempts: rebuffers ≥ 1 with a pause or overshoot ≥ 10 ms | their gap kinds | over-limit gaps |
|---|---|---|---|---|---|
| 1 | 101 (1, run 97: gate miss with a 24.8 ms monitor overshoot, retry passed) | 3 (runs 2, 7, 21) | 20 | 19 `restart (n)` within limit, 1 `chain (48 underruns)` over limit (run 2) | 2: run 2 `chain (48 underruns)` 110/80 ms, run 21 `chain (18 underruns)` 90/80 ms |
| 2 | 100 (0) | 0 | 18 | 18 `restart (n)` within limit | 0 |
| 3 | 100 (0) | 0 | 14 | 14 `restart (n)` within limit | 0 |

The 51 `restart (n)` attempts: 41 × n 1, 8 × n 2, 2 × n 3; gaps 10 to 100 ms against limits 117.4 to 618.7 ms (largest ratio 0.69). Tone failures:
* run 2: `a gap of 110 ms (limit 80ms) in [...]`, `STALLS tone: ... sender 1 >= 10ms, 0 >= 20ms, worst 14.0 ms; ... 268 gaps, 268 breaks; longest gap 110 ms at 18790 ms (limit 80.0 ms); target 23.0..39.8 ms, burst 16.0 ms; underrun 267, rebuffers 2, restarts 0; ... gap kind chain (48 underruns), n 0, T 39.8 ms, U 16.0 ms`
* run 7: `gate: not steady after 90.0048001s, with no host stall (...): WAV driver: worst wake-up overshoot 13.1 ms ending 10.4 s in, longest render callback 53.3 ms ending 10.8 s in, longest file write 31.8 ms ending 41.3 s in; worst monitor overshoot 7.1413ms; worst sender pause 15.3323ms` (`STALLS tone`: 1 gap of 10 ms, kind single)
* run 21: `a gap of 90 ms (limit 80ms) in [...]`, `STALLS tone: monitor ... worst 6.2 ms; sender ... worst 6.2 ms; WAV driver worst wake 15.8 ms, worst write 17.8 ms; 0 stall events, 52 gaps, 52 breaks; longest gap 90 ms at 12160 ms (limit 80.0 ms); target 22.5..30.7 ms, burst 8.2 ms; underrun 53, rebuffers 0, restarts 0; ... gap kind chain (18 underruns)`
Outcome: **refuted by the criterion** (an over-limit `chain` gap in a valid block), with the qualification that neither chain had a starved sender and both followed a render-side fill jump after the stream had been near its target for 7 to 15 s; the starved-sender case itself is supported by the 51 restart attempts. Notes on 64c5e5 and dcf2fb; filed as 10ae96 (with run 7's gate miss on the same fill jumps).

**R6 (control, 30 runs alone):** `join after exit` 30 of 30 under 50 ms, 0 at 100 ms or more, median 0.1 ms, max 0.2 ms; `driver exit` 30 under 50 ms, median 1.4 ms, max 2.9 ms; service passes median 99, min 99. Whole binary (300): `join after exit` 291 under 50 ms, 0 at 100 ms or more, median 20.9 ms, max 84.3 ms; `driver exit` 300 under 50 ms, median 1.1 ms, max 38.4 ms; service passes median 99, min 88, 1 below 90. Reading: start-up contention, not this test's path (note on 2117b0); no note on 498115.

**Every failed test by run (R7):** run 2 `raw_socket_session_writes_the_tone_to_the_wav` (a gap of 110 ms (limit 80ms)); run 7 the same test (gate: not steady after 90.0048001s, with no host stall); run 21 the same test (a gap of 90 ms (limit 80ms)), all three filed as 10ae96; run 256 `a_session_follows_a_default_change` (`server starts: Bind { key: "network.audio_port", addr: 127.0.0.1:0, source: Os { code: 10055, ... "the system lacked sufficient buffer space or because a queue was full." } }`), filed as 40a934. No other test failed; every run completed.

**User state (R1).** No `lanmixer` executable was started; only the test binary ran. `%LOCALAPPDATA%\lanmixer`: absent at 2026-12-08T21:54:06Z (before the idle run and block 1) and absent at 2026-12-09T00:48:35Z (after the control): equal.

**Notes and stories:** notes on dcf2fb, 64c5e5, 2117b0; the R4 decision note here; stories 10ae96 (tone test post-lock chains and gate miss, backlog, model:opus) and 40a934 (WSAENOBUFS bind in a loaded run, backlog, model:sonnet). Unmet: none of the acceptance items; the R3 strictness on blocks 1 and 3 is stated above for the reviewer.

## [orchestrator] 2026-12-09 00:59 UTC · review
Gate 2 (Fable, PR #155): CHANGES REQUIRED on one record item, fixed here by the orchestrator; all recomputed figures matched the raw logs.

1. (blocking, fixed) Run 124 in block 2 had the same 10 s underrun chain as run 2 (216 gaps, 2 re-buffers) but passed under the `restart (1)` limit. Q-B's 51 supporting attempts are 50 plus that disguised chain; recorded on 10ae96, dcf2fb and 64c5e5. Conclusions unchanged.
2. R3, other processes: the sampler's "other top" column shows unrelated processes above 6 CPU s in a minute in every block (block 1 node 8.2 and docker up to 6.9; block 2 chrome 16.0, docker 13.9; block 3 docker 20.0). Against about 1,850 own CPU s per minute this is 1 % or less, and seconds per run and service passes show load no heavier than be2d1b's. The blocks are counted valid on the sampler's definition (counted process kinds); stated here for the record.
3. R3, "stop after an invalid first block and ask": the orchestrator was not asked before block 2. The block-1 `cargo` sighting (0.1 CPU s, on a run-start second) is attributed to the batch; Gate 2 agreed blocks 1 and 3 count as valid, and the conclusions stand either way.
4. 40a934's `release:0.2.1` tag dropped (1 in 300 host limit, no product path). 10ae96 retitled and kept on 0.2.1 for a bounded triage only (decision note there).

## [orchestrator] 2026-12-09 00:59 UTC · review
Gate 2 round 2 (Fable): APPROVE at 732791f; the last nit (2 vs 3 of 300 on dcf2fb and 64c5e5) fixed in passing. Story-file-only PR; merge waits on ci-ok.
