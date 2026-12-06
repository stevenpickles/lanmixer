---
title: "render_faults and PLC dropped counters saturate instead of wrapping"
status: "backlog"
rank: 250
tags: ["epic:m1-foundation", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-03T03:26:19Z"
updated_at: "2026-12-04T15:56:31Z"
---
## Requirements

Found while doing fcf759 item 8 (which made `underrun`/`rebuffers` wrap, SPEC §5.12: counters wrap). In `crates/lanmixer-dsp/src/render.rs` the `render_faults` counter (two sites, `saturating_add(1)`) and the gap `dropped` counter (`saturating_add(1)`, feeding `pending_overflow` together with `plc.dropped_events()` via `saturating_add`) saturate rather than wrap. Hardening only: a u64 cannot reach the limit in practice, and the telemetry deltas are wrapping. Decide whether to switch them to `wrapping_add` for consistency with §5.12, or document that saturation is equivalent here.
