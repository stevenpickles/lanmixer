---
title: "Drift, packet-loss and NaN integration tests"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["0b18ec", "29b102", "42cc2c", "6e253b", "842a4d", "a24577", "aa635f", "c2fa21"]
assignee: "opus-pipe"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T04:41:51Z"
---
## Requirements

End-to-end simulated pipeline tests in crates/lanmixer/tests/ using the mock backend.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable): a deterministic, single-threaded, in-process simulation of the real pipeline (encoded datagrams → real `SlotIngest`/`ArrivalClock` → real `Mixer` with the real ASRC). No `AudioPlayback`, mock device, sockets or threads (those are 5380bb and 9e8f77).

- [ ] Harness in `crates/lanmixer-dsp/tests/pipeline_sim/`: `SlotTable` split three ways, one admitted client, real `SlotIngest` + `poll` (5 ms grid), `ArrivalClock`, and `Mixer` (2 channels, 48 kHz). Datagrams go through `packet::encode` → `decode` → `on_datagram`. Every `process` call runs under `assert_no_alloc`
- [ ] Timing reuses the `clock_sim` generator (`rng.rs` via `#[path]`; same stream order, cell names, and seeds 1..=20 XOR FNV-1a(name)). Jitter is exponential: 0.6 ms p99 arrival per capture block, 0.1 ms p99 per render block. Impairments draw from a separate RNG stream, so timing draws equal those of `clock_sim`
- [ ] Scenarios: +100 ppm, −100 ppm, ramp −30 ppm + 0.3 ppm/s (48→48), 44.1→48 and 96→48 at +100 ppm. Each runs 60 s
- [ ] Loss-free control (seeds 1..=3, six cells): TH-6 to TH-12, `rebuffers == 0`, `reacquires == 0`, using the `clock_sim` checkers and masks (not re-implemented). Report max |Δδ| against `clock_sim` for the same cell and seed
- [ ] Random loss: 2 % i.i.d. per datagram from 15 s to 50 s. Asserts: TH-9 on every block; TH-13 (every output sample finite and ≤ 10^(C/20)); TH-14 on a DC 0.5 signal (per-frame |Δ| ≤ 0.5/F plus the kernel DC tolerance of `render_continuity::th14_dc`), with `render_faults == 0`; every Concealing entry starts no earlier than an injected loss and no later than `target_ms + T_block` after it; TH-15 after the last loss (fill within ±0.5 ms within 5 s and staying there; |δ| below its mode's clamp from the first loss); `lost` equals the injected frame count when `timeline_reset == 0`
- [ ] Burst loss: every datagram captured in [30 s, 30.020 s) is dropped. Asserts at least one underrun, all attributable as above; TH-9, TH-13, TH-14; TH-15 from the first accepted datagram after the burst. Reports `rebuffers` and `reacquires` without asserting them
- [ ] Injection: NaN, ±Inf and ±1e30 samples at seeded positions (about 1 in 1000 frames) from 15 s, no loss. Asserts TH-13 at the Mixer output, published limiter gain reduction > 0, and `underrun`, `rebuffers`, `reacquires`, `render_faults` all 0
- [ ] Loop-driven TH-1 and TH-2: 997 Hz and 19 kHz at −1 dBFS (f64 sine cast to f32), for 48 kHz + 100 ppm → 48 and 44.1 → 48, blocks 480/480, loss-free, 20 seeds. Strip gain −6 dB; assert limiter gain reduction is 0 over the window. Analyse the last 2^20 output frames; assert the window starts ≥ 5 s after the lock switch. `f0` = true output frequency `f·(1 + d)`. `thd_n_db_notch(±2 Hz)` ≤ −100 dB (997 Hz) and ≤ −90 dB (19 kHz); `close_in_dbc(2 Hz)` ≤ −80 dBc and ≤ −54 dBc
- [ ] Default debug run (`cargo test`): seed 1 of the control (48 kHz +100 ppm, 480/480), one run of each impairment kind, and one TH-1 case. The binary takes ≤ 60 s wall; state the measurement in the handoff
- [ ] `#[ignore]` release set, run by a new `pipeline-sim` job in `ci.yml` (windows-latest and ubuntu-latest, added to `ci-ok`): 20 seeds × 5 scenarios × 3 impairment kinds × six cells {48/48, 128/128, 480/480, 1024/1024, 48/1024, 1024/48}, plus the TH-1/TH-2 set. ≤ 5 min per OS; if not, the PR job keeps 480/480, 48/1024 and 1024/48 and the handoff says so
- [ ] `#[ignore]` manual tests: the full 16-cell set (run once in release on Windows and Linux, table in the handoff) and a 1 h run (TH-16)
- [ ] Two same-platform runs give byte-identical report text. The `clock_sim` report is byte-identical before and after
- [ ] Stop rule: any threshold failure not traced to a harness bug gets a `--kind question` note with worst cases, and the story stops unmerged. No retuning, threshold edits or seed swapping
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`; no new dependencies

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
