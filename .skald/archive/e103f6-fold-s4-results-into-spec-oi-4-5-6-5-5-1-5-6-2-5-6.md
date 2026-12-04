---
title: "Fold S4 results into SPEC (OI-4/5/6, §5.5.1, §5.6.2, §5.6.3, §5.7)"
status: "done"
rank: 150
tags: ["epic:spikes", "model:opus", "release:0.1.0"]
blocked_by: ["f5826f", "f65934"]
assignee: "opus-s4fold"
released: "0.1.0"
created_at: "2026-12-01T15:53:39Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Only `docs/SPEC.md`, a pointer banner in `docs/design/clock-asrc.md`, and story files change; `spikes/` and SPEC §5.4, §4.A, §4.D, §5.8 untouched (5bd3a9 owns those)
- [x] Note §8.1–§8.8 applied; every departure from the note (binding corrections, Gate 1 decisions) listed in the handoff with its reason
- [x] `TBD (spike S4)` no longer appears outside the Conventions paragraph (incl. §9 "rubato or custom" and Appendix A row 6)
- [x] §5.11: TH-1/2/4/6/7 carry the binding values with the seed preamble (decision 6)
- [x] Re-buffer specified in §5.5.2, §5.3.4, §5.6.3, §5.6.4; `rebuffers` in §5.12; §7 M1 asserts it
- [x] §5.7 states the notch (±12·fs/N), blind zone (±19·fs/N) and minimum N per TH row; §5.6.2 cites §4.D `monotonic_ns`
- [x] §6.5 states wake-on-capture and the floor-step figure
- [x] Arithmetic re-checked: W_low 608 / 256 / 562 / 1216; required frames 1047 / 1136 / 432 / 480; "fits the ring" incl. head
- [x] Skald notes with the final section numbers on 0b18ec, a24577, 6e253b, a34ce8, acdf5f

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

- [x] All binding corrections above applied (thresholds, re-buffer counter and rule, guess points)

- [x] All proposed changes applied verbatim or with documented deviations
- [x] Appendix B open items for S4 removed
- [x] Resampler (0b18ec) and clock (a24577) stories reference the final SPEC sections

## [claude] 2026-12-01 17:42 UTC
From 52b81c Gate 1: item 14 (analyzer blind zone ±12·fs/N Hz and minimum FFT size per scenario, N >= 2^18 for near-unity ratios) must be covered in this fold. Also reference SPEC §4.D's monotonic_ns time-base text (added by 52b81c) from the §5.6.2 rewrite. 52b81c will not touch §5.5.1, §5.6.2-§5.6.4, §5.7, §5.11 or OI-3..6.

## [fable] 2026-12-01 18:39 UTC · decision
Gate 1: APPROVE WITH CHANGES. Decisions 1-12 and acceptance additions in body. Re-buffer predicate (decision 3) and wobble wording (decision 10) confirmed by orchestrator as implementing the human's 2026-12-01 decisions; predicate marked provisional, validated by a24577.

## [opus-s4fold] 2026-12-01 18:52 UTC · handoff
S4 fold done. Files changed: docs/SPEC.md, docs/design/clock-asrc.md (two banners only, decision 12), story files (notes on 0b18ec, a24577, 6e253b, a34ce8, acdf5f; this story). spikes/ and SPEC §4.A, §4.D, §5.4, §5.8 are byte-identical to the base (checked by script). origin/dev had no SPEC changes at finish (5bd3a9 not merged), so there was no re-merge.

SPEC sections changed
- §5.1: the callback's sender wake is now required, not optional (consistent with §6.5).
- §5.3.4: Priming exit per note §8.9. Streaming and Concealing rows gain "Re-buffer → Priming (tested first)". Stall output: "target can be up to 100 ms" became "above 50 ms", because the head can push it past 100 ms.
- §5.5.1: note §8.4 with H; 96 kHz example added.
- §5.5.2: re-buffer bullet (decisions 3 and 4).
- §5.5.3: "drains into a pending list" (decision 11); last bullet per §8.9.
- §5.6.2: rewritten.
- §5.6.3: rewritten.
- §5.6.4: rewritten (decision 2).
- §5.7: rewritten.
- §5.11: preamble plus TH-1/2/4/6/7.
- §5.12: `rebuffers`.
- §6.5: wake-on-capture and the delay-floor step.
- §7 M1: items 5 and 6.
- §9: resampling.
- Appendix A row 6.
- Appendix B: OI-3/4/5/6 and three new B.1 rows.
- TH numbering and section numbering are unchanged.

Departures from note §8, with reasons
1. §8.10 not applied for TH-4/6/7. Binding values used instead: TH-4 in-band, 20–24 kHz reported, N = 80 non-normative; TH-6 15 s with no degraded bound; TH-7 ±8 ppm peak, ≤ 3 ppm rms constant, ±10 ppm on ramps ≤ 0.3 ppm/s. Reason: binding corrections, decisions 1 and 6.
2. §5.11 preamble added: simulation thresholds under i.i.d. one-sided jitter at budget, ≥ 20 seeds × matrix, committed seed set, correlated jitter a stated limitation. Reason: decision 6.
   - Also redefined "After lock" to exclude re-acquire/re-buffer intervals and the time after an injected loss. Reason: TH-7/8/10 are unmeetable during a re-acquire, and this is how the sim measures them (sim.rs after-lock metrics).
3. §8.4: added "after the re-buffer test (§5.5.2)". Reason: decision 4 ordering.
4. §8.5: four additions.
   - Time-base bullet citing §4.D monotonic_ns (52b81c item).
   - Render timestamp is the wake-up time while OI-3 is open; the device-clock SHOULD applies once OI-3 closes (decision 8).
   - Min-delay window rules spelled out exactly per clock.rs 179–209: spacing EMA seeded by the first interval, α 0.05; the first point seeds the DLL and is not a candidate; the window closes on a point ≥ win after win_start; the closing point opens the next window. σ_e² EMA with α = min(Δt/2 s, 1). Reason: decision 9, matching the sim.
   - fd made precise: max(0, delta(frame_index, next_frame)), computed even when the timeline start was already pending, as the sim does.
5. Two gap-fills marked provisional in B.1; neither is simulated.
   - Arrival DLL re-init after RESET_STREAM or the first timeline after Idle, where the jump is unknown.
   - Render DLL re-init plus a loop restart as for a session's first Streaming on output device (re)open. Reason: a new device may have a different clock, and Y_j breaks.
   - Also added "one render DLL MAY serve every slot".
6. §8.6, "target changes after lock" replaced per decision 4:
   - a re-buffer resumes in tracking with δ = I and no re-acquire;
   - any other change in Streaming re-acquires with I kept;
   - a change landing while Concealing re-acquires on resume. This deviates from the sim, which never re-acquires for a change made outside Streaming;
   - a change in Priming has no loop effect.
   Other §8.6 changes:
   - The per-block update order (I', δ_raw, clamp, slew, anti-windup) and the 0.5 s error average are written out exactly as in clock.rs.
   - "A change of target restarts the hold" now applies after lock as well. Minor sim deviation: the sim restarts the hold only for pre-lock changes, and reacquire() zeroes the hold anyway.
   - Re-prime without a lock: "acquisition with δ = I = the last trim". The note said "with that seed"; this follows the sim (lp.delta()).
   - "First lock is per bound generation" (decision 2), plus device reopen (item 5).
   - Wobble wording per decision 10.
7. §8.7 restructured per decision 2.
   - required_frames rename and target_ms line moved into the hysteresis text.
   - Kept the observed_burst/render_period/cap bullets and deleted the "PI tracks target changes / never steps the read position" bullet.
   - Exact sim.rs 456–514 semantics: pre-lock held = max(held, fresh); rise head = fresh on a size change, else max(held, fresh); fall test against 2·max(held, fresh), then target = required + fresh, held = fresh; period_ms is element n/2 of the sorted last ≤ 32, with the capture_block_frames fallback below 8 samples.
   - Head bound ≤ 25 ms derived and stated.
   - The note's "rise > 2 ms re-buffers" is replaced by the decision 3 predicate. The sim mismatch is recorded in B.1 (PROVISIONAL, validated by a24577).
   - Observation: with capture_block_frames = 0, period_ms falls back to 0 ms, so the head is max(1, 1.5·observed) up to 5 ms, or 1 ms once a "size change" is assumed. Stated in the text, not otherwise handled. The sim always has a hint.
8. Ring-fit sentence rechecked including the head (script): worst 118 ms + H = 22,796 frames at 192 kHz in and 44.1 kHz out with a 40 ms render period; 32,396 with one more 50 ms burst, which is < 38,400. Stated for a render period ≤ 40 ms; SPEC bounds WASAPI periods nowhere.
9. §8.8 additions.
   - TH-4 in-band and the non-normative N = 80 option.
   - Blind-zone table and the minimum N_fft per TH row (52b81c item 14). Minimums I derived: 44.1→48 2^16 and TH-4 2^16; S4 measured everything at 2^20, as stated.
   - Close-in level defined as the power between the ±12-bin and ±2 Hz notch edges.
10. §8.9 changes.
    - §5.5.2 re-buffer per decisions 3 and 4, not the note's 2 ms rule.
    - The §5.4 step 5 companion was not applied (5bd3a9 owns §5.4). The DLL shift is fully specified in §5.6.2 instead; 5bd3a9 may want a cross-reference in step 5.
    - §5.3.4 and §5.5.3 as the note says, plus decision 5's re-buffer rows.
11. §8.3's OI-3 suggestion is applied as decision 8 says: the S4 finding plus `TBD (spike S1)`.
12. §6.5 now requires wake-on-capture. Timed polling is forbidden even at ≤ 1 ms, replacing "MUST NOT rely only on polling > 1 ms". The +0.5 ms floor step gives ~81 ppm (the review figure, quoted, not re-derived; a continuous 2nd-order estimate gives about 107 ppm DLL rate peak before PI filtering).
13. §7 M1 has a ramp scenario (−30 ppm + 0.3 ppm/s) and a burst-step run.
    - The burst-step run asserts rebuffers == 1 per decision 6. I also added: TH-9 and TH-14, at most 1 underrun (the sim shows 1, before any estimator can see the step), and tracking again within 15 s of the step (the sim shows 3.5 s). Reviewers may trim these.
    - Item 6 points at the §5.7 FFT lengths.

Arithmetic checked by script: Kp/Ki 4603/8277 and 349.0/21.15; K1/K2 0.2147/0.02351; 4/K1 18.6 s; H 32/35/64/128/140; W_low 608/256/562/1216 (plus 238/512); required 1047/1136/432/480; head max 25 ms; 2000 ppm = 3.46 cents, 150 ppm = 0.26 cents; blind zones ±13.9/±3.5/±0.87 Hz.

## [steven] 2026-12-01 19:04 UTC · decision
Human decisions 2026-12-01 (from PR #44 Gate 2 round 1): (1) loss-free CI runs must have zero re-acquisitions after first lock (add reacquires counter); (2) freeze the observed_burst window and target-fall timer while Idle so resume neither re-acquires nor wobbles; (3) capture_block_frames >= 1 is a protocol requirement (client_hello with 0 rejected as bad_format); (4) if a24577 finds TH-6/TH-7 failures on the full M1 matrix it reports worst cases and stops for a human decision.

## [opus-s4fold] 2026-12-01 19:12 UTC · handoff
Gate 2 fix round 1 done. Story left in review. origin/dev (PR #41) is merged in.

Merge
- B1: the only conflict was .skald/stories/a34ce8; I kept both notes and the later updated_at.
- SPEC §4.D, §5.4 and §5.8 are identical to origin/dev (checked by script).
- §4.A differs from origin/dev only in the capture_block_frames change.
- Checked my sections against dev's new §5.3.3 and §5.4 text: arrival-only drops and the "gap fill counts as written" rule are consistent with §5.6.2 and §5.6.4. Resync is now referenced as §5.4 step 4's seq_synced = false baseline.

Blocking items
- B2 §5.6.2: the time base is "the clock that produces BlockInfo::timestamp_ns (§4.D)": monotonic_ns for real backends and the wall-clock mock, mock::VirtualClock for the virtual mock. Arrival and render timestamps MUST come from that one clock. The a24577 note is corrected in place, and a new note is added.
- B3: added the `reacquires` counter to §5.12, defined in §5.6.3: each tracking -> acquisition transition after the first lock, including an applied pending one; a re-buffer is not one.
  - §7 M1 loss-free runs assert reacquires == 0 and rebuffers == 0.
  - §5.11 "after lock" now lists its three exclusions explicitly. A re-acquire is excluded until the lock block (which is measured). A re-buffer is excluded until the first Streaming block in tracking after the resume (which is measured, as in sim.rs).
- B4 §5.6.3: the loop is frozen in Streaming while a known final segment is pending or either DLL has no point. Frozen means I, δ, e_f, ē, hold, mode and time in acquisition are held, and ρ comes from the held δ.
  - §5.6.2 defines "has a point" and adds `has_point` to the published tuple. It is published (Release) before that datagram's Reset is pushed.
  - The §5.3.4 Priming exit cites has_point.
  - The §5.5.2 re-buffer test in Streaming requires the arrival DLL to have a point.

Human decisions
- N1 pause freeze (§5.6.4, provisional in B.1): the burst window and its "10 s of data" count age only while the tracking record has idle = false. The target update (target_frames, held, fall timer) is skipped while Idle.
- capture_block_frames >= 1: §4.A.3 row, the bad_format reason row and the §4.A.5 validation step are updated, and the B.1 row now records the ruling. The "0 ms when the hint is 0" text is removed.
  - I also capped the hint at 50 ms in §5.6.4 (hint_ms). Without the cap, a large hint breaks the stated "at most 50 ms" bound, the 25 ms head bound and the u32-ns packing.
  - I did NOT create the decoder code story; the coordinator should create it.
- Wider matrix: the §5.11 preamble has the "report worst cases and stop for a human decision" sentence and the S4 validation scope (B in {128, 480}, no 96 kHz, one seed, 1 ppm/s ramps).

Non-blocking items
- N2/N3 §5.6.2 timeline starts have three rules (provisional, B.1):
  - Shift by -fd only if: no RESET_STREAM, same session and epoch, not Idle, not a resync baseline, the DLL has a point, fd >= 0, and |fd - fd_exp| <= r·(observed_burst_ms + 10 ms)/1000, where fd_exp = r·(t_k - t_last) - frame_count. A script checked the tolerance against the burst structure for bursts of 1–50 ms: the worst structural difference is one burst minus one datagram, which leaves at least 10 ms for jitter.
  - Re-initialise on a new session, epoch or format, a resync baseline, or a negative or implausible jump. Re-init clears everything, including S, the pending burst point and the window.
  - DEPARTURE from the review text: RESET_STREAM and the first timeline after Idle now RE-PHASE instead of re-initialising. The DLL keeps r, n, T, σ_e² and S, drops pending points, and takes the phase from the best point of the next min-delay window (no point until then). The first interval does not update S. A DLL waiting for its phase point is re-phased again rather than re-initialised.
  - Reason for the re-phase: N1 asks that a resume after a pause neither re-acquires nor wobbles. A full re-init restarts the rate at nominal with least-squares start-up while the loop resumes in tracking. Re-phasing from a min-delay window also avoids the failure of the sim's single-point re-seed variant (TH-15, design note §6.7), which B.1 cites.
  - "Resume in tracking after a re-init or re-phase" is marked provisional in B.1.
- N4: §5.5 has a per-block order list:
  1. render DLL point;
  2. per slot: drain, target (skipped while Idle), fill (if the arrival DLL has a point), re-buffer test, state checks, PI, render.
  §5.6.3 now states:
  - a target change while already in acquisition restarts the hold and the error average but not the 0.5 s minimum;
  - a change while frozen in Streaming, or while Concealing, leaves a pending re-acquire, applied at the next Streaming update and cancelled on entry to Priming or Idle;
  - Priming, Stalled and Idle have no loop effect.
- N5 §5.6.4: observed_burst_ms and period_ms are published as one AtomicU64 (u32 ns each, both at most 50 ms), stored with Release before W is published and loaded with Acquire once per block.
- Departures 8 and 13: B.1 rows added for the render period <= 40 ms assumption (WASAPI is unbounded) and for the burst-step extras (at most 1 underrun, tracking within 15 s). rebuffers == 1, TH-9 and TH-14 stay normative.

Extra items from the acdf5f Gate 2 review
1. A foreign-generation Reset, or a late event (at <= R), while audible fades out over F from the current level (§5.5.3).
2. The final-segment test in check 1 uses R + φ + debt. Check 2 was changed to match.
3. The re-buffer test also runs during a low-watermark fade-out. A pending EOS or same-generation Reset excludes it in both states. A foreign Reset at the front of the list does not block it.
4. Priming is held for at least one block after any Reset rebind (§5.3.4 row and §5.5.3).
5. Canonical position P_k = R + φ + ρ·k. Fades are latched, and R can pass `at` by up to F·ρ frames, which are consumed as zeros.
6. Pending-list overflow: EOS dropped, newest Reset kept (it replaces the newest entry), counted as the new §5.12 counter `pending_overflow`.
   - My addition: a Gap is also dropped on overflow; the review did not say.
   - The pending-list capacity is "fixed, allocated with the slot"; no number is given.
7. Envelopes are integer levels 0..F combined by minimum, never multiplied.

Notes added or updated: a24577 (corrected in place, plus a new note), 6e253b, a34ce8 (two), acdf5f (two).

Arithmetic script re-run; all earlier figures unchanged. New checks: u32 ns holds up to 4.29 s; plausibility tolerance as above.

## [steven] 2026-12-01 19:20 UTC · decision
Human decisions 2026-12-01 (PR #44 Gate 2 round 2 escalation): resume behaviour after pause/RESET = option (b) re-phase with a provisional phase (has_point from the first offered point, overwritten by the first window's best point; no onset clipping). Final human-authorized commit applies (b) + N1-N6 + PLC alignment, followed by a targeted Fable check.

## [opus-s4fold] 2026-12-01 19:23 UTC · handoff
Gate 2 round 2: final commit implementing the human decision (option b) and the small fixes. origin/dev merged first (949e1b3; no SPEC changes came in). Story left in review. §4.D, §5.4 and §5.8 are identical to origin/dev (checked by script).

B1: re-phase with a provisional phase (§5.6.2, B.1)
- The rate is kept.
- The first offered point sets p and t_p (no loop step) and has_point.
- The first min-delay window's best point overwrites the phase (no loop step).
- The cost is stated: a one-off correction of up to the jitter (about 0.6 ms) entering the tracking loop, slew-limited to 8 ppm/s. There is no onset clipping; I searched the SPEC and no other text implies it.
- The "has a point" definition is updated.
- Ring fit re-checked by script (scratchpad s4ring2.py). Priming occupancy is at most target + 2 bursts + one render period. Worst cases (50 ms bursts, 192 kHz in, 44.1 kHz out unless stated):
  - render period 10 ms: 38,156 frames, which fits;
  - render period 40 ms: 49,676 frames, which does NOT fit;
  - fs_in ≤ 96 kHz at 40 ms: 24,838 frames, which fits.
  I stated this honestly: the overflow corner (176.4/192 kHz, render period > 10 ms, bursts near 50 ms) ends in ingest `overrun` drops. The B.1 render-period row is updated.
- §7 M1 item 5 has a new pause/resume run (EOS at 25 s, resume at 30 s, plus a RESET_STREAM variant). It asserts reacquires == 0, TH-8, and a resume delay ≤ target_ms + one render period.

Small fixes
- N1: a re-phase of a DLL that was re-initialised but not yet seeded leaves it re-initialised.
- N2: per-block step 6 is per state, not one ordered list.
- N3: per-block order step 1 is the W snapshot (Acquire) before the drain. Steps are renumbered, and the two §5.6.4 references now say step 3.
- N4: "at the front of the pending list" in §5.5.1 (exemption), §5.5.2 check 1, the re-buffer conditions, and the §5.6.3 freeze.
- N5: a publish-order bullet: the shifted p, or has_point = false, is published (Release) before the Reset push.
- N6: the pending-list capacity is 256 (SLOT_EVENT_CAPACITY).

PLC alignment
- §5.3.4 Priming row and §5.5.3: "the Priming exit is not taken in the block that applies a Reset rebind" replaces "held at least one block".
- §5.5: ρ guard, clamping ρ to ρ_nom × [0.5, 2]; non-finite or non-positive ρ becomes ρ_nom.

Notes: a24577 has a new note on validating the provisional phase and the pause/resume run.

## [fable] 2026-12-01 19:28 UTC · decision
Gate 2 targeted final check (Fable) on d6c4625: APPROVE WITH FOLLOW-UP. Option (b) implementable; N1-N6 and PLC alignment match plc.rs at dc1309d. Follow-ups: 88fc99 (ring 57,600), 68b97d (TH-7/TH-10 post-re-phase exclusion, pause/resume bound, cost text).
