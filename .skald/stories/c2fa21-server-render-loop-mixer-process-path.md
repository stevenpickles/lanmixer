---
title: "Server render loop (mixer process path)"
status: "ready"
rank: 600
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["6e253b", "891428"]
created_at: "2026-12-01T21:44:20Z"
updated_at: "2026-12-02T02:56:22Z"
---
## Requirements

Split from 6e253b at its Gate 1 (Fable). The server render loop (mixer process path) on the real-time audio thread:

- iterates slots by `state_gen`; runs `RenderDll::on_block` once per block;
- chains `SlotRenderer` (6e253b) → channel strip → sum → limiter → output channel mapping;
- the Releasing 2 ms fade (a min-combined ramp inside the renderer, not a post-multiply) and `render_ack`;
- the no-device 10 ms service loop;
- calls reopen (RenderDll, per-slot `on_device_open`), owns the `KernelSet` rebuild and hand-off off the callback;
- sets FTZ/DAZ; rejects or splits a WASAPI period above 40 ms (B.1 open row).

Its Gate 1 must settle the Releasing fade design and the PlcCore support for "keep Priming, discard all".

## Acceptance

- [ ] To be set at Gate 1 (claim time)

## [claude] 2026-12-02 01:58 UTC · context
From 891428 Gate 1 (Fable) — MUST address at c2fa21 Gate 1: cross-session audio leak. SlotRenderer/PlcCore bind to whatever generation a Reset carries and have no park or expected-generation input. After a Releasing pause, a renderer left in Streaming would play the old session's leftover ring frames in the new session, and a stale queued Reset{g} could re-prime on old audio. c2fa21 needs a real-time-safe park() plus 'discard everything until Reset{generation == bound}', driven by 891428's gate Bind(g). Also: clear device_open on device loss (else a slot can stay Releasing forever); c2fa21 calls ack(g) after the 2 ms fade and park; drop render bundles only at shutdown, off the render thread.

## [claude] 2026-12-02 02:28 UTC · context
From PR #60 (891428) Gate 2 (Fable) — carry into c2fa21 Gate 1: (a) park/discard must be keyed on Bind(g), not Release/ack: after a valve free the renderer never parked and Bind(g) can follow Run(g-1) directly, so Bind(g) must unconditionally park then discard frames and events until Reset{generation == g}; Release(g) may also arrive with no prior Bind(g). (b) strip() can be None at Bind on the valve path (free + re-admit between gate() and strip()) — fall back to defaults, never expect. (c) Keep the 891428 contract: build bundles off-thread at startup, gate once per block per slot, store device_open on open/loss, drop bundles only at shutdown off the render thread.

## [claude] 2026-12-02 02:35 UTC · context
From a34ce8 Gate 1: c2fa21 owns telemetry call sites — publish RenderTelemetryCell once per slot per block AFTER gate/park handling (so the new generation's baseline isn't latched a block early); limiter gain reduction fetch_max once per block; create strips with new_metered and hand MeterReaders to the control side; add impl From<SlotTelemetry> for RenderSample if a34ce8 landed first.

## [claude] 2026-12-02 02:56 UTC · context
From PR #61 Gate 2 (Fable): publish render telemetry on EVERY rendered block, including the Release block; add impl From<SlotTelemetry> for RenderSample if 65d9b3 hasn't.

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22 (SPEC follow-ups from renderer and slot-lifecycle reviews): contract changes for the render loop. (1) §5.5 'Render faults': a fault is an instant cut (the TH-14 exception), counts render_faults, R moves to the block end, ASRC reset at max(R, ring read index), F-frame fade-in after. (2) §5.3.4 'After the safety valve': a slot the valve freed while bound may come back Free (render nothing, drop the binding: gate Off) or Active with a newer generation (Bind as new); never fade, park or ack the old generation. Releasing -> Free stores (Free, same generation). (3) §5.12 publish contract (normative): publish render telemetry on EVERY block, including gate Off and Release blocks. (4) §5.9/§5.12: limiter gain reduction is max since last read with a single reader (control thread). (5) W_low now has a δ margin (§5.5.1; 611 at 48/48 B=480): use plc::w_low_frames, never a local formula.
