---
title: "Triage: PR #50 Gate 2 nits (clock ρ-lag docs, reopen fs_out, mutant tests)"
status: "backlog"
rank: 50
tags: ["epic:m1-core", "model:opus", "release:0.1.0", "triage"]
blocked_by: ["070a65"]
created_at: "2026-12-01T21:08:15Z"
updated_at: "2026-12-01T21:08:49Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #50 (a24577, clock core), Fable — code side:

1. `clock.rs` module docs (~25-29, ~1720): `post_block` returns the ρ for the **next** block (PlcCore needs ρ before `block`). Document the one-block lag.
2. `SlotClock::on_device_open()` (~1598) must take `fs_out` (as `RenderDll::on_device_open(fs_out)` does) so ρ and `T_block` follow a reopen at another rate.
3. Tests for surviving mutants: Idle re-phase after a 5 s pause asserts `S` is not fed the pause interval (`last_offer` reset); a Primed block with a skip asserts PI error `e = 0` (post-skip fill); a re-acquire asserts `hold = 0` and `ē` restarted.
4. `sigma_r_formula…` (`tests.rs` ~115) pins a hand-computed value instead of comparing code with itself.
5. After the SPEC follow-up lands: clear `Target` (target_frames, held, fall timer) on an `fs_in` change within a generation, keeping the lock (~1633, ~1648).

## Acceptance

- [ ] Items 1-5 applied with tests; each new test fails against its mutant; checks green
