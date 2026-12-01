---
title: "Fold S4 results into SPEC (OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7)"
status: "in_progress"
rank: 10
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["f5826f", "f65934"]
assignee: "opus-s4fold"
created_at: "2026-12-01T15:53:39Z"
updated_at: "2026-12-01T18:39:40Z"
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


## Gate 1 (Fable) — acceptance additions

- [ ] Only `docs/SPEC.md`, a pointer banner in `docs/design/clock-asrc.md`, and story files change; `spikes/` and SPEC §5.4, §4.A, §4.D, §5.8 untouched (5bd3a9 owns those)
- [ ] Note §8.1–§8.8 applied; every departure from the note (binding corrections, Gate 1 decisions) listed in the handoff with its reason
- [ ] `TBD (spike S4)` no longer appears outside the Conventions paragraph (incl. §9 "rubato or custom" and Appendix A row 6)
- [ ] §5.11: TH-1/2/4/6/7 carry the binding values with the seed preamble (decision 6)
- [ ] Re-buffer specified in §5.5.2, §5.3.4, §5.6.3, §5.6.4; `rebuffers` in §5.12; §7 M1 asserts it
- [ ] §5.7 states the notch (±12·fs/N), blind zone (±19·fs/N) and minimum N per TH row; §5.6.2 cites §4.D `monotonic_ns`
- [ ] §6.5 states wake-on-capture and the floor-step figure
- [ ] Arithmetic re-checked: W_low 608 / 256 / 562 / 1216; required frames 1047 / 1136 / 432 / 480; "fits the ring" incl. head
- [ ] Skald notes with the final section numbers on 0b18ec, a24577, 6e253b, a34ce8, acdf5f

## Gate 1 decisions (Fable, orchestrator-confirmed)

1. Merge order: binding corrections > these decisions > note §8 > current SPEC. Note §8.10 is not applied for TH-4/6/7.
2. §5.6.4: rename the formula block's `target_frames` to `required_frames`; move the `target_ms` line into the hysteresis text; retitle the worked-example column `required_frames`. Keep the `observed_burst_ms`, `render_period_ms` and cap bullets; delete the fourth bullet ("A rise… never steps the read position"). Follow `spikes/s4-clock-asrc` `sim.rs` 456–514 exactly: before first lock `held = max(held, fresh)` and `target = required + held` every block; rise: head is `fresh` on a size change, else `max(held, fresh)`, then `held = head`; fall: `target − required > 2·max(held, fresh)` continuously for 20 s gives `target = required + fresh`, `held = fresh`. `period_ms`: median (element n/2 of the sorted last ≤ 32 intervals of ≥ 0.5 ms); below 8 samples use `capture_block_frames / fs_in × 1000`. "First lock" is per bound generation. State the head bound (≤ 25 ms) and recheck the ring-fit sentence.
3. Re-buffer predicate (implements the human's "re-buffer only when needed" decision; orchestrator-confirmed; mark PROVISIONAL in Appendix B.1, validated by a24577): after first lock, on a target rise, with no final segment pending — Streaming: re-buffer iff `fill − burst_frames < W_low` using the new `observed_burst_ms` (head not in the test); Concealing: any rise re-buffers; never in Priming, Stalled or Idle, never before first lock. Record the sim mismatch (sim uses "> 2 ms incl. head") in B.1.
4. Re-buffer action: fade out over F, go to Priming, keep R, drop the debt without discarding frames, count `rebuffers` (not `underrun`). Loop resumes as a same-session re-prime in tracking with `δ = I` (last locked trim) — no re-acquire. Any other post-lock target change in Streaming goes to acquisition with `I` kept. A fall landing while Concealing re-acquires on resume (list as a deviation from the sim). §5.5.2 order: re-buffer test runs at block start, before the watermark check and Concealing check 1.
5. §5.3.4: Priming exit per note §8.9; add "re-buffer → Priming" to the Streaming and Concealing rows; no new state. §5.5.3 last bullet per §8.9.
6. Thresholds: preamble — TH-6..TH-12, TH-15 and loop-driven TH-1/2 are CI-simulation thresholds under i.i.d. one-sided jitter at budget; every run of ≥ 20 seeds × the matrix must pass; CI runs a committed fixed seed set; correlated jitter is a stated limitation. TH-6 15 s (no degraded bound). TH-7 ±8 ppm peak and ≤ 3 ppm rms; ±10 ppm on ramps ≤ 0.3 ppm/s (add one ramp scenario to §7 M1). TH-4 in-band only; N = 80 non-normative option. §7 M1: loss-free runs assert `rebuffers == 0`; add a burst-step scenario asserting exactly one.
7. §5.12: `rebuffers` directly after `underrun`.
8. S1 items: OI-1/OI-2 untouched. OI-3 becomes the S4 finding plus `TBD (spike S1)` (§4.D still says OS timestamps aren't mixed in while OI-3 is open); §5.6.2 says both DLL timestamps are in the §4.D base and the device-clock SHOULD applies once OI-3 closes. OI-4/5/6 rows stay, reading "Decided by S4".
9. Min-delay window (`clock.rs` 179–209 in the spike): spacing EMA seeded by the first interval, α = 0.05; the first point seeds the DLL; a window closes when a point arrives ≥ `win` after `win_start`; its best point steps the loop; the closing point opens the next window.
10. Acquisition wobble wording (orchestrator-confirmed, consistent with the human's acceptance): "up to ±3.5 cents (clamp) concentrated in the first ~2 s, then ≲ 0.3 cents (≈150 ppm rms) until lock (median ≈ 5.7 s); the same after each re-acquire; TH-9-compliant".
11. §5.5.3 first sentence: replace "peeks" with "drains into a pending list" (`EventConsumer` has no peek).
12. `clock-asrc.md`: add a banner at the top and at §8 saying SPEC.md and e103f6's binding corrections supersede §8.6, §8.7, §8.9 and §8.10. No other edits.

## Out of scope (Gate 1)

- Sim or code changes; a testkit ±Hz notch API (leave a note for 0b18ec: `thd_n_db` has no width parameter); the note's §5.4 step 5 companion edit (5bd3a9 owns §5.4); an S1 fold.

## Acceptance

- [ ] All binding corrections above applied (thresholds, re-buffer counter and rule, guess points)

- [ ] All proposed changes applied verbatim or with documented deviations
- [ ] Appendix B open items for S4 removed
- [ ] Resampler (0b18ec) and clock (a24577) stories reference the final SPEC sections

## [claude] 2026-12-01 17:42 UTC
From 52b81c Gate 1: item 14 (analyzer blind zone ±12·fs/N Hz and minimum FFT size per scenario, N >= 2^18 for near-unity ratios) must be covered in this fold. Also reference SPEC §4.D's monotonic_ns time-base text (added by 52b81c) from the §5.6.2 rewrite. 52b81c will not touch §5.5.1, §5.6.2-§5.6.4, §5.7, §5.11 or OI-3..6.

## [fable] 2026-12-01 18:39 UTC · decision
Gate 1: APPROVE WITH CHANGES. Decisions 1-12 and acceptance additions in body. Re-buffer predicate (decision 3) and wobble wording (decision 10) confirmed by orchestrator as implementing the human's 2026-12-01 decisions; predicate marked provisional, validated by a24577.
