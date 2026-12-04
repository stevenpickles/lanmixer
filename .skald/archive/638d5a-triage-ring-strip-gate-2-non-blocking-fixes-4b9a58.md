---
title: "Triage: ring/strip Gate 2 non-blocking fixes (4b9a58)"
status: "done"
rank: 80
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0"]
blocked_by: []
assignee: "sonnet-striptriage"
released: "0.1.0"
created_at: "2026-12-01T16:18:22Z"
updated_at: "2026-12-04T15:04:21Z"
---
## Requirements

Non-blocking findings from the Gate 2 review of PR #16 (ring + channel strip, story 4b9a58). Refs in `crates/lanmixer-dsp/src/{channel,ringbuf}.rs` and tests at the PR head.

1. Non-finite samples reach meters and output (channel.rs:346–358, 276–282): NaN/Inf corrupt a meter window; a muted strip turns Inf into NaN (0 × Inf). Skip non-finite samples in `observe` and make muted output exactly 0 regardless of input; add tests.
2. Document meter latency semantics (channel.rs:394–413): `read()` returns the window ending at the first block end after the previous read; after a pause the first reading is stale. Document in rustdoc so the UI discards the first reading after a pause.
3. `meter_thread_smoke` cannot detect torn reads: use a monotonically increasing signal and assert `prev_peak < rms ≤ peak` per window.
4. Exhaustive round-trip test over all centi-dB −6000..1200 and all Q15 pan values; stronger ramp linearity check.
5. Doc comment that `push_with` writes each slot twice (rtrb default-fills).
6. Nits: redundant `.min(block.len())` (channel.rs:263); "within 1/65534" → "about" (channel.rs:68); `MeterWriter` visibility `pub(crate)` (channel.rs:336–361); exercise `push_zeros` with n > 0 in the no-alloc test.

Constraint recorded for the slot (891428) and control/API stories: `StripCommandCell::publish` encodes non-finite gain/pan as 0 dB / centre, so callers MUST validate (finite, in range) before publishing.

## Acceptance

- [x] Items 1–6 done with tests where applicable
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings clean with `--locked`; no manifest/lock changes

## [claude] 2026-12-01 16:54 UTC · decision
Gate 1: content authored by Fable during the parent story's Gate 2 review; treated as pre-reviewed (orchestrator decision).

## [sonnet-striptriage] 2026-12-01 16:58 UTC · handoff
Items 1-6 done in channel.rs, ringbuf.rs, tests/strip.rs, tests/no_alloc_strip.rs. (1) apply_gain: gain exactly 0 outputs exactly 0 (Inf/NaN safe, also fully-panned side); MeterWriter::observe skips non-finite samples (counted as silence). Tests: muted_output_is_exactly_zero_for_any_input, non_finite_samples_do_not_corrupt_meter_windows. (2) MeterReader::read latency rustdoc. (3) meter_thread_smoke uses increasing signal, asserts prev_peak < rms <= peak. (4) exhaustive centi-dB and Q15 round-trip test (bit-exact); ramp linearity checks every frame and step. (5) push_with double-write doc. (6) nits done; MeterWriter is pub(crate); push_zeros(5) in no-alloc test. Verified --locked: fmt, clippy -D warnings, test debug+release (strip/ring x5 release), doc -D warnings. No manifest/lock changes. Reminder: StripCommandCell::publish callers must validate gain/pan before publishing.

## [fable] 2026-12-01 17:04 UTC · decision
Gate 2 (Fable): APPROVE. Muted output bit-exact 0 for Inf/NaN; torn-read test verified by mutation; exhaustive round trip. Nits filed as 07471e.
