---
title: "Tone gap limit: a counted restart adds the priming to the server's target; name the gap's kind from the counters"
status: "done"
rank: 310
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: ["5286d5", "be2d1b"]
assignee: "opus-worker"
created_at: "2026-12-07T20:30:10Z"
updated_at: "2026-12-08T14:17:23Z"
---
## Requirements

Gate 1 at claim time (Fable, 2026-12-08), with the `STALLS` lines of be2d1b's two loaded batches (300 runs at dev a220101; 250 regression runs at 5d709d7; 559 lines with the retries; logs in the session scratchpad `be2d1b-batch/` and `be2d1b-reg/`, which can be cleared, so the records are quoted here). It replaces R1 to R5 as filed at 5286d5's Gate 1 and fixes the formula.

**Verdict on the premise.** The story assumed that an over-limit gap is one underrun that the sender cannot cover, followed by a Priming to the applied target. The counters say that this is one of three kinds, and not the common one. Only that kind gets the priming term. Test code only.

### The records: every longest gap over its limit

`+u` and `+n` are the `underrun` and the `restarts + rebuffers` gained from the before-sample to the after-sample of the gap's bracket (before `none`: from 0). `rebuffers` is 0 in every one of these lines. "New limit" is the formula below.

| Run | Gap (ms) at (ms) | Limit | Kind | +u | +n | Before the gap | After it | New limit |
|---|---|---|---|---|---|---|---|---|
| batch 29 | 110 at 5180 | 80.0 | chain | 10 | 0 | -0.4 s, target 61.8, burst 38.0, fill 29.8 | +0.5 s, target 66.4, burst 42.7, fill 66.7 | 80.0 |
| batch 129 | 110 at 1220 | 83.1 | chain | 13 | 0 | -0.4 s, target 22.5, burst 2.8, fill 22.7 | +0.5 s, target 63.9, burst 40.1, fill 64.8 | 83.1 |
| batch 207 | 1650 at 47260 | 80.0 | restart | 0 | 1 | -3.4 s, target 58.9, burst 35.2, fill 59.0 | +2.9 s, target 58.9, burst 35.2, fill 58.9 | 184.1 |
| batch 207 retry | 90 at 60 | 80.0 | single | 1 | 0 | none | +0.8 s, target 22.5, burst 2.7, fill 23.3 | 80.0 |
| batch 213 | 90 at 20 | 80.0 | chain | 3 | 0 | none | +0.7 s, target 22.0, burst 2.7, fill 17.0 | 80.0 |
| batch 220 | 90 at 10 | 80.8 | chain | 2 | 0 | none | +0.6 s, target 22.5, burst 2.7, fill 17.5 | 80.8 |
| batch 241 | 130 at 29510 | 99.7 | restart | 0 | 1 | -0.5 s, target 71.7, burst 48.0, fill 71.6 | +0.3 s, target 71.7, burst 48.0, fill 71.1 | 229.4 |
| batch 261 | 120 at 220 | 80.0 | chain | 6 | 0 | none | +0.6 s, target 56.5, burst 32.8, fill 53.5 | 80.0 |
| batch 271 | 100 at 2900 | 84.5 | chain | 20 | 0 | -0.9 s, Concealing, target 57.7, burst 33.9, fill 31.0 | +1.0 s, target 71.1, burst 47.4, fill 71.2 | 84.5 |
| reg 9 | 230 at 3300 | 101.7 | restart | 5 | 2 | -0.4 s, Concealing, target 57.0, burst 33.3, fill 24.1 | +0.4 s, target 73.5, burst 49.8, fill 67.4 | 448.3 |
| reg 20 retry | 90 at 30 | 80.0 | single | 1 | 0 | none | +0.8 s, target 22.5, burst 2.6, fill 23.5 | 80.0 |
| reg 25 | 110 at 1850 | 99.6 | restart | 23 | 1 | -1.1 s, target 22.5, burst 2.7, fill 22.5 | +0.8 s, target 69.8, burst 46.1, fill 71.1 | 225.5 |
| reg 26 | 100 at 1810 | 88.6 | chain | 4 | 0 | -0.1 s, Concealing, target 57.6, burst 33.8, fill 27.5 | +0.8 s, target 57.6, burst 33.8, fill 49.9 | 88.6 |
| reg 66 | 130 at 67040 | 91.4 | restart | 0 | 3 | -0.3 s, target 73.4, burst 49.7, fill 73.4 | +0.5 s, target 73.6, burst 49.9, fill 73.7 | 651.9 |
| reg 129 | 110 at 2160 | 82.4 | chain | 9 | 0 | -0.4 s, target 61.3, burst 37.6, fill 24.4 | +0.5 s, target 68.3, burst 44.5, fill 104.7 | 82.4 |
| reg 141 | 90 at 10 | 80.0 | single | 1 | 0 | none | +0.6 s, target 22.5, burst 2.7, fill 18.2 | 80.0 |
| reg 155 | 100 at 2530 | 97.6 | restart | 11 | 3 | -0.8 s, target 63.6, burst 39.8, fill 25.3 | +1.1 s, target 73.1, burst 49.4, fill 73.3 | 655.1 |
| reg 184 | 140 at 3740 | 80.0 | chain | 18 | 0 | -1.0 s, target 63.8, burst 40.0, fill 26.1 | +0.9 s, target 73.4, burst 49.7, fill 73.5 | 80.0 |
| reg 215 | 200 at 1200 | 101.3 | restart | 11 | 2 | -0.5 s, target 22.5, burst 2.7, fill 22.6 | +0.3 s, Priming, target 72.2, burst 48.5, fill 95.3 | 442.7 |
| reg 230 | 170 at 12980 | 114.7 | restart | 0 | 1 | -1.2 s, target 59.4, burst 35.7, fill 44.6 | +0.7 s, target 72.1, burst 48.4, fill 65.0 | 245.2 |
| reg 233 | 90 at 24200 | 86.3 | restart | 1 | 1 | -0.2 s, target 66.4, burst 42.7, fill 66.4 | +0.7 s, target 70.7, burst 46.9, fill 68.4 | 213.9 |
| reg 247 | 110 at 4710 | 96.6 | chain | 17 | 0 | -0.8 s, target 57.3, burst 33.6, fill 27.1 | +1.1 s, target 71.5, burst 47.8, fill 70.7 | 96.6 |

Distribution of the longest gap over the lines that have one: batch (259) median 20, p90 50, p99 120, max 1650 ms, 13 over 60 ms; regression (247) median 20, p90 60, p99 170, max 230 ms, 20 over 60 ms.

### The three kinds

1. **Restart** (`restarts` rose across the bracket; 9 lines). The stream reached 50 ms of debt, went to Stalled, restarted its timeline and primed to the applied target (SPEC §5.5.2 check 4, §5.4 step 4, §5.3.4). This is the story's premise, and the formula below is for it. All nine are from block 3 of the batch or from the regression batch, which ran heavier than specified (1.6 to 1.9 times slower per run). Batch run 207's first attempt is already handled: its WAV driver's 2423 ms file write overran the ring, the attempt was an `OVERRUN tone` miss and was retried (afbe54's rule); it needs nothing here.
2. **Underrun chain** (no restart, `underrun` up by 2 to 20; 10 lines, and the two failures under the specified load, runs 29 and 129). Several counted underruns in a row with too little tone between them for a 10 ms window to be loud. The telemetry of the failed runs shows the state: before the first lock, target raised by the sender's bursts, `delta_ppm` at -2000, fill 24 to 31 ms under a target of 57 to 64 ms. Run 29: fill 23.8, 25.9, 27.8, 29.8 ms in four 1 Hz samples under targets of 41.8 to 61.8 ms, `underrun` 10 to 14, then 66.7 ms with `underrun` 24 and no restart or re-buffer. Run 213: 179 underruns in its first 14 s. There is no Priming in this kind, so no priming term applies. It is the server's pre-lock rule under a starved sender (2 ms naps taking about 17 ms): dcf2fb, noted there with these records. **The limit does not change for it**, and such an attempt still fails.
3. **Single underrun at the start** (the gap begins 10 to 60 ms after the first loud window, one underrun, no restart; 3 lines, all under the heavier load). 90 ms against a limit of 80 ms. One underrun without a restart is at most 50 ms of debt, so the counters do not explain the length: filed as d89766, not changed here.

### Requirements

R1. **The formula** (`tone_gap_limit`, `crates/lanmixer/tests/server_runtime.rs`). With `cause = max(50 ms, worst monitor overshoot, worst sender pause)` as today, `n` the `restarts + rebuffers` gained across the longest gap's bracket, and `T` and `U` the larger `target_ms` and `burst_ms` of the two bracketing samples:

```text
priming(T, U) = P + U + T + P + 2·W          P = 10 ms (the WAV sink's block), W = 10 ms (level window)
limit = cause + 30 ms                                    if n = 0   (today's value)
limit = cause + (n − 1)·50 ms + n·priming(T, U)          if n ≥ 1
```

   Each term is specified or server-reported: `P`, the block in which the 50 ms debt check runs (§5.5.2 check 4); `U`, the wait for the next accepted datagram, which takes the restart request (§5.4 step 4; the server's largest measured arrival interval); `T`, the fill to the applied target before Priming ends (§5.3.4, §5.6.4), with nothing left in the ring after Stalled; `P`, the aligned start at the next block (§5.6.3); `2·W`, the two edge windows of the level measurement; `50 ms`, the debt of each further restart inside the same gap. A re-buffer (§5.5.2) is a Priming to the target too and uses the same bound. A bracket with no before-sample counts from 0; with no after-sample `n = 0`. The limit never falls below `cause + 30 ms`.
R2. **What must not move it.** With `n = 0` the target and the burst have no effect, so an idle run and every chain keep today's limit. Monitor overshoots and sender pauses below 50 ms change nothing. `STALL`, `SENDER_STALL`, `DRIVER_STALL`, `BREAKING_STALL`, the gap count rule (`gaps <= breaks + events`) and the retry rule are unchanged.
R3. **The path is printed.** A pure function names the longest gap's kind from the bracket: `restart` (with `n`), `chain` (`+u >= 2`), `single` (`+u == 1`), `uncounted` (no change), `unknown` (no after-sample). The `STALLS` line and the gap failure message carry it, with `n`, `T` and `U` as used, and each bracketing sample also prints `delta_ppm` and `setpoint_ms` (so the pre-lock clamp shows). Known limit, stated in the doc comment: telemetry is 1 Hz, so a restart counted anywhere in the bracket (up to about 2 s wide under load) is credited to the gap.
R4. **Deterministic check of the bound** (`crates/lanmixer-dsp/tests/pipeline_sim/`, default run, no host timing): `restart_gap_is_within_the_priming_bound`. On the 48 kHz 480/480 cell, after the first lock, with a 997 Hz tone: at least (i) one network hold longer than the fill plus 50 ms, released as one burst; (ii) two holds in quick succession, each shorter than the fill plus 50 ms, that together end the timeline; (iii) case (i) with the target raised first by earlier holds (`burst_ms` of 30 ms or more). Each case asserts `restarts >= 1` across the gap and that the silence in the output, measured in 10 ms windows as the tone test does, is within R1's limit for the case's own `n`, `T`, `U` and hold length; it prints a table (case, hold, `n`, `T`, `U`, silence, bound, margin). Adapt the shapes to the harness if needed and say so. **If a case exceeds the bound, stop**: blocker note with the table, no limit change.
R5. **be2d1b's records as test vectors.** A unit test holds the 22 lines of the table above as constants and checks, through `tone_gap_limit` and the kind function: each line's kind; eight of the nine restart lines are within the new limit (smallest margin: reg 230, 170 ms against 245.2 ms) and batch run 207's first attempt is over it (1650 ms against 184.1 ms; an overrun miss, which the gap check never judges); the ten chain and three single lines keep their old limit and stay over it.
R6. `CONTRIBUTING.md` (the `STALLS` paragraph) and the doc comments of `tone_gap_limit` state the rule, the three kinds and that a chain before the first lock on a loaded host fails the attempt (dcf2fb). No SPEC change: this is a test rule, and it uses SPEC terms as they stand. No file under `crates/*/src` changes.
R7. No loaded batch is needed: the rule is derived, R4 checks it without the host and R5 against the records. Not in this story: the pre-lock chains (dcf2fb), the start gaps (d89766).

## Acceptance

- [x] R1: `tone_gap_limit_needs_a_stall` extended: no stall, `n = 0` gives 80 ms; e00bda's figures (214 ms, 930 ms, `n = 0`) give 960 ms; `n = 1`, target 22 ms, burst 3 ms, no stall gives 115 ms; run 241's figures (cause 69.7 ms, `n = 1`, target 71.7, burst 48.0) give 229.4 ms, so its 130 ms gap passes and a 250 ms gap fails; `n = 2` adds 50 ms and one more priming; no after-sample gives `n = 0`
- [x] R2: in the same test, `n = 0` with target 73 ms and burst 50 ms is still `cause + 30 ms`, and overshoots or pauses of 49 ms leave the cause at 50 ms; `STALL`, `SENDER_STALL`, `DRIVER_STALL`, `BREAKING_STALL` and the gap count assert are unchanged in the diff
- [x] R3: unit test `gap_kind_follows_the_counters` (restart with its `n`, chain, single, uncounted, unknown); `stalls_line_carries_the_tone_counts` checks the kind, `n`, `T`, `U`, `delta_ppm` and `setpoint_ms` in the line verbatim
- [x] R4: `restart_gap_is_within_the_priming_bound` runs in the default `pipeline_sim` set and passes; its table and smallest margin are in the handoff (or a blocker note with the table and no limit change)
- [x] R5: unit test `be2d1b_gaps_against_the_limit` with the 22 records passes
- [x] R6: `CONTRIBUTING.md` and the doc comments state the rule and the kinds; `git diff origin/dev --stat` shows no file under `crates/*/src` and none of `docs/SPEC.md`
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes (including the `pipeline-sim` job)

## [orchestrator] 2026-12-07 21:24 UTC · decision
From 5286d5's Gate 2 (Fable): two shapes of over-limit gap now exist. Run 189: first sample after the gap fill_ms 22.23 against target_ms 34.42 (the stream did not prime to the raised target). 5286d5's round 3 loaded run (110 ms gap at 130 ms, much heavier load): first sample after the gap (+0.7 s) fill 42.2 ms against target 41.7 ms (it did). The priming term must cover both, and the deterministic reproduction should explain run 189's. The bracket's mapping error is about 50 to 113 ms under load and the telemetry is 1 Hz, so an exact target at the Priming exit must come from the reproduction, not from the STALLS line.

## [orchestrator] 2026-12-08 12:35 UTC · decision
From be2d1b's Gate 2: batch run 207 had a 2423 ms block write in the tone test's own WAV sink with no injection. That is a host file-I/O episode, not a priming-target matter; a gap it causes should be classified apart from the priming term. The be2d1b tone-gap distribution from block 3 (runs 201 to 300) and the regression batch was taken under heavier load than specified (1.6 to 1.9 times slower per run).

## [fable] 2026-12-08 13:12 UTC · decision
Gate 1 (Fable, 2026-12-08): APPROVE as rescoped. The formula is fixed in R1; the premise is corrected first. Decisions:

1. **The batch does not support the premise for most gaps.** Of the 22 longest gaps over their limit in be2d1b's two batches, 9 have a counted restart (the premise: Stalled, new timeline, Priming to the applied target), 10 are chains of counted underruns with no restart and no re-buffer, and 3 are a single underrun at the very start. The two failures under the specified load (batch runs 29 and 129) are chains. Run 189 of 11a734, which started this story, was in the chains' state (fill 22.2 ms under a target of 34.4 ms, climbing 2 ms per second) with one underrun counted and no restart: in this table's terms a single underrun, not a Priming.
2. **Restart kind: the priming term follows the server's target and burst**, only when the counters show a restart or re-buffer across the gap's bracket: `limit = cause + (n − 1)·50 ms + n·(P + U + T + P + 2·W)`, with P = W = 10 ms. Each term is from SPEC or server-reported (R1); none is fitted. Eight of the nine records are inside it with at least 75 ms to spare (reg 230: 170 ms against 245.2 ms); the ninth is run 207's first attempt (item 6). The spare is expected of a worst-case bound: the test sender delivers its backlog at once after a pause, so the fill to the target is usually much shorter than `T`.
3. **Idle value** (asked for by the old R3): without a counted restart the limit is unchanged, 80 ms with no stall. With one restart at the idle target (22 ms, burst 3 ms) it is 115 ms, 35 ms above today's: the old 30 ms did not hold the target (22 ms), the datagram wait (3 ms) or the second edge window (10 ms).
4. **Chain kind: no change to the limit.** There is no Priming in it, so a priming term would be fitted, not derived. It is the server's rule before the first lock (no re-buffer, fill climbing at the acquisition clamp) meeting a sender that the host starves into 17 ms bursts: dcf2fb, noted there with the records. Until dcf2fb changes the rule, a tone attempt on a host under all-core load can fail its gap check before the first lock (2 of 200 runs under the specified load); `CONTRIBUTING.md` says so. I did not add an evidence rule that sums sender pauses: under that load the sender is late at every nap, so such a sum excuses any gap.
5. **Single underrun at the start: filed as d89766**, limit unchanged (the old R5's stop rule, applied to this kind only). Three records, all under the heavier load.
6. **Run 207** (the orchestrator's note of 12:35): its 1650 ms gap is the first attempt, which the existing rule already ended as an `OVERRUN tone` miss on the driver's 2423 ms file write and retried. The run failed on its retry's 90 ms start gap (d89766). Nothing to classify apart in the limit; the new kind in the `STALLS` line separates them in later tables. be2d1b's handoff lists 207 as one 1650 ms failure; that row mixes the two attempts.
7. **Several restarts in one bracket** are credited `n` times, as derived. Telemetry is 1 Hz and the bracket is up to about 2 s wide under load, so a restart elsewhere in the bracket is credited to the gap: a known limit of the rule, stated in the doc comment. Capping at one would also pass all nine records, but two back-to-back restarts would then fail a correct server.
8. **No loaded batch** for this story, so it does not need A's exclusive slot (`lane:a-load` removed). The bound is checked without the host in `pipeline_sim` (R4) and against the 22 records as test vectors (R5). a71b96's batch, if it runs after this merges, prints the kinds for free.
9. **Load caveat.** Blocks 1 and 2 (runs 1 to 200) are the specified load; every restart-kind and start-kind record is from block 3 or the regression batch. That does not weaken the formula (it is not fitted), but the rates of those kinds under the specified load are 0 in 200.
10. `sync_all` (removed by be2d1b) plays no part here: no tone gap in either batch came from a sync; run 207's stall was a block write.

## [opus-worker] 2026-12-08 13:28 UTC · decision
R4 finding (opus-worker): `restarts` counts only a same-generation `Reset` that takes effect in Streaming (SPEC §5.5.3, `plc.rs` `restarted`). The Stalled path that R1 describes (debt past 50 ms, Stalled, restart request, Priming to the target) counts one `underrun` and no restart and no re-buffer, so the gap kind is `single`, not `restart`. In the bracket's terms that path has `n = 0`.

`restart_gap_is_within_the_priming_bound` (pipeline_sim, 48 kHz +100 ppm, 480/480, seed 1, 997 Hz, holds released as one burst), debug run:

| case | holds ms | fill before | +u | +restarts | +rebuffers | n | T | U | silence | cause | bound | margin |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| (i) one hold > fill + 50 ms | 100 | 26.5 | 1 | 0 | 0 | 0 | 26.5 | 11.0 | 90 | 100 | 130.0 | 40.0 |
| (ii) two holds < fill + 50 ms | 45, 45 | 26.5 | 1 | 0 | 1 | 1 | 68.7 | 45.0 | 50 | 50 | 203.7 | 153.7 |
| (iii) (i) after a raise (48 ms hold at 20 s) | 150 | 71.7 | 1 | 0 | 0 | 0 | 71.7 | 48.0 | 100 | 150 | 180.0 | 80.0 |
| (iv) one 58 ms hold after a raise | 58 | 71.7 | 0 | 1 | 0 | 1 | 71.7 | 48.0 | 10 | 58 | 217.7 | 207.7 |
| (v) two 58 ms holds, 0.3 s apart, after a raise | 58, 58 | 71.7 | 0 | 2 | 0 | 2 | 71.7 | 48.0 | 10 | 58 | 427.5 | 417.5 |

Every case is within its bound. The smallest margin is 40.0 ms, in (i), at `n = 0`. Among the cases with `n ≥ 1` the smallest margin is (ii)'s 153.7 ms.

How the shapes were adapted:
* (i) and (iii), a hold longer than the fill plus 50 ms, do not count a restart. They are kept and judged at their own `n = 0`: the cause is the hold, which covers the silence.
* (ii) counts its break as a re-buffer, not a restart.
* Two cases were added for the restart in Streaming: a hold of 50 ms or more but shorter than a raised fill ((iv) and (v)).
* A 52 ms hold ended no timeline. The ingest checks the 50 ms timer on its 5 ms poll, so the holds are 58 ms.
* The test asserts, per case, `n` and `restarts` at least as shown.

In (iv) and (v) the restart in Streaming is one 10 ms quiet window, because the held backlog arrives at once and refills to `T` immediately. The `T` and `U` terms are a worst case that this harness does not reach.

The same point applies to d89766: a single counted underrun can include a full stall and a Priming, so "one underrun is at most 50 ms of debt" does not hold.

## [opus-worker] 2026-12-08 13:57 UTC · handoff
Handoff (opus-worker).

Files changed:
* `crates/lanmixer/tests/server_runtime.rs`: `tone_gap_limit(monitor, sender, &GapPath)` uses R1's formula with P = W = 10 ms (cause + 30 ms when n = 0), and its doc comment states the rule, the three kinds, dcf2fb and the 1 Hz limit. The tone test computes the limit from the bracket's path. Tests: `tone_gap_limit_needs_a_stall` (extended), `gap_kind_follows_the_counters` (new), `be2d1b_gaps_against_the_limit` (new, holds the 22 records), `stalls_line_carries_the_tone_counts` (extended).
* `crates/lanmixer/tests/common/mod.rs`: `GapKind`, `GapPath` and `gap_path`. The `STALLS` text gains the kind, n, T and U, and each bracketing sample gains `delta_ppm` and `setpoint_ms`.
* `crates/lanmixer-dsp/tests/pipeline_sim/restart_gap.rs` (new), `main.rs` (`restart_gap_is_within_the_priming_bound` in the default set) and `harness.rs` (per-block slot telemetry for recorded runs).
* `CONTRIBUTING.md`: the `STALLS` paragraph.
* No file under `crates/*/src` and no `docs/SPEC.md` change.

Results:
* R5: all 22 records give the kind and the new limit the table shows (within 0.06 ms). Eight of the nine restarts are within the new limit; the smallest margin is reg 230 (170 ms against 245.2 ms, 75.2 ms to spare). Batch 207 is over its limit (1650 ms against 184.1 ms). The 10 chains and 3 singles keep their old limits and stay over them.
* R4: the table is in the decision note of this session. Every case is within its bound. The smallest margin is 40.0 ms, in case (i) with n = 0; among the cases with n of 1 or more it is 153.7 ms, in case (ii).
  * The R4 shapes were adapted: a hold longer than the fill plus 50 ms takes the Stalled path, which counts an underrun and no restart.
  * Two cases with 58 ms holds after a raise exercise the restart in Streaming. A 52 ms hold ended no timeline, because the 50 ms timer is checked on the 5 ms poll.

Gates on A, at commit 9b2e87a plus this story-file commit:
* `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`: clean.
* The default `pipeline_sim` set: 9 passed and 9 ignored (70 s), including `restart_gap_is_within_the_priming_bound`.
* `cargo test --workspace --locked`: 873 passed, 0 failed and 34 ignored.
* `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS="-D warnings"`: clean.

Not done:
* Acceptance 7 has its local part met; the CI part (both OSes and the `pipeline-sim` job) is left unticked.
* Discovered work is noted rather than filed as a story: d89766 has a pointer note, because its single-underrun records may be the Stalled path.

## [opus-worker] 2026-12-08 14:05 UTC · decision
Gate 2 follow-up (opus-worker): my R4 decision note of 2026-12-08 supersedes the Requirements' description of the restart kind ("reached 50 ms of debt, went to Stalled, restarted its timeline and primed"; R1's term list from §5.5.2 check 4 and §5.4 step 4). That Stalled path counts underrun only (n = 0). The counted kind is a restart in Streaming (the buffered audio plays to the Reset's at, fades, primes to T; §5.3.4, §5.5.3) or a re-buffer from Concealing (§5.5.2). The formula is unchanged; the tone_gap_limit doc comment, GapKind docs and CONTRIBUTING now derive it from those two paths. d89766's 50 ms-of-debt line is marked superseded.

## [fable] 2026-12-08 14:08 UTC · review
Gate 2 round 1 (Fable, fresh reviewer) on PR #148, head a40e0cd: CHANGES REQUIRED, one doc fix. Code, formula and vectors are correct.

Checked:
- **Formula:** matches Gate 1 R1 exactly. With n = 0 the function returns `cause + 30 ms` before T or U are read, so nothing is loosened.
- **`gap_path` edges:** correct.
- **The 22 vectors:** match the raw records field by field, from a re-run of Gate 1's `t3.py`; output is in the orchestrator's scratchpad `g2-7fd335/raw.txt`.
- **R4 deviation:** the worker is right and Gate 1's description of the restart kind was wrong. Per SPEC §5.3.4, §5.5.3 and §5.12 and `plc.rs:1063-1077`, `restarts` counts only a Reset that takes effect in Streaming.
- **d89766 pointer note:** accurate.
- **Local runs:** `server_runtime` passes 37 of 37, and the default `pipeline_sim` set passes 9.

Findings:
1. BLOCKING, fixed by the worker in 67802c7. The `tone_gap_limit` doc derived the priming term from the Stalled path, which counts as n = 0. It now derives it from a restart in Streaming and a re-buffer from Concealing, and says a drained stall-and-Priming path shows as `single` or `chain` with n = 0. The `GapKind` docs and CONTRIBUTING say the same.
2. NON-BLOCKING, filed as a follow-up story. The sim test proves only a loose bound: every case also passes the old limit, and dropping T, U or the n term fails nothing, because each hold's backlog arrives in one burst. `bound_ms` is a second copy of the formula. The evidence for the term is the recorded vectors plus the derivation.
3. NON-BLOCKING, fixed in 67802c7. The counter asserts are now exact for every case.
4. NON-BLOCKING, done.
   - A worker note on this story supersedes the Requirements' restart-kind text.
   - d89766's 50 ms line is marked superseded.
   - The dcf2fb pointer was passed to dcf2fb's running Gate 1.
5. NON-BLOCKING, fixed in 67802c7: `saturating_mul` and `saturating_add`.

## [fable] 2026-12-08 14:09 UTC · review
Gate 2 round 2 (same reviewer) on 67de8b2: APPROVE. Finding 1 fixed; the docs match SPEC §5.3.4, §5.5.2, §5.5.3 and §5.12. Findings 3 and 5 fixed; 4 done; 2 filed as 95a11c. Re-run on A: fmt, clippy, doc clean, server_runtime 37/37, restart_gap with exact asserts passes. Two nits fixed by the orchestrator: the doc's "while the break is not an underrun" (a re-buffer from Concealing counts underrun then rebuffers) is reworded, and the empty Requirements heading skald new leaves is removed from 95a11c, 2117b0 and 98ae83.

## [orchestrator] 2026-12-08 14:16 UTC · decision
CI green on Ubuntu and Windows for c0f94f0 (PR #148): check, clock-sim, pipeline-sim, skeleton on both OSes, deny, ci-ok.
