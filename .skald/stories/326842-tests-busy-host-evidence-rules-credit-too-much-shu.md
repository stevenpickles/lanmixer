---
title: "Tests: busy-host evidence rules credit too much (shutdown allowance, gap count, retry evidence)"
status: "ready"
rank: 660
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-07T05:18:46Z"
updated_at: "2026-12-07T05:18:46Z"
---
## Requirements

From the PR #114 (e00bda) Gate 2, 2026-12-07. Re-decide the stall-evidence rules in `crates/lanmixer/tests/common/mod.rs` and `server_runtime.rs` with the measured numbers, so that a busy host does not silently widen what the tests prove about the server.

1. **Shutdown allowance** (`shutdown_limit`, `Overshoots::breaking_sum`): today it is 1 s plus the sum of 2 ms-monitor overshoots of 10 ms or more during the call.
   - On a saturated A, the tone test's monitor recorded 365–1700 overshoots of 10–15 ms per 41 s run. That is up to 0.83 s of allowance in a 1 s window and 1.8 s in a 3 s window, so a shutdown a defect slows to about 2–2.5 s can pass.
   - Gate 1's "chain of waits" argument assumed discrete stalls. These are per-sleep delays, and a few poll or deadline waits cannot accumulate hundreds of them.
   - Options: count only overshoots ≥ `STALL` (20 ms), which would give about 0–41 ms of allowance per 41 s on loaded A; or cap the allowance; or credit at most the waits the stop sequence actually has.
   - In every case, print an uncaptured line (like RETRY) whenever a shutdown of 1 s or more passes on the allowance.
2. **Gap count check** (`gaps.len() <= breaks + stalls + pauses`): it is vacuous under load (thousands of stalls and pauses against 5–22 gaps), and one host event can count in both terms. Count only events ≥ `STALL`, or count clusters.
3. **Retry evidence:** under load, sender pauses ≥ 20 ms (5 of 6 runs) and driver wake overshoots ≥ 20 ms (3 of 6) make a missed tone gate almost always retried.
   - Decide whether the sender kind needs a higher bound.
   - Coordinate with ca92a3 (driver evidence at 100 ms), which should add: rerun e00bda's `neg-c.patch` (gate never opens) at the unmodified 90 s deadline and expect "no host stall" and no retry.
4. Check whether CI runners show monitor overshoots ≥ 10 ms; passing output is captured, so print a one-line summary.

## Acceptance

- [ ] New rules, with unit tests: no allowance and no excuse on a host with no stall ≥ the chosen bound; a measured stall of that size is credited.
- [ ] A shutdown slowed to 2 s by a temporary stop-sequence patch fails on a loaded A (32 busy loops), 3 of 3.
- [ ] 30 loaded runs on A tabulated; any remaining failure is listed with its evidence (495628 stays separate).
- [ ] A shutdown passing on the allowance prints an uncaptured line; CI logs show the per-run overshoot summary.
- [ ] fmt, clippy -D warnings, `cargo test --workspace` pass; CI green.
