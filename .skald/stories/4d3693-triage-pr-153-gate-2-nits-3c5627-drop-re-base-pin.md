---
title: "Triage: PR #153 Gate 2 nits (3c5627 drop re-base: pin the upper bound, the opening drop point and the spacing; SPEC omissions)"
status: "backlog"
rank: 440
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T21:19:06Z"
updated_at: "2026-12-08T21:19:06Z"
---
## Found by

Gate 2 of 3c5627 (PR #153), findings 1 to 3 and 5 to 7; see its review note.

## Requirements

Tests and docs only; no change of behaviour (every existing `clock` row prints the same).
1. Add a state assertion that a drop point followed by another long interval does not re-base. It pins `d < CATCH_UP_DROP_SPACINGS * s` (`clock.rs`, about line 804).
2. Add a row or state test for the window-opening drop point (`clock.rs`, about lines 823-825): a fast catch-up, a pause of 1.5·S up to `pause_len` that opens the window, and a block about one spacing later. It asserts the re-base.
3. Add a row that fails if `CATCH_UP_DROP_SPACINGS` falls well below 1.5: a jittered or burst row where an interval of 1.1·S must not act as a drop point. Otherwise state in SPEC that the lower side is not test-backed.
4. SPEC §5.6.2:
   - Add Gate 1's seed-16 observation: 480 at 9000 µs, 30 ms after 100 and 110; `|e_f|` 0.60 ms against bound (b), back after 8.57 s, 1 underrun.
   - Add the G2 9300 µs sim row: 79 to 145 underruns, 1 to 3 re-primes.
5. `drop_flag_is_cleared`: explain the equivalent `render_gap` mutant in the comment, or assert through `render_gap()` directly.
6. Re-wrap `crates/lanmixer-dsp/tests/clock_sim/render_stall.rs:29` and the overlong SPEC lines that 3c5627 added.

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 to 3 each kill their mutant (run once, reverted, named in the handoff)
- [ ] Items 4 to 6 done; `clock` unit tables identical to dev apart from added rows
- [ ] fmt, clippy, doc, `cargo test --workspace --locked`; CI green
