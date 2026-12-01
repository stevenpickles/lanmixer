---
title: "Clock recovery: timestamp DLLs and PI controller"
status: "ready"
rank: 190
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "842a4d", "e103f6", "f5826f"]
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T21:04:44Z"
---
## Requirements

Implement the S4 design: DLLs on arrival and render timelines, fill estimate at a common
instant including ASRC fractional phase, PI controller with acquisition/tracking bandwidths,
clamp and slew limits.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] Lock within 10 s and steady trim within ±5 ppm of true drift under block I/O 48/128/480/1024
- [ ] Trim clamped (±500 ppm tracking, ±2000 ppm acquisition) and slew ≤ 10 ppm/s after lock
- [ ] Filtered fill within ±0.5 ms of target after lock
- [ ] Reset re-primes without NaN
- [ ] No allocation (harness)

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
