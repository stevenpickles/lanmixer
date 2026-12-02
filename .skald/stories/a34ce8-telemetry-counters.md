---
title: "Telemetry counters"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: ["891428"]
assignee: "opus-telemetry"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T02:35:26Z"
---
## Requirements

Lock-free per-slot counters readable off the RT thread: filtered fill, trim ppm, packets
lost/late/duplicate, underruns, overruns, limiter gain reduction. Periodic log summary.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

Scope set at Gate 1 (Fable): a34ce8 owns the telemetry cells, publishers, snapshot reader and summary formatter. c2fa21 owns the render-loop call sites (publish once per slot per block after gate/park handling, limiter gain reduction once per block, strips created `new_metered`). 9e8f77 owns the runtime (1 Hz control-thread timer, network-thread publish call, "zero underruns" checks via the snapshot API). No §4.A wire message (M5).

- [ ] New `lanmixer-dsp::telemetry`; all cells allocated in `SlotTable::new`; no `unsafe`
- [ ] Publish paths (network and render) do no allocation, locks, logging or panicking indexing; covered by the `testkit::no_alloc` harness
- [ ] Writers are wait-free: no loop or retry on the publishing side (exception: the limiter `fetch_max`, see decision 7)
- [ ] Multi-word snapshots cannot tear: the reader gets a consistent set or `None` after a bounded number of retries (reuse clock.rs's retry constant); test with an injected mid-write state plus a two-thread stress test
- [ ] Every snapshot is generation-tagged; the reader returns `None` for a part whose tag differs from the slot's current `state_gen` generation
- [ ] Counters are per session: zero at the first publish of a new generation, by a publisher-side baseline, with no change to `SlotIngest` or `SlotRenderer`; test across two generations
- [ ] Counters are u64; deltas use `wrapping_sub`; test with a baseline near `u64::MAX`
- [ ] Global `malformed` and `unknown_session`, and bus limiter gain reduction (max since last read, dB)
- [ ] `ControlSlots::telemetry(index) -> Option<SlotTelemetrySnapshot>` and `global_telemetry()`; `MixerState` wrappers by `client_id`
- [ ] Snapshot carries every §5.12 name plus `render_faults`
- [ ] `server::telemetry::summary_line(...)` is a pure formatter, with one `tracing::info!` emitter for non-real-time threads only; test the format and that Free slots are skipped
- [ ] Snapshot fields cover the `docs/hw-report-template.md` Telemetry block (underruns, overruns, fill and target, trim ppm)
- [ ] `slot.rs` word-layout table and single-writer rules updated
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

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
