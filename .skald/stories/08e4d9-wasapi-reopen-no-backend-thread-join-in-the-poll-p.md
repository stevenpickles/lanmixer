---
title: "WASAPI reopen: no backend-thread join in the poll path; cap the abandoned open threads (PR #97 Gate 2 nits 1, 2)"
status: "backlog"
rank: 490
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "triage"]
blocked_by: []
created_at: "2026-12-12T22:34:18Z"
updated_at: "2026-12-12T22:34:18Z"
---
## Requirements

## Found by

Gate 2 of 06af49 (PR #97), findings 1 and 2. Split out of e28dc3 at Gate 1 on 2026-12-12: both change how the server's WASAPI reopen path treats its backend threads, which is device behaviour that only a sick or hung audio service shows. Not on 0.2.1.

## Requirements

Checked against `dev` 644bb14.

1. **Poll-path join.** `crates/lanmixer-audio/src/win_playback.rs` `PendingOpen::resolve` (lines 350-389) joins the backend thread on the `Ok(Err(e))` arm (line 369) and on the `Disconnected` arm (line 385). `resolve` is reached from `PendingOpen::poll`, which the server's host loop calls once per 10 ms service pass (SPEC §6.1: "An attempt does not pause the 10 ms service loop"). The thread has reported its error but still releases its COM objects and runs `CoUninitialize`; if that is slow, the service loop waits. Join only when `resolve` is reached from `wait()`; from `poll` drop the `JoinHandle` (the thread ends by itself).
2. **Abandoned-thread cap.** An attempt that times out after `OPEN_TIMEOUT` (10 s) leaves its thread detached and the next attempt starts 1 s later, so a hung audio service accumulates about 6 threads a minute without bound (accepted at Gate 1 of 06af49 as unchanged behaviour). Count the backend threads that were abandoned and have not ended (an `Arc<AtomicUsize>` that the thread decrements when it returns is enough), and begin no new attempt while the count is at a small cap (proposal: 4). Log the refusal by the `ReopenLog` rule. SPEC §6.1 gets one sentence for the cap; Appendix B.1 gets the number as PROVISIONAL.

Gate 1 of this story decides the cap, where the count lives (`lanmixer-audio` or the server's host loop) and what the server's `DeviceFactory` stubs need to show both in CI without hardware.

## Acceptance

To be written at Gate 1. At least: a CI test in which a stub attempt that never finishes is abandoned `cap` times and no further attempt begins until one of them ends; a CI test that `poll` returns an error without waiting for a backend thread that is slow to end; the hardware part (if any) named as a separate step on A.
