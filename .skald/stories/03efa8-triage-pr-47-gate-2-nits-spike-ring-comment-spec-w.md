---
title: "Triage: PR #47 Gate 2 nits (spike ring comment, SPEC wrap)"
status: "done"
rank: 430
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-01T20:00:47Z"
updated_at: "2026-12-12T22:25:54Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #47 (88fc99 (Raise slot ring to 57,600 frames (Priming fit at 192 kHz))). Rewritten at Gate 1 on 2026-12-12 against `dev` at 8277d17. Done in one PR with 017cf5, 8e90fc, 901ac0 and 99844c. A comment and a re-wrap only.

1. `spikes/s4-clock-asrc/src/sim.rs` line 16: `pub const RING_CAPACITY: f64 = 38_400.0;` drives the spike's overrun logic and its TH-11 check. Do not change the value (the committed spike results used it). Add a comment above it: the spike ran with the slot ring capacity from before story 88fc99; the product ring is `SLOT_RING_FRAMES` = 57,600 frames (`crates/lanmixer-dsp/src/ringbuf.rs`, SPEC §5.3.1).
2. `docs/SPEC.md` §5.3.1, line 1225 (135 characters, "bound of §5.6.4 fits at every rate for a render period up to 40 ms. The capacity is the same ..."): re-wrap the bullet to the width of the lines around it. No change of wording. This is the only SPEC change of the PR; §5.3.1 is not among the sections the docs worker is editing (§2, §3.6, §7).

Dropped at Gate 1 (stale):

* Old item 3 (optional: say in the B.1 render-period row that the Priming fit holds up to about 60 ms). The row is now closed by story c2fa21: the fit is stated for a render period ≤ 40 ms (worst Priming occupancy 49,694 frames), the WAV sink and the render host enforce 40 ms, and the mixer splits longer callbacks. The 60 ms figure also used the head rule from before c11f29.

## Acceptance

- [x] `spikes/s4-clock-asrc/src/sim.rs`: the comment is there and the diff of the file has no non-comment line
- [x] `docs/SPEC.md` §5.3.1: no line of the "frame ring" bullet is longer than 80 characters; `git diff --word-diff docs/SPEC.md` shows no changed word
- [x] No other file changes for this story
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass (and `cargo fmt --check` in `spikes/s4-clock-asrc` if CI runs it there)

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Moves to 0.2.0.

## [fable] 2026-12-12 21:39 UTC · decision
Gate 1 (Fable), 2026-12-12, batch: APPROVE, rewritten. Stays on 0.2.1.
- Item 1 (spike `RING_CAPACITY` comment) still open: `spikes/s4-clock-asrc/src/sim.rs` line 16 has no comment. Kept; value unchanged.
- Item 2 (SPEC §5.3.1 long line) still open: line 1225 is 135 characters. Kept as a re-wrap with no changed word. §5.3.1 is outside the sections the docs worker edits (§2, §3.6, §7), so no conflict is expected.
- Item 3 (60 ms note in the B.1 render-period row) is stale and dropped: the row is closed by c2fa21 with a 40 ms bound enforced by the WAV sink, the render host and the mixer.
- Size: very small (one comment, one re-wrap).

## [sonnet-worker] 2026-12-12 21:55 UTC · handoff
Files: spikes/s4-clock-asrc/src/sim.rs (5 comment lines above RING_CAPACITY, value unchanged), docs/SPEC.md §5.3.1 (frame ring bullet re-wrapped, no changed word: `git diff --word-diff=porcelain` shows only the line break). Longest line of the bullet is 76 characters. `cargo fmt --check` in spikes/s4-clock-asrc passes. No other file changed.

## [orchestrator] 2026-12-12 22:25 UTC · review
Gate 2 (Fable, PR #164): round 1 CHANGES REQUIRED (901ac0 doc note overstated saturation), round 2 APPROVE at 5cd40af; mutants re-checked by the reviewer. 99844c item 2 was reworded to the reviewer's narrow-mutant text (Fable's wording, orchestrator-approved). CI green on 5cd40af (all 10 checks).
