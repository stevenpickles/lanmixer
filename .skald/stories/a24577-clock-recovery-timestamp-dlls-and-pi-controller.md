---
title: "Clock recovery: DLLs, burst estimator, PI and target (pure logic)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "842a4d", "e103f6", "f5826f"]
assignee: "opus-clock"
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T19:59:24Z"
---
## Requirements

Implement the S4 design: DLLs on arrival and render timelines, fill estimate at a common
instant including ASRC fractional phase, PI controller with acquisition/tracking bandwidths,
clamp and slew limits.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Rescoped at Gate 1 (Fable): this story is **Part A — pure logic** (`lanmixer-dsp::clock`, ingest hook, unit tests). The closed-loop CI simulation and B.1 validation moved to the Part B story (see blockers of 2bacdb).

- [ ] `Dll` per §5.6.2: form, seed, least-squares start-up, 0.5 ms burst merge, min-delay window, `σ_r`; unit test K1 = 0.2147, K2 = 0.02351, hand-over ≈ 18.6 s
- [ ] Timeline starts: one unit test per row — shift; re-phase (provisional phase, overwrite without a loop step, `S` not updated); re-init; re-phase of an unseeded DLL stays re-initialised; `fd` plausibility bound at both edges
- [ ] PI per §5.6.3: gains 4603/8277 and 349.0/21.15, update order, anti-windup, lock criterion and hold, lock switch `δ = I = d̂`, freeze rules, pending re-acquire and its cancel, start-of-Streaming modes, `reacquires`
- [ ] Target per §5.6.4: worked examples 1047 / 1136 / 432 / 480, head ≤ 25 ms, pre-lock, rise, 20 s fall, Idle skip
- [ ] Burst estimator: 10 s window, hint capped at 50 ms, median with n < 8 fallback, pause freeze, u32-ns packing
- [ ] Re-buffer predicate feeds `plc::BlockInput::rebuffer`; `clocks_ready` from both `has_point` flags
- [ ] Publication: two-thread test shows no torn tuple; ordering tests show DLL state published before the `Reset` push and the burst word before `W`
- [ ] Real-time: every per-datagram and per-block call under `assert_no_alloc`; no locks; seqlock reader bounded
- [ ] Reset/re-init never yields NaN; non-finite inputs leave `ρ = ρ_nom`
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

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
