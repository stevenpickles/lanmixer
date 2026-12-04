---
title: "Clock loop closed-loop CI simulation and B.1 validation"
status: "done"
rank: 240
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["64caf1", "68b97d", "88fc99", "a24577"]
assignee: "opus-sim"
released: "0.1.0"
created_at: "2026-12-01T19:58:59Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Part B of the clock-recovery split (Gate 1 of a24577, Fable). Build a deterministic closed-loop CI simulation of the production clock (a24577) with the production `PlcCore`, a model ingest emitting the same `ArrivalPre`/`Arrival` as the real one, and a modelled ASRC (read position `P = R + φ` advancing `ρ` per output frame, as in `spikes/s4-clock-asrc/src/sim.rs`). Validate SPEC §5.11 thresholds and the provisional Appendix B.1 rows across the §7 M1 item 5 matrix.

Human stop rule (e103f6): if TH-6/TH-7 fail on the full matrix, report worst cases and stop for a human decision — no seed swapping, retuning or threshold edits.

## Acceptance

Re-checked at Gate 1 (Fable, after a24577/68b97d/88fc99 merged); this list replaces the earlier one. Seeds 1..=20, each XOR FNV-1a(scenario name). Runs last 60 s, except pause/resume (120 s).

- [x] Harness in `crates/lanmixer-dsp/tests/clock_sim/` wires the real `SlotIngest` (+ `poll`), `ArrivalClock::hook`, `ClockShared`, `RenderDll`, `SlotClock` and `PlcCore` exactly as `tests/clock_ingest.rs` does; only the ASRC is modelled (`R + φ` advances by `plan.rho × render_frames`)
- [x] One-block ρ lag modelled: `post_block`'s ρ is fed to the NEXT block's `BlockInput::rho`; a test fails if the same-block ρ is used
- [x] Loss-free matrix: 5 scenarios × capture {48,128,480,1024} × render {48,128,480,1024} = 80 cells. Per run: TH-6 lock ≤ 15 s from the first Primed block; TH-7 peak ≤ 8 ppm and rms ≤ 3 ppm (ramp: peak ≤ 10 ppm only); TH-8 ≤ 10 ppm/s from the block after a lock; TH-9 every block; TH-10 ≤ 0.5 ms; TH-11 `W − (R+φ) ≥ ρ·B` at each Streaming block start and occupancy < `SLOT_RING_FRAMES`; TH-12 zero underruns/overruns after 10 s; `rebuffers == 0`; `reacquires == 0`
- [x] "After lock" = Streaming, tracking, at/after the lock block, less the three §5.11 exclusions and the post-re-phase window
- [x] Burst-step (capture 480→1024 at 30 s, render 480): `rebuffers == 1`, TH-9; provisional: ≤ 1 underrun after the step, tracking within 15 s
- [x] Pause/resume, 120 s, 480/480, +100 ppm, two variants (EOS at 25 s + resume at 30 s; RESET_STREAM at 25 s with no pause): `last_timeline_action() == Rephase`; `reacquires == 0`; `rebuffers == 0`; zero underruns over the whole run; resumes in Tracking; TH-8 across the resume; TH-9
- [x] Pause/resume: `target_frames` and the burst word are identical before the pause and at the first block after resume (pause freeze)
- [x] Pause/resume: TH-7 and TH-10 asserted from lock to the EOS/RESET datagram, and from the window end to the run end. Window end = 60 s of summed `T_block` over PI-updating blocks, counted from the first block that reads the overwritten DLL; assert it falls before 100 s
- [x] Pause/resume: resume delay ≤ `target_ms` + 2·T. Start = arrival `t_k` of the first datagram of the new timeline. End = `t_j + k/fs_out` of the first output frame with canonical position `R + φ + ρ·k ≥ Reset.at` and `BlockPlan::gain(k) > 0`
- [x] Pause/resume report per seed: overwrite step (ms), peak `δ − d`, time back within ±8 ppm, time `e_f` back within ±0.5 ms
- [x] 200 ms dropout at 30 s (sender keeps capturing): `Shift(fd)`, TH-15 (fill within ±0.5 ms within 5 s of the first accepted datagram, staying there; δ below the clamp), `reacquires == 0`
- [x] Implausible jump at 30 s (`frame_index += fs_in`, no time gap): `Reinit`, resumes in Tracking; TH-15 asserted as provisional
- [x] Long-outage probe, report-only (asserts TH-9 and finite state only): shift outages of 2.9, 10, 20, 30 s with no slot release modelled, plus a 30 s EOS pause. Report arrival-DLL `Δr` (ppm) at the first step, peak `δ − d`, TH-15 recovery time. Post the table as a note on 070a65 (item 7), stating which cases §5.3.4's 3 s release makes unreachable
- [x] Determinism: two same-platform runs give byte-identical report text; single thread per run, no wall clock, no `HashMap` iteration
- [x] CI default (debug `cargo test`): seed 1 over the 80 cells, one `#[test]` per scenario; seeds 1..=2 for burst-step, both pause/resume variants (120 s), dropout and jump. Whole binary ≤ 60 s wall in debug, measured and stated in the handoff. If over, default drops to the 30 cells with capture == render plus (48,1024) and (1024,48)
- [x] Full set: 20 seeds × everything, `#[ignore]`d, run by a new `clock-sim` job in `ci.yml` (windows-latest, ubuntu-latest) in release, added to `ci-ok`'s `needs`; results table from both OSes in the handoff
- [x] B.1 note (validated, or the measured failure) on each row: re-buffer predicate; arrival DLL at a timeline start; post-re-phase window; resume in tracking after re-init/re-phase; pause freeze; burst-step extras. No other SPEC edits
- [x] Stop rule: on any TH-6/TH-7 failure in the 20-seed matrix, or any seed with `δ` outside ±8 ppm or `e_f` outside ±0.5 ms at the window end, or any post-window TH-7/TH-10 miss: post a `--kind question` note and stop unmerged. No seed swapping, retuning, window or threshold edits
- [x] Stop-rule note holds: passes/20 per scenario × capture × render; worst lock time, TH-7 peak and rms, TH-10; every failing (scenario, blocks, seed, TH, measured, limit); the five thinnest passing margins; for window failures the step size, peak and settle time
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; no new dependencies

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

## [opus-sim] 2026-12-01 21:39 UTC · decision
Harness decisions and harness validation (all fixed before the full 20-seed results were read, except item 9, which is a harness bug found and fixed after the first full run; see below).

Decisions
1. Seed. The run seed is `seed ^ FNV-1a(name)`, where the name names the cell: "48k +100ppm C480 B480". So each of the 80 cells gets its own jitter streams, as in the spike, where the name includes C and B. Event runs use the event name, e.g. "pause/resume EOS".
2. Network thread. `SlotIngest::poll` runs after every datagram and on a 5 ms grid (the receive timeout). The consumer stores `plan.restart_request` with `StreamShared::request_restart`. This is a documented consumer step (plc.rs module docs, step 5) that clock_ingest.rs does not need. Everything else is wired line for line as in clock_ingest.rs.
3. Datagrams. Stereo, built as a `Header` directly, with one static zero payload. Split per §4.B.6 with P = min(round(fs_in/1000), 172). Arrivals follow the spike: t + 0.3 ms + exp(0.6/ln100 ms) per capture block + i·5 µs, monotonic, rounded to ns.
   - Lost datagrams (dropout) still advance seq and frame_index.
   - EOS variant: the capture block completing at ≥ 25 s carries END_OF_STREAM on its last datagram. Then come 3 identical 1-frame markers (same seq), and nothing until the first block completing at ≥ 30 s, which restarts frame_index at 0 without RESET_STREAM (the Idle path). A sanity check asserts ingest drops exactly 2 duplicates.
4. TH-8 is |δ_j − δ_{j−1}|/(B/fs_out) over "after lock" blocks. It skips the lock-switch block and every Primed (Start of Streaming) block, because §5.6.3 measures TH-8 "from the next block" after both. Across the pause, δ is held in frozen blocks, so the pair (Primed, Primed+1) is the first one measured after the resume.
5. TH-11. The raw-fill check runs at Streaming block starts with no known final segment pending: the low watermark does not apply to a final segment (Q3, §5.5.1). Occupancy is the ring occupancy right after each write. Overruns count `Overrun` and `EventOverflow` outcomes.
6. TH-15 for the dropout and the jump. Measured over Streaming blocks from the first accepted datagram after the event, on `fill_ms() − target_ms()`. "Staying there" means through the end of the run. δ below the clamp means |δ| < its mode's clamp from that datagram on.
7. Resume delay, EOS variant. It starts at the first datagram of the resumed audio (30 s), not at the EOS marker's 1-frame timeline.
8. Window. It starts at the resume datagram's re-phase; the marker's re-phase is replaced, per §5.11. The 60 s count is in output frames (B per PI-updating block, ≥ 60·fs_out), from the first block whose timestamp is ≥ the overwrite datagram's arrival.
9. HARNESS BUG FIXED: pause-freeze measurement point. The first full run failed "pause freeze" on EOS seed 12. The burst word loaded by the first block after the resume differed in `period` (9948737 → 9939362 ns). Trace: the resume datagram arrived at 30.000731 s and published the unchanged word. The first render block came at 30.010612 s, after the second resumed burst had arrived with a valid ~10 ms interval. That interval enters the median legitimately, because the stream is no longer Idle. The check now compares:
   - the burst word published by the EOS datagram with the word published by the resume datagram;
   - `target_frames` at the last non-Idle block with `target_frames` at the first block after the resume (unchanged definition).
   It passes 20/20.

Harness validation against the spike (instruction: rule out harness bugs). The spike's sim.rs was run, unmodified apart from a driver subcommand in a scratch copy outside the repo, with the SAME names and seeds over all 1600 matrix runs. Its RNG stream order is identical (capture phase, client, render, offset), so the jitter draws match exactly.
- Median |Δ lock time| was 0.010 s and median |Δ TH-7 peak| 0.007 ppm. The residual differences come from ns rounding, f64-seconds vs ns time, and the production versus spike lock-statistic details.
- The one TH-7 failure is reproduced by the spike: 48k +100ppm C1024 B1024 seed 17 gives 8.245 ppm in the spike and 8.2465 ppm here.
- The 5 loss-free re-acquire runs are exactly the 5 runs where the spike re-buffers once (rebuffers = 1, relocks = 0). The spike applies its old "rise > 2 ms incl. head" rule (B.1 records that mismatch); production re-acquires instead. No other spike run re-locks or re-buffers.
- Windows and Linux (Docker rust:1.100) give byte-identical tables.

## [opus-sim] 2026-12-01 21:39 UTC · question
STOP RULE (e103f6, acceptance item 18, decision 11): the 20-seed loss-free matrix has 1 TH-7 failure and 5 runs with `reacquires == 1`. Neither is traceable to a harness bug: the spike reproduces all six on the same seeds (see the decision note). Windows and Linux (Docker rust:1.100) give byte-identical results. Seeds, loop, windows and thresholds are untouched. The story stays in progress, unmerged. Everything else passes 20/20: burst-step, both pause/resume variants (window included), dropout, jump and the long-outage probe.

Passes/20 per scenario × capture (rows) × render (columns 48 / 128 / 480 / 1024)
- 48k +100ppm: C48 20 20 20 20 | C128 20 20 19 20 | C480 20 20 19 20 | C1024 20 20 20 19
- 48k -100ppm: C48 20 20 20 20 | C128 20 20 20 20 | C480 20 19 20 20 | C1024 20 20 20 20
- 48k -30ppm+0.3ppm/s: C48 20 20 20 20 | C128 20 20 20 20 | C480 20 20 20 19 | C1024 20 20 20 20
- 44.1k +100ppm: C48 20 20 20 20 | C128 20 19 20 20 | C480 20 20 20 20 | C1024 20 20 20 20
- 96k +100ppm: 20/20 in all 16 cells
- Total 1594/1600.

Worst over 20 seeds × 16 cells (lock s | TH-7 peak ppm | TH-7 rms ppm | TH-10 fill ms | TH-10 e_f ms)
- 48k +100ppm: 11.41 | 8.25 | 1.73 | 0.0348 | 0.0307
- 48k -100ppm: 10.13 | 6.59 | 1.80 | 0.0269 | 0.0231
- 48k ramp: 10.05 | 5.39 (limit 10) | 1.79 | 0.0243 | 0.0223
- 44.1k +100ppm: 11.75 | 6.29 | 1.82 | 0.0332 | 0.0277
- 96k +100ppm: 10.67 | 5.56 | 1.04 | 0.0174 | 0.0162
- TH-8 worst 6.40 ppm/s; TH-11 min raw − ρB 0.785 ms; TH-12 0 underruns / 0 overruns; rebuffers 0 everywhere. TH-10's two measures never disagree.

Every failure (scenario, C/B, seed, TH, measured, limit)
1. 48k +100ppm, 1024/1024, seed 17, TH-7 peak, 8.2465 ppm, ≤ 8 ppm.
   - Lock switch at 6.814 s (δ = I = d̂); δ − d peaks two blocks (43 ms) later. It is the DLL rate-ratio error at the lock switch (lock statistic ≤ 2.5 ppm).
   - Spike, same seed: 8.245 ppm.
2. 48k +100ppm, 128/480, seed 5, reacquires, 1, = 0.
3. 48k +100ppm, 480/480, seed 4, reacquires, 1, = 0.
4. 48k -100ppm, 480/128, seed 6, reacquires, 1, = 0.
5. 48k -30ppm+0.3ppm/s, 480/1024, seed 9, reacquires, 1, = 0.
6. 44.1k +100ppm, 128/128, seed 10, reacquires, 1, = 0.

Mechanism of the 5 re-acquires
- In each, one large arrival interval after lock lifts `observed_burst` by 0.8-1.3 ms. `required_frames` then exceeds `target_frames`; the head held since before lock is about 1 ms.
- The target rises by 2.5-3.3 ms. `fill − burst_frames ≥ W_low`, so the §5.5.2 predicate does not re-buffer, and the loop re-acquires. It re-locks 3.5-3.9 s later.
- Each case: time, observed_burst ms, target frames, re-lock time.
  - #2: 35.41 s, 3.75→4.53 ms, 860→1018, 39.28 s
  - #3: 12.34 s, 10.73→11.53 ms, 1208→1330, 15.77 s
  - #4: 19.69 s, 10.57→11.60 ms, 859→981, 23.22 s
  - #5: 31.29 s, 10.96→11.80 ms, 1755→1899, 35.08 s
  - #6: 8.29 s, 3.83→4.61 ms, 478→608, 11.93 s
- The spike re-buffers (rebuffers = 1) on exactly these 5 runs, under its old "rise > 2 ms" rule.

Five thinnest passing margins (matrix)
- 48k +100ppm 1024/1024 s18: TH-7 peak 6.6323 ≤ 8 (17.1 %)
- 48k -100ppm 1024/480 s19: TH-7 peak 6.5895 ≤ 8 (17.6 %)
- 48k +100ppm 480/48 s15: TH-7 peak 6.4169 ≤ 8 (19.8 %)
- 44.1k +100ppm 1024/48 s20: TH-7 peak 6.2875 ≤ 8 (21.4 %)
- 44.1k +100ppm 480/480 s14: TH-6 lock 11.75 ≤ 15 s (21.7 %)

Window failures: none.
- All 40 pause/resume runs are within limits at the window end: worst |δ − d| 0.93 ppm (RESET seed 9), worst |e_f| 0.0031 ms.
- Window end is 90.1 s (EOS) and 85.1 s (RESET), < 100 s.
- No post-window TH-7/TH-10 miss.
- Largest overwrite step 0.658 ms (RESET seed 1): peak δ − d +87.6 ppm, back within ±8 ppm after 41.6 s, e_f within ±0.5 ms after 7.0 s. This matches the 68b97d model (0.6 ms: +84 ppm, 39 s, 5.8 s).

Question for the human: how should aa635f proceed? Options the data supports, with no choice made here:
- (a) Accept TH-7 for 0.1.0 at the measured worst; the excursion is at the lock switch and lasts a few blocks.
- (b) A loop change in a new story: for example a tighter lock statistic, or measuring TH-7 from a settle after the switch. This needs a SPEC change.
- (c) For `reacquires == 0` in loss-free runs, one of:
  - allow rare post-lock re-acquires (for example ≤ 1 per run, with TH-7 still excluded during it);
  - re-buffer instead (the spike rule);
  - a larger or growing post-lock head (§5.6.4).
- (d) Something else.
The `clock-sim` CI job is added and will fail on `full_matrix` as committed. Nothing is pushed. The debug default run (seed 1) passes.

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

## [opus-sim] 2026-12-01 23:07 UTC · decision
Answers Q1 [opus-sim] 2026-12-01 21:39 UTC · STOP RULE (e103f6, acceptance item 18, decision 11): the 20-seed loss-free matrix has 1 TH-7 failure and 5 runs with `reacquires == 1`. Neither is traceable to a harness bug: the spike reproduces all six on the same seeds (see the decision note). Windows and Linux (Docker rust:1.100) give byte-identical results. Seeds, loop, windows and thresholds are untouched. The story stays in progress, unmerged. Everything else passes 20/20: burst-step, both pause/resume variants (window included), dropout, jump and the long-outage probe.
Answered by the human decision of 2026-12-01 22:19 UTC (steven decision note above): TH-7 is judged from 5 s after each lock switch, with ±16 ppm peak inside that window; the minimum head is 2 ms (64caf1, merged in PR #56); the zero-re-acquire rule is kept. With these, the full 20-seed set passes (handoff).

## [opus-sim] 2026-12-01 23:07 UTC · handoff
Done after the human's stop-rule decision. origin/dev is merged, including 64caf1 (2 ms head, settle window), 8cf6ce (δ-lag API), ed78ef, 070a65 and 68b97d. Every check passes on Windows and on Linux (Docker rust:1.100), and the tables are byte-identical on both OSes.

Changes since the stop (ff3395f)
- sim.rs uses the 8cf6ce API:
  - `BlockInput::rho = pre.rho`;
  - `post_block` has no return value, and the harness passes it `rebuffer_fade_latched = plc.rebuffer_fade_latched()`;
  - δ is `SlotClock::delta()` (step 7's δ); TH-8 and TH-9 are judged on it (§5.5 one-block δ lag).
- `rho_lags_one_block` is replaced by `delta_lags_one_block` (44.1k, 480/480, 20 s). For 2,000 blocks it asserts that block j+1's `BlockInput::rho` equals ρ_nom·(1+δ_j) bit for bit, and that R+φ advances by that ρ. It also asserts that in more than 1,000 blocks ρ_nom·(1+δ_{j+1}) differs, so the test fails if a block renders with its own block's δ.
- TH-7 mask per §5.11 "Post-lock settle window" and the 64caf1 note.
  - A lock switch is a block that is tracking now, was not tracking in the previous block, and is not Primed. It opens a window of 5·fs_out output frames, summed over every block.
  - Rules, first match wins: (1) not after lock, or excluded; (2) in the post-re-phase window, so no TH-7; (3) in the settle window: a new check, "TH-7 settle peak ≤ 16"; (4) otherwise steady-state peak and rms, or ramp peak.
  - TH-10 is unchanged: every after-lock block, except the post-re-phase window, as before.
- SPEC: B.1 notes only, on the 6 rows the acceptance names plus the settle-window row and the k2 row. No other SPEC edit.
- Q1 is closed with the human decision.

Timings
- Debug default (`cargo test`, the clock_sim binary): 21.9 s alone; 36.8 s when run right after other builds; the first run before the merge took 18.1 s. All are under the 60 s limit, so no subset fallback was needed.
- Release full set (`--ignored`): 4.25 s on Windows and 4.04 s on Linux, far under 5 min, so the `clock-sim` job stays in ci.yml with a 20 min timeout and is in `ci-ok`'s needs.

Results, 20 seeds, identical on Windows and Linux
- Loss-free matrix: 1600/1600; all 80 cells 20/20. Worst per scenario (lock s | TH-7 settle peak | steady peak | rms | TH-10 fill ms | TH-10 e_f ms):
  - 48k +100ppm: 11.41 | 8.25 | 5.25 | 1.43 | 0.0348 | 0.0306
  - 48k −100ppm: 9.65 | 6.59 | 4.39 | 1.47 | 0.0269 | 0.0231
  - 48k ramp (−30 ppm + 0.3 ppm/s): 10.05 | 5.31 | 4.66 (limit 10) | 1.71 | 0.0243 | 0.0223
  - 44.1k +100ppm: 11.04 | 6.29 | 5.39 | 1.49 | 0.0332 | 0.0277
  - 96k +100ppm: 10.21 | 5.92 | 2.28 | 0.78 | 0.0184 | 0.0168
  - All runs: 0 rebuffers, 0 reacquires, 0 underruns and 0 overruns after warm-up, and TH-9 holds. TH-10's two measures never disagree.
  - The five thinnest margins are all TH-6 lock times: 11.41 s (23.9 %), 11.04 s, 10.64 s, 10.38 s and 10.24 s.
- Burst-step: 20/20. Exactly 1 re-buffer in every run; at most 1 underrun after the step (16 seeds had one, 4 had none); back in tracking 0.05–0.06 s after the step; 0 re-acquires.
- Pause/resume EOS: 20/20.
  - Rephase, 0 re-acquires, 0 re-buffers, 0 underruns, resumes in tracking, TH-8 and TH-9 hold; the pause freeze and the EOS-marker duplicate count (2) hold.
  - The window ends at 90.1 s. At its end |δ−d| ≤ 0.82 ppm and |e_f| ≤ 0.0031 ms.
  - Overwrite step ≤ 0.323 ms; peak δ−d +57.1 ppm, back within ±8 ppm after ≤ 20.6 s.
  - Resume delay 19.96–29.89 ms against a bound of target_ms + 2T ≥ 46.2 ms.
- Pause/resume RESET_STREAM: 20/20.
  - The window ends at 85.1 s. At its end |δ−d| ≤ 0.93 ppm and |e_f| ≤ 0.0028 ms.
  - Overwrite step up to 0.658 ms: +87.5 ppm, back within ±8 ppm after 41.6 s, e_f within ±0.5 ms after 7.0 s.
  - Resume delay ≤ 29.6 ms against a bound of ≥ 45.2 ms.
- Dropout 200 ms: 20/20. Shift(9600), TH-15 recovery ≤ 0.03 s, max |δ|/clamp 0.202, 0 re-acquires.
- Jump (+fs_in): 20/20. Reinit, resumes in tracking, TH-15 recovery ≤ 2.82 s (provisional), max |δ|/clamp 0.352, peak δ−d +76.1 ppm.
- Long-outage probe (report only; TH-9 and finite state pass). Columns: action | largest rate step (ppm) | peak |δ−d| (ppm) | TH-15 worst (s):
  - shift 2.9 s: Shift | −2.1 | 4.7 | 0.03
  - shift 10 s: Shift | 3.4 | 4.2 | 0.03
  - shift 20 s: Shift | −11.4 | 9.3 | 0.03
  - shift 30 s: Shift | −25.7 | 16.2 | 0.03
  - EOS pause 30 s: Rephase | −0.3 | 79.0 | 3.00
  - The same table is posted on 070a65. Only the 2.9 s shift is reachable with the 3 s stall release.

B.1 outcomes, all validated:
- re-buffer predicate;
- arrival DLL at a timeline start;
- post-re-phase window;
- post-lock settle window (worst settle peak 8.25 ppm; steady-state peak 5.39 ppm, rms 1.71 ppm);
- resume in tracking after re-init or re-phase;
- pause freeze;
- burst-step extras.
- The k2 row has the probe figures and stays open; the bound decision is not this story's.

Verification (all `--locked`): fmt --check, clippy --workspace --all-targets -D warnings, workspace tests in debug and release, doc -D warnings, and the full `--ignored` set in release on Windows and on Linux (Docker). No new dependencies, no `unsafe`, and clock.rs, plc.rs and ingest.rs are unchanged by this story.

## [steven] 2026-12-02 00:09 UTC · decision
Human decision 2026-12-01 (PR #58 Gate 2, B1): the first Streaming block in tracking after a re-buffer is treated like a lock switch for TH-7: the same 5 s post-lock settle window applies (±16 ppm peak inside it, the steady 8 ppm peak / 3 ppm rms limits after it). SPEC §5.11 'Lock switch' bullet, the TH-7 row reference and the B.1 settle-window row are extended minimally to match; aa635f asserts TH-7 in the burst-step run.

## [opus-sim] 2026-12-02 00:14 UTC · question
STOP RULE (PR #58 Gate 2 B1, after the human decision): with the settle window opened at the first Streaming block in tracking after the re-buffer, the burst-step run still FAILS TH-7 in 20 of 20 seeds. It is not a harness bug, as checked below. Windows and Linux (Docker rust:1.100) give byte-identical tables. Nothing was retuned or adjusted. The story moves back to in progress, unmerged.

Why it still fails: the excursion peaks after the window has closed.
- The re-buffer is at 30.025–30.036 s. The resume is a Primed block in tracking at 30.055–30.056 s, and that block opens the 5 s window, which closes at about 35.06 s.
- δ − d keeps drifting and peaks at about 35.78–35.80 s, roughly 5.7 s after the resume.
- Seeds 1 and 4 were traced block by block. The window opener, the re-buffer block and the peak times match the numbers above.
- The spike's own burst-step run (clock_burst_step.csv, hysteresis policy) also showed a 9.0 ppm tracking peak, so the excursion comes from the loop, not from the harness.

Burst-step, 20 seeds (48 kHz → 48 kHz, +100 ppm, render 480, capture 480 → 1024 at 30 s, 60 s run)
- Passes: rebuffers == 1, TH-9, at most 1 underrun after the step, back in tracking at 0.05–0.06 s, 0 re-acquires, TH-10, and the steady-sample floor.
- TH-7 settle-window peak (limit 16): 9.84–12.35 ppm, passes.
- TH-7 steady peak (limit 8): 10.39–12.58 ppm, fails in 20/20.
  - Per seed 1–20: 12.19, 10.59, 10.89, 12.58, 11.35, 11.50, 12.48, 11.21, 11.87, 12.04, 11.79, 11.20, 11.36, 11.90, 12.10, 11.12, 12.14, 11.42, 10.39, 10.96.
  - The sign is negative in every seed (δ < d).
- TH-7 rms (limit 3): 3.27–3.89 ppm, fails in 20/20. Only about 25 s of steady state follow the step, and the excursion is most of it.
- Back within ±8 ppm 8.16–9.74 s after the step.
- Failing list (scenario, C/B, seed, TH, measured, limit): every one of seeds 1–20 of "burst-step 480->1024" at 480/480 fails both "TH-7 peak" (as above, ≤ 8) and "TH-7 rms" (3.27–3.89, ≤ 3).

Everything else in the full set passes, with tables identical to the previous run:
- matrix 1600/1600;
- both pause/resume variants, dropout and jump 20/20 each;
- the long-outage probe.
The new non-blocking checks pass too:
- N2: the steady-sample floors;
- N3: Shift(fd) equals the lost frames, 9600 in every seed;
- N5: every block between the EOS and resume datagrams holds the EOS word.

Done regardless of the outcome:
- SPEC §5.11 extended as the decision says: the "Lock switch" bullet, a combination-rules sentence for the re-buffer exclusion, the TH-7 row and the B.1 settle-window row.
- The B.1 burst-step row records the measured failure; it no longer says "validated" for TH-7.
- N1–N5 are fixed.

CI state: the default `cargo test` burst_step test (seeds 1 and 2) now FAILS honestly, so the `check` job would be red. The full set is still `#[ignore]` and fails in `clock-sim`. Nothing is pushed.

Question for the human: how should the burst-step TH-7 be judged? Options the data supports, with no choice made here:
- (a) Extend the post-re-buffer settle span. About 10 s from the resume would cover every seed: the worst return to ±8 ppm is 9.74 s after the step.
- (b) Exclude the burst-step from steady TH-7, keeping the settle bound or ±16 ppm through the run.
- (c) A loop or design change in a new story, to remove the post-re-buffer drift.
- (d) Something else.

## [steven] 2026-12-02 00:58 UTC · decision
Human decision 2026-12-01 (aa635f Q2, burst-step TH-7): after a buffer refill, and only then, a 15 s post-refill recovery window starts at the first Streaming block in tracking after a re-buffer. Inside it the steady TH-7 limits (8 ppm peak, 3 ppm rms) do not apply; TH-7 is bounded by ±16 ppm and those blocks are left out of the rms. After 15 s the steady limits apply again. The post-lock settle window stays 5 s for lock switches. This replaces the earlier 're-buffer resume is a lock switch' extension. (The question first reached the human with an incorrect '~3 s' settle figure; the measured 8.2–9.7 s was given before this decision.)

## [opus-sim] 2026-12-02 00:58 UTC · decision
Answers Q2 [opus-sim] 2026-12-02 00:14 UTC · STOP RULE (PR #58 Gate 2 B1, after the human decision): with the settle window opened at the first Streaming block in tracking after the re-buffer, the burst-step run still FAILS TH-7 in 20 of 20 seeds. It is not a harness bug, as checked below. Windows and Linux (Docker rust:1.100) give byte-identical tables. Nothing was retuned or adjusted. The story moves back to in progress, unmerged.
Answered by the human decision of 2026-12-01 recorded above (steven): a separate 15 s post-refill recovery window from the first Streaming block in tracking after a re-buffer, ±16 ppm inside, not in the rms; steady limits after it; the 5 s settle window for lock switches is unchanged.

## [opus-sim] 2026-12-02 01:02 UTC · handoff
Done after the human's Q2 decision: a 15 s post-refill recovery window. This supersedes the ab412f4 stop. origin/dev was already merged (no new commits). Windows and Linux (Docker rust:1.100) give identical tables.

Changes
- SPEC §5.11: the ab412f4 extension ("a re-buffer resume is a lock switch") is reverted. A separate bullet now defines the "Post-refill recovery window" (provisional):
  - It is 15 s long and starts at the first Streaming block in tracking after a re-buffer, and only then.
  - It is counted in output frames (sum of B < 15·fs_out, every block counting), like the settle window.
  - A re-buffer inside an open recovery window starts a new one at its own resume.
- Bounds: ±16 ppm inside the settle window or the recovery window, and those blocks are left out of the rms; steady limits outside both.
- Combination rules:
  - rule 3 now covers either window;
  - the re-buffer exclusion ends at the block where the recovery window starts, so that block falls under rule 3;
  - a loss or a post-re-phase window does not pause or extend a window, and a re-buffer only starts its own.
  - The four rules were rechecked as consistent.
- TH-7 row: the limits apply from 5 s after each lock switch and from 15 s after each re-buffer resume.
- B.1:
  - the settle-window row points re-buffers to the new window;
  - new PROVISIONAL row "Post-refill recovery window for TH-7";
  - the burst-step row has the measured figures.
- Harness: `classify` marks lock switches (the 5 s window) and the re-buffer resume (the 15 s window) separately; `stats` applies rule 3 in either window. Burst-step asserts `th7_checks`: ±16 ppm in the window, steady peak and rms after it. The N2 sample floor holds.
- Gate 2 non-blocking fixes N1–N5 are in (ab412f4).
- Questions Q1 and Q2 are closed with the human decisions.

Results, 20 seeds, release, Windows and Linux identical
- Loss-free matrix: 1600/1600, tables identical to the earlier handoff:
  - worst settle peak 8.25 ppm;
  - steady peak 5.39 ppm (ramp 4.66 ppm);
  - rms 1.71 ppm;
  - lock 11.41 s;
  - 0 rebuffers and 0 reacquires.
- Burst-step: 20/20.
  - Exactly 1 re-buffer, TH-9 holds, at most 1 underrun, back in tracking 0.05–0.06 s after the step, 0 reacquires.
  - Recovery window starts 0.046–0.059 s after the step.
  - Peak δ−d in the window: 10.39–12.58 ppm (≤ 16).
  - Back within ±8 ppm 8.16–9.74 s after the step, which is 8.11–9.68 s into the window. The worst margin to 15 s is 5.32 s (seed 19).
  - After the window: steady peak ≤ 3.18 ppm, rms ≤ 1.49 ppm, and the steady-sample floor passes.
- Pause/resume EOS and RESET_STREAM: 20/20 each, unchanged. The N5 check (every block between the EOS and resume datagrams holds the EOS word) passes.
- Dropout: 20/20. Shift(fd) equals the lost frames (9600) in every seed (N3).
- Jump: 20/20.
- Long-outage probe: unchanged; the table is on 070a65.

Timings
- Release full set: 3.87 s on Windows, 3.51 s on Linux.
- Debug default run (clock_sim binary alone): 14.5 s.

Verification (all `--locked`): fmt, clippy -D warnings, workspace tests in debug and release, and doc -D warnings all pass. No new dependencies and no `unsafe`.

## [fable] 2026-12-02 01:10 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Recovery window fully defined and consistent; harness mutants killed except two (filed); re-run on merge with dev after PR #57 passes 15/15 release, 12/12 debug. Non-blocking: 8e90fc.
