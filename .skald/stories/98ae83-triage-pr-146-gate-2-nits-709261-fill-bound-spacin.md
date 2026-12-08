---
title: "Triage: PR #146 Gate 2 nits (709261 fill bound: spacing latch, reopen state, spacing row, SPEC limit 2)"
status: "backlog"
rank: 420
tags: ["epic:m1-core", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-08T13:48:52Z"
updated_at: "2026-12-08T13:48:52Z"
---
## Requirements

## Found by

Gate 2 of 709261 (PR #146); the findings are in its review note.

## Requirements

1. `clock.rs` (the fill-bound attribution, about line 2299): latch "a fill-bound request is outstanding" from the request until `rebuffered` or Start of Streaming, so a re-prime whose fade completes after `e_f` dips below the bound still arms the 10 s spacing. Add a unit row with B < F.
2. `on_device_open`: either reset `reprimed` and `since_reprime_s`, or add a unit assertion that pins that they survive (SPEC says "in the generation"); say which in the note.
3. `fill_bound_requests_are_spaced`: add a row where the error clears and returns within 10 s (no request until the spacing has passed, then the hold counts afresh).
4. SPEC §5.6.3 limit (2): one sentence on the stale-fill Primed block before an overrun restart (one-block `e_f` peak up to about 75 ms, hold at most 0.01 s).

No change of behaviour beyond item 1; every `clock_sim` log identical except where item 1 applies (state which).

## Acceptance
- [ ] Gate 1 decision
- [ ] Items 1 to 4 done, each with its test or text
- [ ] `clock_sim` and `pipeline_sim` default sets pass; fmt, clippy, doc, `cargo test --workspace --locked` pass
- [ ] CI green
