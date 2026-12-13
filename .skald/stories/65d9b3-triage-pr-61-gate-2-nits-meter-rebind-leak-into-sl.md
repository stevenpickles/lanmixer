---
title: "Triage: PR #61 Gate 2 nits (meter rebind leak, into_slots, test strength)"
status: "done"
rank: 550
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-02T02:56:22Z"
updated_at: "2026-12-13T00:13:03Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #61 (a34ce8 (Telemetry counters)), Fable, as re-checked at Gate 1 on 2026-12-12 against dev 09f5733. Item numbers are the original ones. Tests only; no behaviour change.

Closed or moved:

* Items 2, 3 and 5 went to fcf759 (human decision of 2026-12-02, below) and are in the code: the two-reading meter discard after a rebind, no `NetSlots::into_slots`, and no parts for generation 0.
* Item 6: `impl From<SlotTelemetry> for RenderSample` exists (`crates/lanmixer-dsp/src/render.rs`). Nothing to do.

To do (`crates/lanmixer-dsp/src/telemetry/tests.rs`):

1. **"Meters only with a render part" is untested.** `SlotTelemetrySnapshot::read` reports `meters: render.and(reading)`. In `meters_follow_the_render_part` the only read without a render part is the first, which has no answered reading yet and is inside the rebind discard anyway. New test `meters_wait_for_the_render_part`: a metered strip and its reader attached; `admit`; the render side does **not** poll the gate and publishes nothing for the generation; read telemetry four times (the read that arms the request, the `METER_DISCARD_AFTER_REBIND` = 2 discarded readings, then the first reading that would be reported), with a strip block processed before each read after the first. All four have `render == None` and `meters == None`; the fourth reading is answered and past the discard, so it is withheld only for the missing render part (use the constant, not a literal 2, for the count). Then the gate binds, `publish_telemetry` runs, one more block is processed, and the next read has `render.is_some()` and `meters == Some(..)` with the block's peak. Mutant: `meters: reading` in `SlotTelemetrySnapshot::read` (drop `render.and`).
4. **`seqlock_two_threads_never_tear` can pass without any overlap of reader and writer**: it asserts `ok > 0`, which the final read alone satisfies. Make the overlap certain and assert it: the reader counts the distinct values of `k` it has seen in an `AtomicU64` shared with the writer; the writer keeps publishing (k rising) until it has done `WRITES` writes **and** the reader has seen at least two distinct nonzero `k`, with a hard cap of 50 x `WRITES` writes; after the join, assert that at least two distinct nonzero `k` were seen (message with `ok`, `misses` and the write count). The torn-read assertions stay as they are. Check (in place of a product mutant, since this guards the test itself): with the reader loop moved after `writer.join()`, the test must fail on the new assertion and end within the cap; record the message and revert.

Mutant protocol (every item that names a mutant): apply the mutant as a temporary edit, run the named test, copy the failing assertion message into the handoff note, revert, and confirm `git diff` shows no trace of it. A mutant that the test does not fail is a finding: strengthen the test, do not drop the item.

This story is one of eight in one PR (branch `feature/triage-f1/foundation-nits-1`); the workspace checks are run once on the PR head and ticked here on that evidence.

## Acceptance

- [x] Item 1: `meters_wait_for_the_render_part` passes and fails with its mutant (message in the handoff); `meters_follow_the_render_part` and `the_first_two_meter_readings_after_a_rebind_are_discarded` are unchanged and pass
- [x] Item 4: `seqlock_two_threads_never_tear` asserts at least two distinct nonzero `k`; it passes 20 of 20 times in debug and 20 of 20 in release (`cargo test --locked -p lanmixer-dsp --lib seqlock_two_threads_never_tear`), and the reader-after-join check fails on the new assertion (message in the handoff)
- [x] no change to `crates/lanmixer-dsp/src/telemetry.rs` from this story; doc comments only, from 00f90a
- [x] On the PR head: `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --locked --release`; `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 2, 3, 5 moved to fcf759; the rest moves to 0.2.0.

## [fable] 2026-12-12 23:17 UTC · decision
Gate 1 (Fable, 2026-12-12, batch triage-f1, checked against dev 09f5733): APPROVE with the rewritten Requirements. Items 1 and 4 stay on 0.2.1 (tests only, `telemetry/tests.rs`). Size: small, about 50 lines.

1. Item 1 valid and re-specified for today's code: since the rebind discard (fcf759) a reading is withheld for two reasons, and the existing tests only reach the "no render part" case while the discard also applies. The new test needs four reads without a render part (arm, two discarded, one answered). Mutant: `meters: reading`.
2. Item 4 valid: `ok > 0` is satisfied by the final read. "More than one distinct k" as filed could fail on a host that runs the writer to completion before the reader's first read, so the writer now waits (bounded) until the reader has seen two values. This guards the test, so the check is a test-side one (reader after join), not a product mutant.
3. Item 6 stale: `impl From<SlotTelemetry> for RenderSample` is in `render.rs`.
4. Items 2, 3, 5 were moved on 2026-12-02 (fcf759) and are in the code.

## [sonnet-worker] 2026-12-12 23:54 UTC · handoff
Files: crates/lanmixer-dsp/src/telemetry/tests.rs only (telemetry.rs diff empty).
Added meters_wait_for_the_render_part (4 reads with no render part, all meters None, using METER_DISCARD_AFTER_REBIND; then bind, publish, one block: render and meters Some, peak [0.5, 0.25]). Mutant `meters: reading`: fails "assertion left == right failed: read 4  left: Some(MeterReading { peak: [0.5, 0.25], rms: [0.5, 0.25] })  right: None". The two named existing tests are unchanged and pass.
seqlock_two_threads_never_tear: the writer runs until WRITES writes and the reader has seen 2 distinct nonzero k (cap 50 x WRITES); the reader counts them in a shared AtomicU64; asserts distinct >= 2 (message with ok, misses, writes). Torn-read assertions unchanged. Runs: 20/20 debug, 20/20 release (one cargo invocation each, another worker possibly compiling). Reader-after-join check: fails "the reader saw 1 distinct nonzero values of k (reads 1, misses 0, writes 10000000): reader and writer did not overlap", ending in 5.6 s at the cap. Reverted.
Unmet: nothing; workspace checks ticked on the PR head.

## [sonnet-worker] 2026-12-13 00:02 UTC · handoff
Gate 2 fix: the telemetry.rs diff clause was false on the PR head; reworded to 'no change from this story; doc comments only, from 00f90a'.

## [orchestrator] 2026-12-13 00:12 UTC · review
Gate 2 (Fable, PR #168): round 1 CHANGES REQUIRED (4fa500: the natural parked-supersede mutant survived the property test), fixed in fb93ab3 (supersede assertion and count; 6 supersedes on the fixed seed); round 2 APPROVE. CI green on fb93ab3, all 10 checks.
