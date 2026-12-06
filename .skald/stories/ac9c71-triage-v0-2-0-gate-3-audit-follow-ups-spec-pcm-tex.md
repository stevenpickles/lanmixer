---
title: "Triage: v0.2.0 Gate 3 audit follow-ups (SPEC PCM text, burst-seed decay, reopen blocking, comments)"
status: "ready"
rank: 550
tags: ["epic:m2-windows", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T18:38:08Z"
updated_at: "2026-12-06T18:38:08Z"
---
## Requirements

Non-blocking findings from the v0.2.0 Gate 3 code audit (2026-12-06), for 0.2.1:
- SPEC §6.1 still allows 16/24/32-bit PCM mix formats, but `crates/lanmixer-audio/src/wasapi_core.rs` (about line 223) rejects integer PCM; align the SPEC with the float-only decision (D7) or implement PCM.
- The burst seed can sustain itself: the seed is recorded in the new session's 600 s window (`crates/lanmixer-dsp/src/clock.rs` about line 999) and written back to the burst memory (`crates/lanmixer/src/server/session.rs` about line 457), so a client that reconnects more often than every 10 minutes never decays its entry (bounded by 50 ms and `max_target_ms`). Decide whether that is intended and say so in SPEC §5.6.5.
- The device reopen (`crates/lanmixer/src/server/runtime.rs` about line 684) can block the host thread for up to the 10 s open timeout, pausing the 10 ms service pass if the audio service hangs (see also the note on 06af49).
- Comments: `crates/lanmixer-audio/src/win_common.rs` about line 62 ("Allocation-free on both paths"; the error path is not strictly so) and about line 352 (`PropVariantClear` runs twice, harmlessly, not "once").

## Acceptance

To be written at Gate 1.
