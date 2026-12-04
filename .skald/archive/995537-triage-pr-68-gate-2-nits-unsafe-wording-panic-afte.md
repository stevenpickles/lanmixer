---
title: "Triage: PR #68 Gate 2 nits (unsafe wording, panic-after-take, nightly check)"
status: "done"
rank: 440
tags: ["epic:m1-core", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
released: "0.1.0"
created_at: "2026-12-02T11:45:17Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #68 (5380bb, render host), Fable:

1. PLAN §6 item 17 and the 5380bb note say "first `unsafe`" — `lanmixer-testkit/src/no_alloc.rs` already has `unsafe impl GlobalAlloc` and the spikes use WASAPI `unsafe`. Say "first `unsafe` in a shipping crate".
2. SPEC §2 ~L179 still says FTZ/DAZ needs `unsafe` intrinsics in the backend module that creates the render thread (fold into 30bf95 item 5 if that lands first).
3. `render_host.rs`: a panic after `take()` (in `on_device_open` or `start`) still loses the Mixer; later calls hit `unreachable_state`. Consider restoring the Mixer on unwind or documenting release-abort semantics.
4. `kernel_builds` is incremented before `KernelSet::new`; increment after success.
5. Decision date in the denormals docs says 2026-12-01; the story note is 2026-12-02 — align.
6. Confirm `macos-nightly` is green after merge (aarch64 FPCR path is only built there).

## Acceptance

- [ ] Items 1-5 applied; item 6 checked; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 3, 4, 6 moved to fcf759 and 1, 2, 5 to 839bba; nothing else remains here.

## [claude] 2026-12-02 21:03 UTC · decision
Correction: every item moved to fcf759 (3, 4, 6) or 839bba (1, 2, 5); this story is closed by them, not left for 0.2.0.

## [claude] 2026-12-03 14:33 UTC · decision
Closed: per the human decision of 2026-12-02 (only correctness and SPEC-accuracy items stay in 0.1.0), its correctness items were done in fcf759 (PR #79) and its SPEC items in 839bba (PR #82); the rest were sorted into 0.2.0 triage stories (PR #77). The acceptance box is left unticked because the items were done elsewhere, not here.
