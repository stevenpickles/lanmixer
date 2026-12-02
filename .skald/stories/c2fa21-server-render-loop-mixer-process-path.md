---
title: "Mixer: per-block render loop, park/bind/release, bus and output mapping"
status: "in_progress"
rank: 10
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["6e253b", "891428", "a34ce8"]
assignee: "opus-mixer"
created_at: "2026-12-01T21:44:20Z"
updated_at: "2026-12-02T03:00:40Z"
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

Rescoped at Gate 1 (Fable): c2fa21 is the pure single-threaded `lanmixer_dsp::mixer::Mixer` (per-block loop, park/bind/release, service pass, device open/lost entry points, bus, limiter, output mapping, telemetry call sites), tested on the 6e253b end-to-end rig. In scope: a new `mixer.rs`, plus changes to `render.rs`, one method in `plc.rs`, one method in `channel.rs`. The device runtime and FTZ/DAZ moved to the new "Render host" story.

- [ ] `Mixer::new(RenderSlots, cfg)` allocates everything and returns the `MeterReader`s; strips are created with `new_metered`. `process`, `service`, `on_device_open` and `on_device_lost` run under `assert_no_alloc` in every test, with no locks, logging or unchecked indexing
- [ ] Leak, valve path: session g−1 streams a marker tone, then device lost → release → valve free → re-admit g → reopen. With stale g−1 frames and a stale `Reset{g−1}` still queued, no output sample is nonzero until `Reset{g}` primes, and no g−1 sample appears afterwards. The frame at `Reset{g}.at` is rendered, not discarded
- [ ] Leak, ack path: Release(g−1) → fade → ack → Bind(g), with leftover ring frames. Same assertions
- [ ] Race: a `Reset{g′}` popped while the renderer expects g ≠ g′ and the live `state_gen` generation is g′ is held and delivered after `Bind(g′)`, and the session primes. With the live generation ≠ g′ it is dropped
- [ ] Releasing fade: on DC 1.0 the applied levels step ≤ 1/F from the current level to 0 (TH-14), at B = 48 < F, during a fade-in and across a gap ramp. `render_ack == g` is stored in the block containing the zero frame and not earlier. A silent slot acks in the first Release block. Release(g) with no prior Bind(g) parks and acks
- [ ] Bind with `strip() == None` uses `StripParams::default()` without panicking. Bind does `reset_to` (no ramp from the previous client's gain); later changes ramp
- [ ] Device loss: `device_open` is false after `on_device_lost`. Service passes drain events, apply Reset/EOS, leave the ring empty, and no slot leaves Priming. A Releasing slot is acked by a service pass
- [ ] Reopen 48 → 44.1 kHz: the old `KernelSet` is returned, not dropped. Slots re-prime, and tone pitch and `F` are correct at the new rate. Strip ramp length and limiter release follow the new `fs_out`. `device_open` is true before the first block
- [ ] Mix: two slots sum sample-exactly against an offline reference. Master gain, limiter and clamp give |out| ≤ ceiling under NaN/Inf/1e30 (TH-13). `publish_limiter_gr` gets the block maximum
- [ ] Output mapping: 1 channel = (L+R)/2; 2 = L,R; N > 2 = L,R on channels 0 and 1, zeros elsewhere. Every sample is overwritten
- [ ] A callback longer than `MIXER_MAX_BLOCK` is split, with `render_faults == 0` and one DLL point. Variable short blocks work
- [ ] Telemetry: one publish per slot per block, including Off and Release blocks, after gate/bind/park. Counters read 0 at a new generation's first publish. `impl From<SlotTelemetry> for RenderSample` is added (unless 65d9b3 already did)
- [ ] A `plc.rs` unit test pins `block` with `b = 0, clocks_ready = false`: events applied, never leaves Priming, no counts
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`. Module docs state the order and invariants

## Gate 1 decisions (Fable)

1. Per-callback order: `RenderDll::on_block(t_ns, y)` once; split into sub-blocks ≤ `MIXER_MAX_BLOCK = 7680` (40 ms at 192 kHz), same `t_ns`, `y` advanced. Per sub-block, zero the bus, then for each slot in index order: gate poll; Off → park, no render; Bind(g) → `renderer.bind(g)`, `strip.reset_to(..)`, then as Run; Run → `set_params` if `Some`, render, strip, `mix_into`; Release(g) → `renderer.release()`, render, strip, mix, and `ack(g)` if `is_parked()`; publish telemetry. Then `MasterBus::process`, `publish_limiter_gr`, output mapping.
2. Park/discard lives in `SlotRenderer`, with one small PlcCore method. `PlcCore::park()`: Idle, binding and pending list cleared, fades and debt cleared, counters and `t` kept. `SlotRenderer::bind(g)`: unconditional park, clear gaps, mark the ASRC dirty, expect g, unsynced. Drain filter: until `Reset{g}` is popped, Gap/EOS are dropped and blocks are silent with the ring skipped to the `W` snapshot (safe: ingest pushes the Reset before publishing `W`). A `Reset{g′ ≠ g}` triggers a live `state_gen` load after the pop: if it equals g′, hold the event, stop draining, park, and never skip past its `at`; otherwise drop it. `render` and `service` gain a `live_generation: &dyn Fn() -> u32` parameter. Parked (no expectation) drops everything. A bind while audible is an instant cut, reachable only through the valve with no device open.
3. Releasing fade is a renderer-level cap, not PlcCore state: `release()` latches `zero_at = t + last_level`, min-combined with the plan and gap levels in `apply_gains`; parks when the cap reaches 0 or the plan leaves Streaming; with `last_level == 0` parks at once.
4. "Keep Priming, discard all" needs no new PlcCore entry point: `SlotRenderer::on_device_lost()` re-primes via the `on_device_open(self.fs_out)` path. `service()` snapshots `W`, drains with the filter, calls `plc.block` with `b = 0`, `clocks_ready = false`, `target = u64::MAX`, applies `discard_to`, then sets `R = max(R, W)` and skips the ring. No clock calls in a service pass.
5. KernelSet owned by value in `Mixer`: `on_device_open(fs_out, channels, KernelSet) -> Option<KernelSet>` swaps and returns the old set; also reinitialises the DLL, calls each renderer's `on_device_open`, calls a new `ChannelStrip::on_device_open(fs_out)` (ramp length, snap to target), rebuilds `MasterBus`, resets `y`, then stores `device_open = true`. The host builds and drops sets on its own thread while it owns the `Mixer`.
6. Hand-off: the callback owns `Box<Mixer>` in a wrapper whose `Drop` sends it back over a channel; `stop()` drops the callback on the caller's thread. No lock, no `unsafe`.
7. Output mapping is f32 only. Integer PCM and channel masks stay in the WASAPI backend.
8. Service loop: `Mixer::service()` is one pass; the host calls it every 10 ms while it has no device. The 1 s reopen timer and the real thread are 9e8f77/M2.
9. Period > 40 ms: the host rejects it at open. The `Mixer` splits over-long callbacks and never faults.

## Out of scope

- Sockets and control sessions; WASAPI and loss detection; integer PCM; SPEC edits (feed 13ce22 or a follow-up: §5.3.4 park and expected-generation rule, closing the B.1 40 ms row, §5.2 FTZ/DAZ set by the callback wrapper); the telemetry timer; changes to `SlotClock` or ingest; thread priority and MMCSS; the device runtime and FTZ/DAZ (Render host story).

## [claude] 2026-12-02 01:58 UTC · context
From 891428 Gate 1 (Fable) — MUST address at c2fa21 Gate 1: cross-session audio leak. SlotRenderer/PlcCore bind to whatever generation a Reset carries and have no park or expected-generation input. After a Releasing pause, a renderer left in Streaming would play the old session's leftover ring frames in the new session, and a stale queued Reset{g} could re-prime on old audio. c2fa21 needs a real-time-safe park() plus 'discard everything until Reset{generation == bound}', driven by 891428's gate Bind(g). Also: clear device_open on device loss (else a slot can stay Releasing forever); c2fa21 calls ack(g) after the 2 ms fade and park; drop render bundles only at shutdown, off the render thread.

## [claude] 2026-12-02 02:28 UTC · context
From PR #60 (891428) Gate 2 (Fable) — carry into c2fa21 Gate 1: (a) park/discard must be keyed on Bind(g), not Release/ack: after a valve free the renderer never parked and Bind(g) can follow Run(g-1) directly, so Bind(g) must unconditionally park then discard frames and events until Reset{generation == g}; Release(g) may also arrive with no prior Bind(g). (b) strip() can be None at Bind on the valve path (free + re-admit between gate() and strip()) — fall back to defaults, never expect. (c) Keep the 891428 contract: build bundles off-thread at startup, gate once per block per slot, store device_open on open/loss, drop bundles only at shutdown off the render thread.

## [claude] 2026-12-02 02:35 UTC · context
From a34ce8 Gate 1: c2fa21 owns telemetry call sites — publish RenderTelemetryCell once per slot per block AFTER gate/park handling (so the new generation's baseline isn't latched a block early); limiter gain reduction fetch_max once per block; create strips with new_metered and hand MeterReaders to the control side; add impl From<SlotTelemetry> for RenderSample if a34ce8 landed first.

## [claude] 2026-12-02 02:56 UTC · context
From PR #61 Gate 2 (Fable): publish render telemetry on EVERY rendered block, including the Release block; add impl From<SlotTelemetry> for RenderSample if 65d9b3 hasn't.

## [fable] 2026-12-02 03:00 UTC · decision
Gate 1 (Fable): READY (split; device runtime + FTZ/DAZ moved to 5380bb). Acceptance and decisions 1-9 in the body.

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22 (SPEC follow-ups from renderer and slot-lifecycle reviews): contract changes for the render loop. (1) §5.5 'Render faults': a fault is an instant cut (the TH-14 exception), counts render_faults, R moves to the block end, ASRC reset at max(R, ring read index), F-frame fade-in after. (2) §5.3.4 'After the safety valve': a slot the valve freed while bound may come back Free (render nothing, drop the binding: gate Off) or Active with a newer generation (Bind as new); never fade, park or ack the old generation. Releasing -> Free stores (Free, same generation). (3) §5.12 publish contract (normative): publish render telemetry on EVERY block, including gate Off and Release blocks. (4) §5.9/§5.12: limiter gain reduction is max since last read with a single reader (control thread). (5) W_low now has a δ margin (§5.5.1; 611 at 48/48 B=480): use plc::w_low_frames, never a local formula.
