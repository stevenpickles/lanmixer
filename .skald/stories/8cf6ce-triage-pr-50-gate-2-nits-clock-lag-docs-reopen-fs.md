---
title: "Triage: PR #50 Gate 2 nits (clock ρ-lag docs, reopen fs_out, mutant tests)"
status: "backlog"
rank: 50
tags: ["epic:m1-core", "model:opus", "release:0.1.0", "triage"]
blocked_by: ["070a65"]
created_at: "2026-12-01T21:08:15Z"
updated_at: "2026-12-01T21:18:39Z"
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

## [opus-spec2] 2026-12-01 21:18 UTC
From 070a65 (SPEC clock follow-ups), what the code must change. Line numbers are on branch feature/070a65/spec-clock-followups.
1. Hint rounding: no change. SPEC §5.6.4 (lines ~1936 and ~2005-2012) keeps round-to-nearest ns for the hint (as `hint_ns`) and notes that the third worked example gives 433 from the 2,666,667 ns word and 432 from 2,666,666 ns. The existing tests already pin both.
2. Device reopen (§5.6.2 "Device (re)open" / "Streaming slots re-prime" / "Loop restart", lines ~1740-1760; B.1 row). `SlotClock::on_device_open(fs_out)` takes the new `fs_out` (ρ_nom, T_block, W_low and required_frames follow it). It no longer keeps updating in place: set `streamed = false` unconditionally, so the next Start of Streaming is a first one (acquisition, I = δ = 0) whatever the state. The re-prime itself (Streaming/Concealing → Priming, R kept, debt dropped, no `rebuffers` count) is the consumer's job (6e253b), possibly with a PlcCore entry point. `target_frames` stays (pre-lock rule).
3. fs_in change within a generation (§5.6.4, lines ~2048-2058): clear `Target` (target_frames, held, fall) at the first target update whose `fs_in` differs from the `fs_in` of the previous target update. Updates are skipped while Idle, so compare against the rate of the last update, not of the last block. Keep `locked_once`. That block is in Priming, so the rise has no loop effect.
4. ρ lag (§5.5 step 7 and "One-block ρ lag", lines ~1265-1290): document in clock.rs that `post_block` returns the ρ for the next block. Before the first `post_block` the consumer uses ρ_nom. `SlotClock::new` sets `rho = 1.0`; consider ρ_nom, or document that `rho()` is meaningless before the first `post_block`.
5. Nothing else departs. The SPEC now states, as the code already does: the dropped re-phase/re-init latches, LS gains only with T > 0, re-phase of an Empty DLL drops the pending point, seqlock 1+4 attempts keeping the previous snapshot, a non-finite tuple counts as no point, a non-finite fill skips the update, the lock needs a finite d̂, a re-acquire restarts the hold and ē, target-change state at step 3 and freeze at step 7, the fall timer in output frames, and shift plausibility using observed_burst before this datagram.
