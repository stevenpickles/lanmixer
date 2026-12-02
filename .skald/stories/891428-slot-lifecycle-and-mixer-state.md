---
title: "Slot lifecycle and mixer state"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c", "4b9a58", "acdf5f"]
assignee: "opus-slots"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T01:58:56Z"
---
## Requirements

Pre-allocated max_clients slots at max rate×channels; generation-counter state machine for
connect, disconnect, reset and format change; lock-free command/telemetry exchange between
control, network and render threads.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable). SPEC §5.3.1 allocates every slot once at startup, so there is no per-connect resource creation or reclamation; a session change is only atomic-word traffic. 891428 owns: the per-slot atomic words (`state_gen`, `session`, `format`, `render_ack`) composed with `StreamShared`, `ClockShared`, `StripCommandCell`; the startup builder and its split into control/network/render bundles; the pure, sans-I/O control-side state machine (admit, format update, release, ack poll with the 100 ms valve, 3 s stall poll, validated strip publish); the network-side consistent `SlotSnapshot` loader; and a render-side lifecycle gate. Telemetry words move to a34ce8.

- [ ] `lanmixer_dsp::slot`: `SlotTable::new(max_clients)` allocates all slots (57,600-frame ring, 256-event queue, shared words) and splits into `ControlSlots`, `NetSlots` and `RenderSlots`, each `Send`; nothing allocates afterwards
- [ ] Free → Active follows the SPEC §5.3.4 order (zero `stalled_since`/`restart_request`; `session`, `format` epoch 0; strip cell tagged with the new generation; then `state_gen`); generation increments per activation and skips 0, with a wrap test from `u32::MAX`
- [ ] Admission takes the lowest-index Free slot; with none Free it returns `Full`; Releasing slots are never admitted; `max_clients` of 1 and 16 tested
- [ ] `format_update` stores only the `format` word (generation unchanged); rejected unless Active with a matching generation
- [ ] Release stores (Releasing, same generation). Releasing → Free only when `render_ack == generation`, or after ≥ 100 ms with `device_open == false`; never while the device is open without an ack. Both paths and the 99 ms boundary tested with an injected clock
- [ ] Stall poll loads `stalled_since` before `now_ms`, ignores foreign-generation tags, and releases at ≥ 3000 ms (reusing `ingest::stall_release_due`)
- [ ] Network snapshot: `state_gen`, `session`, `format`, then `state_gen` re-read; a mismatch yields a non-Active snapshot (drop). No loop
- [ ] Render gate: per block returns `Off`, `Bind(g)`, `Run(g)` or `Release(g)`. `Bind(g)` comes exactly once and before any `Run(g)`; Active(g) → Active(g′) with no Releasing seen yields `Bind(g′)`; `ack(g)` stores `render_ack` and is idempotent
- [ ] Strip: `set_strip` rejects non-finite or out-of-range gain/pan (−60..+12 dB, −1..1) and non-Active slots before `StripCommandCell::publish`; the render-side accessor returns params only when the tag equals the bound generation; stale-generation commands are ignored
- [ ] Every gate, snapshot, ack and strip-load call in tests runs inside `assert_no_alloc`; no locks, logging or unchecked indexing on the network or render paths
- [ ] Deterministic interleaving test: all orderings of control steps against gate and snapshot steps for one connect, release and reconnect cycle
- [ ] Three-thread stress test of ≥ 10,000 connect/format/strip/release cycles asserting: no `Run(g)` before `Bind(g)`; no ack for a generation not seen Releasing; an Active snapshot never pairs generation g with another generation's session or format (test encodes g in them); a strip load tagged g holds only values published for g; every release reaches Free
- [ ] `server::mixer_state`: thin typed wrapper (slot status, set gain/mute/pan with validation errors) over `ControlSlots`
- [ ] `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` (debug + release), `doc -D warnings` pass with `--locked`; module docs state the word layout, orderings and single-writer rules

## Gate 1 decisions (Fable)

1. Location: `crates/lanmixer-dsp/src/slot.rs`, `#![forbid(unsafe_code)]` kept, no new dependencies (no loom: rtrb and the existing atomics are not loom-instrumented). Reuse `SlotState` and `SlotSnapshot` from `ingest`.
2. Structure: `Box<[Arc<SlotShared>]>`, fixed at startup; plain `AtomicU64`/`AtomicU32` words packed per SPEC §5.3.2, Release stores and Acquire loads. No seqlock or epoch scheme: each word has one writer; the snapshot's double read of `state_gen` covers the multi-word case.
3. Single writer: `ControlSlots` is `&mut`-only and owns the per-slot generation and a shadow `StripParams` (set-gain needs no read-modify-write of the cell). Any future API thread goes through the control thread.
4. Bundles: `NetSlots[i]` holds `FrameProducer`, `EventProducer` and the shared words. `RenderSlots[i]` holds `FrameConsumer`, `EventConsumer`, the shared words and the gate, with `into_parts()`. c2fa21 builds `SlotRenderer` and `ChannelStrip` from these off-thread at startup.
5. Reclamation: nothing is dropped per session. The render bundle is dropped only at shutdown, off the render thread (returned by join, or dropped by whoever calls `AudioPlayback::stop`) — documented as a contract for c2fa21.
6. Gate state is `{bound generation, last acked}`. 891428 implements no fade; c2fa21 calls `ack(g)` after the fade and park. `render_ack` starts at 0 (never matches; generations ≥ 1).
7. Valve: one table-global `device_open: AtomicBool`, default false, stored by c2fa21, read by the control poll.
8. Strip: `Bind(g)` means the caller does `ChannelStrip::reset_to` (no ramp from the previous client); later changes use `set_params` (ramped). Defaults arrive as a `StripParams` argument to `admit`.
9. KernelSet: not in the slot table; c2fa21 owns it.
10. Telemetry: no words here; `SlotShared` left extensible for a34ce8.

## Out of scope

- Sockets and sessions; uuid/name rules; parked admission; the Releasing fade and renderer park; mixing; KernelSet; telemetry words and meters plumbing; edits to `render.rs`, `plc.rs` or `ingest.rs`; SPEC edits.

## [claude] 2026-12-01 16:18 UTC
Constraint from 4b9a58 Gate 2: StripCommandCell::publish encodes non-finite gain/pan as 0 dB/centre (cell cannot express 'ignore'), so the slot/control layer MUST validate gain/pan (finite, in range) before publish.

## [fable] 2026-12-02 01:58 UTC · decision
Gate 1 (Fable): READY. Scope, acceptance and decisions 1-10 in the body; telemetry exchange moved to a34ce8.
