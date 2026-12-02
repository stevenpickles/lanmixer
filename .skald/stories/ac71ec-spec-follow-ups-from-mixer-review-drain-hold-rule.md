---
title: "SPEC follow-ups from Mixer review (drain/hold rule, valve wording, release cap)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec4"
created_at: "2026-12-02T04:30:52Z"
updated_at: "2026-12-02T04:35:11Z"
---
## Requirements

SPEC follow-ups from the PR #65 (c2fa21, Mixer) Gate 2 reviews. SPEC-only.

1. §5.3.4: the expected-generation / drain rule — after Bind(g) the renderer parks, drops Gap/EOS/frames until `Reset{g}`; a popped `Reset{g′}` whose generation equals the live `state_gen` is held (including while parked) and delivered after Bind(g′); otherwise dropped.
2. §5.3.4 valve wording (Fable ruling): "never runs the release sequence (fade, ack) for the old generation; it drops the binding at once (the renderer's park, an instant silent cut)". Replace the current "never fade, park or ack".
3. §5.3.4 near line 1119: "frames left in the ring are discarded by the next session's Reset" — now done by bind plus the drain filter.
4. §5.5: the release cap (renderer-level, min-combined with plan and gap levels; parks when the cap reaches 0 or the plan leaves Streaming; fade length `last_level + 1` frames incl. the zero frame).
5. §5.5 / TH-14: hold-while-synced instant cut as an exception (reachable only after the valve with no device open).
6. Appendix B.1: close the 40 ms render-period row (host rejects periods > 40 ms at open; mixer splits callbacks at `MIXER_MAX_BLOCK = 7680`).
7. §5.2: FTZ/DAZ is set by the callback wrapper (5380bb).
8. §5.12: a Release(g) the gate never bound publishes `gate_off = true` under the previous generation's tag (invisible to the reader).

## Acceptance

- [ ] Items 1-8 applied; §4.D numbering and TH IDs stable; notes on 5380bb/9e8f77 if their contract changes

## [claude] 2026-12-02 04:35 UTC · decision
Gate 1: Fable-authored follow-ups (PR #65 Gate 2); pre-reviewed.
