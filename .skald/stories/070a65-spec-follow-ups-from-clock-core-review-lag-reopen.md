---
title: "SPEC follow-ups from clock core review (ρ lag, reopen, fs_in change, hint rounding)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec2"
created_at: "2026-12-01T21:08:16Z"
updated_at: "2026-12-01T21:11:57Z"
---
## Requirements

SPEC changes from PR #50 (a24577, clock core) Gate 2, Fable:

1. §5.6.4: the burst hint word — either floor to ns (so 128 frames @ 48 kHz reproduces 432) or note the examples use exact rationals and the ns word gives 432 or 433.
2. §5.5 step 7 and §5.6.2 fill: ρ from the PI applies from the **next** block; the PI error uses the post-discard, post-skip read position.
3. §5.6.4: an `fs_in` change within a generation clears `target_frames`, `held` and the fall timer (lock kept).
4. §5.6.2/§5.6.3 device reopen: Streaming slots re-prime (no in-place restart with stale backlog); `fs_out` may change.
5. §5.6.3: a re-acquire restarts the hold and `ē`; target-change state is taken at step 3, freeze at step 7.
6. §5.6.2: a dropped re-phase or re-init start is remembered until applied; least-squares gains need `T > 0`; re-phase of an unseeded DLL drops its pending point.
7. §5.6.2: note that `k2 = K2·Δt` is unbounded after long outages (a shift after a 10–30 s outage can move `r` ~70–200 ppm); decide a bound after aa635f's long-outage TH-15 probe (leave a provisional B.1 row).

## Acceptance

- [ ] Items 1-7 applied; §4.D/§5.4/§5.8 untouched; notes added on aa635f/6e253b where wording changes their contract

## [claude] 2026-12-01 21:11 UTC · decision
Gate 1: Fable-authored follow-up from PR #50 Gate 2; treated as pre-reviewed (PLAN §3).
