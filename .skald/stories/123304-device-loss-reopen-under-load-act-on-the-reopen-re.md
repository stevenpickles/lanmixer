---
title: "Device-loss session test: reopen time from the poller, and a sample record that names why the slot is Concealing after the reopen"
status: "done"
rank: 300
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["3148b6", "be2d1b"]
assignee: "opus-worker"
created_at: "2026-12-07T20:30:08Z"
updated_at: "2026-12-08T14:04:19Z"
---
## Requirements

Gate 1 at claim time (Fable, 2026-12-08), with the `REOPEN` records of be2d1b's two loaded batches (300 runs at dev a220101, 250 regression runs at 5d709d7; logs in the session scratchpad `be2d1b-batch/` and `be2d1b-reg/`, which can be cleared, so the records this story rests on are quoted here). It replaces the four branches filed at 3148b6's Gate 1. be2d1b removed `sync_all`, so the lost sink's stop has no `sync` step any more.

**Branch named: 2, with a part of 3. Branch 1 does not apply.** Test code only; the server-side question goes to the follow-up story a71b96 and to dcf2fb.

### The records (`a_session_survives_device_loss_and_reopen`)

Every failure and every run that printed as near its limit (4 s or more). Times are from the loss request.

| Run | Outcome | Lost sink's stop (driver join) | Reopened | After the end of the stop | Service passes | Samples (1 Hz) |
|---|---|---|---|---|---|---|
| batch 70 | not Streaming at 5.010 s | 12.3 ms | 1.033 s | 1.008 s | 98 | Priming, Concealing, Concealing, Concealing |
| reg 90 | not Streaming at 5.001 s | 45.0 ms | 1.102 s | 1.051 s | 32 | Priming, Concealing, Concealing, Concealing |
| reg 107 | not Streaming at 5.005 s | 43.1 ms | 1.079 s | 1.035 s | 60 | Priming, Concealing, Concealing, Concealing |
| reg 153 | not Streaming at 5.001 s | 61.2 ms | 1.080 s | 1.017 s | 34 | Priming, Concealing, Concealing, Concealing |
| reg 173 | not Streaming at 5.005 s | 1.1 ms | 1.033 s | 1.026 s | 98 | Priming, **Streaming (2.000 s)**, Concealing, Concealing |
| reg 36 | Streaming at 4.998 s | 29.7 ms | 1.061 s | 1.023 s | 33 | Priming, Concealing, Concealing, Concealing, Streaming |
| reg 98 | Streaming at 4.022 s | 43.4 ms | 1.072 s | 1.028 s | 51 | Priming, **Streaming (2.000 s)**, Priming, Streaming |
| reg 109 | Streaming at 4.006 s | 39.3 ms | 1.128 s | 1.083 s | 30 | Priming, Concealing, Concealing, Streaming |
| reg 144 | Streaming at 4.004 s | 46.1 ms | 1.095 s | 1.044 s | 39 | Priming, **Streaming (2.005 s)**, Concealing, Streaming |

Sample sequences of all runs: batch 294 of 300 "Priming, Streaming, Streaming" (2 "Priming, Concealing, Streaming", 2 "Priming, Concealing, Concealing, Streaming", 1 "Priming, Priming, Streaming", run 70); regression 232 of 250 (16 runs with a Concealing or second Priming sample at 2 s or later). The outcome was at 2 s in 139 and at 3 s in 160 batch runs.

### What the records say

1. **Not the stop (branch 1).** In all nine records the stop took 62 ms or less and the device reopened 1.008 to 1.083 s after its end. The reopen logic did what SPEC §6.1 says.
2. **The test's own sampling costs one sample (branch 3).** The closure of `poll_samples` sets `reopened_ns` to `monotonic_ns()` at the first sample it handles after the reopen, and accepts only samples with `at_ns` after that. So the sample in hand when the test first sees `device_opens == 2` is always refused, although the server produced it after the reopen. Regression run 173 failed for this alone: its 2.000 s sample was Streaming, 0.97 s after the reopen at 1.033 s. Runs 98 and 144 passed 2 s later than they should have.
3. **After the reopen the slot is Concealing in the 2, 3 and 4 s samples (branch 2).** Batch run 70 and regression runs 90, 107, 153, 36 and 109. The record has only the state: no fill, target, counters or trim, and this test does not record its sender's pauses or run the 2 ms monitor. So the cause is **not measured**. A reading, from the tone test of the same batches (7fd335's Gate 1): after a reopen the slot counts as not yet locked (SPEC §5.6.2), so there is no re-buffer (§5.5.2) and the fill follows a raised target only at the 2000 ppm acquisition clamp, 2 ms per second; under 32 busy loops the test sender's 2 ms naps take about 17 ms, and a stream in that state underruns at every burst (tone test, batch run 213: 179 underruns in its first 14 s, `concealing` in five 1 Hz samples in a row, `delta_ppm` -2000). That is dcf2fb's regime (holds before the first lock), entered here by the reopen. If the record confirms it, the cause is the starved test sender plus the server's pre-lock rule, not the reopen.

### Requirements

R1. **Reopen time from the poller.** `ReopenWatch` publishes `monotonic_ns()` at its first read of `device_opens == 2` in an atomic that the test reads while the watch runs (0 before). `a_session_survives_device_loss_and_reopen` accepts a sample when its `at_ns` is after that stamp; it no longer stamps the reopen itself. The poller sees the reopen late by at most its worst gap, so an accepted sample was still produced after the reopen: the test's claim (Streaming again within 5 s of the loss, in a sample after the reopen) is unchanged. Put the accept rule in a pure function so it has a unit test.
R2. **The record names the cause next time.** In the session test's `REOPEN` line each sample carries, besides the state, `fill_ms`, `target_ms`, `burst_ms`, `delta_ppm`, `underrun`, `rebuffers` and `restarts` of the slot's render part (`none` where absent). The line adds the sender's pauses from the request to the end (count of `BREAKING_STALL` or more, count of `STALL` or more, worst; `Sent.pauses`) and the 2 ms monitor's overshoots over the same window (`monitor_stalls`, started before the request). Both device-loss tests' lines add the mean host tick while the device was away (the time after the end of the stop divided by the service passes at the reopen). `reopen_line` stays one pure function; `CONTRIBUTING.md`'s paragraph on the `REOPEN` line is updated.
R3. **Reproduction on an idle host.** A manual test (`#[ignore]`, `manual_device_loss_with_a_bursty_sender`, in `crates/lanmixer/tests/server_runtime.rs`) runs the session test's sequence with `send_tone_with` holds: none (control); a 15 ms hold every 17 ms (the loaded sender's cadence); a 40 ms hold every 100 ms. Five repetitions each, the device lost once the session is Streaming; it prints each `REOPEN` line and a table (case, time to the first Streaming sample after the reopen, samples not Streaming at 2 s or later, `underrun` and `restarts` gained after the reopen, largest `|delta_ppm|`). It asserts only that the record is complete. Run it on A with no loaded batch and no other build running (CPU before the run recorded) and put the table in the handoff. It says whether a bursty sender alone gives Concealing in consecutive samples after a reopen. The virtual-clock reproduction of the pre-lock rule itself belongs to dcf2fb, not here.
R4. Nothing else changes: `LIMIT` 5 s, the 900 ms to 2500 ms window, `service_passes >= 30`, `REOPEN_POLL`, `REOPEN_GRACE`, the 4/5 print rule. No file under `crates/*/src` changes; no SPEC change (test rules live in `CONTRIBUTING.md`).
R5. **Not in this story** (each has its owner, see the decision note): the loaded batch that reads the new record and classifies branch 2 (a71b96, blocked by this story); the long `join after exit` and `driver exit` of `device_loss_runs_service_passes_and_reopens_after_1_s` (2117b0: thread start and exit in the first second of the test binary); the `service passes >= 30` misses (498115: the tick of a normal-priority loop on loaded A); the pre-lock rule (dcf2fb).

## Acceptance

- [x] R1: the session test reads the reopen stamp from `ReopenWatch`; unit test `a_sample_after_the_reopen_stamp_counts` covers: a Streaming sample stamped after the reopen is accepted; one stamped at or before it is refused; no stamp yet refuses every sample; regression run 173's figures (reopen 1.033 s; samples 0.998 s Priming, 2.000 s Streaming) end at the 2.000 s sample
- [x] R2: `reopen_line_names_the_test_and_the_steps` checks the new parts verbatim (per-sample fill, target, burst, trim and three counters; sender pauses; monitor overshoots; mean host tick) and their `none` forms; `CONTRIBUTING.md` describes them
- [x] R3: `manual_device_loss_with_a_bursty_sender` exists, is `#[ignore]`, and its table from an idle A (3 cases, 5 repetitions, CPU before the run) is in the handoff with one sentence on what it shows
- [x] R4: `git diff origin/dev --stat` shows no file under `crates/*/src` and none of `docs/SPEC.md`; the limits' values are unchanged (5 s; 900 ms and 2500 ms; 30 passes)
- [x] `cargo test -p lanmixer --test server_runtime -- device_loss a_session_survives reopen_line a_sample_after` passes on A, and each device-loss test prints its `REOPEN` line with `LANMIXER_TEST_SHUTDOWN_RECORDS=1`
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

## [orchestrator] 2026-12-08 12:35 UTC · decision
From be2d1b's Gate 2: in `device_loss_runs_service_passes_and_reopens_after_1_s`, `join after exit` was 100 to 400 ms in 223 of 300 batch runs, against under 50 ms in the sibling device-loss test. That is systematic to this test's path, not host noise, and this story should find its cause together with the test's `service passes >= 30` failures (regression runs 4, 50, 82 and 139 in `be2d1b-reg`). In regression runs 82, 130 and 184 the largest part of the loss stop is `driver exit` (312 to 505 ms), not `join after exit`. The be2d1b data from block 3 (runs 201 to 300) and from the regression batch was taken under heavier load than specified (1.6 to 1.9 times slower per run, cause not identified), so read the failure counts with that in mind.

## [fable] 2026-12-08 13:09 UTC · decision
Gate 1 (Fable, 2026-12-08): APPROVE as rescoped. Branch 2 with a part of 3, named from be2d1b's `REOPEN` records (session test: batch run 70; regression runs 90, 107, 153, 173 failed; 36, 98, 109, 144 at 4 s or more; quoted in the body). Decisions:

1. Branch 1 (measure from the end of the lost sink's stop) is dropped. In the nine records the stop took 62 ms or less and the reopen came 1.008 to 1.083 s after its end; `sync_all` is gone since be2d1b. Moving the start of the 5 s would change nothing that was observed.
2. Branch 3 holds in part and is fixed here: the test stamps the reopen when it handles its next 1 Hz sample and then refuses that sample. Regression run 173 failed for that alone (Streaming at 2.000 s, reopen at 1.033 s). The stamp comes from the 5 ms poller instead. This is not a loosened limit: the 5 s and the claim (a Streaming sample produced after the reopen) stay.
3. Branch 2 is the main finding and is not measured yet: Concealing in the 2, 3 and 4 s samples after an on-time reopen (6 records). The record has the state only. This story adds what names the cause (per-sample fill, target, burst, trim, counters; the sender's pauses; the monitor) and an idle-host reproduction with a bursty sender. The loaded batch that reads the new record is split off as a71b96 (blocked by this story), so this PR can merge without waiting for A's exclusive slot.
4. No evidence rule and no limit change for the session test now. If a71b96 shows a starved sender in the pre-lock regime, the server side is dcf2fb's and a test rule is a separate story with its own Gate 1.
5. Where the other concerns go (the orchestrator's note of 12:35 asked this story to find them; they have owners, and one record settles the first):
   * `join after exit` of 100 to 400 ms in `device_loss_runs_service_passes_and_reopens_after_1_s` (235 of 300 batch runs at 100 ms or more, against 294 of 300 under 50 ms in the session test), and its `driver exit` of 312 to 505 ms: **2117b0**. The loss in that test is requested 10 ms after the server starts, in the first moments of the test binary. In regression runs 82, 130 and 184 the record reads `last block none; driver worst wake 0s callback 0s output 0s`: the WAV driver thread had not run one block when the stop was requested, first ran 312 to 505 ms later, and its exit took another 307 to 338 ms to reach the join. So thread start and thread exit both took hundreds of ms there. The same batch has 207 `SHUTDOWN SLOW` lines, nearly all in the three tests that stop right after their start (`net_thread_priority_is_reported` 77, `binds_only_bind_ip_and_reports_addresses` 71, `oversized_datagrams_do_not_throttle_the_loop` 51), with a median `control join` of 350 ms (10th to 90th percentile 278 to 478 ms). That is 2117b0's subject (control join 495 ms), so one reading should cover both: threads of the test binary start and exit slowly in its first second under load. Noted on 2117b0; a71b96 R5 runs the test alone as the control.
   * `service passes >= 30` (regression runs 4, 50, 82, 139: 27, 26, 28, 24 passes): **498115**. It is the 10 ms tick of the normal-priority host loop on loaded A. The count separates the two batches: 97 to 100 passes in 299 of 300 batch runs of the reopen test (block 3 included), but a median of 47 and a minimum of 24 in the regression batch from its first run on (the session test there: median 97, 10th percentile 34). So the regression batch's heavier load is of another kind than block 3's, and the four failures belong to it. Noted on 498115; the assert is not changed.
   * The pre-lock rule itself: **dcf2fb** (no change here).
6. Caveat kept: five of the six branch-2 records and all three branch-3 records are from the regression batch, which ran heavier than specified. Batch run 70 is the one branch-2 failure under the specified load (1 in 300).

## [opus-worker] 2026-12-08 13:50 UTC · handoff
Handoff (opus-worker, 2026-12-08). Test code and CONTRIBUTING.md only; no file under `crates/*/src`, no `docs/SPEC.md` (`git diff origin/dev...HEAD --stat`: CONTRIBUTING.md, tests/common/mod.rs, tests/server_runtime.rs, story files).

Files and changes:
- `crates/lanmixer/tests/common/mod.rs`: `ReopenWatch` stores `monotonic_ns()` in an `AtomicU64` at its first read of `device_opens == 2` (0 before), read with `reopen_ns()`; pure `after_reopen(at_ns, reopen_ns)` (stamp set and `at_ns` after it). `ReopenRecord.samples` is now `Vec<ReopenSample>` (time, state, render part); new `sender` and `monitor` fields (`Pauses`: count >= 10 ms, count >= 20 ms, worst; `worst under 10ms` when the window lists none); `mean_tick()` = time after the end of the stop / service passes at the reopen (`none` without both, with no pass, or a reopen read before the stop's end). `reopen_line` adds `mean host tick` (both tests), `sender pauses` and `monitor` (session test), and per sample fill, target, burst, trim, underrun, rebuffers, restarts (`none` where absent).
- `crates/lanmixer/tests/server_runtime.rs`: the session test's sequence is one helper, `device_loss_session` (sender with an optional hold, `MonitorWatch` started before the `ReopenWatch` and the request, sender pauses windowed from the request). `a_session_survives_device_loss_and_reopen` uses it; its checks and LIMIT are unchanged. New `a_sample_after_the_reopen_stamp_counts` (R1, incl. regression run 173's figures ending at the 2.000 s sample) and `manual_device_loss_with_a_bursty_sender` (`#[ignore]`, R3). `reopen_line_names_the_test_and_the_steps` checks the new parts and their `none` forms verbatim.
- `CONTRIBUTING.md`: the `REOPEN` paragraph describes the new parts, the reopen stamp rule and the manual test.

Unchanged (R4): LIMIT 5 s; 900 ms..2500 ms; `service_passes >= 30`; `REOPEN_POLL` 5 ms; `REOPEN_GRACE` 100 ms; the 4/5 print rule.

Results on A (exclusive slot, 2026-12-08):
- `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test -p lanmixer --test server_runtime -- device_loss a_session_survives reopen_line a_sample_after`: 4 passed, 1 ignored (the manual test). Both `REOPEN` lines printed. Reopen test: reopened 1.021 s, 99 passes, mean host tick 10.2 ms. Session test: Streaming again after 2.000 s (the 2.000 s sample, reopen at 1.014 s; the old rule would have refused it).
- fmt --check, clippy --workspace --all-targets -D warnings, doc --workspace --no-deps (RUSTDOCFLAGS=-D warnings): clean. `cargo test --workspace --locked`: 41 result lines, 871 passed, 0 failed, 35 ignored.
- A bug found and fixed before these runs: `ok_or(stop - reopened)` evaluated eagerly and panicked on overflow; now `ok_or_else`.

R3 on idle A (no batch, no other build; CPU before the run, 5 x 1 s `\Processor(_Total)\% Processor Time`: 21.8, 6.9, 9.3, 9.8, 10.9 %, mean 11.7 %; 2026-12-08T08:48 local). `cargo test -p lanmixer --test server_runtime -- --ignored --nocapture --exact manual_device_loss_with_a_bursty_sender`: passed, 91.5 s. Underrun and restarts are "before the loss -> last sample".

```
case                run  back after loss  not Streaming >= 2 s  underrun  restarts  max |delta_ppm|
no hold               1          2.002 s                     0      0->0      0->0              146
no hold               2          2.000 s                     0      0->0      0->0             2000
no hold               3          2.002 s                     0      0->0      0->0               39
no hold               4          2.004 s                     0      0->0      0->0              263
no hold               5          2.000 s                     0      0->0      0->0              170
15 ms every 17 ms     1          2.005 s                     0      0->0      0->0              126
15 ms every 17 ms     2          1.998 s                     0      0->0      0->0               46
15 ms every 17 ms     3          2.000 s                     0      0->0      0->0               71
15 ms every 17 ms     4          2.001 s                     0      0->0      0->0              221
15 ms every 17 ms     5          1.998 s                     0      0->0      0->0              403
40 ms every 100 ms    1          1.998 s                     0      9->9      0->0              152
40 ms every 100 ms    2          1.997 s                     0      9->9      0->0               56
40 ms every 100 ms    3          2.003 s                     0      9->9      0->0              163
40 ms every 100 ms    4          1.995 s                     0     9->10      0->0              218
40 ms every 100 ms    5          1.991 s                     0      9->9      0->0              198
```

What it shows: on an idle A a bursty sender alone does not give Concealing after a reopen. All 15 runs were Streaming at the first sample after the reopen (1.99 to 2.005 s after the loss; reopen 1.009 to 1.022 s, 99 to 100 passes, mean host tick 10.1 to 10.2 ms), with no sample not Streaming at 2 s or later. Sender pauses 0 >= 10 ms, monitor worst 0.9 to 3.0 ms in every run.

Details from the REOPEN lines (`C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\bursty-123304.log`, can be cleared):
- Before the loss the target had already risen to fit the holds: 41.5 to 41.9 ms (15/17) and 66.7 to 67.2 ms (40/100), against 22.5 ms with no hold. After the reopen the slot primed to that target: in the 40/100 case fill 23.0 to 23.3 ms at the ~1 s Priming sample, then 66.8 to 67.3 ms at 2 s.
- The 40/100 case's 9 underruns happened before the loss, while the target was learning the bursts. Run 4's 10th came between the pre-loss sample and the ~1 s Priming sample, not after the reopen.
- No-hold run 2's 2000 ppm is the 2.000 s sample after the target moved from 22.5 to 24.0 ms (fill 22.8 ms), still Streaming; 84.8 ppm at 3 s.

So the loaded records' Concealing after the reopen needs more than designed holds on a trained target. a71b96's loaded batch, with this record, should show which: the starved sender's pauses, the target at the reopen, or the pre-lock rule (dcf2fb).

Unmet: acceptance 6's CI part (not ticked, per instructions; nothing pushed).

## [fable] 2026-12-08 13:56 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #147, head 97c3ef8: APPROVE, conditional on CI. No blocking findings.

Checked and sound:
- **Reopen stamp:** race-free. `device_opens` rises only after `host.open` succeeds, and the poller stamps after reading 2, so the stamp is never before the reopen. A stamp of 0 refuses every sample. The only valid samples it can reject fall within the poller gap (about 5.6 ms).
- **Nothing loosened:** the limits and asserts are as before, with nothing under `crates/*/src` and no SPEC change.
- **REOPEN fields:** the sender window, the monitor, the mean host tick (10.7 ms = (1100 − 55)/98) and the `none` forms are correct. The line test compares the whole line verbatim.
- **BURSTY table:** matches `bursty-123304.log` row for row. The CPU-before figures are not in the log, so they could not be checked.

Non-blocking findings:
1. **`bursty_row` cutoff** (`server_runtime.rs:2196`): `x.at >= 2 s` misses the first sample after the reopen in 7 of 15 runs, which was read at 1.991 to 2.000 s. The result stands, but count samples with `after_reopen` and rename the column. a71b96's "at 2 s or later" wording should also read "after the reopen" (note added there).
2. **`Pauses::since`** (`common/mod.rs:993`) has no unit test. Also, `CONTRIBUTING.md:220-221` says each record has the "worst under 10ms" form; only the sender's windowed record does.
3. **The reopen-before-stop-end branch** (`common/mod.rs:926-940`, the `-{d}` print and `mean_tick` None) is untested.
4. **The handoff's conclusion is narrower than it reads.** The holds were constant and the target was trained before the loss, so the target never rose after the reopen. No-hold run 2 (trim at −2000 ppm while the target went 22.5 to 24.0 ms) shows the acquisition clamp after a reopen, but small. Input for a71b96 is noted there.

Findings 1 to 3 are filed as a triage story.

## [orchestrator] 2026-12-08 14:03 UTC · decision
CI green on Ubuntu and Windows for 3ac8be9 (PR #147): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok.
