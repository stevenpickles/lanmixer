---
title: "Raise slot ring to 57,600 frames (Priming fit at 192 kHz)"
status: "done"
rank: 160
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-ring"
released: "0.1.0"
created_at: "2026-12-01T19:28:19Z"
updated_at: "2026-12-04T15:04:21Z"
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
- [x] fmt, clippy -D warnings, test (debug+release), doc -D warnings with `--locked`; CI green

## [claude] 2026-12-01 19:52 UTC · decision
Gate 1: Fable-authored follow-up from PR #44 targeted check; treated as pre-reviewed (PLAN §3).

## [sonnet-ring] 2026-12-01 19:57 UTC · handoff
PR #47 (draft), CI green (ci-ok, ubuntu, windows, deny). fmt, clippy -D warnings, test debug+release, doc -D warnings all pass with --locked.

Literals changed: SLOT_RING_FRAMES 38_400 -> 57_600 and its doc comment (200 ms -> 300 ms at 192 kHz) in crates/lanmixer-dsp/src/ringbuf.rs; tests/ring.rs capacity_is_exact (all 38_400 -> 57_600). No other 38400/derived literal in crates/, docs/ or fuzz/ (ingest.rs uses the constant). Left unchanged: SPEC 200 ms admission deferral (unrelated), clock-asrc.md 200 ms dropout (unrelated). SPEC: 5.3.1 (57,600 frames, about 461 KB = 57,600 x 8 B), 5.6.4 Streaming fit sentence (margin 25,204 vs 32,396), Priming fit bullets replaced by a margin table, Appendix capacity row, B.1 render-period row marked resolved.

Arithmetic (scratchpad s4ring2.py; bound target + 2 bursts + one render period; 192 kHz in, 44.1 kHz out, 50 ms bursts): 10 ms 38,156 (margin 19,444); 20 ms 41,996 (15,604); 40 ms 49,676 (7,924). fs_in <= 96 kHz at 40 ms: 24,838. Streaming steady worst at 40 ms: 32,396.
Note: a periods above 40 ms (WASAPI not bounded by SPEC) would need a new fit check.

## [fable] 2026-12-01 20:00 UTC · decision
Gate 2 (Fable): APPROVE. Arithmetic recomputed (38,156/41,996/49,676; Streaming margin 25,204); rtrb exact capacity, no index-width issue; ~461 KB/slot, ~7.4 MB at 16 slots; clippy transient did not reproduce. Non-blocking: 03efa8.
