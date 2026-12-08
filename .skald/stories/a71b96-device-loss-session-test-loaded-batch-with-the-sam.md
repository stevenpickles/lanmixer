---
title: "Device-loss session test: loaded batch with the sample record, and the cause of Concealing after the reopen"
status: "ready"
rank: 770
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["123304"]
created_at: "2026-12-08T13:08:46Z"
updated_at: "2026-12-08T13:56:50Z"
---
## Requirements

Follow-up of 123304, filed at its Gate 1 (Fable, 2026-12-08). **Blocked by 123304** (the `REOPEN` line's per-sample fill, target, burst, trim and counters, the sender's pauses and the monitor's overshoots). It gets no further Gate 1 unless outcome (c) below is reached. No code changes: the result is notes and, if needed, one story.

The question: in be2d1b's batches the session of `a_session_survives_device_loss_and_reopen` was Concealing in the 2, 3 and 4 s samples after a reopen that came on time (batch run 70; regression runs 90, 107, 153, 36, 109; quoted in 123304). The cause was not measured. 123304's reading: the reopen starts the slot "not yet locked" (SPEC §5.6.2), a starved test sender (2 ms naps taking about 17 ms under 32 busy loops) underruns it at every burst, and there is no re-buffer before the first lock (§5.5.2): dcf2fb's regime.

R1. **One loaded batch on A** (exclusive slot, lane `a-load`: no other loaded or timing batch and no simulation on A while it runs; the orchestrator confirms before the start). Method of be2d1b's R2 (`be2d1b-batch/block.sh` in the session scratchpad if it is still there): debug, `--locked`, at `dev` with 123304 merged (commit named), `cargo test --no-run` first, 32 busy loops, about 100 % CPU confirmed, every test on, `LANMIXER_TEST_SHUTDOWN_RECORDS=1 cargo test --locked --no-fail-fast -p lanmixer --test server_runtime`, per-run summary, loops stopped and counted after each block (also on an interrupted run). Nothing on the machine is changed.
R2. **Stop rule.** Blocks of 100 runs, read after each block. Stop at the end of the first block where the session test has, over the batch so far, at least 2 records with a sample that is not Streaming at 2 s or later; else at 300 runs or 4 h 30 min of batch wall time (at most two sessions). At be2d1b's rate under the specified load (5 in 300) 300 runs give 2 or more such records with a probability of about 96 %.
R3. **Load validity.** Per block: CPU before the loops start, mean seconds per run, and a process sample that counts (does not skip) every `bash`, `cargo`, `rustc` and test-binary process that is not the batch's own. be2d1b's blocks 1 and 2 took 48.2 and 39.8 s per run; block 3 and the regression batch 75.8 and 77.7 s. A block above 60 s per run is reported as heavier than specified and its records are tabulated apart. Also report, per block, the service passes at the reopen in both device-loss tests (be2d1b: 97 to 100 in 299 of 300 batch runs of the reopen test, but a median of 47 and a minimum of 24 in the regression batch, from its first run on).
R4. **Classify** every session-test record with a non-Streaming sample at 2 s or later, quoting its `REOPEN` line:
   * (a) **starved sender, pre-lock rule**: sender pauses or monitor overshoots of `BREAKING_STALL` or more throughout, `underrun` rising between samples, `delta_ppm` at the acquisition clamp or the fill below the target. Then: a note on dcf2fb with the records (the server side is its subject), and a decision note here on whether the session test needs an evidence rule; if it does, file that as a story with the records (it gets its own Gate 1; the 5 s is not raised).
   * (b) **restarts**: `restarts` rising (a sender pause of 50 ms or more ended the timeline). Same handling as (a), named apart.
   * (c) **neither**: Concealing with no sender pause, no overshoot and the counters still, or a state the SPEC does not allow after a reopen. A server defect: file it with the records (`model:opus`), add a `--kind question` note if it should hold the release.
R5. **Control for 2117b0** (after the last block, same loops, about 5 min): 30 runs of `device_loss_runs_service_passes_and_reopens_after_1_s` alone (`-- --exact device_loss_runs_service_passes_and_reopens_after_1_s`). In be2d1b its `join after exit` was 100 ms or more in 235 of 300 batch runs, with the whole binary starting around it. Report the distribution alone; add it as a note on 2117b0 (under 50 ms alone in 27 of 30 or more: the binary's start-up; else: this test's path, and say so).
R6. The handoff has the tables, because the scratchpad can be cleared: every classified record, the per-block load figures, R5's distribution, and every other failed test by run (not fixed here).

## Acceptance

- [ ] R1: the batch ran at a `dev` head with 123304 merged (commit named) in the exclusive slot; busy loops left after each block: 0
- [ ] R2: the stop rule that ended it is named, with runs done and wall time (at most 300 runs and 4 h 30 min)
- [ ] R3: per-block CPU before, seconds per run, foreign process counts and service passes are in the handoff; blocks above 60 s per run are marked
- [ ] R4: every record with a non-Streaming sample at 2 s or later is quoted and classified (a), (b) or (c); the note on dcf2fb, the evidence-rule decision, or the defect story exists and cites the records
- [ ] R5: the 30-run distribution of `join after exit` is in a note on 2117b0
- [ ] No file outside `.skald/` changed

## [orchestrator] 2026-12-08 13:56 UTC · decision
From 123304's Gate 2, for this batch:
- **Wording:** read "a non-Streaming sample at 2 s or later" in R2 and R4 as "a non-Streaming sample after the reopen", tested with `after_reopen(at_ns, reopen_ns)`. In 7 of 15 idle runs, the first sample after the reopen was read at 1.991 to 2.000 s. `MonitorWatch::start` blocks on a barrier before the request, so under load the sample phase can drift further.
- **Baseline:** use the sample at about 1 s, taken while the device is away. It holds the target, burst and counters before the reopen. In each record, compare target and burst at the samples after the reopen against it, and look for trim at ±2000 ppm with fill below target.
- **What 123304's idle runs left open:** they never raised the target after the reopen, because the holds were constant and the target was already trained. An optional idle case whose hold starts or grows after the reopen would test that reading directly.
