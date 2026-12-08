---
title: "Tone gap limit: the priming term follows the server's applied target (from the loaded batch's distribution)"
status: "ready"
rank: 750
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["5286d5", "be2d1b"]
created_at: "2026-12-07T20:30:10Z"
updated_at: "2026-12-08T12:35:30Z"
---
## Requirements

Follow-up of 5286d5, filed at its Gate 1 (Fable, 2026-12-07). **Blocked by 5286d5 (the `STALLS` line's gap fields) and be2d1b (the shared loaded batch). It gets its own Gate 1 at claim time, with the batch's distribution in hand**; that Gate 1 fixes the formula and replaces the acceptance below.

The defect is in the test's limit, as far as the evidence goes: `tone_gap_limit` (`crates/lanmixer/tests/server_runtime.rs`) is the cause's length (50 ms, or the worst monitor overshoot or sender pause if longer) plus a constant 30 ms "to prime again". After an underrun that the sender cannot cover, the stream primes to the **applied target**, which the server raises with its measured burst (SPEC §5.6.4). The target in force at the gap is **not measured** (corrected at 5286d5's Gate 2): the first sample after run 189's gap read `target_ms` 34.42 but `fill_ms` 22.23, and the fill climbed about 2 ms/s to 43.6 only around sample 12, so that stream primed to about 22 ms; the 34 to 44 ms range is the target over the whole log under all-core load, not at the gap. 11a734's run 189 had a 90 ms first gap against the 80 ms limit with one `underrun` and no stall of 20 ms.

R1. From be2d1b's batch, tabulate for every `STALLS tone` line: longest gap, its position, the limit, `target` min and max, `burst` max, the bracketing samples' `target_ms`, `burst_ms`, `fill_ms` and counters (the after-sample's `fill_ms` bounds what the stream primed to; the counter change says which path the gap took) and the mapping error, worst monitor overshoot, worst sender pause, and the `underrun`, `rebuffers` and `restarts` counts. Report the distribution of the longest gap with and without stall evidence, and every run whose longest gap was over 60 ms.
R2. Derive the priming term from SPEC, each part from a specified or server-reported quantity, not fitted to the batch: the block in which the 50 ms debt check runs (§5.5.2 check 4; one render period), the wait for the datagram that takes the restart request (the server's `burst_ms`), the fill to the applied target (`target_ms`, and the burst granularity of its arrival), the aligned start (§5.6.3; one render period), and the test's 10 ms measuring windows. Confirm the path with a deterministic reproduction on the virtual clock or the pipeline simulation (a sender in bursts of U ms, a target of T ms: the gap after an uncovered underrun), so the terms are measured once without the host.
R3. `tone_gap_limit` takes the telemetry-reported target (and burst, if R2 needs it) and returns cause + the derived priming term, never less than today's value for the same inputs. The value on an idle host (target 22 ms, burst 3 ms) is stated in the decision note; if it is above 80 ms, the note says by how much and why.
R4. The limit does not grow with monitor overshoots or sender pauses below `STALL` except through the server-reported `target_ms` and `burst_ms`. `STALL`, `SENDER_STALL`, `DRIVER_STALL`, the gap count rule and the retry rule are unchanged.
R5. If the batch shows gaps that the SPEC terms do not explain (longer than the derived bound with no stall evidence), stop: that is a render-side finding. File it with the lines and leave the limit.

## Acceptance

- [ ] Gate 1 of this story fixes the formula from R1 and R2 and replaces this list
- [ ] `tone_gap_limit_needs_a_stall` extended: today's value for an idle target; run 189's figures pass; a gap 20 ms over the new limit for run 189's figures fails; overshoots below `STALL` alone do not raise it
- [ ] The deterministic reproduction of R2 is a committed test, named in the handoff
- [ ] Every no-evidence longest gap of the batch is within the new limit; the smallest margin is reported
- [ ] `CONTRIBUTING.md` and the test's doc comments state the rule; fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass; CI green on both OSes

## [orchestrator] 2026-12-07 21:24 UTC · decision
From 5286d5's Gate 2 (Fable): two shapes of over-limit gap now exist. Run 189: first sample after the gap fill_ms 22.23 against target_ms 34.42 (the stream did not prime to the raised target). 5286d5's round 3 loaded run (110 ms gap at 130 ms, much heavier load): first sample after the gap (+0.7 s) fill 42.2 ms against target 41.7 ms (it did). The priming term must cover both, and the deterministic reproduction should explain run 189's. The bracket's mapping error is about 50 to 113 ms under load and the telemetry is 1 Hz, so an exact target at the Priming exit must come from the reproduction, not from the STALLS line.

## [orchestrator] 2026-12-08 12:35 UTC · decision
From be2d1b's Gate 2: batch run 207 had a 2423 ms block write in the tone test's own WAV sink with no injection. That is a host file-I/O episode, not a priming-target matter; a gap it causes should be classified apart from the priming term. The be2d1b tone-gap distribution from block 3 (runs 201 to 300) and the regression batch was taken under heavier load than specified (1.6 to 1.9 times slower per run).
