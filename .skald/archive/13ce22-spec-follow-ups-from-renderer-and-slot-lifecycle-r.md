---
title: "SPEC follow-ups from renderer and slot-lifecycle reviews (W_low δ margin, faults, valve)"
status: "done"
rank: 270
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec3"
released: "0.1.0"
created_at: "2026-12-02T02:28:31Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

SPEC follow-ups from the PR #59 (6e253b SlotRenderer) and PR #60 (891428 slot lifecycle) Gate 2 reviews. SPEC-only.

From PR #59 (Fable rulings on the worker's gaps):
1. **`W_low` has no δ margin (real gap):** §5.5.1/§5.5.3 "guarantees a full 2 ms fade" is false for δ > 0 — the F-frame fade can need one input frame more than `W − R`. Either add `ceil(ρ_nom·δ_max·(F+B)) + 1` to `W_low`, or specify zero-masking of reads past W during a watermark fade (what the renderer now does). Decide and state it.
2. §5.6.3: prime-skip formula subtracts a same-block discard; no skip on `Resumed`, `FinalSegment` or a `Primed` plan with `zero_from`.
3. §5.5.3: state the gap fade-out latching rule and the one-frame guard.
4. §5.5.3: a play-out zero may come one frame before the first `P_k ≥ at` (f64 rounding at the latch); gain is 0 at every frame with `P_k ≥ at`.
5. §5.12: add `render_faults`; TH-14: a render fault is an instant cut — state the exception (and the post-fault 2 ms fade-in).

From PR #60:
6. §5.3.4: Releasing → Free keeps the generation; a valve-freed slot that the render thread had bound goes Off then Bind; valve 100 ms measured from the control-side release time.
7. §5.3.2 / §5.4 step 1: the `state_gen` re-read in the network snapshot is load-bearing; a torn read counts as `unknown_session`. Optionally record the bit layout chosen in slot.rs.
8. §3 / §5.8: whether out-of-range saved strip defaults are rejected at config load or clamped (admit validates them).

## Acceptance

- [x] Items 1-8 applied; §4.D/§5.4 numbering stable; notes on c2fa21 where wording changes its contract

## [claude] 2026-12-02 02:52 UTC · context
From PR #59 round 2 (Fable): the renderer's zeros-past-W branch accepts a shortfall up to H frames (≈ ρ·δ·(B+F)+2; ~17 frames at B=7680, 2000 ppm; up to ~H/F gain in a reset-raise corner). Prefer adding the δ margin to W_low (item 1) over only documenting zero-masking. Also from a34ce8 handoff (telemetry SPEC gaps): render_faults in §5.12; meter windows not generation-tagged though §5.3.2 says all telemetry is; §5.12 should state counters are per session (reset at a new generation) and globals cumulative; state limiter gain-reduction is max-since-last-read with a single reader; hw-report fill min-max/trim range need runner-side history.

## [claude] 2026-12-02 02:52 UTC · decision
Gate 1: Fable-authored follow-ups (PR #59/#60/#61 Gate 2); pre-reviewed.

## [opus-spec3] 2026-12-02 03:08 UTC · handoff
Handoff (opus-spec3): items 1-8, the a34ce8 telemetry gaps and the PR #61 Gate 2 additions are applied. Ready for Gate 2.

**Item 1: decision (A).** `W_low` gets a δ margin. There was no cost: targets rise by 2-6 frames, ring fits move by at most 18 frames, and the closed-loop sim still passes.

New formula:
- `D = (2·fs_out + 1000·B)·fs_in/(1000·fs_out)`
- `M = ceil(D·δ_max) + 1`, with δ_max = 2000 ppm (the acquisition clamp)
- `W_low = ceil(D) + M + H`

Proof (SPEC §5.5.1):
- Take a block that starts with exactly `W_low` available, renders B frames, and is followed by an F-frame fade-out.
- Together they read up to `R + floor(φ + ρ(B+F−1)) + H`, with ρ ≤ ρ_nom(1+δ_max) and φ < 1.
- Because F−1 < 2 ms of output frames, that read stays below W.
- The bound is tight: the minimum slack is 0, at 44.1→48 kHz with B=1504. A unit test pins it.

Code changes:
- `plc::w_low_frames` uses the new formula, and the new const `plc::W_LOW_DELTA_MAX_PPM = 2000` sets δ_max.
- Clock test `w_low_delta_margin_uses_the_acquisition_clamp` ties that const to ACQ_CLAMP.
- `render.rs`:
  - The zeros-past-W branch is kept as defence only.
  - The module docs and the `process()` comment now say it is unreachable under the margin.
  - New probe `BlockReport::zeros_past_w`.
- Tests:
  - New `w_low_covers_a_full_fade_at_the_trim_clamp` (plc): all rate pairs, B up to 40 ms.
  - The B1 test is renamed `watermark_fade_with_positive_trim_stays_within_w`. It adds eps = +2500 ppm (the loop sits at its clamp) and asserts no fault and `!zeros_past_w`.
  - New `a_short_w_snapshot_reads_zeros_past_w_instead_of_faulting` exercises the defence. The W snapshot trails the ring by 12 frames, as when a snapshot is taken between the ring write and the W store.
  - `a_lying_w_within_h_still_faults` now removes 8 frames below W from the ring. A lie above W can no longer be reached under the margin.
  - Pinned values updated in plc, clock/tests.rs, render.rs, render_scenarios.rs and render_continuity.rs.

**Recomputed figures** (scratch script `wlow.py`, exact rationals; old → new):
- §5.5.1 W_low:
  - 48/48 B=480: 608 → 611 (M=3)
  - B=128: 256 → 258
  - 44.1→48 B=480: 562 → 565
  - 96→48: 1216 → 1220
  - 192→48: 2432 → 2438
  - 48→44.1 B=441: 611 → 614
  - 44.1→48 B=128: 238 → 240
  - 48/48 B=48: 176 → 178
- §5.6.4 worked examples (required → target):
  - 1047/1136 → 1050/1139 (23.81/25.83 ms)
  - 1136/1232 → 1139/1235 (23.73/25.73 ms)
  - 432/528 → 434/530 (9.04/11.04 ms)
  - ns variant 433/529 → 435/531 (9.06/11.06 ms)
  - target_latency row unchanged at 480/576
- Streaming ring fit (192→44.1, 40 ms, M=18, H=140): 22,796 → 22,814; +burst 32,396 → 32,414; margin 25,204 → 25,186.
- Priming occupancy:
  - 10 ms: 38,156 → 38,162 (margin 19,438)
  - 20 ms: 41,996 → 42,006 (margin 15,594)
  - 40 ms: 49,676 → 49,694 (margin 7,906)
  - fs_in ≤ 96 kHz at 40 ms: 24,838 → 24,848
  - Appendix B.1 row updated to match.
- The 64caf1 head rationale is not affected: required and target move together.

**Sim:** `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture` passes; 3 passed, no failures in any section.
- Loss-free matrix: 0 UR/OR and 0 rebuffers/reacquires in every cell.
- Thinnest margin: TH-6 lock 11.41 s ≤ 15 s (23.9 %).
- Burst-step 480→1024: every seed passes, tracking again 0.05-0.06 s after the step, 0 reacquires.
- Long-outage probes: 0 reacquires.

**SPEC changes** (post-change line numbers in docs/SPEC.md):
- §3.2 (218-224): config values are rejected, never clamped; this includes saved strip defaults (out-of-range, NaN, inf), and admit re-validates them as a backstop.
  - config.rs already does this (`Reader::float` range check, lines 950-955), so no code follow-up is needed.
- §5.3.2:
  - (993-994) meter windows are the exception to generation tagging.
  - (999-1025):
    - Releasing → Free keeps the generation.
    - Network snapshot: `state_gen` is re-read, and the re-read is load-bearing. A torn read is treated as not Active, dropped and counted `unknown_session`, with no retry loop.
    - Informative bit layout from slot.rs.
- §5.3.4:
  - Rows (1056-1057): the Free store; the valve's 100 ms run on the control clock from the release time (for a stall release, the poll's sampled now_ms).
  - "After the safety valve" (1123-1131): on Free, render nothing and drop the binding (Off); on a newer Active generation, Bind as new; never fade, park or ack the old generation.
- §5.4 step 1 (1164-1168): uses the snapshot; a torn snapshot counts `unknown_session`. The step numbering is unchanged.
- §5.5 "Render faults" (1359-1373):
  - definition, instant cut, `render_faults`, R moved to the block end;
  - ASRC reset at max(R, ring index), then an F-frame fade-in;
  - a missing kernel counts only when the block renders;
  - TH-14 tests also assert `render_faults == 0`.
- §5.5.1 (1377-1421): formula, margin rationale and proof, the defence clause (MAY read zeros for up to H frames), and the new examples.
- §5.5.3:
  - (1521-1522): the full-fade guarantee is tied to the margin.
  - (1537-1545), item 4: gain is 0 at every frame with P_k ≥ at; the first zero may come one frame early (f64 rounding at the latch), never late.
  - (1562-1585), item 3, Gap envelope:
    - Latch once the start falls within the block or the next 2 frames.
    - One-frame guard, which covers 2500 ppm over F+2 frames.
    - On late notice, fade from the current level.
    - Fade-in is positional.
    - Latches are dropped on Streaming entry and on blocks that render nothing.
    - Prune rule.
- §5.6.3 Start of Streaming (2046-2066, 2070), item 2:
  - `skip = max(0, min(fill − target − m, (W − R') − W_low))`, where m is the same-block discard.
  - No skip on a non-finite fill, on a Concealing resume, on the final-segment exit, or on a Primed exit with a known final segment pending (zero_from).
- §5.6.4: floor rationale (2119-2120), ring fits (2165-2170, 2185-2191), worked examples (2194-2195, 2202-2213).
- §5.8 (2413-2420): meters are not tagged (see §5.12); strip defaults are validated, never clamped by the caller.
- §5.9 (2454-2457): gain reduction is the maximum since the last read (running max plus atomic take-and-reset).
- §5.11 TH-14 row (2640): render-fault exception; the post-fault fade-in obeys TH-14. The TH ID is unchanged.
- §5.12 (2656-2702):
  - `render_faults` added.
  - Per-session counters with a publisher baseline; globals (malformed, unknown_session) are cumulative; u64 wrapping.
  - **Publish contract (normative):** publish after every on_datagram whatever the outcome, after every poll, and on every render block including Off and Release. Counts made after the last old-session publish go to the new session.
  - Absent part (never published, tag mismatch, retries exhausted) means "no data", not zero.
  - Meters: reported only with a current-generation render part, and the first reading after the render part's generation changes is discarded.
  - Limiter gain reduction: max since last read, single reader.
  - hw-report history comes from the runner (1 Hz samples).
- Appendix B.1 (3075): ring-fit figures.

No §4.D, §5.4 step or TH ID/heading changes.

**Notes added:**
- c2fa21: render faults, the after-valve Off/Bind rule, publish on every block, single limiter reader, use plc::w_low_frames.
- 9e8f77: torn snapshot means unknown_session, the ingest publish contract, absent parts, meter discard, single reader, config rejection.
- c8af7c: item 4's doc rewording is done here; the item-1 fade-audio assertion now applies to the new zeros test.

**Verification** (all `--locked`, CARGO_BUILD_BUILD_DIR=C:\cbs3):
- fmt --check, clippy --workspace --all-targets -D warnings, and doc -D warnings all clean.
- test --workspace passes in debug and in release.
- The clock_sim full set passes in release (above).

## [fable] 2026-12-02 03:16 UTC · decision
Gate 2 (Fable): APPROVE. W_low margin proven (brute force over 36 rate pairs × every B to 7680: min slack 0, never negative); ρ cannot exceed the 2000 ppm clamp via SlotClock; figures and SPEC items verified; 3/3 mutants caught; sim passes. Non-blocking: e20c97. c2fa21 must merge dev and re-run after this lands (textual render.rs conflict, no semantic one).
