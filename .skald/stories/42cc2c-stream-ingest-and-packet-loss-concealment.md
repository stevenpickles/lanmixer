---
title: "Stream ingest, network side (§5.4)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["3c3e92", "4b9a58"]
assignee: "opus-ingest"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-01T17:34:47Z"
---
## Requirements

Per-slot ingest on the network thread: session/epoch check, seq/frame_index tracking,
exact-length gap zero-fill, late/duplicate drop, NaN/Inf→0 and ±4.0 clamp, reset and re-prime.
Consumer-side PLC: 2 ms fade at low watermark, 2 ms fade-in on resume; 50 ms stall fade.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] §5.4 steps 1–8 implemented per datagram in `ingest.rs`; all four rows of the step-5 table tested
- [ ] Gap of N frames (N ≤ G) pushes `Gap{at, len: N}` and exactly N zero frames; W advances by N + frame_count; the §5.4 worked example (ds = 3, fd = 144) passes
- [ ] Gap > G, or one that does not fit, starts a timeline and counts `timeline_reset`; G matches the six worked values
- [ ] Late and duplicate datagrams dropped and counted separately via the bitmap; `late_run ≥ 64` resyncs
- [ ] `seq` and `frame_index` wrap across `u32::MAX → 0`
- [ ] NaN/±Inf → 0.0, 1e30 → 4.0, −7.5 → −4.0; a seeded test shows every ring sample finite and |x| ≤ 4.0 (ingest share of TH-13); mono written as `[s, s]`
- [ ] EOS pushes `EndOfStream{at: W}` after the frames; triple EOS-marker copies give one event and two `duplicate`; a marker after EOS gives Reset, 1 frame, EndOfStream
- [ ] `wrong_epoch`, channel mismatch, wrong session/peer/state dropped with typed reasons; an epoch change starts a timeline without skipping the seq check
- [ ] `restart_request` equal to the bound generation gives a `Reset` on the next accepted datagram; another generation's value is discarded; the swap always happens
- [ ] Stall poll: after 50 ms sets `new_timeline` and stores the generation-tagged `stalled_since`; accept and EOS zero it; never armed while `idle`
- [ ] Slot reuse: after a generation change the poll rebinds first and never stores a new-generation stall from the old record; the predicate helper ignores an old-generation tag
- [ ] Overrun and `event_overflow` drop without partial writes; the next datagram shows a gap
- [ ] Seeded randomized test (loss, dup, reorder, reset, EOS): for every timeline, ring position − `Reset.at` equals the `frame_index` delta from the timeline start
- [ ] `on_datagram` (every branch) and `poll` run under `assert_no_alloc`

## Gate 1 decisions (Fable)

Scope split: this story is the **network side only** (§5.4 and §5.3.4 stall rules). Render-side PLC moved to child stories (PLC core; render-side consumer wiring).

1. Files: `ingest.rs` only; `plc.rs`, `slot.rs`, `clock.rs` stay stubs.
2. Add `lanmixer-protocol` as a dependency of `lanmixer-dsp` and use `packet::{Header, delta, payload_samples, FLAG_*}` (do not re-implement `delta`). This is the only manifest/lock change allowed (orchestrator-accepted).
3. `IngestEvent`: `Copy` enum exactly per §5.3.3: `Reset{at, generation, fs_in, channels, epoch}`, `Gap{at, len}`, `EndOfStream{at}`. No other variants.
4. Shared atomics: `StreamShared { write_index: AtomicU64, stalled_since: AtomicU64, restart_request: AtomicU32 }` with Release/Acquire; pure pack/unpack helpers and the 3 s predicate for `stalled_since` so 891428 reuses one encoding. `state_gen`, `session`, `format`, `render_ack` belong to 891428.
5. Slot view: ingest receives a plain snapshot per call (state, generation, session_id, peer IP, fs_in, channels, epoch); the `client_id ≥ max_clients` lookup is the caller's.
6. Time: `now_ns` is a parameter (monotonic ns since server start); no clock calls inside. `tag_ms = (last_accept_ns / 1e6) as u32`.
7. Counters: plain per-slot `IngestCounters` (u64) plus a returned outcome enum; `unknown_session` and `malformed` are returned for the caller to count. Atomic telemetry belongs to a34ce8.
8. Clock stub: return `Arrival { t_ns, w_after, frames_written, interval_valid }` per accepted datagram (`interval_valid` false for the first datagram and across Gap/Reset/stall). Implement neither the DLL nor the burst estimator.
9. Sanitize: private function in `ingest.rs`, applied inside the `push_with` closure.
10. Atomicity: check event-queue free slots (up to 2) and ring space before any mutation; the bitmap shift handles ds ≥ 64.
11. SPEC gaps (implement as stated, record in handoff for 52b81c): overrun on a timeline-start datagram pushes no `Reset` and keeps `new_timeline = true`; `event_overflow` counts as an arrival, like overrun, and leaves tracking unchanged.
12. Harness: unit tests feed `Header` + payload directly into real `frame_ring`/`event_queue` pairs; no mock backend, `VirtualClock`, sockets or threads; local seeded PRNG; no new dev-dependencies.
13. Note for the PLC/consumer stories: `EventConsumer` has no peek; the consumer must snapshot available frames first, then drain events into a fixed pending buffer.

## Out of scope

- Everything render-side (§5.5 stream states, fades, W_low, TH-14) — child stories.
- TH-15 and full-pipeline TH-13 (2bacdb); DLL, burst estimator and target (a24577); slot table and state machine (891428); telemetry atomics (a34ce8); sockets and threads.

## [fable] 2026-12-01 17:34 UTC · decision
Gate 1: APPROVE WITH CHANGES and SPLIT. This story is now network-side ingest only; render-side PLC moved to the two new child stories. Acceptance and decisions in body. lanmixer-protocol dependency for lanmixer-dsp accepted.
