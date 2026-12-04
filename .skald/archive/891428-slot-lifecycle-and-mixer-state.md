---
title: "Slot lifecycle and mixer state"
status: "done"
rank: 250
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["42cc2c", "4b9a58", "acdf5f"]
assignee: "opus-slots"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Pre-allocated max_clients slots at max rate×channels; generation-counter state machine for
connect, disconnect, reset and format change; lock-free command/telemetry exchange between
control, network and render threads.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable). SPEC §5.3.1 allocates every slot once at startup, so there is no per-connect resource creation or reclamation; a session change is only atomic-word traffic. 891428 owns: the per-slot atomic words (`state_gen`, `session`, `format`, `render_ack`) composed with `StreamShared`, `ClockShared`, `StripCommandCell`; the startup builder and its split into control/network/render bundles; the pure, sans-I/O control-side state machine (admit, format update, release, ack poll with the 100 ms valve, 3 s stall poll, validated strip publish); the network-side consistent `SlotSnapshot` loader; and a render-side lifecycle gate. Telemetry words move to a34ce8.

- [x] `lanmixer_dsp::slot`: `SlotTable::new(max_clients)` allocates all slots (57,600-frame ring, 256-event queue, shared words) and splits into `ControlSlots`, `NetSlots` and `RenderSlots`, each `Send`; nothing allocates afterwards
- [x] Free → Active follows the SPEC §5.3.4 order (zero `stalled_since`/`restart_request`; `session`, `format` epoch 0; strip cell tagged with the new generation; then `state_gen`); generation increments per activation and skips 0, with a wrap test from `u32::MAX`
- [x] Admission takes the lowest-index Free slot; with none Free it returns `Full`; Releasing slots are never admitted; `max_clients` of 1 and 16 tested
- [x] `format_update` stores only the `format` word (generation unchanged); rejected unless Active with a matching generation
- [x] Release stores (Releasing, same generation). Releasing → Free only when `render_ack == generation`, or after ≥ 100 ms with `device_open == false`; never while the device is open without an ack. Both paths and the 99 ms boundary tested with an injected clock
- [x] Stall poll loads `stalled_since` before `now_ms`, ignores foreign-generation tags, and releases at ≥ 3000 ms (reusing `ingest::stall_release_due`)
- [x] Network snapshot: `state_gen`, `session`, `format`, then `state_gen` re-read; a mismatch yields a non-Active snapshot (drop). No loop
- [x] Render gate: per block returns `Off`, `Bind(g)`, `Run(g)` or `Release(g)`. `Bind(g)` comes exactly once and before any `Run(g)`; Active(g) → Active(g′) with no Releasing seen yields `Bind(g′)`; `ack(g)` stores `render_ack` and is idempotent
- [x] Strip: `set_strip` rejects non-finite or out-of-range gain/pan (−60..+12 dB, −1..1) and non-Active slots before `StripCommandCell::publish`; the render-side accessor returns params only when the tag equals the bound generation; stale-generation commands are ignored
- [x] Every gate, snapshot, ack and strip-load call in tests runs inside `assert_no_alloc`; no locks, logging or unchecked indexing on the network or render paths
- [x] Deterministic interleaving test: all orderings of control steps against gate and snapshot steps for one connect, release and reconnect cycle
- [x] Three-thread stress test of ≥ 10,000 connect/format/strip/release cycles asserting: no `Run(g)` before `Bind(g)`; no ack for a generation not seen Releasing; an Active snapshot never pairs generation g with another generation's session or format (test encodes g in them); a strip load tagged g holds only values published for g; every release reaches Free
- [x] `server::mixer_state`: thin typed wrapper (slot status, set gain/mute/pan with validation errors) over `ControlSlots`
- [x] `cargo fmt --check`, `clippy -D warnings`, `cargo test --workspace` (debug + release), `doc -D warnings` pass with `--locked`; module docs state the word layout, orderings and single-writer rules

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

## [opus-slots] 2026-12-02 02:15 UTC · handoff
Handoff (opus-slots): 891428 ready for Gate 2.

API (crates/lanmixer-dsp/src/slot.rs)
- SlotTable::new(max_clients) -> Result<SlotTable, InvalidMaxClients> (1..=16). Allocates per slot a 57,600-frame ring, a 256-entry IngestEvent queue and Arc<SlotShared>. split() -> (ControlSlots, NetSlots, RenderSlots), all Send. Nothing allocates afterwards (test nothing_allocates_after_startup runs admit/format/strip/snapshot/gate/release/ack/polls under assert_no_alloc).
- SlotShared: private state_gen/session/format/render_ack words and strip cell; pub stream() -> &StreamShared, clock() -> &ClockShared, load_state(), load_render_ack(), snapshot(). Telemetry (a34ce8) adds fields here.
- Word layout: state_gen = state bits 39-32 (Free 0, Active 1, Releasing 2) | generation bits 31-0; session = session_id << 32 | IPv4; format = fs_in << 32 | channels << 8 | epoch. pack_/unpack_ helpers and next_generation() are pub.
- ControlSlots (&mut only, single writer): admit(session_id, peer, fs_in, channels, strip_defaults) -> Admitted{index, generation} or AdmitError{Full, InvalidSession (0), SessionInUse (duplicate among non-Free), Strip}; format_update(i, g, fs, ch, epoch); set_strip(i, g, StripParams) (validates finite and range first, then Active and generation); release(i, g, now_ms); poll_releases(now_ms) -> SlotSet freed; poll_stalls(now_ms: FnOnce() -> u32) -> SlotSet released (loads all stalled_since words, then calls now once; uses ingest::stall_release_due; the release time is that now); status(i) -> SlotStatus (control-side record including the shadow strip); device_open().
- Control ops are planned as an ordered list of Store values and then applied (activate_plan etc.). The admit order is exactly SPEC 5.3.4: stalled_since=0, restart_request=0, session, format (epoch 0), strip tagged g, state_gen.
- NetSlot: snapshot() (state_gen, session, format, state_gen re-read; a mismatch gives the non-Active drop snapshot {Free, generation 0}; a non-Active first read returns early with the real state and generation; no loop), shared(), into_parts() -> (FrameProducer, EventProducer<IngestEvent>, Arc<SlotShared>).
- RenderSlot: gate() -> GateAction{Off, Bind(g), Run(g), Release(g)}; ack(g) -> bool (stores render_ack only for a g the gate reported as Release; idempotent; false otherwise); strip() -> Option<StripParams> (only when the cell tag equals the bound generation); frames_mut(), events_mut(), shared(), into_parts() -> (FrameConsumer, EventConsumer<IngestEvent>, Arc<SlotShared>, RenderGate). RenderGate::{poll, ack, strip}(&shared, ..) for use after into_parts.
- RenderSlots::set_device_open(bool) and into_parts() -> (Box<[RenderSlot]>, RenderDevice); RenderDevice::set_open(bool). Default closed.
- crates/lanmixer/src/server/mixer_state.rs: MixerState::new(ControlSlots); status/statuses (ClientStatus), set_gain/set_mute/set_pan(client_id, ..) -> MixerError{UnknownClient, NotActive, GainOutOfRange, PanOutOfRange}; slots()/slots_mut() for the lifecycle. Added lanmixer-dsp (workspace path crate) as a dependency of lanmixer; Cargo.lock gains that one line only. No external dependency added.

Bundles contract for c2fa21
- Build at startup, off the render thread: per NetSlot, into_parts -> SlotIngest::new(frames, events) plus shared.stream()/clock(); per RenderSlot, into_parts -> SlotRenderer/ChannelStrip with the gate.
- Per block per slot call the gate once. Off: silence, read nothing (also covers Free(g) after the valve freed a bound slot: treat the old binding as dead). Bind(g): rebind (Idle-equivalent until the first Reset) and ChannelStrip::reset_to(strip()), which is guaranteed Some at Bind. Run(g): render; set_params(strip()) when it changed. Release(g): 2 ms fade if audible, park, then ack(g); Release(g) repeats every block until acked, Off after. Release(g) can arrive without a prior Bind(g) (session too short to be seen).
- Store device_open on device open and loss. The valve frees a Releasing slot after 100 ms only while device_open is false.
- Drop the render bundle (or its parts) only at shutdown and off the render thread (return it from join, or drop it in whoever calls AudioPlayback::stop). Dropping frees the rings.
- KernelSet, fades, parking and telemetry are not here.

Tests (all pass: fmt, clippy -D warnings, test debug and release, doc -D warnings, all --locked)
- slot/tests.rs: 21 unit tests (activation plan order, word clearing, generation wrap u32::MAX-1 -> MAX -> 1, admission lowest-index/Full/Releasing never admitted for max 1 and 16, session and strip admission errors, format_update touches only format, release rules, ack path including a stale render_ack from the previous generation never freeing with the device open, valve 99/100 ms boundary including u32 wrap and device-open blocking, stall 3999/4000 and foreign tags, stall load-before-now ordering, snapshot re-read, gate Bind/Run/Release/ack idempotence, gate rebind when Releasing is never seen, strip validation and generation tags). Every gate, snapshot, ack and strip-load call runs in assert_no_alloc.
- Deterministic interleavings: interleavings_control_vs_snapshot enumerates all 5,985 placements of one snapshot's 4 loads among the 17 single-store control steps of connect, format update, strip, release, free (valve), reconnect, strip. It asserts the snapshot never pairs g with another generation's session, peer or format, and that both drop and success outcomes occur. interleavings_control_vs_render_gate enumerates C(25,6) = 177,100 orderings of the control program (device open, so only the ack frees; 2 slack poll steps) against 6 render steps (poll, strip load after Bind/Run, ack after Release). It asserts Bind once and before Run, strip present and from g, acks only for Released g, wrong-generation ack refused, Free only after the matching ack. Both run in about 0.5 s in debug.
- tests/slot_stress.rs: three threads, 4 slots, at least 10,000 complete connect/format/strip/release cycles (about 10,000 admits, 12,500 format updates, 12,500 strip sets), random ack delays. Asserts: no Run(g) before Bind(g); Bind strictly increasing per slot; strip at Bind present and from g; strip loads only g's values; acks only for Released g and wrong-generation ack refused; Active snapshots carry g's session, peer and format; every release reaches Free (5 s deadline per release); acks equal completed cycles.
- Stress-test time: about 22-25 ms in debug, about 7 ms in release (Windows, this machine).

Mutants (applied by hand, each caught, file restored)
- Snapshot without the re-read: snapshot_detects_a_changed_state_gen, interleavings_control_vs_snapshot.
- state_gen stored before session on admit (swap): activation_plan_follows_spec_order, both interleaving tests, slot_stress.
- Control frees on render_ack != 0 (wrong generation): ack_path_frees_only_on_the_matching_generation, slot_stress.
- Gate ack accepted for a generation not reported as Release: 3 unit tests including interleavings_control_vs_render_gate, and slot_stress.
- Valve frees while device_open is set: valve_frees_after_100_ms_only_without_a_device, ack_path_frees_only_on_the_matching_generation, interleavings_control_vs_render_gate.

SPEC gaps and notes (no SPEC edits made)
1. 5.3.2 gives no bit positions for the state in state_gen; chosen bits 39-32 (generation 31-0). Format word: fs_in 63-32, channels 15-8, epoch 7-0.
2. 5.3.4 does not say which word Releasing -> Free stores; we store (Free, same generation), so readers keep the last generation.
3. 5.4 step 1 and 5.3.2 do not say what a torn snapshot yields; per Gate 1 it is a non-Active drop snapshot (Free, generation 0, zero fields) and the datagram is dropped as unknown_session. Not counted separately.
4. The valve's 100 ms is measured from the control-side release time on the control clock (the stall release uses the poll's sampled now). The SPEC says "within 100 ms" without naming the reference.
5. 4.A.4 session_id uniqueness among non-Free slots is enforced in admit (SessionInUse) as a backstop; the session layer still generates the id.
6. Strip defaults passed to admit are validated like set_strip (3 and 5.8 do not say whether saved defaults may be out of range).
7. When the valve frees a slot the render thread had bound (render not running), the gate returns Off on Free and Bind on the next Active; c2fa21 must treat Off as dropping any binding. Worth one sentence in 5.3.4.

## [fable] 2026-12-02 02:28 UTC · decision
Gate 2 (Fable): APPROVE. Orderings correct under every constructed interleaving; deterministic tests catch the ordering mutants; deny passes. Non-blocking: 9d7d46 (test strength, wording); SPEC text: 13ce22; c2fa21 notes added.
