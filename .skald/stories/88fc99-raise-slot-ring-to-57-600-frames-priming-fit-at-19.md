---
title: "Raise slot ring to 57,600 frames (Priming fit at 192 kHz)"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ring"
created_at: "2026-12-01T19:28:19Z"
updated_at: "2026-12-01T19:55:36Z"
---
## Requirements

Follow-up from PR #44 (e103f6) Gate 2 targeted check (Fable). Priming occupancy before exit is bounded by target + 2 bursts + one render period. At 176.4/192 kHz input with ~50 ms bursts and render period > 10 ms this exceeds the 38,400-frame slot ring (worst 49,676 frames at a 40 ms period, the WAV sink's allowed maximum), causing `overrun` drops at onset. Margin at 10 ms is only 244 frames.

Fix: keep one fixed capacity for every rate (§5.3.1 "nothing allocated after startup") and raise it to **57,600 frames** (300 ms at 192 kHz; ~461 KB per slot).

1. `crates/lanmixer-dsp/src/ringbuf.rs`: `SLOT_RING_FRAMES` and its doc comment; literals in `crates/lanmixer-dsp/tests/ring.rs`. Grep `crates/` for any other 38400/38_400 or derived literal.
2. SPEC §5.3.1 capacity text; §5.6.4 ring-fit bullets (delete the limitation, restate margins at 10/20/40 ms); the Appendix capacity row; the B.1 render-period row (resolved).
3. Re-run the fit arithmetic (script: scratchpad `s4ring2.py` or equivalent committed reasoning in the handoff).

Must land before 6e253b wires the ring.

## Acceptance

- [x] `SLOT_RING_FRAMES == 57_600`; tests updated; no stale literal in `crates/`
- [x] SPEC §5.3.1, §5.6.4, Appendix and B.1 updated; fit margins stated for 10/20/40 ms at 192 kHz → 44.1 kHz
- [ ] fmt, clippy -D warnings, test (debug+release), doc -D warnings with `--locked`; CI green

## [claude] 2026-12-01 19:52 UTC · decision
Gate 1: Fable-authored follow-up from PR #44 targeted check; treated as pre-reviewed (PLAN §3).
