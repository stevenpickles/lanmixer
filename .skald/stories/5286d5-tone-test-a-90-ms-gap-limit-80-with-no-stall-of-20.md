---
title: "Tone test: the STALLS line carries the longest gap, the target and the burst (evidence for be2d1b's loaded batch)"
status: "done"
rank: 270
tags: ["epic:m1-foundation", "lane:srt-record", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T18:52:06Z"
updated_at: "2026-12-07T21:31:31Z"
---
## Requirements

Rescoped at Gate 1 (Fable, 2026-12-07). This story now adds only the **evidence**: the tone test's uncaptured `STALLS` line carries the longest gap and the quantities that bound it, merged before the shared loaded batch of be2d1b runs. The new limit is the follow-up story 7fd335 filed at this Gate 1, blocked by be2d1b's batch. `tone_gap_limit` is not changed here.

Gate 1's reading of run 189 (from SPEC and the log; the batch is to confirm it). This failure is **not** a file-I/O episode: the WAV driver's worst write was 16.1 ms and nothing reached `STALL`. Every thread was on the loaded host's 16 ms sleep granularity for the whole run (1364 monitor overshoots and 1576 sender pauses of 10 ms or more). The 90 ms gap is the first gap of the tone and telemetry counted one `underrun` for it, no `rebuffers` and no `restarts`. That is the path of SPEC §5.5.2 for an underrun that the sender cannot cover (it sends in real time, so `available - debt` does not grow): Concealing until the debt passes 50 ms (check 4), Stalled, a restart request taken at the next accepted datagram, Priming to the applied target, Streaming. §5.12 counts that as the one `underrun`. Its length is 50 ms of debt, up to one 10 ms block before the check runs, the wait for the next datagram (the sender's burst, 11 to 18 ms here), the fill to the target (`target_ms` 34.4 at that time, against 22 on an idle host, because the server's `burst_ms` rose to 10.7 and later 19.9 ms), the aligned start, and the 10 ms windows the test measures in. `tone_gap_limit` allows "30 ms to prime again", which is below the target the stream had to reach. So the limit's priming term does not follow the target that the server reports; a render-side defect is not indicated. What is missing to set the term is the distribution: passing runs print neither their longest gap nor the target.

R1. **`STALLS` line** (`stalls_line` and `ToneCounts` in `crates/lanmixer/tests/common/mod.rs`, the call in `crates/lanmixer/tests/server_runtime.rs`; the skeleton test's line too if it shares the type). For a tone attempt the line gains, after the counts: `longest gap <n> ms at <t> ms (limit <l> ms)`, where `<t>` is the gap's start from the first loud window and `<l>` is today's `tone_gap_limit` value; `target <min>..<max> ms` and `burst <max> ms` over the attempt's telemetry log (`target_ms`, `burst_ms` of the slot's render part); and the final `underrun`, `rebuffers` and `restarts`. With no gap it prints `longest gap 0 ms`.
R2. The gap assertion's message carries the same figures.
R3. **No behaviour change.** `tone_gap_limit`, `STALL`, `SENDER_STALL`, `DRIVER_STALL`, the gap count rule and the retry rule are unchanged; the line is printed where it is today (before the WAV assertions, uncaptured).
R4. **Docs.** `CONTRIBUTING.md`: the new fields where the `STALLS` line is described. `docs/SPEC.md` is unchanged (test output only; if a SPEC passage lists the line's fields, add them there too).

## Acceptance

- [x] `stalls_line_carries_the_tone_counts` (or a new unit test beside it) asserts the new fields from fixed values, including the no-gap form
- [x] One idle run and one run under 32 busy loops of `raw_socket_session_writes_the_tone_to_the_wav` (single test, not a batch): the two `STALLS tone` lines pasted in the handoff, with the fields filled
- [x] The two injected-stall tests still print their `STALLS inject_300` and `STALLS inject_1500` lines with the fields
- [x] `git diff dev -- crates/*/src` is empty; `tone_gap_limit` and the constants named in R3 are byte-identical
- [x] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

## Background (from the filing, 2026-12-07)

### Found by

Story afbe54 (worker opus-worker), from the 11a734 (Shutdown device stop (WAV sink stop) takes 1.1 s at times: split driver join from finalize) 250-run loaded batch on A (32 busy loops, debug): one failure in 250 of `raw_socket_session_writes_the_tone_to_the_wav` at the gap-limit check, not the after-tone ingest check that afbe54 (Tone test fails its after-tone ingest check after a 0.6 s render stall under all-core load) covers. Log: session scratchpad `batch11a734/run-189.log` (it may be gone later, so the figures are here).

### What the log shows

* Panic: "a gap of 90 ms (limit 80ms) in [90, 10, 10, 10, 10, 10, 10], worst host stall 16.3214ms, worst sender pause 17.8262ms".
* STALLS line: monitor 1364 overshoots >= 10 ms, 0 >= 20 ms, worst 16.3 ms; sender 1576 pauses >= 10 ms, 0 >= 20 ms, worst 17.8 ms; WAV driver worst wake 16.4 ms, worst write 16.1 ms; 0 stall events, 7 gaps, 7 breaks.
* Ingest counters all 0; the after-tone check passed. Underruns were counted (telemetry showed underrun=1 in the first sample, 6 in the second and 7 from the third on, delta_ppm at the -2000 clamp, `target_ms` 34.42, 40.71, 41.58 and later 43.60, `burst_ms` 10.67, 16.96, 17.83 and later 19.87; `rebuffers`, `restarts` and `timeline_reset` stayed 0).
* So the host's per-sleep delay was about 16 ms throughout (below `STALL`), no evidence of any kind existed, and the gap count held (7 gaps, 7 breaks); only one gap was 10 ms over `tone_gap_limit` (80 ms with no stall).
* For comparison, idle runs of afbe54 on A show `target_ms` 22.0 to 22.5 and `burst_ms` 2.7 to 3.9.

### Original question for Gate 1

Whether a gap after a counted underrun (not a sender stall) can legitimately exceed 50 + 30 ms when the per-sleep delay is ~16 ms on every thread (render priming plus the sender's late catch-up), and if so what measured quantity should bound it; or whether this is a render-side issue. Do not loosen `tone_gap_limit` without a decision. Test code only unless Gate 1 finds otherwise.

## [fable] 2026-12-07 20:30 UTC · decision
Gate 1 (Fable): APPROVE after rescope. Decisions:

1. Not a file-I/O episode. Run 189's worst file write was 16.1 ms and no thread reached `STALL`; the host was on its 16 ms sleep granularity for the whole run. It is linked to be2d1b and 3148b6 only by the load, not by their cause.
2. It still shares be2d1b's batch and gets no batch of its own: the batch runs the tone test in every run, so 300 to 600 loaded runs give the distribution of the longest gap for nothing, provided the line prints it. On `dev` a passing run prints neither its longest gap nor the target, so 310 loaded runs so far gave one data point.
3. Answer to the filed question, from SPEC §5.5.2 and §5.12 and the log (to be confirmed by the batch, so it is stated in the body as a reading): yes, such a gap can exceed 80 ms without a stall and without a render defect. An underrun that the real-time sender cannot cover runs to 50 ms of debt, Stalled, a restart at the next datagram, and Priming to the applied target; the target was 34 to 44 ms on the loaded host (22 idle), and the limit's "30 ms to prime" does not follow it.
4. Split. This story is the line only (test code, one PR, no load batch). The limit's new priming term is the follow-up story 7fd335, blocked by be2d1b and by this one, with its own Gate 1 on the distribution. `tone_gap_limit` is not loosened here.
5. Blockers: be2d1b is blocked by this story. Lane changed from `a-load` to `srt-record` (shared with 3148b6).
6. Rejected: setting the new limit now from the one failing run. Any constant that makes 90 ms pass would be fitted to one point.

## [opus-worker] 2026-12-07 20:57 UTC · handoff
Handoff (opus-worker).

Files changed:
* `crates/lanmixer/tests/common/mod.rs`: `ToneCounts` gains `longest` (length, start after the first loud window, ms), `limit`, `target` (min and max `target_ms`, max `burst_ms` over the attempt's telemetry log; `None` without a render part) and `counters` (final `underrun`, `rebuffers`, `restarts`); `ToneCounts::gap_text` formats them; `stalls_line` appends it after the counts.
* `crates/lanmixer/tests/server_runtime.rs`: `tone_session` computes the start of the longest gap and the target/burst range, computes `limit` before the line (same `tone_gap_limit(worst, pause)` call, moved up), fills the new fields; the gap assertion's message ends with `gap_text()`. `stalls_line_carries_the_tone_counts` asserts the full form and the no-gap / no-render-sample form from fixed values.
* `CONTRIBUTING.md`: the `STALLS` line and its fields described in the `server_runtime` paragraph (no passage described it before). `docs/SPEC.md` unchanged (no passage lists the line's fields).

No-gap form: `longest gap 0 ms (limit 80 ms)` (no "at"). The final counters include the tone's end (underrun 1 on an idle run).

Results on A (debug):
* Idle single run of `raw_socket_session_writes_the_tone_to_the_wav`:
  `STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 1.0 ms; sender 0 >= 10ms, 0 >= 20ms, worst 1.0 ms; WAV driver worst wake 1.4 ms, worst write 1.2 ms; 0 stall events, 0 gaps, 0 breaks; longest gap 0 ms (limit 80 ms); target 22.5..22.5 ms, burst 3.0 ms; underrun 1, rebuffers 0, restarts 0`
* Loaded single run, 32 busy loops (a reviewer's ordinary tests may also have been running), passed in 41.9 s:
  `STALLS tone: monitor 698 >= 10ms, 1 >= 20ms, worst 22.3 ms; sender 664 >= 10ms, 0 >= 20ms, worst 18.4 ms; WAV driver worst wake 20.1 ms, worst write 14.4 ms; 1 stall events, 11 gaps, 11 breaks; longest gap 10 ms at 130 ms (limit 80 ms); target 44.1..44.1 ms, burst 20.4 ms; underrun 12, rebuffers 0, restarts 0`
  (gaps [10 x 11]). All 32 loops stopped afterwards.
* Injected-stall tests (workspace run):
  `STALLS inject_300: ...; 0 stall events, 0 gaps, 0 breaks; longest gap 0 ms (limit 80 ms); target 22.5..22.5 ms, burst 2.7 ms; underrun 1, rebuffers 0, restarts 0`
  `STALLS inject_1500: ...; 0 stall events, 1 gaps, 1 breaks; longest gap 500 ms at 2190 ms (limit 80 ms); target 22.0..22.0 ms, burst 2.7 ms; underrun 1, rebuffers 0, restarts 1`
* `git diff origin/dev -- 'crates/*/src'` empty; `tone_gap_limit`, `STALL`, `SENDER_STALL`, `DRIVER_STALL`, `BREAKING_STALL`, the gap count and the retry rule untouched.
* fmt --check, clippy --all-targets -D warnings, doc -D warnings, `cargo test --workspace --locked` all pass on A (origin/dev merged). CI not run yet (item 5 left unticked).

## [fable] 2026-12-07 21:01 UTC · review
Gate 2 round 1 (Fable), PR #141 at de13ef7: CHANGES REQUIRED (a gap in the Gate 1 requirement, not a worker error).

Checked: scope (two test files, CONTRIBUTING, story files; nothing under `crates/*/src`; `tone_gap_limit`, the stall constants, gap count and retry rules untouched); `stalls_line_carries_the_tone_counts`, `tone_gap_limit_needs_a_stall` and an idle tone run pass; the gap position arithmetic is right; the loaded log matches the handoff.

1. BLOCKING: `target <min>..<max>` over the log does not give the target the stream primed to at the longest gap. Run 189: the 90 ms gap precedes the first 1 Hz sample (already underrun=1), which reads fill_ms=22.23 target_ms=34.42 burst_ms=10.67; the fill climbs about 2 ms/s to 43.6 by about sample 12. The stream primed to about 22 ms; 34.4 is the target after the rise. The new line would print `target 34.4..43.6`. The loaded single run has the same shape. A priming term built on the max would accept run 189 with about 20 ms to spare for a reason the log contradicts. Fix: print the render samples bracketing the longest gap (last before, or none; first after) with target, burst, fill and the counters; state the gap-to-telemetry clock mapping.
2. The final `underrun` includes the tone's end; say so in CONTRIBUTING and the `counters` doc.
3. `(limit N ms)` truncates; print one decimal.
4. 7fd335's Requirements state the primed target as 22 / 34-44 ms; it is unmeasured, and the fill after the gap was about 22 ms.

## [opus-worker] 2026-12-07 21:12 UTC · handoff
Gate 2 round 1 fixes (opus-worker).

1. Bracket of the longest gap. `ToneCounts::bracket` holds the last render sample before the gap and the first after it (each `None` where there is none) and the mapping error; the line prints `; before the gap [target T ms, burst B ms, fill F ms, underrun U, rebuffers R, restarts S], after it [...] (mapping error E ms)`, `none` for a missing sample, `fill none` without a fill, and `; no bracket (no stop record)` for a gap without the sink's stop record. Nothing is printed without a gap. Samples come from the attempt's log plus the sample read after the tone.
   Mapping (WAV time to the telemetry clock `at_ns`, both `monotonic_ns`): WAV window i is the driver's block i (480 frames each, from frame 0). The wall-clock driver's schedule does not accumulate lateness, so block i was due (blocks - 1 - i) x 10 ms before the last block was due, and the sink's stop record (`wav_sink_stop_delays`, `last_block.start_ns`) stamps the last block. Gap start = due(first silent window), gap end = due(first loud window after it); before = last sample with `at_ns` < start, after = first with `at_ns` >= end. Error: the estimate is late by the last block's lateness and early by the gap block's; each is at most about the driver's worst wake plus its longest callback and write (stop record's `driver`), which is the printed bound (about 1 to 3 ms idle; it includes an injected stall, e.g. 1502.9 ms for inject_1500). The 10 ms window granularity comes on top.
2. `ToneCounts::counters` doc and CONTRIBUTING say the final counters include the underrun at the tone's end.
3. The limit prints with one decimal (`limit 80.0 ms`).
4. 7fd335 Requirements: the target at the gap is stated as unmeasured; run 189's after-gap fill was 22.23 ms (target_ms 34.42), so it primed to about 22 ms; 34 to 44 ms is the whole-log target. R1's tabulation list gains the bracket fields.

Unit test `stalls_line_carries_the_tone_counts`: run 189 shape (no sample before, after = target 34.42/burst 10.67/fill 22.23/underrun 1), both samples with one fill `None`, a gap without a stop record, and the no-gap form.

Results on A after merging origin/dev (no conflicts): fmt, clippy -D warnings, doc -D warnings pass; `cargo test --workspace --locked` passes (41 result lines, 0 failed).
* Idle single run: `STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 1.1 ms; sender 0 >= 10ms, 0 >= 20ms, worst 2.2 ms; WAV driver worst wake 2.3 ms, worst write 0.2 ms; 0 stall events, 0 gaps, 0 breaks; longest gap 0 ms (limit 80.0 ms); target 22.5..23.0 ms, burst 4.4 ms; underrun 1, rebuffers 0, restarts 0`
* inject_1500 (workspace run), the bracket in use: `...; longest gap 500 ms at 2180 ms (limit 80.0 ms); target 22.5..22.5 ms, burst 2.8 ms; underrun 1, rebuffers 0, restarts 1; before the gap [target 22.5 ms, burst 2.6 ms, fill 22.6 ms, underrun 0, rebuffers 0, restarts 0], after it [target 22.5 ms, burst 2.8 ms, fill 22.5 ms, underrun 0, rebuffers 0, restarts 1] (mapping error 1502.9 ms)`. The restarts change 0 to 1 across the bracket (timeline-end path).
No loaded run this round. CI item 5 stays unticked.

## [opus-worker] 2026-12-07 21:22 UTC · handoff
Gate 2 round 2 fixes (opus-worker).

1. The bracket respects its own error: before = last sample with `at_ns < from - error`, after = first with `at_ns >= to + error`. Each bracket sample prints its time from the gap's start (before) or end (after), e.g. `[-1.2 s, ...]`, `[+0.4 s, ...]`.
2. Each bracket sample prints its stream state (`Streaming`, `Stalled`, ... or `gate off`), and the sample read after the tone is marked `after the tone` (new `GapSample { render, offset_s, post_tone }` in `tests/common/mod.rs`).
3. The error now includes the 10 ms level window in code (`wake + callback + write + 10 ms`), which is also the bracket's margin. CONTRIBUTING and the code comment say it approximately bounds the mapping (consecutive overrunning blocks or the unrecorded lock wait can exceed it).
4. Unit test `stalls_line_carries_the_tone_counts` updated: offsets, state, `gate off`, the `after the tone` marker, plus the existing no-stop-record and no-gap forms.

Checks on A after `git merge origin/dev` (already up to date at 93d8831): fmt, clippy -D warnings (after `cargo clean -p lanmixer`, so a real check), doc -D warnings, `cargo test --workspace --locked` (41 result lines, 0 failed) pass.
* inject_1500 now: `...; before the gap none, after it [+2.3 s, after the tone, Stalled, target 22.5 ms, burst 2.9 ms, fill 988.2 ms, underrun 1, rebuffers 0, restarts 1] (mapping error 1513.8 ms)`. The injected 1.5 s write is in the driver record, so the error is 1.5 s and pushes the bracket out to the post-tone sample, which is marked.

Loaded single run (32 busy loops, debug, round 2), FAILED at the gap-limit check, the same class as run 189 (7fd335), not caused by this change (no limit or rule changed). The host was far more loaded than in round 1 (1267 monitor overshoots >= 20 ms against 1), so there may have been other load on A:
`STALLS tone: monitor 2721 >= 10ms, 1267 >= 20ms, worst 34.8 ms; sender 2677 >= 10ms, 1251 >= 20ms, worst 34.9 ms; WAV driver worst wake 37.9 ms, worst write 30.4 ms; 1273 stall events, 4 gaps, 4 breaks; longest gap 110 ms at 130 ms (limit 80.0 ms); target 41.7..60.6 ms, burst 36.8 ms; underrun 5, rebuffers 0, restarts 0; before the gap none, after it [+0.7 s, Streaming, target 41.7 ms, burst 17.9 ms, fill 42.2 ms, underrun 3, rebuffers 0, restarts 0] (mapping error 112.8 ms)`
Panic: `a gap of 110 ms (limit 80ms) in [10, 60, 110, 10], worst host stall 34.8386ms, worst sender pause 34.8566ms; <same figures>`. Gaps 10, 60, 110, 10 ms; the first sample after the gap already had underrun 3 (three underruns before it), fill 42.2 ms against target 41.7 ms. Unlike run 189, the fill after the gap was at the target here, about 42 ms, so this gap fits the "prime to a raised target" reading. The mapping error (112.8 ms, the loaded driver's wake 37.9 + write 30.4 + callback + 10 ms) is about the gap's own size, so the bracket is coarse under this load. Second data point for 7fd335. Log kept at scratchpad/load5286d5/loaded-round2.log. All 32 busy loops stopped (none left). Not retried.
Round 1's loaded run passed (longest gap 10 ms). CI item 5 stays unticked.

## [fable] 2026-12-07 21:24 UTC · review
Gate 2 rounds 2 and 3 (Fable), PR #141.

Round 2 (head c237ea8): CHANGES REQUIRED. Round 1 resolved, mapping judged sound (the wall driver stamps actual wake times and its schedule does not accumulate lateness), but the bracket ignored its own mapping error, so a sample within the error of a gap edge could land on the wrong side. Non-blocking: the after-sample could be the post-tone sample; CONTRIBUTING overstated the bound; the bracket had never printed under load.

Round 3 (head c274092): APPROVE, conditional on CI. The bracket keeps the error as its margin; each sample prints its offset, state and an `after the tone` mark; the docs call the bound approximate. The required loaded single run failed the gap limit (110 ms against 80.0 ms, underrun only, worst overshoot 34.8 ms) under a much heavier host load than run 189 (1267 monitor overshoots of 20 ms or more, against 0); it is the 7fd335 class, not caused by this diff, and acceptable evidence for item 2, which asks for the line, not a pass. Its bracket: before none, after [+0.7 s, Streaming, target 41.7 ms, fill 42.2 ms]. A 112.8 ms mapping error under that load only widens the margin; the real coarseness is the 1 Hz telemetry.

Non-blocking notes: `inject_1500` now brackets with before none and the post-tone sample (honestly marked); the round 1 loaded log was overwritten (its line survives in the handoff and PR body); find what else loaded A before be2d1b's batch.

## [orchestrator] 2026-12-07 21:31 UTC · review
CI at 3712970 (run 47922497140): green on Ubuntu and Windows, all jobs. `STALLS tone` lines carry the new fields (both idle: 0 gaps, longest gap 0 ms (limit 80.0 ms), target 22.0..22.0 ms).
