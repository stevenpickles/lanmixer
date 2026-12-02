---
title: "Clock loop closed-loop CI simulation and B.1 validation"
status: "ready"
rank: 590
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["64caf1", "68b97d", "88fc99", "a24577"]
created_at: "2026-12-01T19:58:59Z"
updated_at: "2026-12-01T22:31:31Z"
---
## Requirements

Part B of the clock-recovery split (Gate 1 of a24577, Fable). Build a deterministic closed-loop CI simulation of the production clock (a24577) with the production `PlcCore`, a model ingest emitting the same `ArrivalPre`/`Arrival` as the real one, and a modelled ASRC (read position `P = R + φ` advancing `ρ` per output frame, as in `spikes/s4-clock-asrc/src/sim.rs`). Validate SPEC §5.11 thresholds and the provisional Appendix B.1 rows across the §7 M1 item 5 matrix.

Human stop rule (e103f6): if TH-6/TH-7 fail on the full matrix, report worst cases and stop for a human decision — no seed swapping, retuning or threshold edits.

## Acceptance

Seeds 1..=20, each XOR an FNV-1a hash of the scenario name; every run 60 s.

- [ ] Loss-free matrix: 5 scenarios × capture {48, 128, 480, 1024} × render {48, 128, 480, 1024} = 80 cells. Per run: TH-6 lock ≤ 15 s from first Streaming block; TH-7 peak ≤ 8 ppm and rms ≤ 3 ppm (ramp: peak ≤ 10 ppm only); TH-8 `|Δδ|/T_block` ≤ 10 ppm/s from the block after a lock or resume; TH-9 on every Streaming block; TH-10 `|fill_ms − target_ms|` ≤ 0.5 ms; TH-11 `W − (R + φ) ≥ ρ·B` at block start and occupancy < `SLOT_RING_FRAMES`; TH-12 zero underruns/overruns after 10 s; `rebuffers == 0`, `reacquires == 0`
- [ ] "After lock" = Streaming, in tracking, at/after the lock block, less the three §5.11 exclusions and 68b97d's post-re-phase window
- [ ] Burst-step: `rebuffers == 1`, TH-9; provisional: ≤ 1 underrun after the step, tracking within 15 s
- [ ] Pause/resume (EOS and RESET_STREAM variants): `reacquires == 0`, TH-8 across the resume, resume delay per 68b97d, target and burst word unchanged across the pause, TH-7/TH-10 after the exclusion; report the transient's peak and duration
- [ ] 200 ms dropout (shift): TH-15, `reacquires == 0`
- [ ] Implausible jump (re-init): resumes in tracking; TH-15 reported and asserted as provisional
- [ ] CI: default `cargo test` runs seeds 1..=2 in ≤ 60 s debug; the 20-seed run is `#[ignore]`, run in release on Windows and Linux, table in the handoff
- [ ] Determinism: two same-platform runs give byte-identical metrics; single thread, no wall clock
- [ ] SPEC B.1 note per provisional row: validated, or the measured failure
- [ ] Stop rule: on any TH-6/TH-7 failure in the 20-seed run, post a `--kind question` note and stop unmerged. Note holds: per scenario × capture × render passes/20, worst lock time, worst TH-7 peak and rms, worst TH-10; every failing (scenario, blocks, seed, TH, measured, limit); the five thinnest passing margins

## Gate 1 decisions (Fable, from a24577 Gate 1)

1. One virtual u64-ns timeline feeds both sides; no `MockCapture`/`VirtualClock` (that is 2bacdb's job).
2. Jitter: exponential with mean = p99 / ln 100 — 0.6 ms arrival per capture block (plus the spike's 0.3 ms fixed delay and 5 µs datagram spacing), 0.1 ms per render block, clamped monotonic.
3. Rate-conversion scenarios use +100 ppm drift; matrix is the full capture × render cross product (S4 precedent).
4. A short Gate 1 re-check is due at claim time, once a24577, 68b97d and 88fc99 are merged, to confirm the exclusion wording and acceptance.

## Out of scope

- Real ASRC and audio samples, 2 % loss and NaN injection, TH-13/TH-14, loop-driven TH-1/TH-2, mock-backend runs, telemetry, render wiring, SPEC edits beyond the B.1 notes.

## [claude] 2026-12-01 20:58 UTC · context
From PR #48 (68b97d) Gate 2 and human decision 2026-12-01 (60 s post-re-phase TH-7/TH-10 exclusion accepted for 0.1.0): acceptance must change at claim-time Gate 1 re-check: (1) pause/resume runs last >= 120 s (TH-16 exception), not 60 s; (2) TH-7/TH-10 asserted from window end to run end; (3) add rebuffers == 0 and no underrun to pause/resume; (4) resume delay <= target_ms + 2 render periods, measured per §7 M1 wording; (5) extend the stop rule to any post-window TH-7/TH-10 miss (report step size, peak, settle time); (6) add a B.1 note for the post-re-phase window row. This story is the named validator of the window (not a24577).

## [claude] 2026-12-01 21:08 UTC · context
From PR #50 Gate 2 (Fable): model the one-block ρ lag (post_block output applies next block); probe TH-15 with long outages (10–30 s) since k2 = K2·Δt is unbounded; confirm SPEC 'locked in this generation' (§5.6.3) does not force acquisition after a pause. From PR #48 round 2: rewrite the validation context from current SPEC §5.11/§7 M1 (pause/resume ≥ 120 s, TH-7/TH-10 from window end, report-and-stop at window end); the old 68b97d note on a24577 is superseded. Note: on x86-64 CI a Relaxed-only seqlock is indistinguishable; ordering correctness rests on review.

## [opus-spec2] 2026-12-01 21:18 UTC
From 070a65 (SPEC clock follow-ups), wording changes for the simulation. Lines are on branch feature/070a65/spec-clock-followups.
- §5.5 "One-block ρ lag" (~1276-1290): the simulation MUST model it. The ρ from block j's PI update drives block j+1. The PI error is at the post-skip, post-discard read position.
- §5.6.2 "Long gaps" (~1545-1556) and the new B.1 row "DLL gain k2 = K2·Δt after a long gap" (~2716): k2 is unbounded. One point moves r by K2·Δt·(e/r), about 7 ppm per second of gap at 0.3 ms error. Please probe TH-15 with shifted outages from about 3 s (the §5.3.4 stall release bounds production at about 3.1 s) up to 10-30 s (the review's case, which needs a harness that skips the release). Report the rate jump, the peak |δ − d| and the TH-15 recovery, so that a k2 bound can be decided. Add the result to that B.1 row.
- §5.6.2 device (re)open (~1740-1760): slots re-prime, the loop restarts as a first Streaming, and fs_out may change. That B.1 row stays provisional and is unsimulated; it is not in your matrix unless Gate 1 adds it.
- §5.6.4 fs_in change within a generation (~2048): the target state is cleared and the lock is kept. That matters only if a format-change scenario is simulated.

## [opus-spec2] 2026-12-01 21:29 UTC
From 070a65 Gate 2 round 1. Lines refer to post-change docs/SPEC.md.
- §5.5 "One-block δ lag" (~1276-1305): model it on δ. Block j+1 renders with ρ_nom·(1+δ_j). TH-8 and TH-9 are judged on the δ and the mode as step 7 leaves them, not on the lagged applied value.
- §5.6.3 (~1884-1893): with B < F (render 48 at 48 kHz), a re-buffer fade spans blocks, and no re-acquire may happen while it is latched. The merged code currently counts one (fixed by 8cf6ce), so the burst-step run at render 48 may show reacquires = 1 until 8cf6ce lands.
- The k2 B.1 row wording is corrected: at the 3 s release, about 20 ppm for 0.3 ms and 45 ppm for 0.6 ms.

## [steven] 2026-12-01 22:19 UTC · decision
Human decisions 2026-12-01 on the stop rule: (1) TH-7 peak/rms judged from 5 s after each lock switch, ±16 ppm peak inside that window; (2) minimum head 2 ms (story 64caf1) — zero-re-acquire rule kept. After 64caf1 merges: merge origin/dev, apply the settle-window mask exactly as 64caf1's SPEC text defines it, re-run the full set (Fable predicts 1600/1600), then finish. Not before.

## [opus-head] 2026-12-01 22:31 UTC
From 64caf1 (2 ms minimum head, TH-7 post-lock settle window): the exact TH-7 mask, as defined by SPEC §5.11 "Post-lock settle window". Apply it after merging origin/dev once 64caf1 is merged.

- Lock switch: a block whose loop mode is tracking at the end of the block, whose previous block ended in acquisition, and which is not a Start of Streaming (cause != Primed). This is the harness's existing `lock_switch = b.tracking && !prev_tracking && !primed`. Every one opens a window: the first lock, each re-lock after a re-acquire, and a lock after a re-init. A Primed block that resumes in tracking opens none.
- Window of lock-switch block j: block j and every later block i with sum of B over blocks j..i-1 < 5 * fs_out (output frames; every block counts, whatever the state). With a constant B: (i - j) * B < 5 * 48_000, i.e. i - j < 500 at B = 480, i - j <= 234 at B = 1024, i - j < 1875 at B = 128, i - j < 5000 at B = 48. A block is "settle" if it is in any window; in practice the window of the latest lock switch (a later switch only extends it).
- Per block, first match wins: (1) not after_lock, or in one of the three §5.11 exclusions (re-acquire until re-lock, re-buffer until tracking resume, loss onward) -> no TH-7; (2) in the 68b97d post-re-phase window (your `th7_mask` false) -> no TH-7 at all, not even the 16 ppm bound; (3) settle -> |delta - d| <= 16 ppm peak only (constant and ramp), not in the rms; (4) otherwise -> steady state: peak <= 8 ppm and rms <= 3 ppm, or ramp peak <= 10 ppm.
- The settle window does not pause or extend for a re-buffer, loss or post-re-phase window; blocks leaving those exclusions while it is still open fall under (3).
- TH-7 only. TH-6, TH-8 (from the block after a lock switch), TH-9..TH-12, TH-10 and the reacquires/rebuffers/underrun counts are unchanged: keep TH-10 over every after_lock block, settle or not.
- Report the settle-window peak separately (new check "TH-7 settle peak <= 16"). The B.1 row "Post-lock settle window for TH-7" names aa635f as the validator; add the measured worst settle peak and steady-state peak/rms there.
- The 2 ms minimum head (clock.rs MIN_HEAD_NS) also shifts every pre-lock target by +1 ms of fs_in frames (for example 1184 -> 1232 at 48 kHz, 10 ms bursts); any harness constant built on the old 1 ms head needs the same update.

## [opus-head] 2026-12-01 22:31 UTC
From 64caf1, scratch check (not committed): ff3395f + merge of dev 7d5a138 + the 64caf1 change, with this mask, and sim.rs adapted to the 8cf6ce API (BlockInput rho = pre.rho; post_block returns nothing, so rho_out = pre.rho; PostBlockInput.rebuffer_fade_latched = plc.rebuffer_fade_latched()). Release, seeds 1-20 loss-free matrix: 1600/1600, worst settle peak 8.25 ppm (48k +100, 1024/1024, seed 17), worst steady TH-7 peak 5.39 ppm, ramp 4.66, rms 1.71, lock 11.41 s, 0 rebuffers/reacquires. Event runs not re-run.
