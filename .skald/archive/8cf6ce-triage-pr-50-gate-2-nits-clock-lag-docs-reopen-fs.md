---
title: "Triage: PR #50 Gate 2 nits (clock ρ-lag docs, reopen fs_out, mutant tests)"
status: "done"
rank: 210
tags: ["epic:m1-core", "model:opus", "release:0.1.0", "triage"]
blocked_by: ["070a65"]
assignee: "opus-clockfix"
released: "0.1.0"
created_at: "2026-12-01T21:08:15Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #50 (a24577, clock core), Fable — code side:

1. `clock.rs` module docs (~25-29, ~1720): `post_block` returns the ρ for the **next** block (PlcCore needs ρ before `block`). Document the one-block lag.
2. `SlotClock::on_device_open()` (~1598) must take `fs_out` (as `RenderDll::on_device_open(fs_out)` does) so ρ and `T_block` follow a reopen at another rate.
3. Tests for surviving mutants: Idle re-phase after a 5 s pause asserts `S` is not fed the pause interval (`last_offer` reset); a Primed block with a skip asserts PI error `e = 0` (post-skip fill); a re-acquire asserts `hold = 0` and `ē` restarted.
4. `sigma_r_formula…` (`tests.rs` ~115) pins a hand-computed value instead of comparing code with itself.
5. After the SPEC follow-up lands: clear `Target` (target_frames, held, fall timer) on an `fs_in` change within a generation, keeping the lock (~1633, ~1648).

## Acceptance

- [x] Items 1-5 applied with tests; each new test fails against its mutant; checks green

## [opus-spec2] 2026-12-01 21:18 UTC
From 070a65 (SPEC clock follow-ups), what the code must change. Line numbers are on branch feature/070a65/spec-clock-followups.
1. Hint rounding: no change. SPEC §5.6.4 (lines ~1936 and ~2005-2012) keeps round-to-nearest ns for the hint (as `hint_ns`) and notes that the third worked example gives 433 from the 2,666,667 ns word and 432 from 2,666,666 ns. The existing tests already pin both.
2. Device reopen (§5.6.2 "Device (re)open" / "Streaming slots re-prime" / "Loop restart", lines ~1740-1760; B.1 row). `SlotClock::on_device_open(fs_out)` takes the new `fs_out` (ρ_nom, T_block, W_low and required_frames follow it). It no longer keeps updating in place: set `streamed = false` unconditionally, so the next Start of Streaming is a first one (acquisition, I = δ = 0) whatever the state. The re-prime itself (Streaming/Concealing → Priming, R kept, debt dropped, no `rebuffers` count) is the consumer's job (6e253b), possibly with a PlcCore entry point. `target_frames` stays (pre-lock rule).
3. fs_in change within a generation (§5.6.4, lines ~2048-2058): clear `Target` (target_frames, held, fall) at the first target update whose `fs_in` differs from the `fs_in` of the previous target update. Updates are skipped while Idle, so compare against the rate of the last update, not of the last block. Keep `locked_once`. That block is in Priming, so the rise has no loop effect.
4. ρ lag (§5.5 step 7 and "One-block ρ lag", lines ~1265-1290): document in clock.rs that `post_block` returns the ρ for the next block. Before the first `post_block` the consumer uses ρ_nom. `SlotClock::new` sets `rho = 1.0`; consider ρ_nom, or document that `rho()` is meaningless before the first `post_block`.
5. Nothing else departs. The SPEC now states, as the code already does: the dropped re-phase/re-init latches, LS gains only with T > 0, re-phase of an Empty DLL drops the pending point, seqlock 1+4 attempts keeping the previous snapshot, a non-finite tuple counts as no point, a non-finite fill skips the update, the lock needs a finite d̂, a re-acquire restarts the hold and ē, target-change state at step 3 and freeze at step 7, the fall timer in output frames, and shift plausibility using observed_burst before this datagram.

## [opus-spec2] 2026-12-01 21:29 UTC
From 070a65 Gate 2 round 1 (supersedes the ρ-lag part of my earlier note). Lines refer to post-change docs/SPEC.md on feature/070a65/spec-clock-followups.
- §5.5 "One-block δ lag" (~1276-1305): the lag is on δ, not ρ. A block uses ρ = ρ_nom·(1+δ_prev), with ρ_nom from the fs_in bound at the start of the block and the current fs_out. δ is 0 after a new generation or a reopen.
  - The code must not return or hold a ρ built with the old rates. Today `post_block` builds ρ from the pre-rebind fs_in, so 48→96 kHz plays at half speed in the Priming-exit block.
  - Either refresh `rho` from the current rates in `pre_block` and `on_device_open(fs_out)`, or have the consumer compose ρ from `delta()`.
  - Also reset `delta_used` to 0 in `new_generation` and `on_device_open`. pre_block's fill uses ρ_nom(current)·(1+delta_used).
- §5.6.3 "A rise that re-buffers" (~1884-1893): while a re-buffer fade is latched (B < F; the rise block and later ones, still Streaming, `rebuffered` false), a target change must neither re-acquire nor set a pending re-acquire, and must not count `reacquires`. This needs a code fix, probably a PlcCore getter such as `rebuffer_fade_latched()` passed in PostBlockInput, and a test with B = 48 at 48 kHz.
- §5.6.3 lock criterion (~1846-1849): the SPEC now matches the code. ē restarts from the e of the first update after the change (the same block's).
- §5.6.4 fs_in change (~2086-2097): when the slot has not locked, the pre-lock rule rebuilds the target. That is automatic in `Target::update`.

## [claude] 2026-12-01 21:34 UTC · context
Also (from PR #51 Gate 2 round 2): fix the PiLoop::target_moved comment — ē restarts from the same block's e (SPEC §5.6.3), not 'the next block's'.

## [claude] 2026-12-01 21:38 UTC · decision
Gate 1: Fable-authored follow-up from PR #50/#51 Gate 2; treated as pre-reviewed (PLAN §3).

## [opus-clockfix] 2026-12-01 22:01 UTC · handoff
Done: clock code fixes from PR #50/#51 Gate 2 (requirements 1-5 plus the later notes; δ lag, not ρ lag).

API changes (lanmixer_dsp::clock / plc), for 6e253b and aa635f:
- `PreBlock` gains `pub rho: f64`: the ratio THIS block renders with, ρ_nom(fs_in of this block, current fs_out)·(1+δ_prev). Feed it to `BlockInput::rho`. The consumer no longer carries ρ between blocks.
- `SlotClock::post_block(&PostBlockInput)` now returns `()` (was `-> f64`, the stale next-block ρ). The δ it leaves is the new `SlotClock::delta() -> f64` (fraction; TH-8/TH-9 are judged on it). `delta_ppm()` is unchanged.
- `PostBlockInput` gains `pub rebuffer_fade_latched: bool` = `PlcCore::rebuffer_fade_latched()` read after `PlcCore::block`.
- `SlotClock::rho()` is now the current block's ρ (set by pre_block; ρ_nom with δ = 0 after on_device_open; 1.0 = ρ_nom(fs_out, fs_out) before the first pre_block). Not touched by post_block.
- `SlotClock::on_device_open()` -> `on_device_open(fs_out: u32)`: fs_out, ρ_nom, T_block, W_low and required_frames follow the new rate; PI restarts, not locked, `streamed = false` unconditionally, δ_prev = 0, target kept.
- New `PlcCore::rebuffer_fade_latched() -> bool` (fading_to == Rebuffer).
- New `PlcCore::on_device_open(fs_out: u32)`: F and ρ_nom follow fs_out; Streaming/Concealing -> Priming with R kept (no discard_to), debt and any latched fade dropped, no `rebuffered`; Priming/Stalled/Idle keep state; pending events kept. 6e253b's reopen sequence: `RenderDll::on_device_open(fs)`, then per slot `PlcCore::on_device_open(fs)` and `SlotClock::on_device_open(fs)`, before the first block on the new device.
Internal: `delta_used` reset in new_generation and on_device_open; fs_in change clears Target at the first update whose fs_in differs from the previous UPDATE's (field `target_fs_in`, reset per generation), lock kept; `streaming` field removed; PiLoop::target_moved doc fixed (ē restarts from the same block's e).

Tests (clock/tests.rs, Rig generalised: fs_in, fs_out, b, skip, fade_latched): idle_rephase_does_not_feed_the_pause_to_s, primed_block_errs_at_the_post_skip_position, target_change_restarts_hold_and_reacquire_restarts_the_average, sigma_r_formula_and_infinite_until_three_points (hand-computed 1.036013574663286e-4), latched_rebuffer_fade_has_no_reacquire_effect (B = 48 at 48 kHz), fs_in_rebind_exit_block_uses_the_new_rho_nom (48->96), fs_in_change_clears_the_target_at_the_first_update_at_the_new_rate, device_open_at_a_new_fs_out, device_open_restarts_the_loop_as_first_streaming (rewritten), slot_clock_rho_before_and_at_the_first_block; new_generation test asserts ρ = 1 (δ reset). plc.rs: rebuffer_fade_latched_spans_the_fade_blocks, device_open_reprimes_streaming_and_concealing_with_r_kept. clock_ingest.rs adapted (pre.rho, rebuffer_fade_latched), still under assert_no_alloc.
Mutation check (scripted, each mutant applied then the target test run): 20 mutants all killed, including the old ρ-from-post_block behaviour (exit block got 1.00006 instead of 2.00012), last_offer reset in the Rephased branch, post-skip fill recompute, target_moved in apply_reacquire and pre-lock, hold reset in target_moved, σ_r formula (12->6, no /r), reopen fs_out/δ/streamed, new_generation δ, latched flag, fs_in clear and compare-with-last-update, and the PlcCore entry points.
Equivalent mutant noted: `hold = 0` in PiLoop::reacquire is unobservable (hold is always 0 in tracking); the hold restart is pinned through target_moved instead.

Checks (--locked): fmt, clippy -D warnings, doc -D warnings, test debug + release green. The lanmixer-audio wall_clock_* mock tests flaked under full-workspace parallel load (pass alone and with --test-threads=1); that crate is untouched.

SPEC gaps / notes (SPEC not edited):
- PlcCore::on_device_open takes no R; it relies on floor <= R in Streaming/Concealing (the Concealing re-buffer path clamps floor.min(r) defensively). If 6e253b can reach Streaming with floor > R, add an `r` argument.
- SPEC does not say what happens to a latched fade (watermark, re-buffer or final segment) at a reopen; the code drops it and lets the ordinary Priming discard pending events, which matches "a pending EndOfStream or Reset discards as in Priming".
- Observation, not verified against other stories: PlcCore's Priming always applies pending events; the §5.5.3 "final-segment exit after a re-buffer" does not appear to be implemented in plc.rs.

## [fable] 2026-12-01 22:19 UTC · decision
Gate 2 (Fable): APPROVE. ρ uses current rates on all four paths; latched-fade, fs_in clear and reopen match SPEC; 8 key mutants killed; flaky wall-clock tests not reproduced on head or dev. Non-blocking: 5e4660.
