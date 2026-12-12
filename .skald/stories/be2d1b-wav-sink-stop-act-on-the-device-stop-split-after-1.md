---
title: "WAV sink stop: shared loaded batch at dev until the 1 s device stop recurs, then the fix its record selects"
status: "done"
rank: 290
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["11a734", "3148b6", "5286d5"]
assignee: "opus-worker"
created_at: "2026-12-07T14:52:10Z"
updated_at: "2026-12-08T12:44:03Z"
---
## Requirements

Second Gate 1 (Fable, 2026-12-07), after 11a734's handoff and the recurrence in afbe54's batch. The step that makes a WAV device stop take 1.5 to 2.5 s is still not measured: 11a734's 250 loaded runs had the stop record and no event; afbe54's loaded run 31 had the event (eight device stops of 1.48 to 2.49 s in one run) on a base without the record. This story runs **one shared loaded batch on A at a `dev` head that has the record**, until the event recurs or a fixed bound is reached, and then applies the branch that the record selects. The same batch is the evidence for the device-loss reopen (3148b6 and its follow-up) and for the tone gap (5286d5 and its follow-up), so **it is blocked by 3148b6 and 5286d5**, whose records must be merged first.

What is known (not repeated in the handoff):

* The event is one host episode that hits several sinks at once while the 2 ms monitor stays within 10 to 20 ms: in run 31 the other shutdown phases took a few ms, and the tone test's WAV driver had one file write of 333.5 ms. That points to host file I/O (finalize flush, `sync_all`, close, or a block write), not to thread scheduling. It is a reading of the pattern.
* 11a734's distribution (4750 stops): `sync` p99 30.3 ms, max 104.2 ms; `flush` max 309.3 ms once; join after driver exit max 78.5 ms; no stop of 500 ms or more.
* Rate so far: one episode in 310 loaded runs with the whole binary (0 in 250, 1 in 60), and "about 1 in 250" before 11a734. The two Ubuntu CI failures (2.52 s and 1.107 s) predate the record.
* The injected-stall caveat. In run 31 `an_injected_render_stall_overruns_the_ring_and_is_a_miss` (1.5 s) was live. Gate 1 read the code: the injection is `thread::sleep` on the injected device's own driver thread, armed through that device's own atomic (`Device::fire`, `crates/lanmixer-audio/src/mock/engine.rs`); the global sink registry (`WAV_SINKS`, `mock.rs`) is locked only for lookups. So no lock or code path links it to another sink's stop; the only possible link is through the host (about 150 catch-up blocks, 0.6 MB, written back to back). 11a734's 250 runs had no injection test and no event, afbe54's 60 had both, so the batch must separate the two.

R1. **Before the batch: CI records.** Search the CI logs of `dev` and of PRs since PR #132 merged (27a1268) for `SHUTDOWN SLOW` lines and shutdown failures with a device stop of 500 ms or more (`gh run list`, `gh run view --log`). Each has the stop detail now. Cite every one by run, OS and test. A CI record counts as an event for R4, for its OS.

R2. **The batch** (A, debug, `--locked`, at `dev` after 3148b6 and 5286d5 merged; merge `dev` into this branch first and record the commit).
   * Script in the session scratchpad, modelled on `batch11a734/run.sh` and `afbe54-loaded.sh`: build first (`cargo test --no-run`), start 32 busy loops (one per logical CPU), confirm about 100 % CPU, run, stop every loop and check that none is left (also on an interrupted run).
   * Each run is the whole binary with the records on: `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`. **Odd runs** run every test. **Even runs** add `-- --skip an_injected` (both injected-stall tests off).
   * Per run the summary has: UTC start, seconds, arm, exit code, failed tests, counts of `SHUTDOWN SLOW`, `REOPEN` and `OVERRUN` lines, and the number of device stops of 500 ms or more.
   * Host side log, read-only: for the whole batch, `typeperf` at 1 s for `\PhysicalDisk(_Total)\Avg. Disk sec/Write`, `\PhysicalDisk(_Total)\Current Disk Queue Length` and `\Process(MsMpEng)\% Processor Time` into a CSV; once, the volume the worktree's `target\tmp` is on and `Get-MpComputerStatus` (real-time protection on or off). Nothing on the machine is changed: no Defender exclusion, no power or timer setting. If an episode's seconds can be matched to the CSV, say what the disk and Defender did.
   * A must run no other load batch and no simulation during the batch (lane `a-load`); the orchestrator confirms that before the start, and the CPU load before the loops start is recorded (afbe54: 13 %).
R3. **Bound on A's time.** Blocks of 100 runs (about 75 min each at 45 s a run), analysed after each block. Stop at the end of the first block where either holds:
   * at least 300 runs are done and at least one episode (a run with a device stop of 500 ms or more) has its record; or
   * 600 runs are done, or 8 h of batch wall time are used (in at most two sessions).
   300 is the floor so that the tone-gap distribution and the reopen records have enough runs whenever the event comes early. At one episode per 280 runs, 600 runs catch at least one with a probability of about 88 %.
R4. **Classify.** For every device stop of 500 ms or more (batch or CI), quote the `SHUTDOWN RECORD` or `SHUTDOWN SLOW` line and name the largest part: driver exit (and whether the last block's callback or its file write was long), join after driver exit, lock, `flush`, `sync`, `close`. The episode's step is the largest part in the majority of its slow records. Report each episode's arm (injection tests on or off) and which tests were running.
R5. **Act on the step** (decided here; no further Gate 1 except where one is named):
   * **S, `sync`.** The WAV sink stops calling `File::sync_all`: remove it from `WavWriter::finalize_timed` (`crates/lanmixer-audio/src/mock/wav.rs`), remove the `sync` step from `FinalizeTimes`, `StopDelays` and their `Display` (`mock/engine.rs`), from the server's shutdown record and its docs (`crates/lanmixer/src/server/runtime.rs`), from the tests that list the steps (`a_clean_shutdown_has_a_phase_record` and the record's unit tests) and from `CONTRIBUTING.md`. SPEC §3.6: drop `sync_all` from the stop record's step list and add one sentence: the sink finalizes the sizes and closes the file without syncing it to stable storage; durability across a power loss or an OS crash is not required of a test and diagnostic backend, and a reader on the same machine sees the final sizes once the stop returns. SPEC §3.6 and ruling Q2 require only the finalized sizes, so this is within the ruling. Then one regression batch of 250 loaded runs (every test on). The handoff says plainly that 250 runs cannot show the rate fell (about 41 % of such batches have no event without any fix): the proof is that the step no longer exists; the batch checks that the time did not move to `flush` or `close`.
   * **F, `flush`, `close`, or the last block's file write.** Host file I/O in calls the sink cannot drop. No server change. File a story for the tests' evidence rule (whether the shutdown bound may credit file-system time that the stop record measured, and with what cap), with the records; that story gets its own Gate 1. If `sync` and another file step are both large in one episode, apply S and file this story too.
   * **C, the driver was inside a long render callback.** Not a shutdown defect. File a story for the callback's length with the records (afbe54 is done).
   * **W, join after driver exit, or the driver not running between blocks.** Host scheduling of a normal-priority thread. Add the records to 498115 as a note; no change.
   * **N, no episode within R3's bound and no CI record.** No code change. Close with the distributions of both batches (850 loaded runs with the record). The record is permanent, so the next device stop of 500 ms or more, in CI or in any later batch, prints its step and is filed as a new story that cites this one. The `sync_all` removal is not applied without a record that names `sync`.
   * **Injection link.** If there are three or more episodes and every one is in the injection arm, add a `--kind question` note (run the injected-stall tests apart from the rest?) and still act on the step.
R6. In every branch `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` are not raised, and nothing on an RT thread changes (the stop runs on the host thread; the driver thread's block path is untouched).
R7. **Hand the batch to the other stories.** Keep the logs in the session scratchpad and put in the handoff, because the scratchpad can be cleared: every `REOPEN` line that printed as near its limit and every failure of the two device-loss tests (for 3148b6's follow-up, 123304); the table of longest gap, limit, target, burst, worst overshoot and pause per run as a compact distribution plus every run with a longest gap over 60 ms (for 5286d5's follow-up, 7fd335); every other failure by run and test, not fixed here.

## Acceptance

- [x] R1: CI searched since 27a1268; every device stop of 500 ms or more cited by run, OS and test, or "none" with the number of runs searched
- [x] R2: the batch ran at a `dev` head with 3148b6 and 5286d5 merged (commit named), arms alternating, summary and host side log kept; busy loops left after the stop: 0
- [x] R3: the stop rule that ended the batch is named, with runs done and wall time (at most 600 runs and 8 h)
- [x] R4: every device stop of 500 ms or more quoted verbatim with its largest part, arm and run; the selected branch named in a `--kind decision` note
- [x] R7: the reopen records and the tone-gap table are in the handoff
- [x] Branch S only: no `sync_all` in `crates/lanmixer-audio/src/mock/` (`grep`), the WAV unit tests still read the finalized sizes back from the file, SPEC §3.6 has the sentence, the 250-run regression batch has no device stop of 500 ms or more and its `flush` and `close` p99 and max are reported beside 11a734's
- [ ] Branches F, C and W: the follow-up story or the note on 498115 exists and cites the records; no file under `crates/` changed
- [ ] Branch N: the closing note has both distributions; no file under `crates/` changed
- [x] If code changed: fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

## [opus-worker] 2026-12-07 18:37 UTC · handoff
Handoff for be2d1b (and Gate 2 of 11a734).

Branch the evidence selects: **no event: distribution only.** The 250-run loaded batch caught no 1 s device stop (none of 500 ms or more; 0 `SHUTDOWN SLOW` lines). The distribution leans to the finalize (cause D), not the driver: the long tail of the device stop is the finalize's `sync_all` (p99 30.3 ms, max 104.2 ms) and once its flush (309.3 ms: the buffered write plus size patch, before `sync_all`), while the join's tail is the join returning after the driver ended (join - driver_exit p99 18.8 ms, max 78.5 ms; cause C) and the driver's own exit is short (driver_exit max 27.6 ms; no cause B event). A long last block (cause A) was never large: of 58 stops that landed inside a block, the worst callback was 15.3 ms and the worst write 14.9 ms. This is a distribution, not the 1 s event, so it does not by itself select a be2d1b branch; the record is now permanent, so the next 1 s occurrence (in CI or a later batch) prints its step.

Slow records (every device stop of 100 ms or more, verbatim from the batch):
* run 34 `no_state_file_without_an_explicit_state_dir`, shutdown took 346.2 ms: `device stop 314.2601ms (driver join 2.0832ms (driver exit 2.0155ms, join after exit 67.7µs); last block start -15.6473ms, callback 48.8µs, write 55.3µs, end -15.5432ms; lock 7µs; flush 309.2506ms; sync 2.645ms; close 249.7µs; driver worst wake 17.4569ms ending -594.2013ms callback 5.9606ms ending -301.1072ms output 6.8311ms ending -944.4723ms)`
* run 113 `a_session_survives_device_loss_and_reopen`, took 135.5 ms: `device stop 113.9707ms (driver join 5.5654ms (driver exit 5.4945ms, join after exit 70.9µs); last block start -9.5692ms, callback 49.5µs, write 55.4µs, end -9.4643ms; lock 6.8µs; flush 136.9µs; sync 104.1902ms; close 4.0543ms; driver worst wake 16.1064ms ending -1.2140745s callback 16.5243ms ending -1.4695681s output 14.4437ms ending -1.5611193s)`
* run 113 `a_non_reading_ping_flooder_is_closed_and_its_slot_freed`, took 366.6 ms: `device stop 109.0404ms (driver join 16.4578ms (driver exit 1.43ms, join after exit 15.0278ms); last block start -5.3541ms, callback 52µs, write 56.1µs, end -5.246ms; lock 7.5µs; flush 235.9µs; sync 92.1547ms; close 158.3µs; driver worst wake 614.1µs ending -312.598ms callback 103.1µs ending -335.1757ms output 292.2µs ending -414.5484ms)`

What I changed (commit 82638e9 plus this one): see the earlier progress note (files, real-time statements, retention 64, `sync_all` moved into `finalize_timed`, unchanged otherwise). Checks: fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` on A; CI green on both OSes at 1af6960. Unmet: nothing in the acceptance; the 1 s event itself was not caught (allowed by R5).
Other failure in the batch, not fixed: run 189 `raw_socket_session_writes_the_tone_to_the_wav` gap check (90 ms over its 80 ms limit, worst host stall 16.3 ms); listed for the owner of that check (afbe54 area).

## [orchestrator] 2026-12-07 19:54 UTC · decision
New evidence (2026-12-07): the 1 s event recurred in afbe54's loaded batch (run 31 of 60 whole-`server_runtime` runs, 32 busy loops, debug, commit 7f02a84 on base fedb614, which predates 11a734's merge, so the log has no device-stop detail). One host episode failed 8 shutdowns at once, running in parallel test threads: device stop 1.48, 1.71, 2.33, 2.41, 2.42, 2.47, 2.49 and 2.49 s; every other phase took a few ms; the monitor's worst overshoot was 10 to 20 ms (credited at most 20.3 ms). In the same run the tone test's WAV driver had a worst file write of 333.5 ms, and `a_session_survives_device_loss_and_reopen` failed to reopen within 5 s (filed as 3148b6). Several sinks stuck at the same time with the CPU monitor nearly clean points to a host-wide file I/O stall (finalize flush or `sync_all`), not to the driver threads; this is a reading of the pattern, not a measurement. The rate is about 1 in 60 to 1 in 300 loaded runs (none in 11a734's 250). Next step for the Gate 1 of this story: a loaded batch at a dev head that has 11a734's record, run until the event recurs, so the record names the step.

## [orchestrator] 2026-12-07 20:02 UTC · decision
Caveat from afbe54's Gate 2 (Fable): in run 31 an injected 1.5 s WAV stall (test `an_injected_render_stall_overruns_the_ring_and_is_a_miss`, about 150 back-to-back catch-up writes after it) was live in the same run. The pattern points to a host file-I/O episode, but one run cannot exclude a link. Later batches should record whether a slow device stop occurs with no injection test running (for example, run with `--skip an_injected` in half of the runs).

## [fable] 2026-12-07 20:30 UTC · decision
Gate 1 (Fable), second pass: APPROVE with this plan. Decisions:

1. One shared loaded batch on A at a `dev` head with the stop record, with the injected-stall tests skipped in every second run (`-- --skip an_injected`). Bound: blocks of 100 runs; stop after the first block with at least 300 runs done and one episode recorded, else at 600 runs or 8 h of batch time. About 88 % of such batches catch an episode at the observed rate of 1 in 280.
2. If it never recurs within the bound: no code change, close with the two distributions; the permanent record names the step at the next occurrence, which is then a new story. The `sync_all` removal that 11a734's Gate 1 allowed is not applied on the distribution alone, because a later quiet batch could not show that it fixed anything.
3. The branches are decided in the body, so no third Gate 1 is needed for `sync` (remove it), for scheduling (note on 498115) or for no event. A slow `flush`, `close` or block write is host file I/O that the sink cannot drop; whether the tests may credit it is a new story with its own Gate 1, because the events are 1.5 to 2.5 s and `SHUTDOWN_ALLOWANCE_CAP` is 500 ms.
4. A fix is verified by the step's absence, not by a quiet batch: 250 runs have no event 41 % of the time with no fix. The 250-run batch after branch S is a regression check that the time did not move to `flush` or `close`.
5. Injection caveat: read in the code, the injected stall is a sleep on the injected device's own driver thread and shares no lock with another sink; only the host can link them. The alternating arms measure that. Three or more episodes all in the injection arm become a question for the human.
6. 3148b6 and 5286d5 share this batch and run none of their own. Each was rescoped to the record it needs and now blocks this story; their verdicts are follow-up stories (123304 and 7fd335, filed on their branches) blocked by this one. 5286d5 is not a file-I/O episode (worst write 16.1 ms), but the batch gives its distribution for nothing once the line prints the gap.
7. The host side log (`typeperf` disk latency, queue and Defender CPU; Defender status) is read-only. Changing the machine to test a host cause (a Defender exclusion for the worktree, for example) is not in this story; if the record points at the host, that is the question to put to the human then.
8. CI logs since PR #132 are searched first: an Ubuntu record that names `sync` selects branch S as well as an A record does (the two CI failures were on Ubuntu, where `fsync` under I/O load is a known slow call; that is a prior, not evidence).

## [orchestrator] 2026-12-08 04:35 UTC · decision
Human answer (2026-12-07): keep be2d1b (and so its follow-ups) in release 0.2.1. The batch was interrupted at 200 of its runs by a session interrupt (not a failure); it resumes from run 201 at the same dev head a220101.

## [opus-worker] 2026-12-08 06:54 UTC · decision
Branch selected: **S (`sync`)**, plus the W note on 498115 for the loss-stop records. Both shutdown device stops of 500 ms or more (one in the batch, one in CI) have `sync` as the largest part by far; no other step of a shutdown stop came near 500 ms.

R1 (CI, since 27a1268): 45 workflow runs created from 2026-12-07 18:58 UTC to 2026-12-08 05:02 UTC (every completed run on `dev` and PRs in that window, including cancelled ones; 89 `server_runtime` runs: 45 Ubuntu, 44 Windows). One device stop of 500 ms or more:
* run 47927443080 (PR #140, head 8073544), `check (ubuntu-latest)`, test `no_state_file_without_an_explicit_state_dir`, passed with a `SHUTDOWN SLOW` line: `shutdown took 575.285279ms; phases: control join 3.166µs; network stop 1.073874ms (...); wake join 3.028853ms; device stop 562.368491ms (driver join 1.651732ms (driver exit 1.621206ms, join after exit 30.526µs); last block start -518.338µs, callback 40.376µs, write 36.728µs, end -441.234µs; lock 5.651µs; flush 25.288µs; sync 560.654432ms; close 11.752µs; driver worst wake 136.698µs ending -106.994194ms callback 2.144152ms ending -798.370194ms output 94.196µs ending -10.129554ms); render shutdown 9.587µs; total 566.494131ms; outside the record 8.791148ms; worst monitor overshoot 1.961163ms`. Largest part: `sync` (560.7 of 562.4 ms). CI runs every test (injection on).
* Also cited (not a device stop): 359f19's Windows CI run 47924069755 attempt 1 (`check (windows-latest)`, `wav_sink_driver_records_its_delays_by_kind`) had a 460.4 ms block file write by the WAV driver before any injection: the same kind of host file-I/O episode, on Windows.

R2/R3 batch on A: 300 runs (blocks of 100), arms alternating, stopped by the first rule (300 runs done, one episode recorded). One episode:
* run 147 (arm all: injection tests on), test `an_injected_render_stall_overruns_the_ring_and_is_a_miss` (the 1.5 s injection test itself; it failed on the shutdown bound, 2.144 s): `SHUTDOWN RECORD an_injected_render_stall_overruns_the_ring_and_is_a_miss (crates\lanmixer\tests\server_runtime.rs:913): shutdown took 2.1444959s; phases: control join 202.8808ms; network stop 12.6832ms (...); wake join 15.7459ms; device stop 1.9083939s (driver join 16.0267ms (driver exit 6.3273ms, join after exit 9.6994ms); last block start -9.7129ms, callback 49.6µs, write 54.9µs, end -9.6084ms; lock 8µs; flush 189.5µs; sync 1.8918019s; close 301.8µs; driver worst wake 16.1464ms ending -883.7044ms callback 16.0412ms ending -4.5179684s output 1.5041967s ending -2.8069606s); render shutdown 476µs; ...`. Largest part: `sync` (1891.8 of 1908.4 ms). The driver's last block ended before the request (callback 49.6 µs, write 54.9 µs). Every other device stop in that run was 30.2 ms or less (unlike afbe54's run 31, where eight sinks were slow at once). The disk counters (typeperf at 1 s) show nothing in that run's window (00:03:29 to 00:04:18 UTC): Avg. Disk sec/Write at most 2.9 ms, queue length 0, MsMpEng at most 77 %. So the wait was not seen as disk latency; the sync of the file that had just taken the 1.5 s stall and its catch-up writes (`output 1.504 s` is the injected stall) waited about 1.9 s.

Injection link: the one batch episode is in the injection arm and on the injected sink; the CI episode is a non-injection test's own sink (CI runs every test, though). Fewer than three episodes, so no question note. The effect is the same in both: a `sync_all` of 0.5 to 1.9 s.

Loss stops (the device-loss path's stop, from the `REOPEN` lines; not a shutdown): 10 of 600 were 500 ms or more, all in `device_loss_runs_service_passes_and_reopens_after_1_s`, largest part `join after exit` in 9 and `driver exit` in 1 (run 285), with `sync` at most 39 ms: W (host scheduling of the joining thread; no failure, all reopened within the 2.5 s limit). Listed in the handoff and as a note on 498115; no change for them here.

Action (R5 S): `File::sync_all` removed from `WavWriter::finalize_timed`; the `sync` step removed from `FinalizeTimes`, `StopDelays` and its `Display`, the server's shutdown record docs, the REOPEN record's stop sum, the tests that list the steps (they now also check that no `sync` step is printed) and SPEC §3.6 (with the sentence). `CONTRIBUTING.md` named no `sync` step, so it is unchanged. `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` unchanged; no RT-thread code changed (the finalize runs on the stopping thread).

## [opus-worker] 2026-12-08 12:29 UTC · handoff
Handoff for be2d1b. Branch taken: **S** (the WAV sink no longer calls `sync_all`), plus a W note on 498115 for the loss-stop joins. The decision note has the R1 and R4 records verbatim.

**R1, CI.** I searched 45 workflow runs (89 `server_runtime` runs: 45 Ubuntu, 44 Windows), created from 27a1268's merge (2026-12-07 18:58 UTC) to 2026-12-08 05:02 UTC. They had one device stop of 500 ms or more: run 47927443080, Ubuntu, `no_state_file_without_an_explicit_state_dir`, device stop 562.4 ms with `sync` 560.7 ms (a `SHUTDOWN SLOW`; the test passed). Also cited from 359f19: Windows run 47924069755 attempt 1 had a 460 ms WAV block write.

**R2/R3, the batch.** It ran on A at 8cfc540 / 2781318 (dev a220101 merged, plus story-only commits), debug, `--locked`, 32 busy loops, with odd runs taking every test and even runs `--skip an_injected`. Blocks:
* block 1: CPU before 5 %, 82.5 min;
* block 2: CPU before 25 % (the threshold), 68.3 min;
* (session interrupt; the coordinator found nothing left running);
* block 3: CPU before 14 %, 130.1 min.

The batch ended on the first stop rule: 300 runs done and one episode recorded. Batch wall time was 4 h 41 min, not counting the interrupt. Busy loops left after each block: 0. The host logs are typeperf at 1 s (disk write latency, queue, MsMpEng, total CPU) and a read-only process sampler. Volume C: is NVMe (Samsung 990 EVO Plus) and Defender real-time protection is on. Nothing on the machine was changed.

Block 3 and the regression batch ran heavier than blocks 1 and 2: the mean run took 75.8 s and 77.7 s, against 48.2 s and 39.8 s. The sampler saw no outside process using notable CPU, but it skipped processes named bash, cargo, rustc and the test binary, so another build or loop of those names cannot be ruled out. The CPU check before each block was 7 to 14 %.

**R4, episodes** (device stops of 500 ms or more):
* Run 147 (injection arm, test `an_injected_render_stall_overruns_the_ring_and_is_a_miss`, which failed the shutdown bound at 2.144 s): device stop 1908.4 ms, `sync` 1891.8 ms. The record is quoted in the decision note.
  * The other 20 stops in that run were all 30.2 ms or less.
  * Disk counters in that run's window stayed low: write latency at most 2.9 ms, queue 0.
* CI run 47927443080 (Ubuntu), described under R1: largest part `sync`.
* Loss stops (device-loss path; the test passed): 10 of 600 were 500 ms or more, all in `device_loss_runs_service_passes_and_reopens_after_1_s`. The largest part was `join after exit` in 9 and `driver exit` in 1. This is branch W; the records are in a note on 498115.

The injection link has 1 episode in the batch, fewer than 3, so there is no question note.

300-run distribution (5989 shutdown stops, ms, given as median / p99 / max):

| Step | Median | p99 | Max |
|---|---|---|---|
| device stop | 10.81 | 83.84 | 1908.39 |
| driver exit | 1.95 | 27.04 | 66.04 |
| join after exit | 0.09 | 36.47 | 77.60 |
| lock | 0.01 | 0.01 | 0.11 |
| flush | 0.14 | 1.43 | 75.23 |
| sync | 2.60 | 54.35 | 1891.80 |
| close | 0.21 | 0.54 | 13.46 |

**R5 S, the change** (commit 5d709d7):
* Removed `File::sync_all` from `WavWriter::finalize_timed`.
* Removed the `sync` field from `FinalizeTimes` and `StopDelays` and from its `Display`.
* Updated the docs in `mock.rs`, `mock/engine.rs`, `mock/wav.rs` and the server `runtime.rs` module docs.
* Removed `sync` from the REOPEN record's stop sum (`tests/common/mod.rs`) and from the step sums in `tests/mock.rs` and `tests/server_runtime.rs`.
* The tests that list the steps (`a_clean_shutdown_has_a_phase_record` and the runtime unit test) now also check that no sync step prints. `reopen_line_names_the_test_and_the_steps` now expects 1.045 s.
* SPEC §3.6 has the sentence.
* `CONTRIBUTING.md` named no sync step, so it is unchanged.

The WAV unit test `finalize_timed` still reads the finalized sizes back from the file. A grep finds no `sync_all` under `crates/lanmixer-audio/src/mock/`. `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` and `JOIN_LIMIT` are unchanged, and no RT-thread code changed.

Checks on A:
* fmt;
* clippy `-D warnings`;
* doc `-D warnings`;
* `cargo test --workspace --locked`: 870 passed, 0 failed, 34 ignored.

CI has not run because nothing was pushed.

**Regression batch after S** (250 loaded runs at 5d709d7, every test on, CPU before 7 to 9 %): no device stop of 500 ms or more and no `sync` step. Two hundred fifty runs cannot show that the rate fell, since about 41 % of such batches have no event even without a fix. The evidence is that the step no longer exists; this batch only checks where the time went.

| Step (ms) | Regression median | Regression p99 | Regression max | 11a734 p99 | 11a734 max | be2d1b batch p99 | be2d1b batch max |
|---|---|---|---|---|---|---|---|
| device stop (5220 stops) | 14.15 | 68.89 | 180.99 | | | | |
| flush | 0.14 | 4.90 | 180.26 | 1.45 | 309.25 | 1.43 | 75.23 |
| close | 0.21 | 7.43 | 37.57 | 0.31 | 4.05 | 0.54 | 13.46 |
| join after exit | 3.11 | 59.35 | 141.76 | | | | |

`close` p99 rose from about 0.3 to 0.5 ms to 7.4 ms, and its max from 13.5 to 37.6 ms. Some of the time that `sync` took may now show up in `close` (Windows writes the cached pages at close), or it may be the heavier load. Either way it is far below the removed `sync` tail (p99 54 ms, max 1.9 s). The loss stops show no sync, with `join after exit` up to 586 ms as before (18 of 500 were 500 ms or more, all `device_loss_runs_service_passes_and_reopens_after_1_s`, all with `join` as the largest part).

**R7 for 123304 (3148b6's follow-up).**

300-run batch:
* `record lacks` failures: 0.
* Limit failures: run 70 (skip arm), `a_session_survives_device_loss_and_reopen` was not Streaming again after 5.0095 s. Its line: `closed 9.0389ms; stop (driver join 12.3131ms (driver exit 12.2317ms, join after exit 81.4µs); ... sync 4.8045ms; close 207.9µs; ...) requested 6.6986ms seen 36.6339ms; reopened 1.0325439s, service passes 98 (after the stop 1.0083953s); poller worst gap 36.1801ms; samples 1.0062694s Priming, 2.0040514s Concealing, 3.0058331s Concealing, 4.0346941s Concealing`. The device reopened at 1.03 s, but the session stayed in Concealing until the 5 s limit.
* No other REOPEN line printed near its limit.
* `device_loss_runs_service_passes_and_reopens_after_1_s`: n 300, median 1191 ms, p99 1707 ms, max 1813 ms (limit 2.5 s).
* `a_session_survives...`: median 3001 ms, p99 3026 ms, max 5010 ms (limit 5 s).

Regression batch (heavier load):
* `record lacks` failures: 0.
* `a_session_survives...` was not Streaming again after 5 s in runs 90, 107, 153 and 173. In each, the reopen came at about 1 s and the stop was under 62 ms.
* Near the limit but passed: runs 36 (4.998 s), 98, 109 and 144 (4.0 s).
* `device_loss_runs_service_passes_and_reopens_after_1_s` failed `service passes >= 30` in runs 4, 50, 82 and 139, with 27, 26, 28 and 24 passes.

**R7 for 7fd335 (5286d5's follow-up)**, tone test `STALLS tone` lines, 300 per batch. Each figure is median / p99 / max, in ms; for the gap, the max is a single run.

| Figure | 300-run batch | Regression batch |
|---|---|---|
| longest gap | 10 / 110 / 1650 | 20 / 170 / 230 |
| limit | 80 / 103.0 / 142.5 | 80 / 108.7 / 120.5 |
| target max | 55.5 / 73.4 / 73.7 | 60.0 / 73.7 / 73.7 |
| burst | 31.8 / 49.7 / 49.9 | 36.5 / 50.0 / 50.0 |
| monitor worst overshoot | 30.1 / 72.3 / 112.5 | 35.6 / 78.7 / 90.5 |
| sender worst pause | 29.7 / 69.7 / 73.0 | 34.5 / 71.7 / 75.0 |

Every batch run with a longest gap over 60 ms:
* run 29 (all): gap 110 ms at 5180 ms, limit 80.0, target 22.0..66.4, burst 42.7, monitor worst 26.9, sender worst 40.6, WAV worst write 15.3 ms; tone FAILED
* run 129 (all): gap 110 ms at 1220 ms, limit 83.1, target 22.5..63.9, burst 40.1, monitor 23.0, sender 53.1, write 16.1 ms; FAILED
* run 142 (skip): gap 70 ms at 2170 ms, limit 88.9, target 22.2..73.1, burst 49.3, monitor 40.8, sender 58.9, write 15.8 ms; passed
* run 207 (all): gap 1650 ms at 47260 ms, limit 80.0, target 22.0..58.9, burst 35.2, monitor 33.4, sender 33.1, **WAV worst write 2423.1 ms** (a host file write of 2.4 s in the tone test's own sink, no injection there); FAILED
* run 213 (all): gap 90 ms at 20 ms, limit 80.0, target 22.0..59.7, burst 36.0, monitor 31.5, sender 33.9, write 31.5 ms; FAILED
* run 220 (skip): gap 90 ms at 10 ms, limit 80.8, target 22.5..69.6, burst 45.9, monitor 50.8, sender 49.5, write 44.2 ms; FAILED
* run 241 (all): gap 130 ms at 29510 ms, limit 99.7, target 55.9..71.7, burst 48.0, monitor 61.3, sender 69.7, write 31.2 ms; FAILED
* run 261 (all): gap 120 ms at 220 ms, limit 80.0, target 56.5..61.6, burst 37.9, monitor 35.7, sender 35.8, write 31.7 ms; FAILED
* run 266 (skip): gap 90 ms at 32210 ms, limit 93.3, target 22.0..67.3, burst 43.5, monitor 63.1, sender 63.3, write 69.5 ms; passed
* run 271 (all): gap 100 ms at 2900 ms, limit 84.5, target 53.9..71.1, burst 47.4, monitor 33.5, sender 54.5, write 29.9 ms; FAILED
* run 273 (all): gap 90 ms at 1130 ms, limit 103.0, target 22.5..73.4, burst 49.7, monitor 31.3, sender 73.0, write 43.6 ms; passed
* run 280 (skip): gap 80 ms at 11090 ms, limit 102.8, target 22.0..73.6, burst 49.9, monitor 36.8, sender 72.8, write 31.0 ms; passed

Regression runs with a gap over 60 ms: 9, 20, 25, 26, 39, 59, 66, 121, 123, 129, 141, 155, 184, 192, 202, 215, 230, 233, 247. The largest was 230 ms in run 9. They are in `be2d1b-reg/analysis.txt`.

**Other failures in the 300-run batch, not fixed here** (run and arm):
* `raw_socket_session_writes_the_tone_to_the_wav`: 29a, 129a, 184s (the gate was not steady after 90 s, with no host stall), 207a, 213a, 220s, 241a, 261a, 271a.
* `burst_memory_seeds_the_next_session_with_the_same_name`: 7a, 221a, 225a, 263a, 271a. Message: "other names were seeded".
* `burst_memory_survives_a_server_restart`: 225a, 255a.
* `idle_network_loop_period_is_bounded`: 7a, 220s, 228s, 231a, 241a. The idle period was 20.1 to 25.2 ms against a limit of 20 ms; see 498115.
* `an_injected_render_stall_inside_the_ring_does_not_overrun`: 51a, 233a, 287a, 289a. The gap check failed, 90 to 340 ms.
* `an_injected_render_stall_overruns_the_ring_and_is_a_miss`: 147a (the episode).
* `net_thread_priority_is_reported`: 300s. The shutdown took 1.0009 s (control join 495 ms, network stop 260 ms, device stop 44.6 ms).

The regression batch had 63 failures under its heavier load, in the same tests plus `device_loss_runs_service_passes_and_reopens_after_1_s` (4) and `oversized_datagrams_do_not_throttle_the_loop` (1, a 1.052 s shutdown); they are listed in `be2d1b-reg/analysis.txt`.

**Unmet:** acceptance 9's CI item (both OSes green) waits for a push. Item 7 (branches F, C, W) is not ticked: the W note on 498115 exists, but this story also took branch S, so files under `crates/` changed. Item 8 (branch N) does not apply. The logs are in the session scratchpad (`be2d1b-batch/`, `be2d1b-reg/`, `be2d1b-ci/`) and may be cleared.

## [fable] 2026-12-08 12:35 UTC · review
Gate 2 (Fable, fresh reviewer) on PR #143, head a7e3215: APPROVE, conditional on CI. No blocking findings. The reviewer recomputed the batch, CI and regression figures from the raw logs with its own parser and confirmed S under R4/R5: one shutdown stop of 500 ms or more in the batch (run 147, `sync` 1891.8 ms), one in CI (run 47927443080, Ubuntu, a non-injected sink, `sync` 560.7 ms), and none in the regression batch. The `sync` removal is complete: no `sync_all` under `crates/`, no stale step in `FinalizeTimes`, `StopDelays`, Display, the REOPEN sum or the test sums. No bound changed and no RT code changed.

Non-blocking findings and what was done with them:
1. Stale comment at `mock/wav.rs:271` ("three steps"): fixed by the orchestrator in this branch.
2. Item 7 bundles "no `crates/` change" with the W note, so it stays unticked as written. Its W half is met: the note on 498115 exists and cites the records.
3. Item 8 (branch N) does not apply. Item 9 waits for CI.
4. Items 4 and 6 mean shutdown device stops. Loss-path stops of 500 ms or more: 10 of 600 in the batch and 18 of 500 in the regression batch, none with a large file step. In regression runs 82, 130 and 184 the largest part is `driver exit` (312 to 505 ms), not `join after exit` as the handoff says.
5. W is a reading, not a measurement: `join after exit` of 100 to 400 ms in 223 of 300 runs of `device_loss_runs_service_passes_and_reopens_after_1_s`, against under 50 ms in the sibling test, is systematic to that path. Noted on 123304.
6. Host file I/O outside the stop: batch run 207 (a 2423 ms block write in the tone test's own sink), the 460 ms CI write (359f19) and the 180 ms regression flush. Run 207 is noted on 7fd335.
7. Shutdown-bound failures with no device-stop cause (batch run 300, `net_thread_priority_is_reported`, 1.0009 s, with control join 495 ms and network stop 260 ms; regression `oversized_datagrams_do_not_throttle_the_loop`, 1.052 s): filed as a triage story.
8. Block 3 and the regression batch ran 1.6 to 1.9 times slower per run, and the sampler skipped bash, cargo, rustc and the test binary. The data handed to 123304 and 7fd335 from those blocks is under heavier-than-specified load. This does not affect S.

## [orchestrator] 2026-12-08 12:43 UTC · decision
CI green on Ubuntu and Windows for fa9d0f2 (PR #143): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok. Item 7 stays unticked as written (S took a crates/ change; its W half is met by the note on 498115) and item 8 does not apply (branch N).
