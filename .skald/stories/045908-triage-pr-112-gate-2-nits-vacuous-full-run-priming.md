---
title: "Triage: PR #112 Gate 2 nits (vacuous full run, Priming-phase stall, SPEC wording)"
status: "done"
rank: 190
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["87c19f"]
assignee: "agent"
created_at: "2026-12-07T04:14:37Z"
updated_at: "2026-12-07T10:28:37Z"
---
## Requirements

Non-blocking findings from the Gate 2 of PR #112 (story 9a7ea3, the pre-lock render-stall run), 2026-12-07. Test and SPEC work only.

Scope fence. Files: `crates/lanmixer-dsp/tests/clock_sim/prelock_stall.rs`, `crates/lanmixer-dsp/tests/clock_sim/main.rs` (the pre-lock functions and the pre-lock lines of the module comment) and `docs/SPEC.md` (§5.6.3 bullet "Render stalls before the first lock"; §7 M1 item 5 bullet "Pre-lock render-stall run"). Not touched: anything under `crates/lanmixer-dsp/src/`, `render_stall.rs`, `sim.rs` (`Config::render_start_s` already exists), SPEC §5.6.2 and Appendix B.1 (stories 87c19f and 7e8817 own those). Start after 87c19f is on `dev` (blocker set: it changes the SPEC bullet just above ours and the same module comment) and merge `dev` first.

Base log. Before any change, on the branch base (dev with 87c19f), save the output of
`cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture full_prelock_render_stall`
and of the default `prelock_render_stall_115ms`. Later items compare against it.

1. Judged assertion. `full_prelock_render_stall` (main.rs) asserts bounds only on judged runs, and nothing asserts that the runs are judged; SPEC says "all judged". Make the full test fail if any run of an asserted case is not judged, with a message that names the case and the seeds. Either an assertion in the test after `prelock_report`, or a `Check::yes` in `prelock_stall::check` for asserted cases; the tables of the existing cases must not change (if a new check adds a column or a margin row, use the assertion). `prelock_render_stall_115ms` keeps its own assertion.

2. Priming-phase stall cases. With the default render start (0.05 s) the first Primed block is the first or second render block (0.061 s in seed 1 of the reference cell), so there is no render block in Priming to stall after; the Gate 2 probe at −0.04 s only delayed the first render block. A late render start is already measured by `clock_sim_startup` `manual_render_start_sweep` (offsets 0 to 0.5 s, story 139eac) and needs nothing here. What is missing is a stall between two render blocks while the slot is in Priming:
   * Give `Case` a render start (default `sim::RENDER_START_S`; the Priming cases use 0.0, so the render loop runs before the first datagram) and key `Base` and the `cells` list in `full_prelock_render_stall` by it as well. It changes no RNG draw.
   * Placement: the stall starts after the last render block before the first Primed block of the same seed's run without a stall (same render start), so the block that would have been the Primed one is the first one held. A negative offset from the first Primed block of about half a render period does this; choose it so that it holds in all 20 seeds.
   * A check on these cases only, "stall in Priming": in the stall run at least one render block comes before the stall's gap and no block before the gap has cause `Primed`. If a seed's run without a stall has no render block before its first Primed block, that is a failure of this check, not a silent skip. Also print the stream state after the block before the gap (Priming, or Idle if no datagram has arrived yet) and give the count of each over the seeds in the note; the render 128 case is expected to be in Priming in every seed.
   * Cases (48 kHz +100 ppm, capture 480, catch-up 100 µs): 50, 115 and 500 ms at render 480, and 115 ms at render 128. Four cases, 80 runs.
   * Print for them, besides the existing columns, the first Primed block of the stall run and how much later it is than without the stall.
   * They join the asserted set (bounds (a) to (d), (a) measured from the stall run's own first Primed block as `Stats::lock_s` does) if all 20 seeds pass. If any run fails a bound: make that case printed-only, put its numbers in a note, and file a story (`epic:m1-core`, `model:opus`, `release:0.2.1`); do not change the clock.

3. SPEC.
   * §7 M1 item 5, "Pre-lock render-stall run": add the Priming cases (what they are, the "stall in Priming" check, the measured figures) and correct the case and run counts ("23 cases", "460 runs"). In the printed-only part, say in one clause that the 2 s catch-up case ends outside bound (d) in some seeds, with the count and the largest `|dtarget|` from the base log (at Gate 2 of PR #112: 1 of 20 seeds, 0.417 ms).
   * The clock changed after these figures were measured (a00397, 9d75c4, 87c19f). Compare every figure in that bullet with the base log; correct any that differ and list them in the handoff. If none differ, say so.
   * §5.6.3, "Render stalls before the first lock": add that a stall during Priming is covered by the same run, and that the frames-lost pattern is not recovered before the lock (backlog worked off at the acquisition clamp; story `709261`).
   * Update the pre-lock lines of the `main.rs` module comment and the `prelock_stall.rs` module comment to match.

## Acceptance

- [x] `full_prelock_render_stall` fails when a run of an asserted case is not judged. Shown once by a temporary patch, not committed (an asserted case with its stall 6.0 s after the first Primed block, later than every no-stall lock): the failure message, naming the case and seeds, is in the handoff
- [x] Four Priming cases exist (50, 115, 500 ms at render 480; 115 ms at render 128; render start 0.0) with the "stall in Priming" check passing in all 20 seeds of each; the state before the gap (Priming or Idle) is printed and counted
- [x] The Priming cases' numbers are in a note (per case over 20 seeds: lock median/worst, first Primed delay, `|dtarget|` max, underruns, Concealing entries, bounds a/b/c/d). All pass and are asserted; or the failing case is printed-only and the filed story's id is in the note
- [x] The rows and summary lines of every existing case in the `full_prelock_render_stall` output are identical to the base log (diff in the handoff: only added tables, added summary rows and, if used, the new column of the Priming cases), and `prelock_render_stall_115ms` prints the same row as before
- [x] SPEC §7 M1 item 5 states the Priming cases with measured figures, the new case and run counts, and the 2 s catch-up (d) miss with its count and size from the log; every other figure in the bullet matches the base log (differences listed, or "none")
- [x] SPEC §5.6.3 bullet names the Priming coverage and points to `709261` for the frames-lost backlog
- [x] `git diff origin/dev --stat` lists only `prelock_stall.rs`, `main.rs` (clock_sim), `docs/SPEC.md` and `.skald/`
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked` pass; CI green, with the Priming cases in the clock-sim job log on both OSes

## [fable] 2026-12-07 09:37 UTC · decision
Gate 1 verdict: APPROVE with changes; no split; no question for the human. Blocked by 87c19f until it is on `dev`. Machine A is not needed for timing (the simulation is deterministic).

Decisions:
D1. Overlap. 87c19f (about to merge) rewrites the "irregular render-stall" bullet of SPEC §7 M1 item 5, which ends on the line before the "Pre-lock render-stall run" bullet, and the lines of the `clock_sim/main.rs` module comment just above the pre-lock lines; it also changes `sim.rs` and `render_stall.rs`. Different bullets, but adjacent hunks, so 045908 is blocked by 87c19f and starts from a `dev` that has it. 7e8817 (the short-pause and close-second-pause rule) will change `clock.rs`, `clock/tests.rs`, SPEC §5.6.2 and B.1; 045908 touches none of those (scope fence in the requirements), so the two can run in parallel.
D2. Item 2 was under-specified ("a correctly placed Priming-phase stall case, or a late-render-start run"). Checked on `dev`: with the default render start the first Primed block is at 0.061 s in the reference run, the first or second render block, so no offset from it can put a stall between two render blocks in Priming. The late render start already has a sweep (`manual_render_start_sweep`, offsets 0 to 0.5 s, 56,000 runs, asserted). So the story asks only for the missing thing: render start 0.0 and a stall that begins after the last Priming block, with a check that proves the placement in every seed.
D3. Asserted if they pass. A printed-only case can rot the same way finding 1 describes. If one fails, this story records it and files the fix; it does not change the clock (that would collide with 7e8817).
D4. Finding 1 gets a named proof: a temporary asserted case at 6.0 s (after every no-stall lock, 3.40 s at the earliest when PR #112 was reviewed) must fail the full test.
D5. The SPEC figures of the pre-lock bullet were measured before a00397, 9d75c4 and 87c19f changed the render DLL. The worker re-reads all of them against a fresh base log while editing the bullet; this is the same paragraph, so it is not scope creep, and the (d) miss count for the 2 s case is taken from the log, not from the review text.
D6. The §5.6.3 pointer to 709261 (optional in the triage text) is required: the bullet says stalls "need no rule of their own", which is false for the frames-lost pattern.
D7. Stays `model:sonnet`: the placement, the cases and the checks are fixed here.

## [sonnet-worker] 2026-12-07 10:16 UTC · handoff
Handoff (sonnet-worker). Files: crates/lanmixer-dsp/tests/clock_sim/prelock_stall.rs, clock_sim/main.rs, docs/SPEC.md (5.6.3 bullet, M1 item 5 bullet), .skald/. Nothing under src/, render_stall.rs, sim.rs, 5.6.2, B.1.

1. Judged assertion: full_prelock_render_stall now asserts, after prelock_report, that every run of an asserted case is judged (message names case and seeds). Temporary patch (not committed): an asserted 115 ms case at 8.0 s (6.0 s is not later than every no-stall lock: worst is 7.05 s) failed with:
  "unjudged runs of asserted cases:\n  pre-lock stall 115ms@8.0s catch-up 100us 48k +100ppm C480 B480: not judged (the run without a stall locked before the stall), seeds 1, 2, ..., 20"
2. Priming cases: Case.render_start_s (default sim::RENDER_START_S); Base and the cells list keyed by it; four cases (render start 0.0, offset -half render period: -5 ms at B480, -1.33 ms at B128; 50/115/500 ms at 480, 115 ms at 128). Check "stall in Priming" (only on those cases; needs base.blocks_before_primed > 0, >=1 block before the gap, none Primed) passes 20/20 in every case. State after the block before the gap: Priming 20/0 (Priming/Idle) in all four. Extra info columns (Priming cases only): state before gap, first Primed (stall run), first Primed delay; plus a "Priming-phase stall summary" table.
3. Numbers (20 seeds; lock med/worst s from own first Primed; first Primed delay med/worst ms; max |dtarget| 0; underruns 0; Concealing 0; bounds a/b/c/d 20/20/20/20 each; all asserted):
  50 ms B480: lock 5.16/6.80, delay 45.0/45.0, clamp worst 0.22 s, max|Yhat-Y| 0.2003 ms
  115 ms B480: lock 4.78/6.53, delay 220.0/230.0, clamp 0.04, Yhat 0.0218
  500 ms B480: lock 4.38/6.13, delay 620.0/620.1, clamp 0.05, Yhat 0.0232
  115 ms B128: lock 4.60/6.88, delay 165.3/165.4, clamp 0.13, Yhat 0.0150 (TH-7 steady 2.93 ppm)
4. Existing rows: base log from origin/dev (b1bb346, identical tree to the branch base) vs new log: diff shows only added tables (4), 4 added summary rows, the Priming summary table, and the thinnest-margins list (it now includes the new cases; ties among 20ms/1.0s etc. reordered). prelock_render_stall_115ms output identical (diff empty apart from the Compiling line).
5. SPEC figures vs base log. Differing, corrected: |Yhat-Y| <= 0.088 -> 0.087 ms; |e_f| <= 0.017 -> 0.016 ms. All other figures match (lock medians 4.73-5.29 and max 7.05, dlock 1.46/1.37/0.31, clamp 0.98/0.23, dtarget 0.042, TH-7 6.56/2.75, frames-lost 54.2-55.0/58.2-58.5/58.0-58.9, 2 s case 14.87/8.88, PR #74 20.8-21.5/20.7-21.4, 63.7 ms, 3 UR). Counts corrected: asserted set 23 -> 27 cases, 540 runs (was 460). 2 s catch-up (d) miss added: 1 of 20 seeds, largest |dtarget| 0.417 ms (matches the Gate 2 text).
6. 5.6.3 bullet: Priming coverage and 709261 pointer added.
Results: fmt, clippy -D warnings, doc -D warnings, cargo test --workspace --locked (see below), full_prelock_render_stall --release passes in 1.5 s. Unmet: acceptance 8 CI-green on both OSes is for after the push.
Workspace tests, clippy, doc, fmt all pass (cargo test --workspace --locked: all ok).

## [fable] 2026-12-07 10:27 UTC · review
Gate 2 (Fable, fresh reviewer), PR #129 head 187c58d: APPROVE, no blocking findings. All numbers from the PR's CI run 47798587032 (green; the clock-sim job runs the full ignored set, so `full_prelock_render_stall` printed all seeds; tables identical on Ubuntu and Windows). The judged assertion fails on an unjudged asserted case (by reading). The Priming placement holds (render jitter p99 0.1 ms is far below the half period; the stall changes no RNG draw; the placement check cannot pass silently); 20/20 Priming, 0 Idle in all four cases. Every SPEC §7 M1 item 5 figure matches the CI tables (27 cases, 540 runs; lock, delay, clamp, TH-7, 2 s catch-up (d) 19/20 with 0.417 ms, PR #74 pattern, frames-lost). All 23 existing asserted tables and the printed-only tables are byte-identical to the dev base log (run 47798454295). Scope fence held.
Findings: (1) the "corrected" bounds were rounded to nearest and are exceeded in the fourth decimal (log maxima 0.0872 and 0.0161 ms; Priming 0.2003 and 0.0232 ms); the orchestrator restored ceilings: ≤ 0.088, ≤ 0.017, ≤ 0.201, ≤ 0.024 ms. (2) three edited SPEC lines not rewrapped (cosmetic, left). (3) the placement check does not assert the Priming state (only counted; 20/0 today) — optional, left. (4) item 8: CI green on both OSes with the Priming tables (run 47798587032).
