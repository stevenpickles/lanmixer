---
title: "Triage: PR #158 Gate 2 nits (d0e2a9)"
status: "backlog"
rank: 480
tags: ["epic:m1-core", "model:sonnet"]
blocked_by: []
created_at: "2026-12-12T20:49:22Z"
updated_at: "2026-12-12T20:49:22Z"
---
## Requirements

Non-blocking findings from Gate 2 of PR #158 (story d0e2a9). Each is small; fix or close with a reason.

* `prelock_backlog_hold_resets_at_the_lock` (clock/tests.rs) probably does not pin the `locked_once && !was_locked` arm of the hold update in `SlotClock::post_block` (clock.rs, around lines 2562-2563: `over = false` in the lock block). Confirm by mutation (delete the arm, or make it fall through to the post-lock `e_f` test, and see whether the test still passes), and strengthen the test so the mutation fails it.
* Bound (d) of the frames-lost cases (clock_sim/prelock_stall.rs, around lines 541-559: the target in the block after the Primed block equals the requesting block's) is close to a tautology by construction, since neither the re-buffer nor `prime_skip` touches the target. Either make it bite (for example, also require no target change over the whole Priming stretch with its own reason), or document it as a guard against a future coupling.
* SPEC §5.6.3 fill bound Limits (3a): "in under 8 s" is loose for a backlog of 10 to about 15 ms plus the arrival sawtooth at 2 ms/s. Give the bound that follows from the numbers, or the measured 20 ms row (about 5.3 s at the clamp).
* Over-long doc lines in clock.rs around lines 1988 and 2337: rewrap them to the file's width.
