---
title: "Mixer: per-block render loop, park/bind/release, bus and output mapping"
status: "done"
rank: 300
tags: ["epic:m1-core", "model:opus", "release:0.1.0"]
blocked_by: ["6e253b", "891428", "a34ce8"]
assignee: "opus-mixer"
released: "0.1.0"
created_at: "2026-12-01T21:44:20Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] `Mixer::new(RenderSlots, cfg)` allocates everything and returns the `MeterReader`s; strips are created with `new_metered`. `process`, `service`, `on_device_open` and `on_device_lost` run under `assert_no_alloc` in every test, with no locks, logging or unchecked indexing
- [x] Leak, valve path: session g−1 streams a marker tone, then device lost → release → valve free → re-admit g → reopen. With stale g−1 frames and a stale `Reset{g−1}` still queued, no output sample is nonzero until `Reset{g}` primes, and no g−1 sample appears afterwards. The frame at `Reset{g}.at` is rendered, not discarded
- [x] Leak, ack path: Release(g−1) → fade → ack → Bind(g), with leftover ring frames. Same assertions
- [x] Race: a `Reset{g′}` popped while the renderer expects g ≠ g′ and the live `state_gen` generation is g′ is held and delivered after `Bind(g′)`, and the session primes. With the live generation ≠ g′ it is dropped
- [x] Releasing fade: on DC 1.0 the applied levels step ≤ 1/F from the current level to 0 (TH-14), at B = 48 < F, during a fade-in and across a gap ramp. `render_ack == g` is stored in the block containing the zero frame and not earlier. A silent slot acks in the first Release block. Release(g) with no prior Bind(g) parks and acks
- [x] Bind with `strip() == None` uses `StripParams::default()` without panicking. Bind does `reset_to` (no ramp from the previous client's gain); later changes ramp
- [x] Device loss: `device_open` is false after `on_device_lost`. Service passes drain events, apply Reset/EOS, leave the ring empty, and no slot leaves Priming. A Releasing slot is acked by a service pass
- [x] Reopen 48 → 44.1 kHz: the old `KernelSet` is returned, not dropped. Slots re-prime, and tone pitch and `F` are correct at the new rate. Strip ramp length and limiter release follow the new `fs_out`. `device_open` is true before the first block
- [x] Mix: two slots sum sample-exactly against an offline reference. Master gain, limiter and clamp give |out| ≤ ceiling under NaN/Inf/1e30 (TH-13). `publish_limiter_gr` gets the block maximum
- [x] Output mapping: 1 channel = (L+R)/2; 2 = L,R; N > 2 = L,R on channels 0 and 1, zeros elsewhere. Every sample is overwritten
- [x] A callback longer than `MIXER_MAX_BLOCK` is split, with `render_faults == 0` and one DLL point. Variable short blocks work
- [x] Telemetry: one publish per slot per block, including Off and Release blocks, after gate/bind/park. Counters read 0 at a new generation's first publish. `impl From<SlotTelemetry> for RenderSample` is added (unless 65d9b3 already did)
- [x] A `plc.rs` unit test pins `block` with `b = 0, clocks_ready = false`: events applied, never leaves Priming, no counts
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`. Module docs state the order and invariants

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

## [opus-mixer] 2026-12-02 03:30 UTC · handoff
Handoff (opus-mixer). Code: 8e919d0 (mixer + renderer/plc/strip changes + tests), 294688e (merge of origin/dev with 13ce22: BlockReport keeps both `draining` and `zeros_past_w`). Not pushed.

API
- `lanmixer_dsp::mixer`: `MIXER_MAX_BLOCK = 7680`; `MixerConfig { fs_out, target_latency_ms, ceiling_db, master_gain_db }` (Default 48 kHz, -0.3 dBFS, 0 dB); `Mixer::new(RenderSlots, cfg) -> (Mixer, Vec<MeterReader>)` (readers in slot order, strips `new_metered`); `process(t_ns, &mut [f32])` (interleaved f32, channels of the last open, 2 before); `service()`; `on_device_open(fs_out, channels, KernelSet) -> Option<KernelSet>`; `on_device_lost()`. Probes: `device_open, fs_out, channels, frames_rendered, render_dll, master, kernels, renderer(i), strip(i), last_report(i), last_action(i)`.
- `SlotRenderer`: `bind(g)`, `park()`, `release()`, `on_device_lost()`, `service(stream, live)`, `render(ctx, stream, clock, live_generation: &dyn Fn() -> u32, scratch, out)`; probes `expected_generation, is_parked, is_synced, is_releasing, held_reset`. A new renderer starts parked. `BlockReport::draining` marks silent filter blocks. `PlcCore::park()`. `ChannelStrip::on_device_open(fs_out)`. `impl From<SlotTelemetry> for RenderSample` (render.rs).

Contract for the render host (5380bb)
- Own `Box<Mixer>`; build `KernelSet::new(fs_out)` off the callback, call `on_device_open` before the first callback (it stores device_open = true last) and drop the returned set on the host thread. Reject periods > 40 ms at open (decision 9); the mixer splits anything longer anyway with no fault.
- Call `process` from the callback with the callback's timestamp (FTZ/DAZ set by the wrapper; not in c2fa21). Channels > 2 get zeros past 0/1; integer PCM and masks are the backend's.
- On loss: `on_device_lost()` (stores device_open = false first), then `service()` every 10 ms until reopen. Never call `process` without an open.
- `Mixer` and the bundles are dropped only off the render thread (decision 6 wrapper).

Design notes / deviations to review
- Drain filter as decision 2, with one extension: a parked renderer (no expectation) also holds a `Reset` of the live generation instead of dropping it (closes the window where Release -> park -> admit happens between a gate poll and the drain). A held Reset of a finished generation is harmless: the next bind drops it unless the generation matches, and the ring skip is capped at its `at` only while held.
- The hold applies whenever a Reset's generation is not the expected one, also when synced: a synced renderer that pops Reset{g'} with live g' parks at once (instant cut; reachable only after the valve, device closed). The core's foreign-Reset fade is no longer reachable through the renderer; render_scenarios' foreign-generation test was rewritten as `new_session_releases_fades_parks_and_never_plays_old_audio`, and the rig's `new_session()` now goes Releasing -> release fade -> park -> Bind(g+1).
- Release(g) with the renderer not bound to g parks (and acks once parked). After the valve the gate gives Off (park, renders nothing, never acked) or Bind, matching 13ce22's §5.3.4 text; note Off still calls `park()` per decision 1, which drops the binding (SPEC says "never fade, park or ack the old generation" - our park on Off is the "drop the binding"; worth a wording check).
- `service()` re-primes a Streaming/Concealing or releasing renderer itself if `on_device_lost` was not called.
- Off blocks publish telemetry with gate_off; service passes publish too. Limiter GR is published per sub-block (fetch_max, so the callback max).
- The parked/rebind blocks do not call the clock; the block that hands a new session's Reset to the parked core renders nothing with the previous δ (render_continuity's delta-lag test skips `draining` and parked-core blocks).

Tests (all under assert_no_alloc)
- tests/mixer.rs (+ tests/mixer_rig): valve leak (two variants: g2 data queued before reopen, and g2 starting 200 ms after reopen so the stale Reset{g1} drains alone) and ack-path leak, both asserting silence until Reset{g2} primes, `L + R == 0` exactly afterwards (marker is L = R, the new session antiphase DC) and Primed r == Reset.at + floor(skip); release ack in the zero-frame callback at B = 48; silent release and release-without-bind ack in the first block; bind jumps / later ramps; service passes; reopen 48 -> 44.1 kHz (old set returned, F = 88, strip 221, limiter rebuilt, 1 kHz pitch); exact two-slot sum; TH-13 ceiling with NaN/Inf/1e30 and the published GR; output mapping 1/2/4 ch with partial frame; long and short callbacks; telemetry baselines.
- src/mixer.rs unit: Bind with an untagged strip cell -> defaults.
- tests/render_sessions.rs: release TH-14 on DC 1.0 at B = 48 during a fade-in and across a gap ramp (falling and rising), release before sync, bind while streaming, hold-and-deliver race, drop race, parked behaviour.
- plc.rs: service block (b = 0, clocks_ready = false) and park unit tests. strip.rs: on_device_open.
- Verified: fmt, clippy -D warnings, test debug + release, doc -D warnings, all --locked; clock_sim (--release --ignored) passes.

Mutants (each caught):
- bind without park -> bind_while_streaming_is_a_cut_and_never_plays_the_old_session
- drain filter off -> leak_valve_path_stale_frames_and_stale_reset_never_play (late variant), and the render_sessions hold/drop tests
- Reset{g'} hold dropped -> foreign_reset_of_the_live_generation_is_held_until_its_bind, a_parked_renderer_drops_everything_but_a_live_reset
- ack before the zero frame -> release_fade_acks_in_the_block_of_its_zero_frame
- KernelSet dropped -> reopen_48_to_44k1_returns_the_kernels..., leak_valve_path (assert_no_alloc catches the drop on the render path too)
- publish before gate handling -> telemetry_publishes_after_the_gate_and_starts_each_generation_at_zero

Memory (sized for MIXER_MAX_BLOCK = 7680 at MAX_RHO ~ 8.7): each SlotRenderer's ASRC buffer ~525 KiB (16 slots ~8.4 MiB), shared RenderScratch ~555 KiB, bus + slot buffer 120 KiB; plus one KernelSet (385-941 KiB) and transiently the old one on the host thread during reopen. Rings are the slot table's. A smaller split (e.g. 40 ms at the actual fs_out) would cut the ASRC share; not done because decision 1 fixes the constant.

SPEC gaps (not edited; for a follow-up)
- §5.3.4: the park / expected-generation rule and the drain filter with the live-generation hold (including the parked-hold extension above).
- §5.3.4 wording vs Off -> park (see above).
- Appendix B.1: close the 40 ms row (host rejects > 40 ms; mixer splits at 7680 frames).
- §5.2: FTZ/DAZ set by the callback wrapper (5380bb).
- §5.5: the release cap (min-combined, renderer-level) and "park when the cap reaches 0 or the plan leaves Streaming".

## [opus-mixer] 2026-12-02 04:16 UTC · handoff
Gate 2 round 1 fixes (opus-mixer). Branch merged with origin/dev first (d30a838, clean).

BLOCKING
- B1: tests/mixer.rs `release_without_bind_after_the_valve_never_primes_on_stale_frames` (Fable's probe: g1 marker, device lost, 40 ms of g1 with no service, release, valve free, admit g2 sending nothing, release g2, reopen). Asserts first action Release(g2), acks == g2 in the first callback, is_parked(), every frame from the reopen [0, 0]. Fails with the `else { park() }` branch deleted.

NON-BLOCKING
- N1: render.rs white-box `stale_gap_and_eos_before_the_reset_never_reach_the_next_session`: bound to 2, unsynced, a stale Gap ending at the next Reset.at (within H) and a stale EOS; the session primes with skip 0 and fades in 1..=F from frame 0 (a passed-through Gap latches level 0 for about H frames). Kills the pass-through mutant. The valve leak scenario also now carries a stale Gap (2 lost datagrams) and an END_OF_STREAM before the Reset; that alone does not kill the mutant (a stale EOS/Gap below Reset{g}.at is benign once the Reset applies), hence the white-box test.
- N2: `device_loss_mid_release_fade_is_acked_by_the_next_service_pass` (B = 48: release, one callback mid-fade, on_device_lost, one service -> acked, Free).
- N3: `off_after_the_valve_parks` (valve free, reopen with nothing admitted: first action Off, is_parked, plc unbound, never acked, silent).
- N4: commented as defence in depth in `SlotRenderer::park` (the syncing Reset marks the ASRC dirty via plan.rebind; old gaps lie below Reset.at and are pruned).
- N5: `publish` now sets gate_off for Release(g) when gate.bound() != g (tag is the previous generation's). Unit test `release_with_no_bind_publishes_gate_off_under_the_old_tag`.
- N6: `Run(g)` with `expected_generation() != Some(g)` rebinds (bind + strip reset_to) as a guard. Unit test `run_for_a_generation_the_renderer_is_not_bound_to_rebinds` (parks the renderer behind the gate's back).
- N7: `release()` docs and the module docs state the fade is `last_level + 1` frames including the zero frame (at most F + 1).

Mutants (12, all killed; script runs lib + mixer + render_sessions + render_scenarios + render_continuity with --no-fail-fast): the six from round 0, plus B1 (else branch deleted), N1 (stale pass-through), N2 (no park on reopen/loss mid-release), N3 (Off no park), N5 (gate_off false), N6 (guard off).

Verified (--locked): fmt, clippy -D warnings, test debug + release, doc -D warnings, clock_sim --ignored in release.

SPEC gaps for the coordinator to file:
- §5.3.4: the expected-generation / drain rule; the live-generation hold, including while parked; valve wording: "never runs the release sequence (fade, ack) for the old generation; it drops the binding at once".
- §5.3.4 (~line 1119): the "discarded by the next session's Reset" text (now: dropped by the drain filter before Reset{g}).
- §5.5: the release cap (renderer-level, min-combined) and its `last_level + 1` frame length.
- §5.5: hold-while-synced is an instant cut, a TH-14 exception (valve path only).
- B.1: close the 40 ms row (host rejects > 40 ms; mixer splits at 7680).
- §5.2: FTZ/DAZ set by the callback wrapper (5380bb).
- §5.12: a Release with no Bind publishes gate_off under the previous generation's tag.

## [fable] 2026-12-02 04:30 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 closed (new test is the only one failing without else{park()}); N1 claim correct; N6 guard safe and unreachable; 29/33 mutants killed (survivors accepted/equivalent). Follow-ups: ac71ec (SPEC), 055aa9 (triage).
