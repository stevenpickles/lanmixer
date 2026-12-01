---
title: "SPEC follow-ups from clock core review (ρ lag, reopen, fs_in change, hint rounding)"
status: "review"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec2"
created_at: "2026-12-01T21:08:16Z"
updated_at: "2026-12-01T21:19:04Z"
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

- [x] Items 1-7 applied; §4.D/§5.4/§5.8 untouched; notes added on aa635f/6e253b where wording changes their contract

## [claude] 2026-12-01 21:11 UTC · decision
Gate 1: Fable-authored follow-up from PR #50 Gate 2; treated as pre-reviewed (PLAN §3).

## [opus-spec2] 2026-12-01 21:19 UTC · handoff
SPEC-only. docs/SPEC.md and story notes only. §4.D, §5.4 and §5.8 are untouched (`git diff` hunks are at 1091 (§5.3.4) and from 1265 on). TH IDs and headings are unchanged. Line numbers below are post-change.

Requirements 1-7
1. Hint rounding (§5.6.4 ~1934-1946, note under the worked examples ~2005-2012). I kept round-to-nearest ns, which is what `hint_ns` merged with. The note says the exact-rational example gives 432, and the 2,666,667 ns word gives plan 353, burst 129, required 433 (9.02 ms). 2,666,666 ns gives 432, and the 10 ms-latency row is 480 either way. No code change; the tests already pin both.
2. ρ lag and PI error position (§5.5 step 7 ~1265-1273; new "One-block ρ lag" ~1276-1285; §5.6.2 Fill ~1771-1775; §5.6.3 Start of Streaming ~1876-1881 and last bullet ~1907; §5.12 filtered fill ~2341).
   - The PI output applies from the next block.
   - Before the first step 7, the consumer uses ρ_nom.
   - The PI error uses the fill recomputed after the step-6 discards (events, prime skip, debt), with step 4's instant, DLL values and ρ.
   - "Zero error" is qualified: it holds when the skip is not clamped.
   - Simulations MUST model the lag.
3. fs_in change within a generation (§5.6.4 ~2048-2058). Target, held and the fall timer are cleared at the first target update with the new fs_in; the lock is kept. The rise lands in Priming (the rebind block never exits), so it has no re-buffer and no loop effect. The next start is a same-session re-prime.
4. Device reopen (§5.6.2 render DLL ~1739-1760, §5.3.4 ~1091, B.1 row ~2715).
   - fs_out may change, and the render DLL re-inits at the new rate.
   - Streaming and Concealing slots re-prime (Priming, R kept, debt dropped, no rebuffers count), so the aligned exit skips the stale backlog.
   - The loop restarts as a first Streaming whatever the state. This departs from the merged code, which restarts in place: see 8cf6ce.
   - target_frames is kept and follows the pre-lock rule.
5. Re-acquire restarts the hold and ē (§5.6.3 ~1818-1820). Target-change state is taken at step 3 and freeze is judged at step 7, with the consequences spelled out (~1841-1851). Before the first lock, every change restarts the hold and average whatever the state.
6. §5.6.2:
   - dropped starts are remembered ("Causes are remembered until applied", ~1614-1626; covers re-init causes and the dropped RESET_STREAM/Idle start);
   - least-squares gains need T > 0 (~1561-1566);
   - re-phase of an unseeded DLL drops its pending point (~1709-1711).
7. k2 unbounded. Sub-bullet "Long gaps" (~1545-1556): Δr/r = K2·Δt·(e/r), about 7 ppm/s of gap at 0.3 ms, which reproduces the review's 70-200 ppm for 10-30 s. A finding: the 3 s stall release (§5.3.4) bounds a shifted outage at about 3.1 s in a running server, which gives about 20-45 ppm. A provisional B.1 row was added (~2716); the bound is to be decided after aa635f's probe.

Handoff ambiguities (a24577), each resolved in SPEC:
- (1) hint: item 1.
- (2) the burst word is outside the seqlock; reader 1+4 attempts, then the previous tuple; a non-finite tuple counts as no point (§5.6.2 ~1718-1730).
- (3) item 6.
- (4) window lifetime (§5.6.4 ~1940-1943), plus the remembered re-init causes.
- (5) item 6.
- (6) and (7) item 5.
- (8) item 2.
- (9) shift plausibility uses observed_burst from before the datagram (~1641-1644).
- (10) item 4; this is a change.
- (11) "Non-finite fill" (§5.6.3 ~1902-1905).
- (12) the lock needs a finite d̂, and the lock block counts as "last locked trim" (~1813, ~1829).
- (13) capture_block_frames comes from client_hello and is applied before the generation's first datagram (~1938-1940).
Departures folded in:
- the fall timer counts output frames (~2070);
- the pause freeze advances by each accepted datagram's interval unless Idle (~1951);
- publication only at arrivals (~1720).
Deliberately left open: only the k2 bound (B.1).

Noticed, not changed (out of scope): §5.11 "Validation scope" and several B.1 rows still name a24577 as the validator, although validation moved to aa635f at Gate 1.

Notes added on 8cf6ce (code changes: on_device_open(fs_out) + streamed=false, fs_in target clear compared with the last update's rate, ρ-lag docs, initial rho = 1.0), 6e253b (ρ lag, ρ_nom before the first step 7, re-prime on reopen, set_capture_block_frames timing, reader bound) and aa635f (model the lag, long-outage probe range including the 3 s release, reopen/fs_in rows).

Verification: re-read every changed paragraph against clock.rs (hint_ns, on_pre latches, Dll::step/rephase, read_dll, Target::update, PiLoop::update, SlotClock::pre_block/post_block/on_device_open) and plc.rs (BlockInput.rho before block). I recomputed the 433 example in integer ns.
