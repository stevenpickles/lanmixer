---
title: "Telemetry counters"
status: "done"
rank: 260
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["891428"]
assignee: "opus-telemetry"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Lock-free per-slot counters readable off the RT thread: filtered fill, trim ppm, packets
lost/late/duplicate, underruns, overruns, limiter gain reduction. Periodic log summary.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable): a34ce8 owns the telemetry cells, publishers, snapshot reader and summary formatter. c2fa21 owns the render-loop call sites (publish once per slot per block after gate/park handling, limiter gain reduction once per block, strips created `new_metered`). 9e8f77 owns the runtime (1 Hz control-thread timer, network-thread publish call, "zero underruns" checks via the snapshot API). No §4.A wire message (M5).

- [x] New `lanmixer-dsp::telemetry`; all cells allocated in `SlotTable::new`; no `unsafe`
- [x] Publish paths (network and render) do no allocation, locks, logging or panicking indexing; covered by the `testkit::no_alloc` harness
- [x] Writers are wait-free: no loop or retry on the publishing side (exception: the limiter `fetch_max`, see decision 7)
- [x] Multi-word snapshots cannot tear: the reader gets a consistent set or `None` after a bounded number of retries (reuse clock.rs's retry constant); test with an injected mid-write state plus a two-thread stress test
- [x] Every snapshot is generation-tagged; the reader returns `None` for a part whose tag differs from the slot's current `state_gen` generation
- [x] Counters are per session: zero at the first publish of a new generation, by a publisher-side baseline, with no change to `SlotIngest` or `SlotRenderer`; test across two generations
- [x] Counters are u64; deltas use `wrapping_sub`; test with a baseline near `u64::MAX`
- [x] Global `malformed` and `unknown_session`, and bus limiter gain reduction (max since last read, dB)
- [x] `ControlSlots::telemetry(index) -> Option<SlotTelemetrySnapshot>` and `global_telemetry()`; `MixerState` wrappers by `client_id`
- [x] Snapshot carries every §5.12 name plus `render_faults`
- [x] `server::telemetry::summary_line(...)` is a pure formatter, with one `tracing::info!` emitter for non-real-time threads only; test the format and that Free slots are skipped
- [x] Snapshot fields cover the `docs/hw-report-template.md` Telemetry block (underruns, overruns, fill and target, trim ppm)
- [x] `slot.rs` word-layout table and single-writer rules updated
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## Gate 1 decisions (Fable)

1. Layout: two seqlock cells per slot in `SlotShared`, from `AtomicU64` in the `ClockShared` DLL seqlock pattern. `IngestTelemetryCell` (network writer): head word (generation) + 7 counters. `RenderTelemetryCell` (render writer): head word (generation bits 31-0, `StreamState` 39-32, flags 47-40 for `fill_valid` and `gate_off`), 5 counters, 3 `f64::to_bits` gauges. Table-global: `malformed`, `unknown_session` (network, single-writer load+store) and `limiter_gr` (`AtomicU32` of f32 bits).
2. Padding (9d7d46 item 6): each cell `#[repr(align(128))]`; regrouping existing words stays optional in 9d7d46.
3. Single writer by type: `RenderSlot` and `NetSlot` each own a publisher holding the baseline, behind `&mut`. Reader is `ControlSlots` only.
4. Cadence: render every block (~11 Relaxed stores + sequence word); network after each datagram processed for the slot and on rebind; reader polls at its own rate (log uses 1 Hz).
5. Reset: the publisher latches a baseline when the generation changes (`RenderGate::bound()` or `SlotIngest::bound_generation()`) and publishes `current.wrapping_sub(baseline)`. Gauges are not baselined.
6. Meters: reuse `MeterReader` unchanged (peak/RMS post-strip, request/ack per §5.8); snapshot has `meters: Option<MeterReading>` from readers handed to the control side. No new meter words.
7. Limiter gain reduction: render thread `fetch_max` per block, reader `swap(0)` (positive f32 bit patterns order as u32). `fetch_max` is lock-free (LL/SC on ARM) — the one accepted exception to "no loop on the publisher".
8. Names equal §5.12 verbatim: `IngestCounters` fields map 1:1; `underrun`, `rebuffers`, `reacquires`, `pending_overflow`, `render_faults` from `SlotTelemetry`; `fill_ms: Option` (None while a DLL has no point); `target_ms`; `delta_ppm` = δ; `state: Option<StreamState>` (None when the gate is Off). `render_faults` ahead of the 13ce22 SPEC edit.
9. Decoupling from PR #59: `telemetry.rs` defines its own plain `RenderSample` input; `impl From<SlotTelemetry>` is added by whichever of a34ce8 or c2fa21 lands after #59.

## Out of scope

- Any §4.A wire message, control API or UI (M5); the render loop and network-thread call sites and the timer (c2fa21, 9e8f77); changes to `SlotIngest`, `SlotRenderer`, `PlcCore` or `SlotClock`; SPEC edits (13ce22); min/max fill history, RTT, client-side telemetry.

## [sonnet-specr2] 2026-12-01 18:37 UTC
From 5bd3a9 Gate 2: per-slot ingest counters are not cleared on generation rebind (42cc2c ruling 5); telemetry must snapshot or reset them on rebind if §5.12 values are per session.

## [opus-s4fold] 2026-12-01 18:51 UTC
From e103f6 (S4 fold): SPEC §5.12 now lists `rebuffers` directly after `underrun` (re-buffers per §5.5.2; a re-buffer is not counted as `underrun`). §7 M1 item 5 asserts `rebuffers == 0` in loss-free runs and `rebuffers == 1` in the burst-step run. Implement against §5.12.

## [opus-s4fold] 2026-12-01 19:10 UTC
From e103f6 Gate 2 fix round 1: SPEC §5.12 adds `reacquires` after `rebuffers` (clock-loop returns from tracking to acquisition after the first lock, §5.6.3; a re-buffer is not one). §7 M1 loss-free runs assert reacquires == 0 and rebuffers == 0.

## [opus-s4fold] 2026-12-01 19:11 UTC
From e103f6 fix round 1: SPEC §5.12 also adds `pending_overflow` after `event_overflow` (render-side pending-list drops or replacements, §5.5.3).

## [claude] 2026-12-02 01:58 UTC · context
From 891428 Gate 1: the 'telemetry exchange' requirement moves here; SlotShared is left extensible for telemetry words.

## [fable] 2026-12-02 02:35 UTC · decision
Gate 1 (Fable): READY; start before/in parallel with c2fa21. Acceptance and decisions 1-9 in the body.

## [opus-telemetry] 2026-12-02 02:48 UTC · handoff
Implementation complete; ready for Gate 2.

API (lanmixer-dsp::telemetry, wired through slot.rs):
- Cells in SlotShared (allocated in SlotTable::new, #[repr(align(128))], size 128): IngestTelemetryCell = seqlock over [head(gen), wrong_epoch, lost, late, duplicate, timeline_reset, overrun, event_overflow]; RenderTelemetryCell = seqlock over [head(gen 31-0, state 39-32 (0 none, 1+variant), flags 47-40 (bit0 fill_valid, bit1 gate_off)), underrun, rebuffers, reacquires, pending_overflow, render_faults, fill_ms, target_ms, delta_ppm bits]. Generic SeqCell<N> in the ClockShared pattern; reader reuses clock::SEQLOCK_RETRIES.
- Globals: GlobalTelemetryWords (own Arc, shared by ControlSlots / NetSlots / RenderDevice): malformed, unknown_session (single-writer load+store, wrapping), limiter_gr AtomicU32 (fetch_max writer, swap(0) reader).
- Writers: IngestTelemetryPublisher (owned by NetSlot; NetSlot::publish_telemetry(generation, &IngestCounters), telemetry_mut()); RenderTelemetryPublisher (owned by RenderSlot; RenderSlot::publish_telemetry(gate_off, &RenderSample) tags with gate.bound(); telemetry_mut()); DropCounters (owned by NetSlots; drop_counters_mut(), count_malformed(), count_unknown_session(), count(DropReason)); RenderSlots/RenderDevice::publish_limiter_gr(gr_db) (ignores <=0 and non-finite). Publishers are pub(crate)-constructed, not Clone, &mut self.
- into_parts changes: NetSlot::into_parts now returns a 4-tuple (+IngestTelemetryPublisher); RenderSlot::into_parts a 5-tuple (+RenderTelemetryPublisher); new NetSlots::into_parts() -> (Box<[NetSlot]>, DropCounters) (into_slots kept, drops the counters).
- Reader: ControlSlots::telemetry(&mut self, index) -> Option<SlotTelemetrySnapshot> {slot_state, generation, ingest: Option<IngestCounters>, render: Option<RenderSample>, meters: Option<MeterReading>}; ControlSlots::global_telemetry(&mut self) -> GlobalTelemetry {malformed, unknown_session, limiter_gr_db}; ControlSlots::set_meter_reader(index, MeterReader). A part is None when its tag != the control record's generation or after 1+SEQLOCK_RETRIES failed attempts. Meters are reported only alongside a render part.
- MixerState::telemetry(client_id) / global_telemetry(). lanmixer::server::telemetry::summary_line(&GlobalTelemetry, &[(u16, SlotTelemetrySnapshot)]) -> String (pure, skips Free slots, §5.12 names) and log_summary(&mut MixerState) (single tracing::info!, target lanmixer::telemetry; allocates, control thread only).
- RenderSample is the plain input (cumulative) and the snapshot's render part (per session); same fields as PR #59's SlotTelemetry, so `impl From<SlotTelemetry> for RenderSample` is a field copy (whoever lands after #59).

Baseline semantics (decision 5, one refinement): the publisher keeps the raw values of its previous publish; when the generation changes those become the baseline. A publish of a new generation that counted nothing reads zero (tested), and a count made by the very datagram/block that rebound the source stays with the new session instead of being lost. Exact as long as the call sites publish after every source update. Gauges not baselined.

c2fa21 call sites (render): per slot per block, AFTER gate/rebind/park handling, call RenderSlot::publish_telemetry(gate_off = (gate == Off), &sample) (or publisher.publish(gate.bound(), gate_off, &sample) after into_parts); every block including Off and Release blocks. Once per block after MasterBus::process: publish_limiter_gr(bus.gain_reduction_db()). Create strips with ChannelStrip::new_metered and pass each MeterReader to ControlSlots::set_meter_reader at startup. Add From<SlotTelemetry> for RenderSample if #59 is on dev.

9e8f77 call sites (network + runtime): after every SlotIngest::on_datagram for a slot AND after every SlotIngest::poll, call NetSlot::publish_telemetry(ing.bound_generation(), &ing.counters()) (or the publisher from into_parts). Keep DropCounters from NetSlots::into_parts: count decode failures and DropReason::Malformed as malformed; out-of-range client_id and DropReason::UnknownSession as unknown_session (count(reason) ignores per-slot reasons). Control thread: 1 Hz timer calls server::telemetry::log_summary(&mut mixer); "zero underruns" checks use MixerState::telemetry(id)?.render.underrun (per session). log_summary consumes the limiter max (swap) and meter windows, so it should be the only reader until M5 adds fan-out.

Tests (crates/lanmixer-dsp/src/telemetry/tests.rs, 15; plus 1 in mixer_state, 3 in server::telemetry): injected mid-write (odd seq) -> None for that part only, recovers; deterministic write-hook test (read inside a write is None) and read-hook test (write between word loads forces retry; write every attempt exhausts 1+SEQLOCK_RETRIES); two-thread stress 200k writes on the render cell: ~70 ms debug, ~4-5 ms release; tag mismatch / never-bound / stale tag; per-session across two generations (ingest and render, incl. Off blocks between); count in rebinding call kept; baseline near u64::MAX (unit + end to end); globals and limiter max-since-read; drop counter wrap; meters; no_alloc over every publish path, the control-side reads and publishers taken via into_parts; 128-byte alignment/size.
Mutations, each caught (debug): drop odd bump (write-hook test + stress), drop reader recheck (read-hook test + stress), ingest tag check, render tag check, baseline reset, wrapping_sub->saturating_sub and ->`-` (u64::MAX test).
Verified: fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug and --release, doc -D warnings, all --locked. No unsafe, no new deps; render.rs/plc.rs/clock.rs/ingest.rs untouched.

SPEC gaps (for 13ce22):
1. §5.12 lacks render_faults (decision 8).
2. §5.3.2 says every telemetry value is generation-tagged, but §5.8 meter windows are not; a window can span a rebind. Implementation reports meters only with a current-generation render part; SPEC should say so or tag meters.
3. §5.12 does not say counters are per session nor define the reset point; the baseline rule above should be written down (and that malformed/unknown_session are cumulative since start).
4. §5.9 "max reduction over each processed block" vs telemetry "max since last read" (swap): SPEC should state the reader semantics and single reader.
5. hw-report "observed min-max fill" and "trim range" need history the snapshot does not keep (out of scope); the soak/runner must track min/max from the 1 Hz samples.

## [fable] 2026-12-02 02:56 UTC · decision
Gate 2 (Fable): APPROVE. Seqlock matches clock.rs; single writer by type; tagging sound; limiter_gr guards correct; baseline deviation ACCEPTED (exact under the publish-after-every-update contract, now a requirement on 9e8f77/c2fa21). Non-blocking: 65d9b3; SPEC gaps to 13ce22.
