---
title: "Triage: efd07a Gate 2 follow-ups (refill rate after a raised burst target, test gaps, SPEC notes)"
status: "backlog"
rank: 630
tags: ["epic:m2-windows", "model:opus", "triage"]
blocked_by: []
created_at: "2026-12-15T04:23:47Z"
updated_at: "2026-12-15T04:23:47Z"
---
## Requirements

Follow-ups from Gate 2 of efd07a (PR #182, Fable). All non-blocking.

1. Exposure after a first episode that does not underrun (`crates/lanmixer-dsp/tests/clock_sim/holds.rs`, `consecutive_checks`; SPEC §5.6.4 "Behaviour"). In about a third of "consecutive holds" runs the first episode misses a block start: the target rises, but the setpoint ramps at 0.05 ms/s for about 270 s. The 150 s episode then dips 1.5 to 2.2 ms below W_low (-21 ppm seeds 1, 2, 3, 5, 7, 16; +21 ppm seeds 7, 12, 14) and underruns in 2 of 40 runs; the 210 s episode clears by only 0.8 to 1.5 ms. Question for the human: should a target rise caused by a recorded depth above the current allowance refill faster than 0.05 ms/s? 71e115 should expect this case on hardware.
2. Unit test (e) in `crates/lanmixer-dsp/src/clock/tests.rs` does not pin "idle arrival records raw": a mutation that records interval plus carry on an idle arrival passes everything. After the idle arrival, use an interval large enough that carry would show, and assert `observed_ns` equals the raw interval.
3. The consecutive run reports max |δ − d| (60 to 63 ppm) but asserts nothing. Add the 80 ppm bound over setpoint-ramp blocks, as `quiet_checks` does.
4. Stale carried lateness on a slow sender after a permanent delay step (`clock.rs`, BurstEstimator): `late` decays at only (1000 − slowness) ppm. At 900 ppm slow, a 20 ms step lingers about 3 minutes, and a later hold in that time records up to about 18 ms too much (errs high, capped at 50 ms, expires with the 600 s window). Add one sentence to SPEC §5.6.4 or Appendix B.1 while the constants are provisional.
5. Senders more than 1000 ppm slow drive `observed_burst_ms` to 50 ms. Add one sentence beside the "unsupported" text in SPEC §5.6.2, so a pegged `burst_ms` is diagnosable.
6. Nits:
   - the `HoldRun::Consecutive => a_trace(19)` arm in `holds.rs` is unreachable;
   - u128 in `on_post` is unnecessary;
   - "gap fill included" in SPEC §5.6.4 is moot, because a Gap arrival is an invalid interval;
   - efd07a acceptance item 1's TH list differs from the code and SPEC §7, and the SPEC wording is the accurate one.
