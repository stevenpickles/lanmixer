---
title: "Drift, packet-loss and NaN integration tests"
status: "done"
rank: 330
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "29b102", "42cc2c", "6e253b", "842a4d", "a24577", "aa635f", "c2fa21"]
assignee: "opus-pipe"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

End-to-end simulated pipeline tests in crates/lanmixer/tests/ using the mock backend.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable): a deterministic, single-threaded, in-process simulation of the real pipeline (encoded datagrams → real `SlotIngest`/`ArrivalClock` → real `Mixer` with the real ASRC). No `AudioPlayback`, mock device, sockets or threads (those are 5380bb and 9e8f77).

- [x] Harness in `crates/lanmixer-dsp/tests/pipeline_sim/`: `SlotTable` split three ways, one admitted client, real `SlotIngest` + `poll` (5 ms grid), `ArrivalClock`, and `Mixer` (2 channels, 48 kHz). Datagrams go through `packet::encode` → `decode` → `on_datagram`. Every `process` call runs under `assert_no_alloc`
- [x] Timing reuses the `clock_sim` generator (`rng.rs` via `#[path]`; same stream order, cell names, and seeds 1..=20 XOR FNV-1a(name)). Jitter is exponential: 0.6 ms p99 arrival per capture block, 0.1 ms p99 per render block. Impairments draw from a separate RNG stream, so timing draws equal those of `clock_sim`
- [x] Scenarios: +100 ppm, −100 ppm, ramp −30 ppm + 0.3 ppm/s (48→48), 44.1→48 and 96→48 at +100 ppm. Each runs 60 s
- [x] Loss-free control (seeds 1..=3, six cells): TH-6 to TH-12, `rebuffers == 0`, `reacquires == 0`, using the `clock_sim` checkers and masks (not re-implemented). Report max |Δδ| against `clock_sim` for the same cell and seed
- [x] Random loss: 2 % i.i.d. per datagram from 15 s to 50 s. Asserts: TH-9 on every block; TH-13 (every output sample finite and ≤ 10^(C/20)); TH-14 on a DC 0.5 signal (per-frame |Δ| ≤ 0.5/F plus the kernel DC tolerance of `render_continuity::th14_dc`), with `render_faults == 0`; every Concealing entry after the §5.11 10 s warm-up starts no earlier than an injected loss and no later than `target_ms + T_block` after it; TH-15 after the last loss (fill within ±0.5 ms within 5 s and staying there; |δ| below its mode's clamp from the first loss); `timeline_reset == 0`, `lost` equals the injected datagrams and the gaps hold exactly the injected frames. TH-14 also bounds the frames the step check skips (Gate 2 B1): every rendered frame whose ASRC window reads lost input has |out| ≤ 1e-6, and a window over other zeroed input (below an ASRC reset, past `zero_from`) stays below 1.15 × DC. The TH-14 tolerance is scaled by DC
- [x] Burst loss: every datagram whose first frame is sampled in [30 s, 30.020 s) (`frame_index / fs_in`) is dropped. Asserts at least one datagram dropped and `lost` = injected datagrams (gaps filled with exactly the lost frames); every Concealing entry after the 10 s warm-up attributable as above; TH-9, TH-13, TH-14; TH-15 from the first accepted datagram after the burst when the burst caused an underrun. Reports underrun counts, `rebuffers` and `reacquires` without asserting them (human-approved change, 2026-12-02)
- [x] Injection: NaN, ±Inf and ±1e30 samples at seeded positions (about 1 in 1000 frames) from 15 s, no loss. Asserts TH-13 at the Mixer output, published limiter gain reduction > 0, and `underrun` (after the §5.11 10 s warm-up, as TH-12; warm-up entries reported), `rebuffers`, `reacquires`, `render_faults` all 0
- [x] Loop-driven TH-1 and TH-2: 997 Hz and 19 kHz at −1 dBFS (f64 sine cast to f32), for 48 kHz + 100 ppm → 48 and 44.1 → 48, blocks 480/480, loss-free, 20 seeds. Strip gain −6 dB; assert limiter gain reduction is 0 over the window. Analyse the last 2^20 output frames; assert the window starts ≥ 5 s after the lock switch. `f0` = true output frequency `f·(1 + d)`. `thd_n_db_notch(±2 Hz)` ≤ −100 dB (997 Hz) and ≤ −85 dB (19 kHz, loop-driven; human-approved 2026-12-02); `close_in_dbc(2 Hz)` ≤ −80 dBc and ≤ −54 dBc
- [x] Default debug run (`cargo test`): seed 1 of the control (48 kHz +100 ppm, 480/480), one run of each impairment kind, and one TH-1 case. The binary takes ≤ 60 s wall; state the measurement in the handoff
- [x] `#[ignore]` release set, run by a new `pipeline-sim` job in `ci.yml` (windows-latest and ubuntu-latest, added to `ci-ok`): 20 seeds × 5 scenarios × 3 impairment kinds × six cells {48/48, 128/128, 480/480, 1024/1024, 48/1024, 1024/48}, plus the TH-1/TH-2 set. ≤ 5 min per OS; if not, the PR job keeps 480/480, 48/1024 and 1024/48 and the handoff says so
- [x] `#[ignore]` manual tests: the full 16-cell set (run once in release on Windows and Linux, table in the handoff) and a 1 h run (TH-16)
- [x] Two same-platform runs give byte-identical report text. The `clock_sim` report is byte-identical before and after
- [x] Stop rule: any threshold failure not traced to a harness bug gets a `--kind question` note with worst cases, and the story stops unmerged. No retuning, threshold edits or seed swapping
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; no new dependencies

## Gate 1 decisions (Fable)

1. No mock devices. The mock's uniform `0..=J` jitter is not used for any §5.11 threshold, and the mock is not changed (closes the a24577 note).
2. Location: `lanmixer-dsp/tests`, not `crates/lanmixer/tests` (`lanmixer` has no dependency on `lanmixer-protocol` or `lanmixer-audio`; the passing seed set belongs to the `clock_sim` generator). A departure from §7 M1's literal "mock backend" wording, following the aa635f precedent.
3. TH-1/TH-2 are measured through the Mixer with the strip at −6 dB (the limiter knee starts at −2.3 dBFS; a −1 dBFS tone at unity would be limited).
4. The three impairment kinds are separate runs; TH-15 under random loss is judged after the last loss (SPEC doesn't define it for continuous loss).
5. Only test code changes. A read-only `Mixer` probe may be added if a checker needs it. Bugs found in `src` become new stories.
6. SPEC wording is not edited here (follow-up: §7 M1 item 5 location and "mock backend" wording, the TH-15 rule of decision 4, and the −6 dB measurement point).

## Out of scope

- Sockets, threads, `AudioPlayback`, the WAV sink, device reopen, multi-client mixing, pause/resume and burst-step (already in `clock_sim`), and changes to the mock or to `clock_sim` behaviour.

## [claude] 2026-12-01 19:59 UTC · context
From a24577 Gate 1: the mock's jitter is uniform 0..=jitter_ns (mock/engine.rs ~351-358) but §5.11 budgets are exponential i.i.d.; add an exponential-jitter option or state the mapping. From 0b18ec Gate 1: 2bacdb asserts loop-driven TH-1/TH-2 (±2 Hz notch, close-in limits) using testkit thd_n_db_notch/close_in_dbc added by 0b18ec.

## [fable] 2026-12-02 04:41 UTC · decision
Gate 1 (Fable): READY. Acceptance and decisions in the body; 5380bb and 2bacdb run in parallel (disjoint files); 9e8f77 follows both.

## [opus-pipe] 2026-12-02 05:08 UTC · question
STOP RULE: threshold and acceptance failures in the release set; the story stays in progress, unmerged. Nothing was retuned, no threshold was edited, no seed was swapped. The failing assertions are committed as they are (release set and manual set are `#[ignore]`; the default debug run passes).

Release set (seeds 1..=20, 5 scenarios, cells 48/48, 128/128, 480/480, 1024/1024, 48/1024, 1024/48; control seeds 1..=3). Windows and Linux (Docker rust:1.100) give identical tables; two runs per OS are byte-identical.

| set | pass |
| :--- | :--- |
| loss-free control (TH-6..TH-12, rebuffers 0, reacquires 0) | 90/90; max abs(d delta) vs clock_sim 0.0000 ppm in every run |
| random loss 2 % | 597/600 (3 fail: F3 only) |
| burst loss 20 ms | 551/600 (F2, F3) |
| NaN/Inf/1e30 injection | 597/600 (3 fail: F3 only) |
| tones TH-1/TH-2 | 39/40 (F1) |

TH-9, TH-13, TH-14 (with render_faults 0), TH-15 after a real loss, the attribution of every post-warm-up Concealing entry, and `lost` = injected datagrams with the gaps filled by exactly the lost frames pass in every run (also over the 16-cell manual set). The 1 h run (TH-16) passes.

**F1, TH-2 (threshold failure).** 44.1 kHz +100 ppm to 48 kHz, 480/480, seed 10: loop-driven THD+N at 19 kHz is -89.12 dB (limit -90 dB). Same run: TH-2 close-in -62.50 dBc (limit -54), TH-1 -113.37 dB and -88.10 dBc (pass); window starts 32.1 s after the lock switch; limiter GR 0; delta peak-to-peak in the window 1.19 ppm. Next worst TH-2: 48 kHz +100 ppm seed 10 -91.45 dB, 48k seed 12 -92.22 dB, 44.1k seed 16 -92.54 dB.
Harness ruled out (`manual_tone_isolation`): (1) the run's block times, burst words and every block's rho equal clock_sim's for the same cell and seed, bit for bit; (2) the `Asrc` driven alone with that rho sequence (200 blocks of history, times the -6 dB strip gain) reproduces the pipeline's analysis window bit for bit (max diff 0), so codec, ingest, PLC, gap envelopes, strip, bus and limiter add nothing; (3) the same `Asrc` at a fixed rho_nom(1 + d) gives -107.61 dB (TH-2) and -118.91 dB (TH-1) on the same window. The only input that differs between (2) and (3) is the loop-driven rho, so the 18.5 dB loss is the ASRC's response to the loop's delta wander (phase modulation, 25.6 dB stronger at 19 kHz than at 997 Hz). Question: does the human accept TH-2 loop-driven at this margin (retune, SPEC change, or a different measurement), or is this a loop/ASRC story? I have not changed anything.

**F2, burst-loss acceptance (definition and SPEC premise).** (a) The burst is defined as "every datagram captured in [30 s, 30.020 s)", which is clock_sim's `Dropout` rule (capture-block completion time). With C = 1024 (21.3 ms blocks) no block completes inside a 20 ms window for some seeds: 10 runs lose nothing (48k -100ppm 1024/48 seeds 6 and 13; ramp 1024/1024 seed 19; 44.1k 1024/1024 seeds 7, 8, 12, 18; 44.1k 1024/48 seeds 12, 14, 17), so `injected losses >= 1`, `underruns >= 1` and TH-15 (no after-loss datagram) fail there. (b) "At least one underrun" also fails in 36 runs that did lose data, all where the buffer exceeds the arrival gap: 1024/1024 (17 runs), 48/1024 (18 runs) and 44.1k 480/480 seed 17 (11 datagrams, one 10.9 ms block, lost). Over the 16-cell manual set: 104 of 1600 burst runs have no underrun (19 of them lost nothing), all with C = 1024 or B = 1024 except that 480/480 run. SPEC §7 M1 item 5 says a 20 ms burst "necessarily enters Concealing"; that holds only when the arrival gap (burst plus one capture period) exceeds the fill above W_low. In those runs the PLC zero-fills the gap through the gap envelopes, with no underrun, TH-14 and TH-15 holding. Question: how should the burst be defined for C = 1024 (for example by frame capture time, or a window of at least one capture period), and should `underruns >= 1` become "at most what the burst causes" for targets above the gap?

**F3, start-up underruns (SPEC conflict).** 48k +100 ppm 128/128 seeds 6 and 9 (one entry each at 0.104 s) and 44.1k +100 ppm 128/128 seed 15 (16 entries between 0.079 s and 0.666 s) have Concealing entries in the first second, before any impairment (which starts at 15 s). They are identical in clock_sim (same block times; d delta 0), and TH-12 exempts the 10 s warm-up, so the clock_sim and pipeline loss-free matrices pass. The acceptance (and §7 M1 item 5, "no underruns other than those caused by the injected loss"; injection "underrun ... all 0") counts the whole run, so the 3 timings fail in all three impairment kinds. I report them as separate "(warm-up)" checks, still asserted. Question: does the §5.11 warm-up apply to these counts?

Timings: debug default run 9.7 s (binary, 16.3 s under load); release set 38 s on Windows (32 threads), 43 s on Linux Docker, 110 s on Linux Docker limited to 4 CPUs (`--cpus=4`, the CI runner size), so the six-cell set fits the 5 min budget. 16-cell manual set plus 1 h run plus isolation: 102 s on Linux. clock_sim report byte-identical before and after (full set, Windows).

## [opus-pipe] 2026-12-02 11:35 UTC · decision
Relayed by the coordinator as a HUMAN DECISION (2026-12-01; recorded by opus-pipe, not authored by the human). F1, TH-2 loop-driven: the ASRC-only TH-2 stays at -90 dB (fixed-rho test, passes at about -106 dB). The clock-loop-driven 19 kHz THD+N limit (thd_n_db_notch, +/-2 Hz) is -85 dB; the 997 Hz TH-1 limit and both close-in limits are unchanged. Evidence: worst -89.12 dB (44.1k +100 ppm, 480/480, seed 10); rho sequence equal to clock_sim; ASRC-alone replay bit-exact; -107.61 dB at fixed rho. SPEC §5.11 and B.1 are edited in this story under this decision. F2 and F3 (coordinator decisions): the burst drops every datagram whose first frame is sampled in [30 s, 30.020 s), no 'at least one underrun' assertion, attribution and TH-15 as for random loss; the §5.11 10 s warm-up applies to the underrun assertions of the impairment runs (as TH-12).

## [claude] 2026-12-02 11:39 UTC · decision
Human decision made directly in the orchestrator session on 2026-12-02 (AskUserQuestion: 'Yes, approve all three'), recorded by claude: (1) SPEC §5.11 TH-2 gets a separate clock-loop-driven 19 kHz limit of -85 dB (thd_n_db_notch ±2 Hz); the fixed-ratio ASRC limit stays -90 dB; TH-1 and close-in limits unchanged; B.1 evidence row added. (2) SPEC §7 M1 no longer claims a 20 ms burst necessarily enters Concealing; the burst is defined by datagram first-frame time in [30 s, 30.020 s); underruns are reported, not asserted. (3) Harness assertions changed accordingly; Concealing entries in the §5.11 10 s warm-up are excluded from the impairment-run underrun assertions (as TH-12), reported only. This answers the open question on this story.

## [claude] 2026-12-02 11:40 UTC · decision
Answers Q1 [opus-pipe] 2026-12-02 05:08 UTC · STOP RULE: threshold and acceptance failures in the release set; the story stays in progress, unmerged. Nothing was retuned, no threshold was edited, no seed was swapped. The failing assertions are committed as they are (release set and manual set are `#[ignore]`; the default debug run passes).
Answered by the human directly in the orchestrator session (2026-12-02): approve all three — loop-driven TH-2 limit -85 dB (fixed-ratio -90 dB unchanged); burst defined by datagram first-frame time, underruns reported not asserted; §5.11 10 s warm-up excluded from impairment-run underrun assertions. See the decision note.

## [claude] 2026-12-02 11:51 UTC · handoff
Handoff (claude, after the human-approved F1-F3 changes). Changes: checks.rs — loop-driven TH-2 limit -85 dB; warm-up (<10 s) underrun and unattributed-entry counts reported, not asserted; burst underruns reported; burst TH-15 asserted only when the burst caused an underrun after warm-up. harness.rs — burst drops every datagram whose first frame (frame_index/fs_in) is in [30 s, 30.020 s). SPEC §5.11 TH-2 row (-85 dB loop-driven, -90 dB fixed ratio), §7 M1 item 5 burst/warm-up wording, new B.1 'Loop-driven TH-2' row. Results (Windows release, seeds 1-20, 6 cells x 5 scenarios): control 90/90 (max |d delta| vs clock_sim 0 ppm); random loss 600/600; burst loss 600/600 (every run loses 20-23 datagrams; underruns 0-2 reported); injection 600/600 (TH-13 |out|/ceiling 1.0000, GR published >= 12.16 dB, 0 underruns after warm-up); tones 40/40 (worst TH-2 -89.12 dB, 44.1k seed 10; next -91.45 dB). Failures: none. Manual set (16 cells, 1 h TH-16, tone isolation): pass on Windows (78 s) and Linux Docker. Timings: release set 31 s test time on Windows (32 threads); 130 s test time (153 s incl. build) on Linux Docker --cpus 4, within the 5 min budget, all six cells kept. Debug default run: about 16-18 s for the pipeline_sim binary in the workspace run. fmt, clippy -D warnings, doc -D warnings, debug workspace tests: pass, all --locked. SPEC follow-ups from Gate 1 decision 6 remain tracked in 30bf95 (pipeline_sim location wording).

## [opus-pipe] 2026-12-02 12:10 UTC · handoff
Gate 2 fixes (PR #69) done; the story stays in review. Only test code and `ci.yml` changed; `src` is untouched.

**B1 (TH-14 blind spot).** The harness now splits the frames the step check skips into two groups:
- `gap_peak`: the largest |out| over rendered frames whose ASRC window overlaps lost (zero-filled) input. Asserted ≤ 1e-6.
- `zero_peak`: the same over windows below an ASRC reset or past `zero_from`. Asserted < 1.15 × DC, the 15 % overshoot bound of `render_continuity::th14_dc`.

Baseline: `gap_peak` is exactly 0 in every random and burst run, and `zero_peak`/DC is at most 0.354. Mutant check: with `src/render.rs:1344` changed from `gaps.level(t, f)` to `gaps.level(t, f).max(f)`, "TH-14 level in gap windows" fails 600/600 in `release_set_random_loss` and 600/600 in `release_set_burst_loss`. `render.rs` was then restored with `git checkout` (no diff in `src`).

**Non-blocking fixes:**
- N1: tone runs use the last lock switch (`rposition`) and assert `reacquires == 0`, `rebuffers == 0` and zero underruns in the analysis window.
- N2: `timeline_reset == 0` is asserted; the `lost` and gap-fill checks always run.
- N3: the TH-14 tolerance is DC × (1/F + 1e-6 + 2·dev).
- N4: `Dgram::t_cap` is removed from clock_sim.
- N5: the CI step runs the five release-set tests with `--exact` and fails unless "test result: ok. 5 passed".

**Results.** Windows and Linux tables are identical, and two Windows runs are byte-identical.

| set | release set (6 cells) | 16-cell manual set |
| :--- | :--- | :--- |
| loss-free control (seeds 1-3) | 90/90 | 240/240 |
| random loss 2 % | 600/600 | 1600/1600 |
| burst loss 20 ms | 600/600 | 1600/1600 |
| NaN/Inf/1e30 injection | 600/600 | 1600/1600 |
| loop-driven TH-1/TH-2 (40 runs) | 40/40 (worst TH-2 −89.12 dB, limit −85) | n/a |
| 1 h run (TH-16) | n/a | pass |
| tone isolation | n/a | bit-identical replay |

**Against clock_sim.**
- Loss-free control: max |Δδ| is 0.0000 ppm in all 240 runs, and block times and burst words are equal.
- Tone runs: every block's ρ equals clock_sim's, bit for bit.
- clock_sim report (full set including the ignored tests) is byte-identical to the pre-story baseline.

**Timings.**
- Debug default run: 9.4 s for the `pipeline_sim` binary (6 tests), within the 60 s limit. The whole workspace `cargo test` passes.
- Release set: 38.3 / 38.5 s on Windows (32 threads); 108.8 s on Linux in Docker with `--cpus=4`, the CI runner size. That is within the 5 min budget, so the PR job keeps all six cells.
- Manual set (16 cells, 1 h run, isolation): 90 s on Windows and 93 s on Linux.

**Verification:** fmt, clippy `-D warnings` (workspace, all targets), doc `-D warnings`, test in debug and release, all `--locked`. No new dependencies and no `unsafe`.

**SPEC follow-ups (decision 6), tracked in 30bf95:** the §7 M1 item 5 location and "mock backend" wording, the TH-15 rule under continuous loss (judged after the last loss), and the −6 dB measurement point for loop-driven TH-1/TH-2.

## [opus-pipe] 2026-12-02 12:28 UTC · handoff
Gate 2 round 3 (PR #69): the last TH-14 gap fixed. This round only tightens a check; `src` is untouched and the story stays in review.

**Fix.** The DC step check now excludes only frame pairs that touch a window over zeroed history (below an ASRC reset, or past `zero_from`). Pairs entering or leaving a gap window are checked against the TH-14 bound. Gap frames are silent (gap peak 0), so those pairs are the gap envelope's own fade edges.

**Mutants.** Each was applied to `src/render.rs`, run against `release_set_random_loss` and `release_set_burst_loss`, then reverted with `git checkout`. No diff remains in `src`.

| mutant | random loss | burst loss |
| :--- | :--- | :--- |
| snap-back at gap end (`GapRamp::level`, line 358: `... as u32` → `f`) | 0/600 pass (TH-14 DC step) | 0/600 pass (TH-14 DC step) |
| no gap fade-out (line 352: `return (z - t)...` → `return f`) | 0/600 pass (TH-14 DC step) | 479/600 pass, 121 fail (TH-14 DC step) |
| no gap envelope (line 1344: `gaps.level(t, f).max(f)`) | 0/600 pass (DC step and gap-window level) | 0/600 pass (both) |

All three fail both sets. The fade-out mutant fails only 121 of 600 burst runs. In the others the burst runs the ring below the low watermark before the gap reaches the read position, so the PLC's own watermark fade-out (not the gap envelope) takes the output to zero. That edge is still covered by the step check.

**Zeroed-window overshoot bound: left at 1.15 × DC.** This is the bound `render_continuity::th14_dc` uses. I did not find a principled tighter bound at this level. On zeroed history the output is the applied level times the kernel's partial step response, and the `Mixer` does not expose the applied level (`RenderScratch` is private). So a missing fade after a reset can only be bounded per frame by the level the envelope should have, which needs a source probe. That is out of scope (test-only). An absolute cap fitted to the measured 0.354 × DC would be an empirical number with no derivation behind it. Fable's concern stands: a missing fade-in right after an ASRC reset is not caught by this bound. A follow-up could add a read-only level probe to `Mixer`.

**Re-run (all `--locked`):**
- Release set: Windows 38.1 s and 38.1 s, two runs byte-identical. Linux Docker with `--cpus=4`: 110.8 s, tables identical to Windows. All 5 tests pass: control 90/90, random, burst and injection each 600/600, tones 40/40. The time is unchanged from round 2 (108.8 s), so the PR job keeps all six cells.
- Debug default run: the `pipeline_sim` binary takes 9.75 s; the whole workspace `cargo test` passes.
- fmt, clippy `-D warnings`, doc `-D warnings`: all clean.

## [fable] 2026-12-02 12:32 UTC · decision
Gate 2 (Fable): round 1 CHANGES REQUIRED (TH-14 blind to gap concealment); round 2 CHANGES REQUIRED (gap-edge pair unchecked); round 3 (human-approved extra round) APPROVE — snap-back and fade-out mutants caught, baseline green in all cells, no regressions. Follow-up: 0af2c8 (zeroed-history level probe).
