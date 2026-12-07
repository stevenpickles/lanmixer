---
title: "Pipeline sim: Mixer level probe to check TH-14 at zeroed-history frames"
status: "done"
rank: 210
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-02T12:32:51Z"
updated_at: "2026-12-07T14:31:06Z"
---
## Requirements

Follow-up from PR #69 (2bacdb) Gate 2 round 3 (Fable): the pipeline sim bounds frames whose ASRC window touches zeroed history (below an ASRC reset, or past `zero_from`) only by a loose 1.15 x DC overshoot (measured worst 0.354 x DC). A missing fade-in right after an ASRC reset, or a missing fade before `zero_from`, would not be caught.

Rewritten at Gate 1 (2026-12-07) against `dev` after v0.2.0. **Partly done already:** the probe exists. Story c11f29 added `RenderScratch::levels()` (`crates/lanmixer-dsp/src/render.rs`: the gain level `0..=F` applied to each frame of the last block, written by the render path, no allocation) and `Mixer::last_levels()` (`crates/lanmixer-dsp/src/mixer.rs`). The pipeline harness already reads it in every run (`pt.level_step_max`, `crates/lanmixer-dsp/tests/pipeline_sim/harness.rs` about line 507), but only `check_no_gap` asserts it. The loss, control, injection, tone and render-stall runs do not, and their zeroed-window bound is still the absolute `1 + OVERSHOOT` (`checks.rs` lines 211 to 216 and 355 to 359). What is left is test-only.

### Change (tests only: `crates/lanmixer-dsp/tests/pipeline_sim/`)

1. **Level step in every run.** Assert `Check::le("TH-14 level step", level_step_max, 1.0).no_margin()` in `check_control`, `check_impair` (every `Impair` kind), `check_render_stall` and `check_tones`, next to their `render_faults == 0` check (the TH-14 rule of SPEC 5.11: a TH-14 assertion goes with `render_faults == 0`; add that check to `check_tones` if it lacks one). `check_no_gap` keeps its own. The level sequence is continuous over block boundaries, as now.
2. **Level-scaled bound at zeroed-history frames.** In the `th14_on` loop of `harness.rs`, for every rendered frame whose window touches zeroed history (`in_zero`), record the largest `|v| − DC · (level_k / F) · (1 + OVERSHOOT)` (new `Th14` field, for example `zero_excess`), with `level_k` from `mixer.last_levels()` of the same block and frame. `check_impair` (Random, Burst) and `check_render_stall` assert `zero_excess <= 1e-6` (DC-scaled like `th14_bound` if the DC level is not 1). This is the derived bound: the kernel's step overshoot (`OVERSHOOT = 0.15`, the constant `render_continuity::th14_dc` uses relative to the level) times the applied level, so a frame early in a fade is bounded by its own level and not by the full DC. Keep the existing `zero_peak / DC` figure as a reported value (`reported(...)`), no longer as the check. Before relying on frame alignment, confirm in the handoff that `out[2k]` and `last_levels()[k]` are the same frame (no delay in the strip or master path for the DC runs); if there is one, shift by it and say so.
3. **Tables.** `tables.rs` prints the largest level step and the worst zeroed-frame ratio `|v| / (DC · level / F)` over frames with level ≥ 10 (as `th14_dc` does), so the margin to 15 % is visible. `report_is_deterministic` must still pass; if the report text is pinned anywhere, update the pin in the same commit.
4. **SPEC.** §7 M1 item 5, the `pipeline_sim` paragraph: state that every run asserts TH-14 on the applied level (step ≤ 1 of `F` per frame) with `render_faults == 0`, and that frames over zeroed history are bounded by the applied level times 1.15. No other SPEC change.
5. **Probe docs.** Extend the doc comments of `RenderScratch::levels` and `Mixer::last_levels` to name `pipeline_sim` as a user (comment only). No other change under `crates/lanmixer-dsp/src/`.

If the new checks fail on the unmodified code in any run, stop and report the run, frame and levels in a note; do not relax a bound, and do not change the render path in this story (file a story for a defect).

Not in scope: a new probe or accessor, multi-slot level probes (`last_levels` reports the last slot rendered; the sim has one slot), a kernel-derived replacement for the 0.15 constant, `render_continuity.rs`.

Nearby open stories: 7e8817 (`clock.rs` catch-up rule) can change the figures of `release_set_render_stall` but not these checks; 017cf5 (zero_from contract test nit) and 0ceaa0 are near; no dependency, no blocker.

Machines: A only, no hardware, no human step. The release set loads every core, so run it only when no timing batch runs on A (`lane:a-load`).

## Acceptance

- [x] `check_control`, `check_impair` (all kinds), `check_render_stall`, `check_tones` and `check_no_gap` each assert "TH-14 level step" ≤ 1 together with `render_faults == 0`; the default tests (`cargo test -p lanmixer-dsp --test pipeline_sim`) pass
- [x] The loss and render-stall runs assert the level-scaled zeroed-history bound (`zero_excess <= 1e-6`); the tables show the largest level step and the worst zeroed-frame ratio; the handoff gives both figures per release-set test and confirms the frame alignment of output and levels
- [x] Release set on A: `cargo test --release --locked -p lanmixer-dsp --test pipeline_sim -- --ignored --nocapture --exact release_set_control release_set_random_loss release_set_burst_loss release_set_injection release_set_tones release_set_render_stall` gives `6 passed`, with the wall time before and after the change in the handoff (no new runs are added; the `pipeline-sim` CI job stays inside its 20 minute timeout on both OSes)
- [x] Mutant 1, the fade-in after an ASRC reset dropped (the entry into Streaming starts at full level): fails at least one release-set test on a new check; the handoff names the test and the check
- [x] Mutant 2, the fade before `zero_from` dropped (full level kept up to the cut): fails at least one release-set test on a new check; the handoff names the test and the check. Each mutant is also run against the checks as they are on `dev`, and the handoff says whether it survived there (the story's premise)
- [x] SPEC §7 M1 item 5 updated; the two probe doc comments updated; no other change under `crates/lanmixer-dsp/src/`; `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and CI green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-07 10:51 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVE with a rewritten body; the story was partly stale. Checked against `dev` at 8277d17 plus PRs #115 to #129 by reading code only (machine A is reserved; nothing was built or run).

Findings:
1. The probe the story asks for exists since c11f29: `RenderScratch::levels()` and `Mixer::last_levels()`, real-time safe (a preallocated `Box<[u32]>` written by the render path). Acceptance item "probe added" is met on `dev`; no new accessor is needed.
2. The harness computes `level_step_max` in every run but asserts it only in `check_no_gap`. The loss and render-stall runs still use the absolute `zero_peak / DC <= 1.15`. So the story's gap (a missing fade at a zeroed-history frame is not caught in those runs) is still open, as far as the code shows; the mutant runs in acceptance confirm or refute it.

Decisions:
1. Scope is tests, one SPEC paragraph and two doc comments. No change to the render path.
2. "Derived bound" is the applied level times `1 + OVERSHOOT` per frame, with `OVERSHOOT = 0.15` unchanged (the constant `render_continuity::th14_dc` already uses relative to the level). A kernel-derived overshoot constant is out of scope; not filed.
3. The level-step check goes into every pipeline check, not only the DC runs, since the levels do not depend on the signal.
4. A failure of a new check on unmodified code is reported, not tuned away.
5. No split and no blocker (7e8817, 017cf5, 0ceaa0 are near but independent). Kept `model:opus` because the two mutants edit the fade logic in `render.rs`/`plc.rs`. Tagged `lane:a-load`: the release set loads every core of A. Moved to `ready`; a worker starts when A is free.

## [opus-worker] 2026-12-07 14:18 UTC · handoff
Handoff (opus-worker): code in 8681a32 (tests, SPEC §7 M1 item 5, two probe doc comments; nothing else under `src/`).

**Changed.** `tests/pipeline_sim/checks.rs`: a shared `level_step` check ("TH-14 level step" <= 1, no margin) in `check_control`, `check_impair` (all kinds), `check_render_stall`, `check_tones` and `check_no_gap`, each next to `render_faults == 0`. A `zero_excess` check ("TH-14 zeroed-window excess over level x 1.15" <= DC·1e-6) in `check_impair` (Random, Burst) and `check_render_stall`. The old zeroed-peak/DC check is now `reported`. `harness.rs`: new `Th14::zero_excess` = max over in_zero frames of `|v| − DC·(level/F)·(1+OVERSHOOT)` (floored at 0) and `Th14::zero_ratio` = max `|v|/(DC·level/F)` over in_zero frames with level >= 10. `level` comes from `mixer.last_levels()[k]` of the same block. `tables.rs`: a "level step" column in the control, impairment and tone tables, and "zeroed/(DC lvl/F)" in the loss tables. The render stall prints both in its info row. `report_is_deterministic` passes (the report text is not pinned anywhere).

**Frame alignment.** `out[2k]` and `last_levels()[k]` are the same frame. Code: the strip at 0 dB/centre is unity with no ramp, `mix_into` is plain addition, the limiter is per-frame with no lookahead (fast path, unity below the knee) and B <= `MIXER_MAX_BLOCK`, so there is one sub-block. Measured with a temporary probe, not committed (default random and burst runs): `|v − DC·level/F|` <= 1.8e-7 over 254 and 117,958 partial-level clean frames. A one-frame shift would give about DC/F = 5.2e-3. No shift applied.

**Checks.** fmt, clippy `-D warnings`, `cargo doc -D warnings` clean. `cargo test --workspace` green; the `pipeline_sim` default set gives 7 passed.

**Release set on A (A to myself), 6 tests, wall time from `cargo test` start, build excluded:**
- dev checks (cee46c6): `6 passed`, 32 s (test time 31.07 s)
- new checks: `6 passed`, 33 s (test time 31.53 s). No new runs were added, so the CI job time is unchanged.

**Figures per release-set test (new checks, unmodified code):**
| test | max level step | worst zeroed ratio, level >= 10 | zeroed peak / DC |
|---|---|---|---|
| control (30 cells) | 1 | n/a | n/a |
| random loss (30 cells × 20 seeds) | 1 | 1.0123 | 0.3542 |
| burst loss (30 cells × 20 seeds) | 1 | 1.0123 | 0.3542 |
| injection | 1 | n/a (TH-14 off) | n/a |
| tones (40) | 1 | n/a | n/a |
| render stall (3 seeds) | 1 | 1.0089 (1.0070 / 1.0089 / 1.0058) | 0.3333 |
The margin to 1.15 is about 12 %. `zero_excess` was 0 everywhere (no frame above level x 1.15).

**Mutants.** Patches were applied to `src/` for the run only and reverted; the tree is clean.
- **M1, no fade-in on entry into Streaming** (`plc::Envelope::level`: up = F from `up_start`).
  - New checks: fails all 6 tests on **"TH-14 level step"** (step 96, 1933 failures). Burst loss also fails "TH-14 DC step" (23 runs).
  - Dev checks: **did not survive**. `release_set_burst_loss` fails the existing "TH-14 DC step" in 23 runs (C1024 B1024, step up to 0.39 against 0.0052). The re-entry after Concealing is not over zeroed history (no ASRC reset), so the DC step check already sees it. The story's premise holds for M1 only at the start-up reset, whose frames the dev 1.15 bound cannot catch.
- **M2a, no fade before `zero_from`** (`render::apply_gains`: full level while `plan.zero_from` is set).
  - New checks: fails `release_set_render_stall` (seeds 1 to 3) on **"TH-14 level step"** (step 96).
  - Dev checks: **survived all 6 tests** (the premise holds). Only the render stall has a `zero_from` (`timeline_reset` = 1); the loss runs have none. Their only ASRC reset is the start-up one (debug probe: one reset at t = 0.061 s, no `zero_from`). Because M2a is caught, no follow-up story was filed.
- **M2b, every fade-out cut** (`plc::Envelope::level`: down = F until `zero_at`).
  - New checks: fails render stall and burst loss on **"TH-14 level step"** (505 failures). Burst loss also fails "TH-14 DC step" (502 failures).
  - Dev checks: burst loss fails the existing "TH-14 DC step" (step 0.5).

**Note for Gate 2.** The level-scaled `zero_excess` check failed under none of the three mutants: wherever a fade is dropped in the plan, the probe records it too, so the level-step check fires first. `zero_excess` only guards against output louder than the recorded level times 1.15 (a gain applied out of step with the probe, or a kernel overshoot regression). That matches the story's derived bound but is not what caught the mutants.

**Unmet.** Acceptance 6's "CI green" waits for the PR (not pushed). Everything else in item 6 is done.

## [fable] 2026-12-07 14:23 UTC · review
Gate 2 (Fable, fresh reviewer), PR #130: APPROVE conditional on CI green; no blocking findings.

Checked: scope (three `tests/pipeline_sim/` files, one SPEC paragraph, two doc comments, story file; no render-path change); fmt clean; default `pipeline_sim` 7 passed. Release-set and mutant logs in the scratchpad match the story (base 6 passed on both check sets, 31.07 s vs 31.53 s; M1 fails 6/6 new vs 1 dev; M2a fails render stall on level step 96 with the new checks and survives dev; M2b fails 2 new vs 1 dev). `level_step()` sits beside `render_faults == 0` in every check. Frame alignment of `out[2k]` and `last_levels()[k]` confirmed from `apply_gains`.

`zero_excess` is meaningful: a reviewer-only mutant that records the fade but applies gain 1 fails `random_loss_default` on it (0.5271 vs 5e-7) while the level step stays silent; at start-up fade-in frames it is the only check tying output to the recorded level.

Non-blocking findings:
1. SPEC "TH-14 in `pipeline_sim`" bullet attributed missing fades to the scaled bound; they fail the level step. Fixed by the orchestrator in this PR.
2. `zero_excess` limit 5e-7 prints as `<= 0.0000` in the failure table. Filed for triage.
3. `harness.rs`: inner `fl` (window position) shadowed the outer `fl` (fade length). Renamed to `pos` by the orchestrator in this PR.
4. Alignment evidence came from an uncommitted probe; an optional two-sided `|v − DC·level/F|` check on clean frames would pin it and catch a one-frame shift. Filed for triage.
5. `zero_excess` also covers frames both in gap and in zero; stricter, passes. No action.

## [orchestrator] 2026-12-07 14:30 UTC
CI run 47841375254 on 3adaacc: all 10 checks green, ci-ok success.
