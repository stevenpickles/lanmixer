---
title: "Harden server runtime tests (tone test under load, untested mutants)"
status: "review"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["eaf952"]
assignee: "opus-harden"
created_at: "2026-12-02T14:42:29Z"
updated_at: "2026-12-02T18:18:20Z"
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

1. Tone test: streams until telemetry shows 6 consecutive 1 Hz pairs (`GATE_PAIRS`) in Streaming with no new underrun, rebuffer or reacquire, the same `target_ms`, and the trim within the tracking clamp (500 ppm) and slew (8 ppm/s); 90 s deadline. Judged: the last 3 s before the tone ends.
2. `bind_with_stop_uses_the_callers_signal`, `the_cli_signal_handler_stops_the_server` (before the bind and while running; all OSes). The OS signal itself is still not raised on Windows.
3. `an_out_buffer_overflow_drops_the_connection_at_once` (unit, deterministic, all OSes). The end-to-end flooder test is unchanged.
4. `one_pass_reads_at_most_the_read_cap`, `a_write_without_progress_is_dropped_at_the_send_deadline`, `oversized_datagrams_do_not_throttle_the_loop`.
5. N4 fixed: `CLOSING_CAP` = 64, one more drops the oldest closing connection (`closing_connections_are_capped`). N7 documented in the `control.rs` module docs, not fixed: a peer that sends around the drop turns it into a reset; only a longer wait would help, and decision 9 limits it to 200 ms.

## Tone test: thresholds, old and new (for the human)
Loosened:
- Whole-run pitch: +-1 Hz -> 10 ms phase steps within the 2000 ppm acquisition clamp (+0.001 cycle), at most 4 outside per underrun or rebuffer that telemetry counted (none on a quiet host unless counted). Evidence: acquisition at the clamp is allowed (TH-9); loaded runs sit there for seconds. Also catches what the old one could not: a single dropped frame.
- Loud time: longest run >= 2.0 s of 3 s -> all loud time >= sent - 100 ms - 50 ms per underrun or rebuffer. Stricter on a quiet host. At 32 loops 11-35 ms per underrun was missing (runs with 5 or more underruns).
- New outcome INCONCLUSIVE (passes, printed to stderr past libtest's capture) when the gate is not reached in 90 s AND the host stalled (a 2 ms sleep >= 10 ms late) at least once in every 35 s. 9e8f77 says 20 ms; 10 ms is one WAV block, and quiet hosts showed no overshoot >= 3 ms. Also when ingest counted drops and the worst stall is >= 200 ms (Linux receive buffer cap); never seen.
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
- A loaded host hides never-lock defects: the +0.3 % ratio mutant at 32 busy loops gives INCONCLUSIVE, not FAIL (measured, one run on the 4-pair build). That mutant fails on a quiet host. No unmodified run was inconclusive.
- The gate is inferred, not proven: 1 Hz telemetry has no lock flag. A `locked` field would make it exact.
- "All judged windows loud" and "steady pitch within 500 ppm" had no mutant of their own (the loud-time and trim checks fire first).
- Not run under load: Linux, macOS, debug builds.

## Verification (final source, `--locked`)
fmt, clippy -D warnings, doc -D warnings, `cargo deny check`; `cargo test --workspace` 646 passed, 0 failed in debug and in release; Linux Docker rust:1.100 `cargo test -p lanmixer` 161 passed, 0 failed.

## SPEC gaps (not edited)
1. 4.A.6 lists no cap on closing connections (runtime: 64, oldest dropped).
2. 4.A.3 / shutdown: does not say that a `goodbye` can be lost when a connection is dropped 200 ms into the stop.
For 9e8f77: gate on `target_ms` as well as trim and counters; a trim that looks steady at 1 Hz is not a lock.
