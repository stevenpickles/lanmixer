---
title: "Triage: v0.2.0 Gate 3 audit follow-ups (burst-seed decay, comments)"
status: "ready"
rank: 550
tags: ["epic:m2-windows", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T18:38:08Z"
updated_at: "2026-12-06T20:22:11Z"
---
## Requirements

Non-blocking findings from the v0.2.0 Gate 3 code audit (2026-12-06), for 0.2.1:
- The burst seed can sustain itself: the seed is recorded in the new session's 600 s window (`crates/lanmixer-dsp/src/clock.rs` about line 999) and written back to the burst memory (`crates/lanmixer/src/server/session.rs` about line 457), so a client that reconnects more often than every 10 minutes never decays its entry (bounded by 50 ms and `max_target_ms`). Decide whether that is intended and say so in SPEC §5.6.5.
- Comments: `crates/lanmixer-audio/src/win_common.rs` about line 62 ("Allocation-free on both paths"; the error path is not strictly so) and about line 352 (`PropVariantClear` runs twice, harmlessly, not "once").

Moved to 06af49 (WASAPI device invalidation recovery) at its Gate 1 (2026-12-06), and no longer part of this story: the SPEC §6.1 integer PCM text (06af49 R4) and the device reopen blocking the host thread (06af49 R1).

## Acceptance

To be written at Gate 1.

## [fable] 2026-12-06 20:22 UTC · decision
06af49 (WASAPI device invalidation recovery) Gate 1, 2026-12-06: two of the four items moved to 06af49 and were removed from the requirements here. (1) SPEC §6.1 PCM text against the float-only `wasapi_core.rs`: 06af49 R4 aligns SPEC §6.1 and §5.10 with float-only; implementing integer PCM is the backlog story 8e4b9c (Integer PCM (16/24/32-bit) WASAPI render mix formats), which carries a question for the human. (2) The reopen in `crates/lanmixer/src/server/runtime.rs` blocking the host thread for up to the 10 s open timeout: 06af49 R1 (non-blocking begin/poll reopen). What stays here: the burst-seed decay decision (SPEC §5.6.5) and the two `win_common.rs` comments. The title was shortened to match. Note for the worker here: 06af49 also edits `win_common.rs` (`active_endpoints`), so rebase on it if it merges first.
