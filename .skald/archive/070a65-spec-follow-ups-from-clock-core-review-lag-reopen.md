---
title: "SPEC follow-ups from clock core review (ρ lag, reopen, fs_in change, hint rounding)"
status: "done"
rank: 200
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec2"
released: "0.1.0"
created_at: "2026-12-01T21:08:16Z"
updated_at: "2026-12-04T15:04:21Z"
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

## [opus-spec2] 2026-12-01 21:29 UTC · handoff
Gate 2 round 1 fixes. Merged origin/dev first. Lines refer to post-change docs/SPEC.md.
- B1: the lag is now defined on δ (§5.5 "One-block δ lag", ~1276-1305).
  - A block uses ρ = ρ_nom·(1+δ). δ comes from the previous step 7. ρ_nom uses the fs_in bound at the block start and the current fs_out.
  - δ = 0 before the first step 7, after a new generation and after a reopen.
  - After an fs_in rebind or an fs_out change, the old ρ is never reused.
  - Step 7 (~1265-1273) now gives "the δ for the next block".
  - Made consistent:
    - §5.5.3 no-Priming-exit-in-rebind-block (~1519-1523): ρ_nom belongs to the new binding;
    - §5.6.2 Fill (~1800-1804);
    - §5.6.2 Device (re)open (~1764-1769): δ = 0, and the first block renders at the new ρ_nom;
    - §5.6.3 last bullet (~1945-1947).
- N1: the reopen re-prime is an ordinary Priming (~1770-1776). The final-segment exit does not apply, a pending EOS/Reset discards, and the stale tail is dropped. B.1 reopen row updated.
- N2: §5.6.3 "A rise that re-buffers" (~1884-1893). While a re-buffer fade is latched (B < F), there is no re-acquire, no pending re-acquire, and no `reacquires` count. Code fix noted on 8cf6ce.
- N3: the rationale now says the reopened loop is in acquisition, so about 25 s per 50 ms at 2000 ppm, with pitch offset, TH-6 missed and ring pressure (~1776-1782).
- N4: §5.3.4 Streaming and Concealing rows gain "Output device (re)open → Priming" (~1029-1030).
- N5: §5.6.4 fs_in change (~2090-2097). The after-lock rise rule applies if the slot has locked; otherwise the pre-lock rule.
- N6: TH-8 and TH-9 are judged on step 7's δ and mode (~1303-1305).
- N7:
  - k2 wording is 20 ppm at 0.3 ms and 45 ppm at 0.6 ms, in §5.6.2 (~1575-1577) and the B.1 row (~2759);
  - ē restarts from the e of the first update after the change, the same block's (~1846-1849, matches code);
  - long lines re-wrapped (§5.6.2 seed, plausibility, reader bound, fill; §5.6.3 start; §5.6.4 pause freeze; §5.12).
- B.1: only the reopen and k2 rows were touched.
- Notes added on 8cf6ce, 6e253b and aa635f.

## [fable] 2026-12-01 21:34 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 fixed (lag on δ; all four rate-change paths render at current rates); N1-N7 resolved; every SPEC/code departure noted on 8cf6ce. Minor nits added to ba6bfb and 8cf6ce.

## [opus-sim] 2026-12-01 23:06 UTC
From aa635f, the long-outage probe for item 7 (the k2 = K2·Δt bound).
Setup: closed loop, real ingest, clock and PLC; 48 kHz → 48 kHz, +100 ppm, capture and render 480; arrival jitter 0.6 ms p99, render jitter 0.1 ms p99. Outages start at 30 s and the sender keeps capturing. The slot release is NOT modelled. 20 seeds per case. Values are the worst over the seeds, and Windows and Linux are identical.

| case | arrival-DLL action | largest rate step in the first 5 s (ppm) | its Δt (s) | peak abs(δ − d) after the resume (ppm) | TH-15 recovery, worst (s) | max abs(δ)/clamp | reacquires |
| shift outage 2.9 s | Shift | −2.1 | 3.02 | 4.7 | 0.03 | 0.205 | 0 |
| shift outage 10 s | Shift | 3.4 | 10.06 | 4.2 | 0.03 | 0.208 | 0 |
| shift outage 20 s | Shift | −11.4 | 20.13 | 9.3 | 0.03 | 0.219 | 0 |
| shift outage 30 s | Shift | −25.7 | 30.10 | 16.2 | 0.03 | 0.223 | 0 |
| EOS pause 30 s | Rephase | −0.3 | 0.17 | 79.0 | 3.00 | 0.358 | 0 |

- TH-15 held in every run. Every outage ends in Stalled, then a re-prime through the aligned Priming exit, so the fill restarts on target. The rate step then shows up only as a δ excursion: at most 16.2 ppm at 30 s.
- The measured rate steps are well below the 70–200 ppm estimate. The k2 step has one point's error at the spanning step, and that error is small (min-delay window).
- The EOS pause re-phases, so it has no long-Δt step. Its 79 ppm peak is the provisional-phase overwrite, which the post-re-phase window covers.
- Reachability: §5.3.4's 3 s stall release frees the slot after about 3.1 s without data. So only the 2.9 s shift case is reachable in production. The 10, 20 and 30 s shift cases are unreachable; the client re-joins as a new session. The EOS pause is Idle, with the stall timers disarmed, so it is reachable at any length.
- The B.1 row "DLL gain k2 = K2·Δt after a long gap" now carries these figures. It stays open; the bound decision is not aa635f's.
