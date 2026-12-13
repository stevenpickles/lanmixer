---
title: "PLC property test: stress profile for foreign Reset + re-buffer"
status: "backlog"
rank: 490
tags: ["epic:m1-core", "model:opus", "triage"]
blocked_by: []
created_at: "2026-12-12T21:37:00Z"
updated_at: "2026-12-12T21:39:21Z"
---
## Requirements

Split from 99844c (PR #45 Gate 2 nits, item 2) at Gate 1 on 2026-12-12. It is off release 0.2.1 because a stronger property test of the PLC core can find a real defect in a rare path, and a patch release should not wait on that.

The PLC property test (`run_random` and `th14_seeded_random_sequences` in the test module of `crates/lanmixer-dsp/src/plc.rs`) draws the re-buffer input at 1 % of blocks (`rebuffer: rng.permille(10)`) and a generation change at 0.2 % (`17..=18` of `rng.below(1000)`). So the foreign-generation `Reset` + re-buffer paths (`rebuffer_allowed`, the `Pending::Front` to `Pending::Rebuffer` retarget in `stream`, the Concealing re-buffer in `conceal_checks`) are reached rarely.

1. Give `run_random` a rate profile (a small struct or two parameters): the default keeps today's rates and today's random sequence bit for bit (the existing seeds must draw the same numbers), and a stress profile uses re-buffer 25 % and generation change about 1.4 % (for example `17..=30`, shifting the later arms, or a separate draw so that the default sequence is unchanged).
2. Add `Coverage` counters for (a) a plan with `rebuffered` whose front event at the block start was a foreign-generation `Reset`, in Streaming and in Concealing separately, and (b) a re-buffer that retargets a latched `Front` fade.
3. Add a test `th14_stress_foreign_reset_rebuffer` that runs the stress profile over the same matrix for at least 4 fixed seeds and asserts every counter of item 2 is above 0, with all the existing invariants.
4. If the stress run fails an invariant, do not weaken the invariant. Record the seed, rate, block size and plan in a `--kind blocker` note and stop: that is a PLC defect for a new story.

No change to non-test code. No SPEC change.

## Acceptance

- [ ] `cargo test -p lanmixer-dsp --lib plc::` passes, including `th14_stress_foreign_reset_rebuffer`
- [ ] `th14_seeded_random_sequences` draws the same sequence as before (state and cause coverage totals printed before and after are equal; both in the handoff note)
- [ ] The three counters of item 2 are each above 0 in the stress run; their totals are in the handoff note
- [ ] The stress test adds at most 5 s to a debug `cargo test -p lanmixer-dsp --lib` on machine A (times in the handoff note)
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [fable] 2026-12-12 21:39 UTC · decision
Filed at Gate 1 of 99844c (Fable), 2026-12-12, from its item 2. Off release 0.2.1 on purpose; model:opus because a failing invariant needs PLC analysis. Has not had its own Gate 1.
