---
title: "Harden server runtime tests (tone test under load, untested mutants)"
status: "done"
rank: 390
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["eaf952"]
assignee: "opus-harden"
released: "0.1.0"
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Follow-ups from PR #74 (0a9415, server runtime) Gate 2 round 2 (Fable). Do before 9e8f77 is judged.

1. Harden `raw_socket_session_writes_the_tone_to_the_wav`: it fails under host load (5/5 with 32 busy loops, 5/8 during a parallel build; 0/17 quiet) because the 3 s run sits inside acquisition. Gate on telemetry (lock / steady delta), count loud time, bound the whole-run pitch by the clamp.
2. Windows: the Ctrl-C-during-bind wiring is untested there (mutants "bind_with_stop ignores the stop" and "run_cli does not pass the stop" survive). Add a Windows-capable test of the StopSignal path, not the OS signal.
3. Flooder test: the "overflow closes gracefully instead of at once" mutant survives; pin it.
4. Test the read cap and the 2 s send deadline (mutants survive today), and that B2 does not throttle the loop (a "count and sleep 1 ms" mutant survives).
5. Cap closing connections at about 64 (N4); final drop after 200 ms can lose the goodbye on Windows (N7) - fix or document.

## Acceptance

- [x] Items 1-5 applied; each named mutant fails; tone test passes under 16 and 32 busy loops (report counts); checks green

## [claude] 2026-12-02 16:42 UTC · decision
Gate 1: Fable-authored (PR #74 Gate 2 round 2); treated as pre-reviewed (PLAN section 3). eaf952 has landed since: the Windows idle-loop bound is back to 20 ms and the receive is untimed, so re-check each item against the merged code.

## [opus-harden] 2026-12-02 18:18 UTC · handoff
Items 1-5 applied. Not pushed. No new dependency, no `unsafe`, no SPEC edit.

## Items against the merged code (after eaf952)
All five still applied: the untimed receive changed none of them. Runtime behaviour changed only for item 5. `run_cli` gained a private seam (`run_cli_with`, the handler installation passed in); same order, same behaviour.

1. Tone test: streams until telemetry shows 5 consecutive 1 Hz pairs (`GATE_PAIRS`) in Streaming with no new underrun, rebuffer or reacquire, the same `target_ms`, the trim within the tracking clamp (500 ppm) and slew (8 ppm/s), and (Gate 2 round 1) full meter RMS: the stream is steady, which does not prove that the loop locked; 90 s deadline. Judged: 3 s that end 1.3 s before the tone does.
2. `bind_with_stop_uses_the_callers_signal`, `the_cli_signal_handler_stops_the_server` (before the bind and while running; all OSes). The OS signal itself is still not raised on Windows.
3. `an_out_buffer_overflow_drops_the_connection_at_once` (unit, deterministic, all OSes). The end-to-end flooder test is unchanged.
4. `one_pass_reads_at_most_the_read_cap`, `a_write_without_progress_is_dropped_at_the_send_deadline`, `oversized_datagrams_do_not_throttle_the_loop`.
5. N4 fixed: `CLOSING_CAP` = 64, one more drops the oldest closing connection (`closing_connections_are_capped`). N7 documented in the `control.rs` module docs, not fixed: a peer that sends around the drop turns it into a reset; only a longer wait would help, and decision 9 limits it to 200 ms.

## Tone test: thresholds, old and new (for the human)
Loosened:
- Whole-run pitch: +-1 Hz -> 10 ms phase steps within the 2000 ppm acquisition clamp (+0.001 cycle), at most 2 outside per underrun or rebuffer that telemetry counted (4 before Gate 2 round 1, which also counted windows with a break in them; now only steps between windows with the tone throughout). Evidence: acquisition at the clamp is allowed (TH-9); loaded runs sit there for seconds. A single dropped frame is caught reliably only in the judged 3 s: outside it, its 0.0208 cycle is inside the 0.0209 limit unless the trim adds to it.
- Loud time: longest run >= 2.0 s of 3 s -> three checks on the whole run (human decision 2026-12-02; they replace 50 ms per break): the tone's span is within 100 ms of the time sent; gaps (runs of 10 ms windows with RMS <= 0.1) <= counted breaks + monitored stalls of 10 ms or more; each gap <= max(50 ms, worst monitored stall) + 30 ms. `loud_ms <= sent + 100` stays.
- A missed gate is retried once, on a fresh server, if the stall monitor saw a 2 ms sleep end at least 20 ms late (the 9e8f77 rule); a second miss fails. No other check is retried or skipped. (Gate 2 round 1; it replaces the INCONCLUSIVE outcome, which no longer exists.)
- Run time: 3 s -> 10-22 s quiet, 34-61 s at 32 busy loops.
Tightened or new: steady pitch +-1 Hz -> +-0.5 Hz (500 ppm) and within 30 ppm of the telemetry trim; phase jumps <= 0.003 cycle in the judged 3 s (one frame is 0.0208); every judged window loud; ingest drops, `pending_overflow`, `render_faults`, `malformed` and `unknown_session` all 0. Level +-0.5 dB unchanged, now on the judged 3 s instead of the whole run.

## Measured: stability (Windows 11, 32 logical CPUs, release, no build running, final source)
| Load | Full binary | Tone test alone | System CPU busy (1 s samples) | Workers alive at the end, CPU/wall |
| :--- | :--- | :--- | :--- | :--- |
| 0 | 20 pass, 0 fail, 0 inconclusive | 20 / 0 / 0 | mean 4-5 % | - |
| 16 | 10 / 0 / 0 | 10 / 0 / 0 | min 52 %, mean 54 % | 16/16, min 0.994 |
| 32 | 10 / 0 / 0 | 10 / 0 / 0 | min 100 %, mean 100 % | 32/32, min 0.927 |
The test before this story, same load tool: 32 loops 1 pass, 4 fail (all the tone test); 16 loops 5/0; 0 loops 3/0.
Margins over those 80 runs: phase jump <= 0.00012 (limit 0.003), pitch minus trim <= 10.7 ppm (30), level 0.000 dB, missing loud time <= 50 % of its allowance, jumps <= 75 % of theirs, 338-1788 stalls per run at 32 loops.

A flaw of my own, found by the first round and fixed: 1 of 20 unloaded full runs FAILED (phase jump 0.0098). The gate (then 4 pairs, no `target_ms` check) had taken a quiet acquisition for a lock: the 1 Hz trims agreed by chance, then the target stepped 22.50 -> 22.75 ms. Not a server defect. Fixed by the `target_ms` check and 6 pairs; nothing was relaxed, and the table is a complete new round (the first round had reached 60 of its 80 runs and was stopped).

## Measured: mutants (Windows, release)
All killed. Tone: ratio +0.3 %; ratio +100 ppm (loop compensates); ratio ignores the trim; WAV block dropped, repeated, or one frame dropped every second; silence after 1 s; silence for 1 s; level -0.9 dB; 10 ms of datagrams dropped every second; datagrams ignored after 1 s; one datagram in 1000 twice; half a frame of ratio glitch per second. Item 2: `bind_with_stop` ignores the stop; `run_cli` does not pass it; the handler does nothing. Item 3: overflow closes gracefully; overflow ignored. Item 4: no read cap; no send deadline; progress does not restart it; the write pass ignores the drop; count and sleep 1 ms. Item 5: no cap; drops the newest; cap off by one.
Which assertion: 0.3 % and "ignores the trim" by the gate deadline with 0 stalls; +100 ppm by pitch against trim on the 4-pair build and by the phase-step clamp on the final one; WAV dropped, repeated and silent by loud time; the single frame by phase steps; the glitch by the phase jump (0.0049-0.0050); net by the ingest counters, except the stopped stream, which fails when the server closes the session. The gate-dependent tone mutants and `bind_with_stop` were run again on the final source; items 2 (rest) to 5 were run before the gate change, which touched none of their code.

## Not covered (known)
- (The INCONCLUSIVE outcome that this list described is gone since Gate 2 round 1; the results above that name it are from before.)
- The gate shows a steady stream, not a lock (a mutant with the lock switch disabled passes on a quiet host): 1 Hz telemetry has no lock flag. A `locked` field would make it exact.
- "All judged windows loud" and "steady pitch within 500 ppm" had no mutant of their own (the loud-time and trim checks fire first).
- Not run under load: Linux, macOS, debug builds.

## Verification (final source, `--locked`)
fmt, clippy -D warnings, doc -D warnings, `cargo deny check`; `cargo test --workspace` 646 passed, 0 failed in debug and in release; Linux Docker rust:1.100 `cargo test -p lanmixer` 161 passed, 0 failed.

## SPEC gaps (not edited)
1. 4.A.6 lists no cap on closing connections (runtime: 64, oldest dropped).
2. 4.A.3 / shutdown: does not say that a `goodbye` can be lost when a connection is dropped 200 ms into the stop.
For 9e8f77: gate on `target_ms` as well as trim and counters; a trim that looks steady at 1 Hz is not a lock.

## [opus-harden] 2026-12-02 19:57 UTC · handoff
Gate 2 round 1 (PR #76): B1 and N1, N2, N4, N7 done; B2 done as specified, but its evidence FAILS. Stopped there, as instructed: the loud-time allowance failed and was not changed. NOT ready for review. Not pushed.

## Done
- B1: INCONCLUSIVE is gone (both paths). Gate miss: one retry on a fresh server if a stall >= 20 ms was seen, else FAIL; second miss FAIL. No functional check is skipped on a miss.
- B2: a phase step counts only between windows with RMS > 0.17; allowance 2 per break (was 4). 0 jumps in every run that reported a count under the 7 s and 20 s patterns on the unmodified server.
- N4: a final sample at least 0.2 s after the tone's end. The end itself is one underrun and is not counted as a break.
- N7: `const` assertion CLOSING_CAP >= 2 x MAX_CLIENTS + MAX_AWAIT_HELLO (stricter than asked: one parked connection per slot too).

## Not asked for (tightens the gate)
First evidence round: 2 of 24 runs under the 7 s pattern failed with "gaps in the steady tone" (9/10, then 13/14). Found from the saved WAV of the second: a sender stall of 50 ms or more ends the timeline (SPEC 5.3.4), and the stream fades out and primes again with no `underrun` or `rebuffers` count, so the gate could not see it (the first one has the same telemetry signature; its WAV was overwritten). The gate now also needs each 1 s meter window to have 99.8 % of the tone's RMS, and the judged 3 s end 1.3 s before the tone does, because a meter reading is one sample late. Not a server defect as far as I can tell; but it means that "breaks" undercounts.

## OPEN: unmodified server, 7 s pattern (30-70 ms, 4 CPUs): 7 pass, 5 FAIL of 12
- Loud time, 4 runs (missing / allowed ms, underruns): 751/750 (13), 692/650 (11), 556/550 (9, in a retry), 704/700 (12). The gaps in the saved WAVs of three of them: 12 to 14 per run, mean 52-58 ms, largest 80-100 ms; the stall is 70 ms plus priming. The 50 ms per break is close to the mean gap, and some gaps are not counted as underruns. Shorter runs stay inside it, so the failure grows with the run time.
- Gate missed twice, 1 run (90 s + 90 s, worst stalls 87 and 102 ms). With the meter condition a stall with a break leaves at most 5 clean pairs in 7 s, so 6 pairs need a phase in which a stall is absorbed.
- Retries used: 2 in 12 runs. Neither run passed (one failed loud time in the retry, one missed the gate again).

Decision needed from the human or the orchestrator: (a) the loud-time allowance (for example 80 ms per break, or a bound from gap lengths instead of a count); (b) GATE_PAIRS (4 covers the judged 3 s with the meter lag; 6 was my safety margin). Neither was changed.

## Evidence on this source (release, Windows, nothing building)
- Frozen-loop mutant: FAILS quiet (1 run; gate miss, worst stall 1.5 ms), under 30 ms per 20 s (1 run; retry used, second miss) and under 15 ms per 30 s (2 runs; retry used, second miss; the injector made 55-66 ms stalls there).
- Frame dropped per second: killed quiet (phase step) and under the 20 s pattern (2 runs: phase step; phase jump). +0.3 % ratio: killed quiet (gate miss, worst stall 2.2 ms) and under the 20 s pattern (1 run, phase steps).
- Unmodified, 20 s pattern: 6 of 6 pass, 0 retries.
- NOT done: 20x quiet, 10x 16 and 10x 32 loops, full binary; release, doc, deny and Linux runs. The earlier table is for 7456237, not for this source. fmt, clippy and the debug workspace tests (646 passed, 0 failed) were run on this source.
- A harness error produced no results: the first `r2/base7.sum` batch never started the test binary (a path quoting mistake in my wrapper).

## [claude] 2026-12-02 20:13 UTC · decision
Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-02), on Fable's design ruling for PR #76. Approved: (1) whole-run pitch: 10 ms phase steps within the clamp, counted only between full-level windows, 2 exceptions per counted underrun or rebuffer; (2) silence: each gap <= max(50 ms, worst monitored stall) + 30 ms, gap count <= counted breaks + monitored stalls of 10 ms or more, WAV span within 100 ms of time sent (replaces 50 ms per break); (3) GATE_PAIRS 5; (4) one retry of a missed gate if a stall of 20 ms or more was seen, then fail; (5) stall target 30-70 ms every 10 s on 4 CPUs, 7 s a stated limit; (6) worst-case run time about 185 s. Cleanups: fix only those that affect correctness or the SPEC's accuracy in 0.1.0, rest to 0.2.0. The S1 probe stays in 0.1.0.

## [opus-harden] 2026-12-02 20:48 UTC · handoff
Gate 2 round 2 (PR #76): the limits of the human decision of 2026-12-02 are implemented, and all the evidence asked for passes. Not pushed.

## Done
- `monitor_stalls` returns the worst overshoot and the count of overshoots of 10 ms or more, and prints those (the stall list, for a failure report). T, L1 and L2 replace 50 ms per break; L2 is checked before L1. `GATE_PAIRS` is 5, with its derivation and the stated limit (about 8 s without a breaking stall in one of two 90 s attempts). The `tone:` line has the gap count, the longest gap and the stall count. No limit was changed after a run.
- The uncounted breaks are story 2161ad (0.2.0). Telemetry was not changed.
- The threshold list in the first handoff is up to date. The statement in the second handoff that the loud-time bound fails is superseded.

## Evidence on the final source (release, Windows, 32 logical CPUs, nothing else building)
| Runs | Pass | Fail | Retries |
| :--- | :--- | :--- | :--- |
| Unmodified, 30-70 ms stalls every 10 s, 4 CPUs | 8 of 8 | 0 | 0 |
| The same every 7 s | 6 of 6 | 0 | 0 |
| Full binary, quiet (mean CPU busy 4 %) | 20 of 20 | 0 | 0 |
| Full binary, 16 busy loops (busy min 52 %, workers alive 16/16, CPU/wall min 0.992) | 5 of 5 | 0 | 0 |
| Full binary, 32 busy loops (busy min 100 %, workers alive 32/32, CPU/wall min 0.878) | 5 of 5 | 0 | 0 |

Mutants, one run each, all killed: silence for 1 s, quiet (L2: 1000 ms, limit 80) and under the 7 s pattern (L2: limit 101); one uncounted 30 ms gap, quiet (L1: 1 gap, 0 underruns, 0 stalls); block dropped every second (T: 13840 for 13999 ms); block repeated (loud time over sent + 100 ms: 17150 for 16997); frame dropped every second (phase step); frozen loop, quiet (gate miss, worst stall 1.1 ms: fails at once) and under the 20 s pattern (retry used, second miss).

`--locked`: fmt, clippy -D warnings, doc -D warnings, `cargo deny`; workspace tests 646 passed, 0 failed, in debug and in release; Linux Docker rust:1.100 `cargo test -p lanmixer` 161 passed, 0 failed. No retry in any of these.

The mutants of items 2 to 5 were run on 7456237. That code has not changed since, except for the const assertion.

## Failures in discarded rounds (all in the second handoff)
Under the 7 s pattern: 1 of 10 and 1 of 14 ("gaps in the steady tone", before the meter condition), then 5 of 12 (4 loud time, 1 gate missed twice). One 10-run batch never started the test binary. Nothing failed in this round.

## Known limits
- At 32 busy loops L1 cannot fail: 551 to 1995 stalls of 10 ms or more per run, against up to 91 gaps. L2 and T still hold there.
- The 7 s pattern passed 6 of 6, but the test needs a clean span of about 8 s by design, so a run may fail there with "not steady twice".
- The mutant runs are single runs, except where the earlier handoffs say otherwise.

## [claude] 2026-12-02 20:59 UTC · decision
Gate 2 round 2 (Fable): APPROVE at b6bab48, no blocking findings. Nits triaged as 5fdf58; SPEC items in 839bba.
