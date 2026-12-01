---
title: "Clock loop closed-loop CI simulation and B.1 validation"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["68b97d", "88fc99", "a24577"]
assignee: "opus-sim"
created_at: "2026-12-01T19:58:59Z"
updated_at: "2026-12-01T21:16:41Z"
---
## Requirements

Part B of the clock-recovery split (Gate 1 of a24577, Fable). Build a deterministic closed-loop CI simulation of the production clock (a24577) with the production `PlcCore`, a model ingest emitting the same `ArrivalPre`/`Arrival` as the real one, and a modelled ASRC (read position `P = R + φ` advancing `ρ` per output frame, as in `spikes/s4-clock-asrc/src/sim.rs`). Validate SPEC §5.11 thresholds and the provisional Appendix B.1 rows across the §7 M1 item 5 matrix.

Human stop rule (e103f6): if TH-6/TH-7 fail on the full matrix, report worst cases and stop for a human decision — no seed swapping, retuning or threshold edits.

## Acceptance

Re-checked at Gate 1 (Fable, after a24577/68b97d/88fc99 merged); this list replaces the earlier one. Seeds 1..=20, each XOR FNV-1a(scenario name). Runs last 60 s, except pause/resume (120 s).

- [ ] Harness in `crates/lanmixer-dsp/tests/clock_sim/` wires the real `SlotIngest` (+ `poll`), `ArrivalClock::hook`, `ClockShared`, `RenderDll`, `SlotClock` and `PlcCore` exactly as `tests/clock_ingest.rs` does; only the ASRC is modelled (`R + φ` advances by `plan.rho × render_frames`)
- [ ] One-block ρ lag modelled: `post_block`'s ρ is fed to the NEXT block's `BlockInput::rho`; a test fails if the same-block ρ is used
- [ ] Loss-free matrix: 5 scenarios × capture {48,128,480,1024} × render {48,128,480,1024} = 80 cells. Per run: TH-6 lock ≤ 15 s from the first Primed block; TH-7 peak ≤ 8 ppm and rms ≤ 3 ppm (ramp: peak ≤ 10 ppm only); TH-8 ≤ 10 ppm/s from the block after a lock; TH-9 every block; TH-10 ≤ 0.5 ms; TH-11 `W − (R+φ) ≥ ρ·B` at each Streaming block start and occupancy < `SLOT_RING_FRAMES`; TH-12 zero underruns/overruns after 10 s; `rebuffers == 0`; `reacquires == 0`
- [ ] "After lock" = Streaming, tracking, at/after the lock block, less the three §5.11 exclusions and the post-re-phase window
- [ ] Burst-step (capture 480→1024 at 30 s, render 480): `rebuffers == 1`, TH-9; provisional: ≤ 1 underrun after the step, tracking within 15 s
- [ ] Pause/resume, 120 s, 480/480, +100 ppm, two variants (EOS at 25 s + resume at 30 s; RESET_STREAM at 25 s with no pause): `last_timeline_action() == Rephase`; `reacquires == 0`; `rebuffers == 0`; zero underruns over the whole run; resumes in Tracking; TH-8 across the resume; TH-9
- [ ] Pause/resume: `target_frames` and the burst word are identical before the pause and at the first block after resume (pause freeze)
- [ ] Pause/resume: TH-7 and TH-10 asserted from lock to the EOS/RESET datagram, and from the window end to the run end. Window end = 60 s of summed `T_block` over PI-updating blocks, counted from the first block that reads the overwritten DLL; assert it falls before 100 s
- [ ] Pause/resume: resume delay ≤ `target_ms` + 2·T. Start = arrival `t_k` of the first datagram of the new timeline. End = `t_j + k/fs_out` of the first output frame with canonical position `R + φ + ρ·k ≥ Reset.at` and `BlockPlan::gain(k) > 0`
- [ ] Pause/resume report per seed: overwrite step (ms), peak `δ − d`, time back within ±8 ppm, time `e_f` back within ±0.5 ms
- [ ] 200 ms dropout at 30 s (sender keeps capturing): `Shift(fd)`, TH-15 (fill within ±0.5 ms within 5 s of the first accepted datagram, staying there; δ below the clamp), `reacquires == 0`
- [ ] Implausible jump at 30 s (`frame_index += fs_in`, no time gap): `Reinit`, resumes in Tracking; TH-15 asserted as provisional
- [ ] Long-outage probe, report-only (asserts TH-9 and finite state only): shift outages of 2.9, 10, 20, 30 s with no slot release modelled, plus a 30 s EOS pause. Report arrival-DLL `Δr` (ppm) at the first step, peak `δ − d`, TH-15 recovery time. Post the table as a note on 070a65 (item 7), stating which cases §5.3.4's 3 s release makes unreachable
- [ ] Determinism: two same-platform runs give byte-identical report text; single thread per run, no wall clock, no `HashMap` iteration
- [ ] CI default (debug `cargo test`): seed 1 over the 80 cells, one `#[test]` per scenario; seeds 1..=2 for burst-step, both pause/resume variants (120 s), dropout and jump. Whole binary ≤ 60 s wall in debug, measured and stated in the handoff. If over, default drops to the 30 cells with capture == render plus (48,1024) and (1024,48)
- [ ] Full set: 20 seeds × everything, `#[ignore]`d, run by a new `clock-sim` job in `ci.yml` (windows-latest, ubuntu-latest) in release, added to `ci-ok`'s `needs`; results table from both OSes in the handoff
- [ ] B.1 note (validated, or the measured failure) on each row: re-buffer predicate; arrival DLL at a timeline start; post-re-phase window; resume in tracking after re-init/re-phase; pause freeze; burst-step extras. No other SPEC edits
- [ ] Stop rule: on any TH-6/TH-7 failure in the 20-seed matrix, or any seed with `δ` outside ±8 ppm or `e_f` outside ±0.5 ms at the window end, or any post-window TH-7/TH-10 miss: post a `--kind question` note and stop unmerged. No seed swapping, retuning, window or threshold edits
- [ ] Stop-rule note holds: passes/20 per scenario × capture × render; worst lock time, TH-7 peak and rms, TH-10; every failing (scenario, blocks, seed, TH, measured, limit); the five thinnest passing margins; for window failures the step size, peak and settle time
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; no new dependencies

## Gate 1 decisions (Fable, re-check — supersede the earlier list)

1. Ingest: the real `SlotIngest`, not a model (B.1's timeline-start row is about `fd`, `idle`, `timeline_start` and resync as ingest produces them). Build `Header` directly, reuse one static zero payload, drain the ring to `R` as `clock_ingest.rs` does.
2. Location: `crates/lanmixer-dsp/tests/clock_sim/main.rs` with modules `rng`, `sim`, `scenarios`, `report`. No new crate; `lanmixer-testkit` must not depend on the crates under test.
3. RNG: port `spikes/s4-clock-asrc/src/rng.rs` verbatim (xoshiro256**, SplitMix64, FNV-1a). Stream order as in the spike: capture phase, client RNG, render RNG, render start offset.
4. Time: one virtual u64-ns timeline; jitter computed in f64 and rounded to ns. Determinism is same-platform only (`ln` differs across libms), hence the release run on both OSes.
5. Jitter: exponential, mean = p99 / ln 100 — 0.6 ms arrival per capture block (plus the spike's 0.3 ms fixed delay and 5 µs datagram spacing), 0.1 ms per render block, clamped monotonic.
6. Scenarios: +100 ppm, −100 ppm, ramp −30 ppm + 0.3 ppm/s (all 48→48), 44.1→48 and 96→48 at +100 ppm. `capture_block_frames` hint = capture block. Datagrams ≤ 172 frames, split as the spike does. `target_latency_ms = None`, `H = 32`.
7. RESET variant: the datagram at 25 s carries `RESET_STREAM` with `frame_index` restarting at 0. EOS variant follows §4.B.4 (flag on the last datagram, then 3 marker copies).
8. Metrics: δ = `SlotClock::delta_ppm()` after `post_block`; d = true drift at the block time; TH-8 = `|Δδ| / (B/fs_out)`; TH-10 asserts both `fill_ms() − target_ms()` and `pi().filtered_error()`; the window-end rule uses `e_f` (§5.11). If the two TH-10 measures disagree on pass/fail, post a question note — not a judgement call.
9. Report: one fixed-width text table per scenario group to stdout under `--nocapture`, fixed decimals, deterministic row order. Paste into the handoff; no results files committed.
10. CI: `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture`, timeout 20 min. If the release run exceeds 5 min per OS, move it to a nightly + `workflow_dispatch` workflow instead and say so in the handoff.
11. Any failure not traceable to a harness bug gets the stop-rule treatment (question note, stop unmerged).
12. Start now against merged code and current SPEC (do not wait for 070a65); touch only B.1 rows in SPEC and merge `origin/dev` before handoff.

## Out of scope

- Real ASRC and audio samples; 2 % loss, 20 ms burst loss, NaN injection; TH-13, TH-14, loop-driven TH-1/TH-2; mock-backend runs (2bacdb); slot release and the control thread; output device reopen (its B.1 row stays provisional); telemetry; changes to `clock.rs`, `plc.rs` or `ingest.rs` (bugs found there become new stories); SPEC edits beyond B.1 notes.

## [claude] 2026-12-01 20:58 UTC · context
From PR #48 (68b97d) Gate 2 and human decision 2026-12-01 (60 s post-re-phase TH-7/TH-10 exclusion accepted for 0.1.0): acceptance must change at claim-time Gate 1 re-check: (1) pause/resume runs last >= 120 s (TH-16 exception), not 60 s; (2) TH-7/TH-10 asserted from window end to run end; (3) add rebuffers == 0 and no underrun to pause/resume; (4) resume delay <= target_ms + 2 render periods, measured per §7 M1 wording; (5) extend the stop rule to any post-window TH-7/TH-10 miss (report step size, peak, settle time); (6) add a B.1 note for the post-re-phase window row. This story is the named validator of the window (not a24577).

## [claude] 2026-12-01 21:08 UTC · context
From PR #50 Gate 2 (Fable): model the one-block ρ lag (post_block output applies next block); probe TH-15 with long outages (10–30 s) since k2 = K2·Δt is unbounded; confirm SPEC 'locked in this generation' (§5.6.3) does not force acquisition after a pause. From PR #48 round 2: rewrite the validation context from current SPEC §5.11/§7 M1 (pause/resume ≥ 120 s, TH-7/TH-10 from window end, report-and-stop at window end); the old 68b97d note on a24577 is superseded. Note: on x86-64 CI a Relaxed-only seqlock is indistinguishable; ordering correctness rests on review.

## [fable] 2026-12-01 21:16 UTC · decision
Gate 1 re-check (Fable): READY. Acceptance and decisions 1-12 replace the earlier list; real SlotIngest instead of a model ingest; CI default is seed 1 (fallback subset if > 60 s debug), full 20-seed set as an ignored release job.
