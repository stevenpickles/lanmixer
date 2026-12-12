---
title: "1655a2 follow-ups on A: hardware test that the elevated threads keep their priority; flood with the server on 2 and 4 CPUs (PR #99 Gate 2 nits 3, 6)"
status: "backlog"
rank: 500
tags: ["epic:m2-windows", "hw:win-a", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-12T22:34:18Z"
updated_at: "2026-12-12T22:34:18Z"
---
## Requirements

## Found by

Gate 2 of 1655a2 (PR #99), findings 3 and 6. Split out of 47e5b3 at Gate 1 on 2026-12-12: both need hardware runs on A beyond a short by-name test, and the second is a load test of real-time threads. Not on 0.2.1.

## Requirements

Checked against `dev` 644bb14.

1. **A test that sees a priority guard dropped early.** Three threads elevate themselves through `lanmixer_audio::thread_priority::elevate_current_thread` and must hold the returned guard for their whole loop: the server's network thread (`crates/lanmixer/src/server/runtime.rs:1091`, `let (_priority, outcome) = ...`), the client's sender (`crates/lanmixer/src/client/sender.rs:409`) and the mock capture driver (`crates/lanmixer-audio/src/mock/engine.rs:884`). Written as `let (_, outcome) = ...` the guard drops at once and the thread runs at normal priority, while the reported outcome is still `ok`. No test fails then: the Windows tests accept `Failed`, because a CI runner may have no MMCSS service. Add an `#[ignore]` hardware test (hw:win-a) that starts a server and a mock client in one process, lets them stream for about a second, and reads the priority of the process's own threads from outside those threads (a ToolHelp thread snapshot and `GetThreadPriority`, as `prio.ps1` did for the 1655a2 smoke S2, which found the elevated threads at priority 24). It passes when the network thread, the sender and the mock driver are each above normal priority while they run. No seam on a real-time thread: the test only reads.
2. **Flood under constrained affinity.** The 1655a2 smoke S4 flooded the audio port with one Python sender (100k to 115k junk datagrams/s) on A, which has 32 logical CPUs. The elevated network thread had a core to itself, so the run cannot show whether a flood starves the control and host threads on a 2 to 4 core server (PLAN §6 item 15: defence against resource exhaustion). Repeat S4 with the server process limited to 2 and then 4 logical CPUs (process affinity of the server process only; no machine or device setting changes), against the same build with the network thread at normal priority as the baseline. Record the longest telemetry gap, whether the session is kept, and the underruns in and outside the flood window. If the control or host thread starves, file a bug story with the numbers; do not fix it here.

Gate 1 of this story decides the pass bounds and whether item 2 needs a human present.

## Acceptance

To be written at Gate 1.
