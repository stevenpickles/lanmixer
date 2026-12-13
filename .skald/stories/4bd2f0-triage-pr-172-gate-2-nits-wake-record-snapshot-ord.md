---
title: "Triage: PR #172 Gate 2 nits (wake record snapshot order, mean_sleep overflow, timer test wait)"
status: "backlog"
rank: 560
tags: ["epic:m1-foundation", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-13T05:04:51Z"
updated_at: "2026-12-13T05:04:51Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #172 (498115, wake-thread timing record).

1. `crates/lanmixer/src/server/runtime/net.rs`, `WakeRecord::record` / `read`: reads are not one snapshot. `record` bumps `sleeps` before `slept_ns` and `read` loads `sleeps` first, so a read between the two drops one sleep's time from the mean (the `mean_sleep >= WAKE_DESIGN` assert has about 26 µs of margin over 190 sleeps). Add `slept_ns` before `sleeps` in `record` (with the matching read order), or document the accepted race at the assert. Same for the "within 2" assert in `check_idle_loop` (`tests/server_runtime.rs`): document that a 10 ms preemption between the `wakes_sent` and `wake_timer` loads can break it.
2. `WakeStats::mean_sleep` returns `None` once `sleeps` exceeds `u32::MAX` (about 248 days), and the `server stopped` line then logs `0ns`. Divide in u128 nanoseconds.
3. `the_wake_timer_records_its_sleeps`: replace the fixed 60 ms wait with a wait for `sleeps >= 1` under a deadline; drop or strengthen the near-vacuous `worst_overshoot <= slept`.

## Acceptance

- [ ] `record`/`read` order fixed or the race documented at both asserts
- [ ] `mean_sleep` correct past `u32::MAX` sleeps, with a unit test
- [ ] The timer test waits on a condition with a deadline
- [ ] fmt, clippy -D warnings, test, doc -D warnings pass; CI green
