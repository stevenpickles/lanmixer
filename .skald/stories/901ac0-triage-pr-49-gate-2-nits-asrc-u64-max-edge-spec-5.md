---
title: "Triage: PR #49 Gate 2 nits (ASRC u64::MAX edge, SPEC §5.7 wording)"
status: "backlog"
rank: 60
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-01T21:17:32Z"
updated_at: "2026-12-04T15:56:30Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #49 (0b18ec, ASRC), Fable rounds 1-2, plus SPEC wording the worker reported:

1. `asrc.rs` `drop_front`: use `to.saturating_sub(H − 1)` (exact at `to == u64::MAX`; current form is one frame early there).
2. Add a monotonicity assert to `positions_near_u64_max_saturate_without_panic` (`next_input` never moves backward) so removing the `max` is caught.
3. Doc note on `Asrc`: at R = u64::MAX the slot outputs silence with `input_needed() == 0` until `reset`.
4. SPEC §5.7: table is (L+1) × 2H (64.25 KiB for fs_in ≤ fs_out, up to 281 KiB for 192 → 44.1); state the row formula `s·h((j + 1 − H − q/L)·s)` for j = 0..2H−1, renormalised to unit mean DC gain; list unsupported conversions (rate 0, min rate ≤ 40 kHz, fs_in/fs_out > 192/44.1), ρ guarded in `process`, `seek` forward-only, `next_input` may jump forward; TH-4 measurement: the pilot must not coincide with `fs_out − f_tone`.

## Acceptance

- [ ] Items 1-4 applied; new assert fails without the `max`; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 1-2 moved to fcf759, item 4 to 839bba; item 3 moves to 0.2.0.
