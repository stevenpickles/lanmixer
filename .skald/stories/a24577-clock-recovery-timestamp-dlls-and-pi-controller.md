---
title: "Clock recovery: timestamp DLLs and PI controller"
status: "ready"
rank: 190
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["1d69af", "842a4d", "e103f6", "f5826f"]
created_at: "2026-12-01T15:03:19Z"
updated_at: "2026-12-01T18:51:56Z"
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
From e103f6 (S4 fold): implement against SPEC §5.6.2 (time base §4.D monotonic_ns; DLL form and gains; seed and least-squares start-up; 0.5 ms burst merge; min-delay window with spacing EMA α = 0.05, window close/open rules; σ_e/σ_r; arrival shift by −fd on a known timeline start; render DLL and OI-3 timestamp source; fill), §5.6.3 (gains table; per-block update order with anti-windup; lock criterion and hold; lock switch; first lock per bound generation; target changes after the first lock; start of Streaming), §5.6.4 (required_frames and the target_frames hysteresis, period_ms median and fallback, head ≤ 25 ms) and §5.11 (TH-6 15 s; TH-7 ±8 ppm peak and ≤ 3 ppm rms constant, ±10 ppm on ramps ≤ 0.3 ppm/s; simulation preamble: ≥ 20 seeds × the §7 M1 matrix must pass, CI runs a committed seed set). This story validates the PROVISIONAL re-buffer predicate in §5.5.2 (Appendix B.1): the S4 sim re-buffers on any rise > 2 ms including the head, the SPEC uses fill − burst_frames < W_low in Streaming and any rise in Concealing; use the §7 M1 burst-step run (exactly one re-buffer) and loss-free runs (zero). Also provisional and unsimulated (B.1): arrival DLL re-init after RESET_STREAM or Idle; render DLL re-init and loop restart on output device (re)open.
