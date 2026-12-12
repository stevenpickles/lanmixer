---
title: "Tone test: a descheduled render callback is not evidence (run 7), and a 216-underrun chain passes because only the longest gap is bounded (run 124)"
status: "ready"
rank: 810
tags: ["epic:m1-foundation", "model:opus"]
blocked_by: []
created_at: "2026-12-09T01:20:46Z"
updated_at: "2026-12-09T01:20:46Z"
---
## Requirements

Split from 10ae96 at its Gate 1 (Fable, 2026-12-08), part (c). Not tagged for 0.2.1 (orchestrator's decision on 10ae96). Two gaps in `crates/lanmixer/tests/server_runtime.rs` and `crates/lanmixer/tests/common/mod.rs`, both shown by the a71b96 loaded batch on A (2026-12-08, `dev` at f0efa7f, 32 busy loops, 300 runs). Test code only; no hardware is needed.

**C1. A render callback that the host descheduled is not evidence.** Run 7 failed with `gate: not steady after 90.0048001s, with no host stall (...): WAV driver: worst wake-up overshoot 13.1 ms ending 10.4 s in, longest render callback 53.3 ms ending 10.8 s in, longest file write 31.8 ms ending 41.3 s in; worst monitor overshoot 7.1413ms; worst sender pause 15.3323ms`. The rule (`common::host_stall` and `evidence_bounds`) counts a monitor overshoot of 20 ms, a sender pause of 50 ms, or a WAV driver sleep overrun or file write of 100 ms, and says on purpose: "The driver's render callback, which is the server's code, is never evidence." All four bad runs of the batch (2, 7, 21, 124) had a longest render callback of about 50 ms (49.1, 53.3, 58.9 and 57.3 ms; the last three implied by the mapping error), against 7 of 67 attempts with a mapping error at 40 ms or more. A healthy callback takes tens of µs (`callback 53.1µs` in the shutdown records), so 50 ms is either the host taking the thread away or a server defect, and wall time alone cannot tell them apart. That is why the rule must not simply add the callback's wall time.

Proposal to check at this story's Gate 1: record the callback's thread CPU time next to its wall time in the mock engine's delay record (`crates/lanmixer-audio/src/mock/engine.rs`, `DriverDelays`; `QueryThreadCycleTime` or `GetThreadTimes` on Windows, `clock_gettime(CLOCK_THREAD_CPUTIME_ID)` elsewhere; mind the 15.6 ms tick of `GetThreadTimes`), and count a callback as host evidence only when its wall time is over a bound and its CPU time is a small part of it (the thread was not running). A callback that was running for 50 ms stays a failure. Decide the bounds from a loaded batch, and decide whether the evidence may excuse a missed gate only, or a gap as well.

**C2. The tone test bounds only the longest gap, so a chain passes.** Run 124 passed with `216 gaps, 217 breaks; longest gap 100 ms ... (limit 145.9 ms); ... underrun 216, rebuffers 2, restarts 0; ... 0 stall events`: the gap count is checked against the counted breaks plus the stall events, and the breaks are the server's own counters, so a server that underruns 216 times excuses its 216 gaps. Run 2 (267 underruns) failed only because its longest gap was not next to a re-buffer.

The batch gives a clean split for a bound on the count. Total `underrun` per tone attempt, 302 attempts: 1 in 235, 2 in 43, 3 in 9, 4 in 9, 5 in 2, 7 in 1 (run 27, 18 stall events), and then 53 (run 21), 216 (run 124) and 267 (run 2), all three with 0 stall events. With 0 stall events the largest count outside those three is 4. Proposal: fail an attempt whose `underrun` exceeds a small constant plus a term per stall event (for example 8 + 2 per event; check it against the be2d1b and e00bda batches too), as a failure with no retry unless the evidence rule finds a host stall. Put the rule in a pure function with unit tests beside `tone_gap_limit` and `gap_kind`, and print the bound in the `STALLS` line.

C2 would have failed runs 2, 21 and 124 whatever the longest gap was. Until 10ae96's chain has a fix or a decision, a C2 failure under load is that defect, not a new one: name 10ae96 in the failure text.

## Acceptance

- [ ] Gate 1 decision at claim time: C1's bounds and what the evidence may excuse; C2's formula; whether C1 and C2 go in one PR
- [ ] C2: a pure function for the underrun bound with unit tests (named in the Gate 1 note), used by `tone_session`; the `STALLS` line prints the bound; the three batch records (53, 216, 267 with 0 stall events) are unit-test rows that fail, and the rows 4 with 0 events and 7 with 18 events pass
- [ ] C1: the delay record carries the callback's CPU time; the evidence text names a descheduled callback; unit tests cover a long running callback (not evidence) and a long descheduled one (evidence)
- [ ] `cargo test --workspace --locked` passes; a loaded batch of at least 100 runs on A (agent-run, `block.sh` style, no human step) shows no new failure kind, with its table in the handoff
