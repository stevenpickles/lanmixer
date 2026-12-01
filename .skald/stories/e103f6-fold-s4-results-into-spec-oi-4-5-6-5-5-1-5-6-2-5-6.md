---
title: "Fold S4 results into SPEC (OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7)"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["f5826f", "f65934"]
assignee: "opus-s4fold"
created_at: "2026-12-01T15:53:39Z"
updated_at: "2026-12-01T18:33:03Z"
---
## Requirements

Apply the "Proposed SPEC changes" section of docs/design/clock-asrc.md (from f5826f) to SPEC.md: OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7, Appendix B. Reconcile with the wording changes from f65934.

## Binding corrections (human-approved 2026-12-01, from S4 Gate 2 round 2)

The S4 design note (docs/design/clock-asrc.md) was merged with these corrections, which this fold MUST apply on top of its §8 "Proposed SPEC changes". The human chose: merge + bind fixes; Fable's revised thresholds; re-buffer only when needed; accept +4–5 ms standing latency headroom.

**Thresholds (replace the note's §8.10 proposals):**
- TH-4: measured in-band (20 Hz–20 kHz) only; the 20–24 kHz alias level is reported, not asserted. 80 taps when downsampling remains an option.
- TH-6: lock within **15 s** at the stated jitter budget (arrival 0.6 ms p99, render 0.1 ms p99, i.i.d. simulation jitter). No 20 s "degraded" bound; if a degraded bound is kept, it is 30 s, arrival-jitter-only, and excludes render jitter ≥ the render period.
- TH-7: constant drift **±8 ppm peak** and **≤ 3 ppm rms** after lock at budget; drift ramps **±10 ppm at ≤ 0.3 ppm/s** (not 1 ppm/s).
- TH-10 / TH-15: unchanged wording, measured against the redefined `target_ms` (§5.6.4 hysteresis).
- Loop-driven TH-1/TH-2: ±2 Hz notch at N = 2^20, plus close-in limits ≤ −80 dBc at 997 Hz and ≤ −54 dBc at 19 kHz. Fixed-ratio TH-1/TH-2 unchanged.
- State TH-6/TH-7 explicitly as CI-simulation thresholds under i.i.d. jitter; correlated jitter is a known limitation (continuity holds, TH-7 may not).
- Statistics: thresholds are judged over multiple seeds (≥ 20 seeds × the scenario matrix), not a single seed; the CI test uses a fixed seed set that has been shown to pass.

**Re-buffers (new):**
- Add a `rebuffers` counter to §5.12 telemetry; loss-free CI scenarios assert **zero** re-buffers.
- Re-buffer rule: a post-lock target rise re-buffers **only when the current fill would otherwise underrun** (the rise threshold excludes the headroom term). Otherwise the target rises smoothly through re-acquisition without a gap. Resolve the §8.6 vs §8.9 conflict accordingly, and state whether re-buffering can happen before first lock (it should not, matching the sim).

**Latency:** accept up to ~+3.9 ms (0.6 ms jitter) / ~+5.0 ms (1.0 ms) standing headroom from the `target_ms` hysteresis.

**Guess points to resolve in the SPEC text (from the review):**
- §8.7: say exactly which existing §5.6.4 bullets stay (`observed_burst_ms`, cap, render period) and delete "PI tracks target changes / never steps the read position".
- Fall test: use max(held, fresh) head as the sim does, or change the sim; text and sim must agree.
- Specify the `period_ms` fallback below 8 samples and the min-window "mean spacing" EMA (α = 0.05) including window-boundary rules.
- §6.5: require wake-on-capture senders (polling at ≤ 1 ms produces a sawtooth floor that degrades the min-delay estimator); quantify "fails gracefully" for floor steps (+0.5 ms step → ~81 ppm transient).
- Acquisition wobble (≤ ~3.5 cents for ≤ 2 s at stream start and after each re-acquire) is accepted and permitted by TH-9; document it.

## Acceptance

- [ ] All binding corrections above applied (thresholds, re-buffer counter and rule, guess points)

- [ ] All proposed changes applied verbatim or with documented deviations
- [ ] Appendix B open items for S4 removed
- [ ] Resampler (0b18ec) and clock (a24577) stories reference the final SPEC sections

## [claude] 2026-12-01 17:42 UTC
From 52b81c Gate 1: item 14 (analyzer blind zone ±12·fs/N Hz and minimum FFT size per scenario, N >= 2^18 for near-unity ratios) must be covered in this fold. Also reference SPEC §4.D's monotonic_ns time-base text (added by 52b81c) from the §5.6.2 rewrite. 52b81c will not touch §5.5.1, §5.6.2-§5.6.4, §5.7, §5.11 or OI-3..6.
