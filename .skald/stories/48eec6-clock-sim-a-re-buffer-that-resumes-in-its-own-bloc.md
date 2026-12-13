---
title: "clock_sim: a re-buffer that resumes in its own block is judged steady, not by the recovery window"
status: "backlog"
rank: 500
tags: ["epic:m1-core", "model:opus", "triage"]
blocked_by: ["8e90fc"]
created_at: "2026-12-12T21:37:00Z"
updated_at: "2026-12-12T21:39:21Z"
---
## Requirements

Found at Gate 1 of 8e90fc on 2026-12-12. Not on release 0.2.1: it changes which TH-7 rule a block falls under in the `clock_sim` harness, and the full set must be re-run to show no result changes.

SPEC §5.11 ("Combination with the exclusions") says the re-buffer exclusion ends at the first Streaming block in tracking after the resume, where the post-refill recovery window starts, so that block falls under rule 4 (±16 ppm peak only).

`classify` in `crates/lanmixer-dsp/tests/clock_sim/scenarios.rs` does this for a re-buffer that takes more than one block. For a re-buffer applied in Concealing whose Priming exits in the same block (`PlcCore::block`: `conceal_checks` sets `rebuffered`, then `silent_exit` reaches Streaming; the plan has `rebuffered`, cause `Primed`, `before` Concealing, `after` Streaming), it does not:

* `in_rebuf` is set and cleared in that block, so the block is "after lock" when the loop is in tracking;
* `refill` needs `!b.rebuffered`, so the 15 s window opens one block later.

That block is then judged by rule 5 (steady: ±8 ppm peak, and it counts in the rms), not rule 4. The error is on the strict side, so no failure is hidden; a run could fail TH-7 on that one block where SPEC allows ±16 ppm.

1. Decide which is right and make SPEC and harness agree. The expected answer: the block is the first Streaming block in tracking after the resume, so `refill` is set on it (drop `!b.rebuffered` for a block that ends in Streaming in tracking). If the harness is kept instead, say so in SPEC §5.11.
2. Extend the synthetic-trace test of 8e90fc (`th7_windows_synthetic` in `crates/lanmixer-dsp/tests/clock_sim/`) with the one-block case.
3. Count how many runs of the full `clock_sim` set have such a block (print it in the report), and show that no check result changes.

## Acceptance

- [ ] The synthetic test has a one-block Concealing re-buffer case that pins the chosen rule for that block
- [ ] `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored --nocapture` passes; the number of runs with a one-block re-buffer after the first lock is in the handoff note
- [ ] SPEC §5.11 and the comment in `classify` describe the same rule
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass

## [fable] 2026-12-12 21:39 UTC · decision
Filed at Gate 1 of 8e90fc (Fable), 2026-12-12. Found by reading `classify` against `PlcCore::block`; not reproduced in a run (item 3 asks for the count). Off release 0.2.1. Has not had its own Gate 1.
