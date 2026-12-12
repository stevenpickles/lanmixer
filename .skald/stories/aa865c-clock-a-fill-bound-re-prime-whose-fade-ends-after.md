---
title: "Clock: a fill-bound re-prime whose fade ends after the hold cleared does not start the 10 s spacing (B < F)"
status: "ready"
rank: 830
tags: ["epic:m1-core", "model:opus"]
blocked_by: []
created_at: "2026-12-12T22:39:35Z"
updated_at: "2026-12-12T22:39:48Z"
---
## Requirements

## Found by

Gate 2 of 709261 (PR #146), finding 1; split from 98ae83 at its Gate 1 (2026-12-12) because it changes behaviour in the render path, which the 0.2.1 triage does not carry. Not on a release.

## Requirements

`SlotClock` (`crates/lanmixer-dsp/src/clock.rs`) starts the 10 s spacing `FILL_REPRIME_SPACING_S` in `post_block` only when the block that reports `rebuffered` also made a fill-bound or pre-lock-backlog request itself (`Scratch::fill_bound`, set in `pre_block` from `over_s >= FILL_BOUND_HOLD_S`). `PlcCore` latches the re-buffer fade when the request is first seen (`Pending::Rebuffer`, `rebuffer_fade_latched()`), and the fade can end in a later block: with a render block shorter than the fade (`B < F`, F = 2 ms: 96 frames at 48 kHz) after 2 or 3 blocks, and with a fade timed to a known end of timeline (`start_fade_out(deadline, Pending::Rebuffer)` in `PlcCore::stream`) later still. The loop keeps updating in those Streaming blocks, so `over_s` can fall to 0 (post-lock: `|e_f|` back under 10 ms; pre-lock, since d0e2a9: `e` or the ring excess back under its bound, which the unfiltered `e` does more easily). Then `rebuffered` arrives with `fill_bound` false, `reprimed` stays false (or `since_reprime_s` is not reset), and the next request is not held back for 10 s.

1. Latch "a fill-bound or pre-lock-backlog request is outstanding" from the block that makes the request until the block that reports `rebuffered` (which then starts the spacing) or the next Start of Streaming, new generation or device (re)open (which drop it). One bool per slot; no allocation, lock or logging (PLAN §6 item 11).
2. Decide and state in the story whether a request by another rule (the c11f29 refill or the pre-lock refill) that is applied while the latch is set starts the spacing. Today it does when the same block also made a fill-bound request.
3. SPEC §5.6.3 "Request" (and "Before the first lock"): say that the spacing starts at the block that applies a request this rule made, also when the rule's conditions ended while the fade ran. Appendix B.1 "Fill bound" and "Pre-lock backlog bound" rows if their text changes.
4. Unit tests in `crates/lanmixer-dsp/src/clock/tests.rs`: a post-lock row and a pre-lock row in which the request is made, the error clears in the next Streaming block, and `rebuffered` is reported one block later; the next request comes `FILL_REPRIME_SPACING_S` after that block. Each fails on today's code.
5. State which `clock_sim` and `pipeline_sim` logs change (expected: none at B >= F; say so for the B = 64 and 128 cases, if any re-prime there).

## Acceptance
- [ ] Gate 1 decision (including item 2 and whether the window is worth closing at all: it is 1 to 3 blocks wide at B < F)
- [ ] Items 1, 3, 4 done; both new rows fail without the latch (run once, named in the handoff)
- [ ] `clock_sim` default and full sets and the `pipeline_sim` default set pass; the changed logs are named
- [ ] `render_fill_bound_under_no_alloc` passes; fmt, clippy, doc, `cargo test --workspace --locked`; CI green

## [fable] 2026-12-12 22:39 UTC · decision
Split from 98ae83 item 1 at its Gate 1 (Fable, 2026-12-12): a behaviour change in the render path, so it is not on 0.2.1. Filed in Ready per the Gate 1 procedure; it still needs its own Gate 1 at claim time.
