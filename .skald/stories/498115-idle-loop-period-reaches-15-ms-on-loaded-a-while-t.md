---
title: "Idle loop period reaches 15 ms on loaded A while the 2 ms monitor is on time: measure the wake thread"
status: "backlog"
rank: 400
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-07T08:33:37Z"
updated_at: "2026-12-07T08:33:37Z"
---
## Requirements

From story d2a788 (blocker path of its requirement D) and the Gate 2 of PR #120. On machine A with all cores loaded, the idle network loop period reached 15.41 ms (3 of 130 loaded runs more than 8 ms above the 2 ms monitor's mean period, worst +13.3 ms with the monitor's worst overshoot 0.45 ms). The 20 ms check (SPEC §4.D) was missed once before (20.17 ms, about 1 in 250 loaded runs). What slows the loop is not measured: the `lanmixer-wake` thread is the likely place, but it is not instrumented.

1. Server instrument (small `src` change): the `lanmixer-wake` thread counts wakes sent and records its own sleep overshoot (sum and worst) in atomics on `Waker` or `NetStats`. Not a real-time thread, but lock-free and no logging on its loop.
2. The `IDLE` line (crates/lanmixer/tests/server_runtime.rs `check_idle_loop`) adds wakes sent, the wake thread's mean period and worst overshoot, and wake send failures (Gate 2 finding 2: the `wake_send_failures == 0` assert comes after the period asserts, so a period failure never shows it).
3. Gate 2 nits: the failure message ends in a dangling "; " when the monitor saw no stall (finding 3); assert `sleeps > 0` on the watch result in `check_idle_loop` (finding 4).
4. A loaded batch on A (the d2a788 method: 32 busy loops; exclusive use of A) that separates "wake thread late" from "wakes sent but passes missing", with per-run tables.
5. Then a decision note (Gate 1 of the next step) between: elevating the wake thread (reverses D6 of 1655a2), driving the idle tick another way, or making SPEC §4.D's 20 ms sentence conditional on load. Any limit built on evidence must use the 5 ms design value as a constant, not the imported `WAKE_INTERVAL` (a rule using `WAKE_INTERVAL` passed its own 25 ms negative check idle).

Shares the wake counter with 495628's phase record ("wakes sent during the network-stop wait"); coordinate the field so both use one counter. Low priority: no run above 20 ms in 160, no audible effect.

## Acceptance

- [ ] Wake-thread counters exist, lock-free; no-alloc tests pass
- [ ] The `IDLE` line carries wakes sent, wake-thread mean period and worst overshoot, and send failures; the message nits are fixed
- [ ] Loaded A batch (at least 100 filtered runs, exclusive slot) tabulated; the note states which of the two readings holds
- [ ] Decision note on the next step (or a question note for the human if it reverses D6)
- [ ] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace` pass; CI green
