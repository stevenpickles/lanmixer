---
title: "Clock recovery: DLLs, burst estimator, PI and target (pure logic)"
status: "done"
rank: 180
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "842a4d", "e103f6", "f5826f"]
assignee: "opus-clock"
released: "0.1.0"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Implement the S4 design: DLLs on arrival and render timelines, fill estimate at a common
instant including ASRC fractional phase, PI controller with acquisition/tracking bandwidths,
clamp and slew limits.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable): this story is **Part A — pure logic** (`lanmixer-dsp::clock`, ingest hook, unit tests). The closed-loop CI simulation and B.1 validation moved to the Part B story (see blockers of 2bacdb).

- [x] `Dll` per §5.6.2: form, seed, least-squares start-up, 0.5 ms burst merge, min-delay window, `σ_r`; unit test K1 = 0.2147, K2 = 0.02351, hand-over ≈ 18.6 s
- [x] Timeline starts: one unit test per row — shift; re-phase (provisional phase, overwrite without a loop step, `S` not updated); re-init; re-phase of an unseeded DLL stays re-initialised; `fd` plausibility bound at both edges
- [x] PI per §5.6.3: gains 4603/8277 and 349.0/21.15, update order, anti-windup, lock criterion and hold, lock switch `δ = I = d̂`, freeze rules, pending re-acquire and its cancel, start-of-Streaming modes, `reacquires`
- [x] Target per §5.6.4: worked examples 1047 / 1136 / 432 / 480, head ≤ 25 ms, pre-lock, rise, 20 s fall, Idle skip
- [x] Burst estimator: 10 s window, hint capped at 50 ms, median with n < 8 fallback, pause freeze, u32-ns packing
- [x] Re-buffer predicate feeds `plc::BlockInput::rebuffer`; `clocks_ready` from both `has_point` flags
- [x] Publication: two-thread test shows no torn tuple; ordering tests show DLL state published before the `Reset` push and the burst word before `W`
- [x] Real-time: every per-datagram and per-block call under `assert_no_alloc`; no locks; seqlock reader bounded
- [x] Reset/re-init never yields NaN; non-finite inputs leave `ρ = ρ_nom`
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## Gate 1 decisions (Fable)

SPEC gaps the worker must not guess at — resolved here:
- "Filtered fill" (TH-10, §5.12) = the §5.6.2 DLL fill (as in the spike).
- Estimators (both DLLs' arrival side, burst window) are cleared on a new generation; the burst window is kept across an epoch change.
- Publication happens only at arrivals (the spike evaluated at render time; production does not).

1. **Numerics.** All state f64. Timestamps u64 ns; `Δt` is an integer-ns difference converted to seconds. Published fields are `AtomicU64` holding `to_bits`. No libm call other than `sqrt` in production clock code.
2. **Spike reuse.** Port `Dll` and `ClockLoop` from `spikes/s4-clock-asrc/src/clock.rs`. Drop Blend, `rate_ff`, `bumpless`, `ls_max_s` and the single-point `reseed`. Port `BurstEst` buckets (100 × 100 ms) and the hysteresis from `sim.rs` 456–514. Constants are fixed, not parameters.
3. **Ingest hook.** `SlotIngest::on_datagram` gains `sink: &mut impl ArrivalSink` with `pre(&ArrivalPre)` and `post(&Arrival)`; `()` is a no-op impl. `pre` runs after classification and before any `Reset` push or `W` store, and carries: RESET_STREAM flag, idle-before-this-datagram, resync baseline, new generation/epoch, `fd`, `frame_count`, `interval_valid`. Ingest must compute `fd` even when a start is already pending and must not clear `idle` before `pre`.
4. **Publication.** `ClockShared`: atomics with a seqlock over `has_point, p, r, t_p, σ_r` plus the burst word. Reader retries at most 4 times, then keeps the previous snapshot. No `unsafe` (crate is `forbid(unsafe_code)`).
5. **Burst window runs on active time:** each accepted arrival advances it by its interval unless the record was idle.
6. **API for 6e253b.** `RenderDll::on_block(timestamp_ns, y)` (one per output device); `SlotClock::pre_block(..) -> { target_frames, fill_frames: Option<f64>, clocks_ready, rebuffer }`; `SlotClock::post_block(state, cause, ..) -> ρ`; getters for a34ce8: `δ` ppm, fill ms, target ms, mode, `reacquires`. `on_device_open()` with unit tests only (B.1 row stays provisional).
7. **Time base.** The clock module never reads a clock; callers pass timestamps.
8. Tests in-module plus `crates/lanmixer-dsp/tests/` as needed; no new dependencies.

## Out of scope

- Closed-loop simulation, matrix runs, TH-6..TH-12/TH-15 assertions and B.1 validation (Part B story); real ASRC (0b18ec); render wiring (6e253b); telemetry atomics (a34ce8); mock-backend runs (2bacdb); SPEC edits.

## [claude] 2026-12-01 17:34 UTC
From 42cc2c Gate 1: the clock story owns the burst estimator and arrival DLL; ingest returns an `Arrival { t_ns, w_after, frames_written, interval_valid }` record per accepted datagram for it to consume.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): implement against SPEC §5.6.2 (time base: the clock that produces BlockInfo::timestamp_ns, §4.D; arrival and render timestamps from that one clock; DLL form and gains; seed and least-squares start-up; 0.5 ms burst merge; min-delay window with spacing EMA α = 0.05, window close/open rules; σ_e/σ_r; arrival shift by −fd on a known timeline start; render DLL and OI-3 timestamp source; fill), §5.6.3 (gains table; per-block update order with anti-windup; lock criterion and hold; lock switch; first lock per bound generation; target changes after the first lock; start of Streaming), §5.6.4 (required_frames and the target_frames hysteresis, period_ms median and fallback, head ≤ 25 ms) and §5.11 (TH-6 15 s; TH-7 ±8 ppm peak and ≤ 3 ppm rms constant, ±10 ppm on ramps ≤ 0.3 ppm/s; simulation preamble: ≥ 20 seeds × the §7 M1 matrix must pass, CI runs a committed seed set). This story validates the PROVISIONAL re-buffer predicate in §5.5.2 (Appendix B.1): the S4 sim re-buffers on any rise > 2 ms including the head, the SPEC uses fill − burst_frames < W_low in Streaming and any rise in Concealing; use the §7 M1 burst-step run (exactly one re-buffer) and loss-free runs (zero). Also provisional and unsimulated (B.1): arrival DLL timeline-start rules (superseded by the fix-round-1 note below); render DLL re-init and loop restart on output device (re)open.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC changes that affect this story.

New SPEC rules:
- §5.6.2: the time base is the clock that produces BlockInfo::timestamp_ns (§4.D); the virtual mock uses mock::VirtualClock. Arrival and render timestamps MUST come from that one clock.
- §5.6.2: the published arrival tuple gains `has_point`.
- §5.6.2: a timeline start now shifts by −fd only when the jump is known and plausible (fd ≥ 0 and |fd − fd_exp| ≤ r·(observed_burst_ms + 10 ms)/1000). It re-phases from a min-delay window after RESET_STREAM or Idle, keeping the rate. It re-initialises on a new session, epoch or format, a seq resync, or an implausible jump; re-init clears S and the pending burst point.
- §5.6.3: the loop is frozen in Streaming while a final segment is pending or either DLL has no point.
- §5.6.3: a target change while already in acquisition does not restart the 0.5 s minimum.
- §5.6.3: a pending re-acquire (from Concealing or a frozen Streaming block) is cancelled on entry to Priming or Idle.
- §5.6.3: Stalled and Idle have no loop effect.
- §5.6.4: while Idle the burst window does not age and target/held/fall timer are not updated (pause freeze).
- §5.6.4: observed_burst_ms and period_ms are published as one AtomicU64 (u32 ns each, Release/Acquire).
- §5.6.4: the capture_block_frames hint is capped at 50 ms (capture_block_frames ≥ 1 per §4.A.3).
- §5.5 has an explicit per-block order.

Assertions and duties for this story:
- §5.12 has a new `reacquires` counter, and §7 M1 loss-free runs assert reacquires == 0 (human decision) as well as rebuffers == 0.
- §5.11: if the full M1 matrix shows TH-6/TH-7 failures, report the measured worst cases and stop for a human decision. S4 validated only B ∈ {128, 480}, no 96 kHz, one seed, and 1 ppm/s ramps.
- Validate the provisional B.1 rows:
  - re-buffer predicate;
  - arrival DLL timeline-start rules (shift/re-phase/re-init and the plausibility bound);
  - resume in tracking after a re-init or re-phase (the S4 single-point re-seed variant failed TH-15, design note §6.7);
  - pause freeze;
  - burst-step extras (≤ 1 underrun, tracking within 15 s).

## [opus-s4fold] 2026-12-01 19:23 UTC
From e103f6 final commit (human decision 2026-12-01, option b). SPEC §5.6.2 now re-phases the arrival DLL with a provisional phase after RESET_STREAM or Idle:
- the rate is kept;
- `has_point` is set from the first offered point, used as a provisional phase;
- that phase is overwritten (no loop step) by the first min-delay window's best point.
The cost is a one-off phase correction of up to the jitter (about 0.6 ms) entering the tracking loop, slew-limited to 8 ppm/s. There is no onset clipping. A re-phase of a re-initialised but unseeded DLL leaves it re-initialised. The shifted/re-phased state is published before the Reset push.

Please validate this (provisional, Appendix B.1) with the new §7 M1 item 5 pause/resume run: EOS at 25 s and resume at 30 s, plus a RESET_STREAM variant. It asserts reacquires == 0, TH-8 across the resume, and a resume delay (first datagram after EOS/RESET to first audible frame) ≤ target_ms + one render period.

Also new:
- §5.5 per-block order now starts with a W snapshot.
- §5.5 ρ guard: the consumer clamps ρ to ρ_nom × [0.5, 2]; non-finite or non-positive ρ becomes ρ_nom.
- §5.6.4 Priming occupancy bound: fits the ring at every rate for render periods ≤ 10 ms, and at fs_in ≤ 96 kHz up to 40 ms.

## [claude] 2026-12-01 19:28 UTC · context
See 68b97d: the provisional-phase overwrite after a re-phase causes a ~70 ppm, 15-20 s trim transient; TH-7/TH-10 need a post-re-phase exclusion. Coordinate wording before asserting TH-7/TH-10 in the pause/resume run.

## [fable] 2026-12-01 19:59 UTC · decision
Gate 1 (Fable): split. This story is Part A (pure logic); closed-loop sim and B.1 validation moved to aa635f. Acceptance and decisions 1-8 written into the body. READY.

## [opus-clock] 2026-12-01 20:24 UTC · handoff
Part A done: `lanmixer-dsp::clock` (pure logic), the ingest `ArrivalSink` hook, and tests. All 10 acceptance items are ticked. Verified with `--locked`: fmt --check, clippy --workspace --all-targets -D warnings, test --workspace (debug and release), doc --workspace -D warnings. No new dependencies, no `unsafe`, no SPEC edits.

## Files
- `crates/lanmixer-dsp/src/clock.rs`: the module.
- `crates/lanmixer-dsp/src/clock/tests.rs`: 48 unit tests.
- `crates/lanmixer-dsp/tests/clock_ingest.rs`: integration tests against real ingest and PlcCore. They cover the publication order and `assert_no_alloc` over the whole per-datagram and per-block path.
- `crates/lanmixer-dsp/src/ingest.rs`: the hook.
- `crates/lanmixer-dsp/src/plc.rs`: one additive getter.

## API for 6e253b (render wiring)
- `ClockShared` is one per slot and shared by the network and render threads (e.g. in an `Arc`):
  - a seqlock over `has_point, p, r, t_p, σ_r` (`publish_dll` / `read_dll`; 1 + 4 attempts, then `None`);
  - the burst word (`publish_burst` / `load_burst`, u32 ns each).
- Network thread, one `ArrivalClock` per slot:
  - call `set_capture_block_frames(n)` when the session or format is applied (it feeds the hint);
  - pass `&mut arrival.hook(&clock_shared)` as the new last argument of `SlotIngest::on_datagram`.
- Render thread, one `RenderDll::new(fs_out)` per output device:
  - `on_block(t_ns, y)` first in every block (`y` = output frames before the block);
  - `on_device_open(fs_out)` on a (re)open, and also call `SlotClock::on_device_open()` for every slot.
- Per slot, one `SlotClock::new(fs_out, target_latency_ms)`. Per block, after the W snapshot and the drain:
  1. `pre_block(&shared, &render, &PreBlockInput{t_ns, y, state: plc.state(), generation: plc.generation(), fs_in: plc.fs_in(), b, h, r, phi})` returns `PreBlock{target_frames, fill_frames, clocks_ready, rebuffer}`. Map it straight into `plc::BlockInput`.
  2. `plc.block(..)`, then execute `discard_to`. On `cause == Primed`, apply `plc::prime_skip(fill_frames - target_frames, avail, w_low)` to (R, φ).
  3. `post_block(&PostBlockInput{after, cause, rebuffered, r, phi, final_segment_pending: plc.final_segment_pending()})` returns this block's ρ. Pass the R/φ the block renders from, i.e. after `discard_to` and the skip.
  4. Render with `plan.rho`. The PLC clamp never engages with the §5.6.3 clamps.
- Getters for a34ce8:
  - `delta_ppm()`;
  - `fill_ms()` (the filtered fill = the §5.6.2 DLL fill);
  - `target_ms()` and `target_frames()`;
  - `mode()` (`Mode::{Acquisition, Tracking}`);
  - `reacquires()`, `locked_once()`, `reacquire_pending()`, `rho()`.

## API for aa635f (closed-loop sim)
- Everything above works without ingest: `ArrivalClock::on_pre(&shared, &ArrivalPre)` and `on_post(&shared, &Arrival)` drive the arrival side directly.
- Building blocks are public: `Dll` (`arrival`/`render`, `measure`, `shift`, `rephase`, `reinit`, `snapshot`, `phase`, `is_provisional`, `points`, `age_s`, `spacing_s`, `sigma_r`, `last_step_least_squares`), `BurstEstimator`, `Target`, `PiLoop`, `pi_gains`, `required_frames`, `fresh_head`, `burst_frames`, `hint_ns`, `pack_burst`/`unpack_burst`, and `ArrivalClock::last_timeline_action()` (`Shift(fd)`/`Rephase`/`Reinit`).
- Constants are fixed `pub const`s, not parameters.
- `tests/clock_ingest.rs::per_datagram_and_per_block_paths_do_not_allocate` is a minimal wired loop (ingest + clock + PlcCore + prime skip) that aa635f can start from. It already shows: lock, tracking at the end, and `reacquires == 0` across a 70 ms stall and a 5 s EOS pause resumed with RESET_STREAM (jitter-free arrivals only; not a validation).

## Ingest hook changes (decision 3)
- `on_datagram(.., now_ns, sink: &mut impl ArrivalSink)`. The trait has `pre(&ArrivalPre)` and `post(&Arrival)`; `()` is a no-op.
- `pre` runs for every accepted datagram:
  - after classification and the space checks;
  - before `idle` is cleared, `stalled_since`/`last_accept_ns` are updated, any push, or the `W` store.
- `ArrivalPre` carries: `t_ns`, `generation`, `epoch`, `fs_in`, `reset_stream`, `idle` (before this datagram), `resync_baseline` (= `!seq_synced`), `timeline_start` (a Reset will actually be pushed), `writes` (false on overrun or event overflow), `fd`, `frame_count`, `interval_valid`.
- `fd = delta(frame_index, next_frame)` is now computed for every accepted datagram, also when a start is pending. The classification is unchanged.
- `post` runs inside `publish()`, immediately before the `W` store (Release), so the burst word is published before W.
- Existing ingest tests are unchanged in substance. The test Rig now feeds every datagram through a probe sink, and asserts that pre/post run exactly once per accepted datagram and never for a dropped one. Four new hook tests were added.

## SPEC ambiguities and how I resolved them (SPEC follow-ups)
1. Worked example 3: the published burst is u32 ns, and 128 frames at 48 kHz is 2,666,666.67 ns. 2,666,666 gives 432 as in §5.6.4; 2,666,667 (rounded to nearest) gives 433 (one more frame in both burst_frames and plan_frames). Pinned in a test. Measured intervals are integer ns anyway; the SPEC example assumes exact rationals.
2. Decision 4 "seqlock ... plus the burst word": the burst word is a separate single `AtomicU64` in `ClockShared` (it is self-consistent; §5.6.4 loads it once per block with Acquire). It is not inside the seqlock. Seqlock reader: 1 attempt + 4 retries, then the previous snapshot is kept.
3. Dropped re-phase start: a RESET_STREAM or Idle start whose datagram is dropped (overrun or event overflow) keeps the start pending in ingest. But ingest clears `idle`, and the next datagram may lack the flag. The clock latches "re-phase" and applies it at the start that is carried out. Generation, epoch and rate changes latch "re-init" the same way. Without this, the resume would shift-test and usually re-initialise.
4. New generation is detected by value (`ArrivalPre::generation`); the burst window is cleared immediately. Epoch or fs_in change: re-init at the next carried-out start; the window is kept (Gate 1 ruling).
5. Least-squares gains are used only while `T > 0` (coincident timestamps would divide by zero). The spike used `max(T̄, 1e-6)`.
6. A re-acquire also restarts the hold and the error average: it is a target change, per the §5.6.3 lock-criterion text. The spike's `reacquire` did not restart ē.
7. Target-change effects (§5.6.3) are picked by the stream state at step 3 (Streaming/Concealing vs Priming/Stalled/Idle). "Frozen" is judged at step 7 of the same block from the after-state, final segment and points.
   - A change in a block that ends in Priming/Idle, or that re-buffers, leaves nothing pending.
   - A change in the block that takes the Priming exit (state Priming at step 3) has no loop effect.
   - Before the first lock, every change restarts the hold and average whatever the state (as the spike).
8. The PI error uses the fill recomputed in `post_block` at the read position the block renders from (after `discard_to`, the start-of-Streaming skip and the debt discard on resume). `pre_block`'s fill is at the block-start position and feeds the re-buffer test and the prime skip. Otherwise "the loop starts with zero error" cannot hold in the Primed block.
9. Shift plausibility uses `observed_burst` before this datagram's own interval is recorded (pre runs before post).
10. `on_device_open()`:
    - The loop restarts at once (acquisition, I = δ = 0, not locked).
    - If the slot is Streaming at that moment, it keeps updating in place, and a later re-prime is a same-session re-prime.
    - Otherwise the next Start of Streaming is a first one.
    - The target is not cleared; it follows the pre-lock rule again. B.1 row stays provisional.
11. Non-finite fill (e.g. φ = NaN): the loop does not update that block and ρ comes from the held δ (ρ_nom from a fresh loop). A non-finite published line counts as "no point". `ratio()` falls back to ρ_nom (or 1).
12. The lock switch additionally requires a finite d̂. The last locked trim is also recorded in the lock block itself.
13. The hint needs `capture_block_frames`, which `ArrivalPre` does not carry, so `ArrivalClock::set_capture_block_frames` was added.

## Departures
- `plc.rs`: added `PlcCore::final_segment_pending()` (= `!rebuffer_allowed()`), needed for the §5.6.3 freeze. It is additive; no behaviour change.
- `Dll::rephase` on an Empty DLL re-initialises it, which also drops a pending burst point. That point belongs to the old phase. This matches "leaves it re-initialised: the next point seeds it".
- The fall timer counts output frames (≥ 20·fs_out) instead of summing f64 seconds, so "20 s" is exact.
- The target and head use exact integer arithmetic (u128).
- Dropped from the spike per decision 2: Blend, `rate_ff`, `bumpless`, `ls_max_s` and the single-point `reseed`. The spike's re-buffer threshold was replaced by the §5.5.2 predicate.

## [opus-spec] 2026-12-01 20:02 UTC
From 68b97d (SPEC follow-ups after the re-phase decision). Final wording to test against; line numbers are on branch feature/68b97d/spec-rephase-followups.

1. §5.11 "Post-re-phase window" (lines 2104-2131; *provisional*, B.1 row at line 2544). TH-7 and TH-10 only exclude a window.
   - Start: the accepted datagram whose timeline start re-phases the arrival DLL (RESET_STREAM, or the first timeline after Idle).
   - End: after 60 s of render time with PI updates (the sum of T_block over the blocks that update the PI), counted from the first block whose fill uses the overwritten (min-delay window) phase. Frozen blocks do not count. A new re-phase replaces an open window. A window that is never overwritten ends at the next timeline start.
   - Not exempt: TH-8, TH-9, TH-11 to TH-14, and the reacquires, rebuffers and underrun counts.
   - Your job: measure the post-re-phase transient at the budget. Run the pause/resume run extended so that it lasts >= 60 s after the overwrite, over >= 20 seeds. Report the peak |delta - d|, the time back within +/-8 ppm, and the time back within +/-0.5 ms.
     - If every case is inside 60 s, you may propose a shorter window.
     - If any case exceeds 60 s, report it and stop for a human decision (as in the §5.11 preamble).
   - Model figures (deterministic tracking PI with the slew limit, no jitter):
     - 0.6 ms step: +84 ppm at 10.4 s, -52 ppm at 27 s, within +/-8 ppm after 39 s, fill within +/-0.5 ms after 5 s;
     - 0.9 ms step: 106 ppm, 55 s;
     - median 0.09 ms step: 23 ppm, 6 s.
2. §5.6.2 cost text (lines 1614-1650): 0.6 ms is the p99 of the arrival-jitter budget, not a hard maximum. It has the step-response table above. The review's "~70 ppm for 15-20 s" matches a 0.45 ms step in peak only; with the slewed overshoot, the p99 transient is about 40 s.
3. §7 M1 pause/resume run (lines 2349-2380). It asserts reacquires == 0, rebuffers == 0, no underrun, and TH-8. TH-7 and TH-10 are excluded by the window above, which outlasts the 60 s run.
   - Resume delay: from the arrival of the first datagram of the new timeline (the first after the EOS, or the RESET_STREAM datagram itself) to the first output frame at or after the new Reset.at with a nonzero gain.
   - The bound is target_ms + TWO render periods, in BOTH variants.
   - Derivation in the text: zero jitter has a supremum of exactly target_ms + T. A harness driving PlcCore over C in {128, 480, 1024}, B in {128, 480}, 50 phases and 20 seeds at the budget measured at most target_ms + 1.16 T, and target_ms + 0.56 T for 480/480.

## [claude] 2026-12-01 21:04 UTC · context
SUPERSEDED: the earlier 68b97d validation note on this story is stale. The post-re-phase window and pause/resume run are as written in SPEC §5.11 / §7 M1 after PR #48; validation belongs to aa635f, not this story.

## [fable] 2026-12-01 21:08 UTC · decision
Gate 2 (Fable): APPROVE. Matches §5.6 line by line; 13/17 mutations caught (survivors: x86 Relaxed seqlock, plus three needing tests — filed); all 8 departures accepted (device-open provisional). Follow-ups: 8cf6ce (code/tests), 070a65 (SPEC); notes on 6e253b, aa635f.
