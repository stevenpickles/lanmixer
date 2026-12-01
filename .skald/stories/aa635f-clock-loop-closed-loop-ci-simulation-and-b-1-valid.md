---
title: "Clock loop closed-loop CI simulation and B.1 validation"
status: "ready"
rank: 590
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["68b97d", "88fc99", "a24577"]
created_at: "2026-12-01T19:58:59Z"
updated_at: "2026-12-01T21:08:16Z"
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
