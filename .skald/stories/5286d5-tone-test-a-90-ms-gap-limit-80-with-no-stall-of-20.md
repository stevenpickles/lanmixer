---
title: "Tone test: the STALLS line carries the longest gap, the target and the burst (evidence for be2d1b's loaded batch)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:srt-record", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T18:52:06Z"
updated_at: "2026-12-07T20:45:38Z"
---
## Requirements

Rescoped at Gate 1 (Fable, 2026-12-07). This story now adds only the **evidence**: the tone test's uncaptured `STALLS` line carries the longest gap and the quantities that bound it, merged before the shared loaded batch of be2d1b runs. The new limit is the follow-up story 7fd335 filed at this Gate 1, blocked by be2d1b's batch. `tone_gap_limit` is not changed here.

Gate 1's reading of run 189 (from SPEC and the log; the batch is to confirm it). This failure is **not** a file-I/O episode: the WAV driver's worst write was 16.1 ms and nothing reached `STALL`. Every thread was on the loaded host's 16 ms sleep granularity for the whole run (1364 monitor overshoots and 1576 sender pauses of 10 ms or more). The 90 ms gap is the first gap of the tone and telemetry counted one `underrun` for it, no `rebuffers` and no `restarts`. That is the path of SPEC §5.5.2 for an underrun that the sender cannot cover (it sends in real time, so `available - debt` does not grow): Concealing until the debt passes 50 ms (check 4), Stalled, a restart request taken at the next accepted datagram, Priming to the applied target, Streaming. §5.12 counts that as the one `underrun`. Its length is 50 ms of debt, up to one 10 ms block before the check runs, the wait for the next datagram (the sender's burst, 11 to 18 ms here), the fill to the target (`target_ms` 34.4 at that time, against 22 on an idle host, because the server's `burst_ms` rose to 10.7 and later 19.9 ms), the aligned start, and the 10 ms windows the test measures in. `tone_gap_limit` allows "30 ms to prime again", which is below the target the stream had to reach. So the limit's priming term does not follow the target that the server reports; a render-side defect is not indicated. What is missing to set the term is the distribution: passing runs print neither their longest gap nor the target.

R1. **`STALLS` line** (`stalls_line` and `ToneCounts` in `crates/lanmixer/tests/common/mod.rs`, the call in `crates/lanmixer/tests/server_runtime.rs`; the skeleton test's line too if it shares the type). For a tone attempt the line gains, after the counts: `longest gap <n> ms at <t> ms (limit <l> ms)`, where `<t>` is the gap's start from the first loud window and `<l>` is today's `tone_gap_limit` value; `target <min>..<max> ms` and `burst <max> ms` over the attempt's telemetry log (`target_ms`, `burst_ms` of the slot's render part); and the final `underrun`, `rebuffers` and `restarts`. With no gap it prints `longest gap 0 ms`.
R2. The gap assertion's message carries the same figures.
R3. **No behaviour change.** `tone_gap_limit`, `STALL`, `SENDER_STALL`, `DRIVER_STALL`, the gap count rule and the retry rule are unchanged; the line is printed where it is today (before the WAV assertions, uncaptured).
R4. **Docs.** `CONTRIBUTING.md`: the new fields where the `STALLS` line is described. `docs/SPEC.md` is unchanged (test output only; if a SPEC passage lists the line's fields, add them there too).

## Acceptance

- [ ] `stalls_line_carries_the_tone_counts` (or a new unit test beside it) asserts the new fields from fixed values, including the no-gap form
- [ ] One idle run and one run under 32 busy loops of `raw_socket_session_writes_the_tone_to_the_wav` (single test, not a batch): the two `STALLS tone` lines pasted in the handoff, with the fields filled
- [ ] The two injected-stall tests still print their `STALLS inject_300` and `STALLS inject_1500` lines with the fields
- [ ] `git diff dev -- crates/*/src` is empty; `tone_gap_limit` and the constants named in R3 are byte-identical
- [ ] fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass on A; CI green on both OSes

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
