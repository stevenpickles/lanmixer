---
title: "Stream ingest, network side (§5.4)"
status: "done"
rank: 120
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["3c3e92", "4b9a58"]
assignee: "opus-ingest"
released: "0.1.0"
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Per-slot ingest on the network thread: session/epoch check, seq/frame_index tracking,
exact-length gap zero-fill, late/duplicate drop, NaN/Inf→0 and ±4.0 clamp, reset and re-prime.
Consumer-side PLC: 2 ms fade at low watermark, 2 ms fade-in on resume; 50 ms stall fade.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] §5.4 steps 1–8 implemented per datagram in `ingest.rs`; all four rows of the step-5 table tested
- [x] Gap of N frames (N ≤ G) pushes `Gap{at, len: N}` and exactly N zero frames; W advances by N + frame_count; the §5.4 worked example (ds = 3, fd = 144) passes
- [x] Gap > G, or one that does not fit, starts a timeline and counts `timeline_reset`; G matches the six worked values
- [x] Late and duplicate datagrams dropped and counted separately via the bitmap; `late_run ≥ 64` resyncs
- [x] `seq` and `frame_index` wrap across `u32::MAX → 0`
- [x] NaN/±Inf → 0.0, 1e30 → 4.0, −7.5 → −4.0; a seeded test shows every ring sample finite and |x| ≤ 4.0 (ingest share of TH-13); mono written as `[s, s]`
- [x] EOS pushes `EndOfStream{at: W}` after the frames; triple EOS-marker copies give one event and two `duplicate`; a marker after EOS gives Reset, 1 frame, EndOfStream
- [x] `wrong_epoch`, channel mismatch, wrong session/peer/state dropped with typed reasons; an epoch change starts a timeline without skipping the seq check
- [x] `restart_request` equal to the bound generation gives a `Reset` on the next accepted datagram; another generation's value is discarded; the swap always happens
- [x] Stall poll: after 50 ms sets `new_timeline` and stores the generation-tagged `stalled_since`; accept and EOS zero it; never armed while `idle`
- [x] Slot reuse: after a generation change the poll rebinds first and never stores a new-generation stall from the old record; the predicate helper ignores an old-generation tag
- [x] Overrun and `event_overflow` drop without partial writes; the next datagram shows a gap
- [x] Seeded randomized test (loss, dup, reorder, reset, EOS): for every timeline, ring position − `Reset.at` equals the `frame_index` delta from the timeline start
- [x] `on_datagram` (every branch) and `poll` run under `assert_no_alloc`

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

## [opus-ingest] 2026-12-01 17:50 UTC · handoff
Handoff (opus-ingest): network-side ingest done in commit daf578b; ready for Gate 2.

API (crates/lanmixer-dsp/src/ingest.rs, only src file touched; lanmixer-protocol added as dsp dependency, Cargo.lock +1 line):
- `SlotIngest::new(FrameProducer, EventProducer<IngestEvent>)`; `on_datagram(&StreamShared, &SlotSnapshot, src_ip: Ipv4Addr, &Header, payload, now_ns) -> IngestOutcome`; `poll(&StreamShared, &SlotSnapshot, now_ns) -> bool` (true = 50 ms stall fired); accessors `counters()`, `write_index()`, `bound_generation()`, `is_idle()`, `timeline_pending()`.
- `IngestEvent` (Copy): `Reset{at, generation, fs_in, channels, epoch}`, `Gap{at, len: u32}`, `EndOfStream{at}`.
- `StreamShared { write_index: AtomicU64, stalled_since: AtomicU64, restart_request: AtomicU32 }` (pub fields, Release/Acquire; `request_restart` stores Release; ingest takes with `swap(0, AcqRel)`).
- Pure helpers for 891428: `pack_stalled_since(gen, tag_ms)`, `unpack_stalled_since(word) -> Option<(gen, tag_ms)>`, `tag_ms(ns)`, `stall_release_due(word, gen, now_ms)` (3 s, wrapping, ignores other-generation tags), `gap_limit_frames(fs_in)`. Constants `SAMPLE_LIMIT`, `STALL_DETECT_NS`, `STALL_RELEASE_MS`, `LATE_RUN_RESYNC`.
- `SlotSnapshot { state: SlotState, generation, session_id, peer_ip: Ipv4Addr, fs_in, channels, epoch }`; `client_id >= max_clients` is the caller's drop.
- `IngestOutcome::{Written, Overrun, EventOverflow}(Arrival)` or `Dropped(DropReason::{Malformed, UnknownSession, WrongEpoch, Late, Duplicate})`; caller counts the global `malformed` and `unknown_session`. `IngestCounters` (u64, wrapping): wrong_epoch, lost, late, duplicate, timeline_reset, overrun, event_overflow.
- `Arrival { t_ns, w_after, frames_written, interval_valid }` for a24577: `frames_written` counts gap fill too, 0 on overrun/overflow; `interval_valid` is false on the first arrival after a (re)bind, on any Reset or Gap datagram, and when the interval is >= 50 ms.

SPEC-gap rulings (for 52b81c; SPEC not edited):
1. (Gate 1) Overrun on a timeline-start datagram pushes no Reset; a pending `new_timeline = true` stays set. For a start forced by the step-5 table (new_timeline was false), tracking is left unchanged and the next datagram is classified again.
2. (Gate 1) `event_overflow` counts as an arrival like overrun (idle = false, stalled_since = 0, last_accept_time, W published) and leaves seq/timeline tracking unchanged. If the event queue and ring are both short, it counts as `event_overflow`.
3. `timeline_reset` and `lost` are counted only when the action is carried out (not on an overrun/overflow drop).
4. A `restart_request` taken by a datagram later dropped for overrun/overflow is kept as `new_timeline = true` (the swap is destructive).
5. `late_run` resets for every datagram that passes step 4, including the re-baseline after a resync (otherwise one late datagram right after a resync would resync again).
6. The bitmap covers exactly the 64 seqs before `expected_seq`; `ds = -2^31` and anything further back counts as late.
7. Counters are cumulative per `SlotIngest` and are not cleared on rebind; W is never reset. a34ce8 can snapshot on generation change via `bound_generation()`.
8. Header invariants of §4.B.3 (channels, frame_count, session_id, flags, payload length) are re-checked because the header is handed in directly; a violation returns `Malformed`.
9. `poll` skips non-Active slots without storing anything, including Releasing slots whose old record is still armed.

Notes for the consumer/PLC stories: EventConsumer has no peek. Snapshot available frames first, then drain events into a fixed pending buffer. Reset and Gap are pushed before their frames, EndOfStream after them.

Verification (Windows MSVC, Rust 1.100, --locked): cargo fmt --check; clippy --workspace --all-targets -D warnings; cargo test --workspace debug and --release (all pass, 34 ingest tests); RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps. Every on_datagram/poll call in the tests runs under assert_no_alloc. The seeded randomized test runs 8 fixed seeds x 3000 steps (loss, dup, reorder, RESET_STREAM, skips <= G and > G, EOS + triple markers, epoch changes, slot reuse, restart requests, stalls, consumer pauses). Across the seeds it hit every outcome (about 19.6k written, 1.2k overrun, 760 event_overflow, 1.7k late, 690 duplicate, 330 wrong_epoch, 150 unknown_session, 353 timeline_reset, 96 stalls, 38 generations). It checks that timelines tile the ring, that position - Reset.at equals the frame_index delta, that gaps are zeros with len <= G, that every sample is finite with |x| <= 4, and that the counters match the outcomes. It also passed with extra seeds 7, 99, 31337, 2718281828 and 18446744073709551557 via LANMIXER_INGEST_SEED (20k steps each). A deliberate gap-length mutation was caught.

## [opus-ingest] 2026-12-01 18:24 UTC
Gate 2 fixes (opus-ingest), after merging origin/dev.

B1 fixed: an overrun or event overflow on a RESET_STREAM datagram now keeps new_timeline = true, so the next accepted datagram starts a timeline with a Reset and is never spliced onto the old one as a Gap. Ruling 1 (Gate 1 ruling 8, extended) now reads: an overrun or overflow on a timeline-start datagram keeps the start pending, whether it came from new_timeline or from RESET_STREAM. A start forced by the step-5 table leaves tracking unchanged. Tests overrun_on_reset_stream_keeps_it_pending and event_overflow_on_reset_stream_keeps_it_pending (the reviewer's repro: ring 30, seq0 fc20, seq1 RESET fc48, drain, seq2 fi48 fc2 gives Reset{at:20}). Both fail without the fix.
N1: bitmap_jump_of_64_or_more_clears_history (ds = 64 and 200 after a full bitmap; replays are Late). It catches the wrapping_shl mutant.
N2: gap_that_exactly_fits_is_filled (fd + frame_count == free gives Gap). It catches the > to >= mutant.
N3 (for SPEC round-2 story 5bd3a9): after a late_run resync caused by 64 duplicate drops, the next copy of a duplicate seq is accepted as the new baseline and starts a timeline. One duplicate is replayed into the ring, as §5.4 step 4 specifies (seq check skipped when seq_synced = false).
N4: an unparseable LANMIXER_INGEST_SEED now panics.

Verification (Windows MSVC, Rust 1.100, --locked): fmt --check, clippy --workspace --all-targets -D warnings, test --workspace debug and --release (38 ingest tests), doc -D warnings all pass. The randomized test also passed with extra seeds 11, 4242, 987654321 and 314159 (20k steps each).

## [fable] 2026-12-01 18:29 UTC · decision
Gate 2 round 2 (Fable): APPROVE. B1 fixed on both drop paths; all six mutations caught by the intended tests; hostile probes clean under assert_no_alloc; extra seeds pass. 5bd3a9 items 5-6 corrected and the resync-duplicate ruling (N3) carried over.
