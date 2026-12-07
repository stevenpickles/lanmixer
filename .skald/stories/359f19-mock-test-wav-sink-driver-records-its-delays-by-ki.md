---
title: "Mock test wav_sink_driver_records_its_delays_by_kind failed on Windows CI after a 460 ms host file write"
status: "ready"
rank: 750
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T21:41:11Z"
updated_at: "2026-12-07T21:41:20Z"
---
## Requirements

## Found by

CI run 47924069755 attempt 1 (PR #140, 3148b6, which changes no `lanmixer-audio` code), job `check (windows-latest)`, 2026-12-07 about 21:35 UTC. The failed job was re-run.

## What the log shows

`crates/lanmixer-audio/tests/mock.rs:1332` (`assert!(d.output.duration >= STALL)`) failed. The two records the test prints:

```
DriverDelays { wake: WorstDelay { duration: 586.7µs, at_ns: 385004800 }, callback: WorstDelay { duration: 60.3911ms, at_ns: 445943200 }, output: WorstDelay { duration: 460.391ms, at_ns: 915547700 } }
DriverDelays { wake: WorstDelay { duration: 593.9µs, at_ns: 921969700 }, callback: WorstDelay { duration: 0ns, at_ns: 0 }, output: WorstDelay { duration: 0ns, at_ns: 0 } }
```

The first record (read after block 30) already holds a 460 ms file write by the host, before any injection. After `reset_wav_sink_delays`, `inject_wav_sink_stall(150 ms)` and 30 more blocks, the record has no callback and no output at all, only a wake: as if no block ran or recorded after the reset, although the test's block counter reached 60.

## This story

Find why the record after the reset is empty: whether the driver, catching up after the 460 ms write, ran its blocks before the reset (so the counter reached 60 with no block after `injected_at`), whether the injected stall was consumed, or whether the record or reset races. A 460 ms write on the CI runner is also the kind of host file-I/O episode be2d1b is about; note it there. Do not loosen the assertion without a Gate 1 decision.

## [orchestrator] 2026-12-07 21:41 UTC · decision
Likely cause (a reading, not measured): the 460 ms write ended at 915.5 ms, so about 46 blocks were overdue and the wall driver fired them back to back. The counter can then pass 60 before the test's reset at 921.9 ms; `until(60)` returns at once, the sink stops, and no block runs after the reset, which leaves only the stop-time wake in the record. If so, it is a test flaw: the test should wait for a block count taken after the reset (for example `until(blocks_at_reset + 30)`), not a fixed 60.
