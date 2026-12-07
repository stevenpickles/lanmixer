---
title: "Triage: PR #112 Gate 2 nits (vacuous full run, Priming-phase stall, SPEC wording)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["87c19f"]
assignee: "agent"
created_at: "2026-12-07T04:14:37Z"
updated_at: "2026-12-07T10:08:46Z"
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

- [ ] `full_prelock_render_stall` fails when a run of an asserted case is not judged. Shown once by a temporary patch, not committed (an asserted case with its stall 6.0 s after the first Primed block, later than every no-stall lock): the failure message, naming the case and seeds, is in the handoff
- [ ] Four Priming cases exist (50, 115, 500 ms at render 480; 115 ms at render 128; render start 0.0) with the "stall in Priming" check passing in all 20 seeds of each; the state before the gap (Priming or Idle) is printed and counted
- [ ] The Priming cases' numbers are in a note (per case over 20 seeds: lock median/worst, first Primed delay, `|dtarget|` max, underruns, Concealing entries, bounds a/b/c/d). All pass and are asserted; or the failing case is printed-only and the filed story's id is in the note
- [ ] The rows and summary lines of every existing case in the `full_prelock_render_stall` output are identical to the base log (diff in the handoff: only added tables, added summary rows and, if used, the new column of the Priming cases), and `prelock_render_stall_115ms` prints the same row as before
- [ ] SPEC §7 M1 item 5 states the Priming cases with measured figures, the new case and run counts, and the 2 s catch-up (d) miss with its count and size from the log; every other figure in the bullet matches the base log (differences listed, or "none")
- [ ] SPEC §5.6.3 bullet names the Priming coverage and points to `709261` for the frames-lost backlog
- [ ] `git diff origin/dev --stat` lists only `prelock_stall.rs`, `main.rs` (clock_sim), `docs/SPEC.md` and `.skald/`
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked` pass; CI green, with the Priming cases in the clock-sim job log on both OSes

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
