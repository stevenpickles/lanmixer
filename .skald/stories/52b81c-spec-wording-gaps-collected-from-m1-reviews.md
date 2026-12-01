---
title: "SPEC wording gaps collected from M1 reviews"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-specgaps"
created_at: "2026-12-01T16:54:25Z"
updated_at: "2026-12-01T17:42:22Z"
---
## Requirements

Collected SPEC wording gaps raised by workers and Gate 2 reviewers during M1 (none blocking; each was resolved provisionally in code). Fold them into `docs/SPEC.md` (no behaviour change unless stated):

From control framing (8edbf8, 5da587):
1. §4.A.2: a duplicate *unknown* key is accepted (values ignored) — reword "a duplicate key" accordingly.
2. §4.A: `null` for an optional field is a wrong-type error (not "absent").
3. §4.A: a `protocol_version` literal ≥ 2^64 yields `protocol_error` (not `version_mismatch`).
4. §4.A: unknown fields are syntax-checked only (e.g. `1e999`, lone surrogates accepted); nesting depth is bounded by the 4 KiB frame cap, not a depth limit.

From config (f504a9):
5. §3.3: `server_addr` must be unicast, non-zero (reject `0.0.0.0`, multicast, broadcast).
6. §3.2: an omitted `[client.mock]` table means all defaults; a missing `[server]`/`[client]` table for the role is an error.

From the UDP codec (3c3e92):
7. §4.B.3: state the order of rejection checks (length, magic, version, flags, sample_format, channels, reserved, frame_count, session_id, length mismatch).

From audio traits (842a4d):
8. §5.6.2: name the shared time base `lanmixer_audio::monotonic_ns()` (Instant-based, primed at startup) for arrival and render timestamps.

From the channel strip (4b9a58):
9. §5.3.2: document the strip command word layout (generation 63–32, pan Q15 31–16, gain 15-bit centi-dB 15–1, mute bit 0) and that callers validate before publishing.
10. §5.8: meters are post-strip; reading semantics are request/ack (first read arms, a reading spans from the previous request to the next block end).
11. §5.2: meters accumulate Σx² in f64 (exception to "all DSP in f32").
12. §5.5.4: pan steps are also ramped (strip ramps total per-channel gain).

From test infrastructure (d24d2d, 1d69af):
13. §9: proptest is listed but the project uses seeded inline PRNG loops; update the crate list.
14. §5.11 / §7: measurement method and minimum FFT size per scenario (blind zone ±12·fs/N Hz) — coordinate with the S4 fold story e103f6, which carries the threshold changes.

## Acceptance

- [ ] Merge current dev into the branch before editing
- [ ] Items 1–4, 6, 7, 9–13 folded as ruled below, with no behaviour change
- [ ] Item 8 folded into §4.D (not §5.6.2)
- [ ] Limiter gaps L1–L4 folded into §5.9 only (re-check constants against `crates/lanmixer-dsp/src/limiter.rs` if PR #27 has merged)
- [ ] No edits to §5.5.1, §5.6.2–§5.6.4, §5.7, §5.11, or Appendix B OI-3..OI-6
- [ ] Item 14 handed to e103f6 with a Skald note; not folded here. Item 5 moved to its own code story (orchestrator); not folded here
- [ ] Appendix B.1 gains rows for the new provisional constants (snap 1e-6 dB, bus bound ±32768, strip quantisation)
- [ ] Appendix A row 10 unchanged apart from still pointing at §5.9
- [ ] Only `docs/SPEC.md` and story files change

## Gate 1 decisions (Fable, with orchestrator amendment)

Orchestrator amendment: item 5 (`server_addr` unicast rule) is a behaviour change touching `config.rs`, which open PR #19 also modifies; it moves to a separate code story carrying both the SPEC row and the code. This story is SPEC-only.

Wording only:
1. §4.A.2 bullet 3: replace "or a duplicate key" with "or a duplicate of a field declared for that message type"; add "Duplicate unknown keys are accepted and ignored."
2. §4.A.2: add "`null` is not 'absent'. An optional field (`ping.last_rtt_us`, `goodbye.session_id`, `goodbye.message`) present with `null` is a wrong-type `protocol_error`."
3. §4.A.2 "Version first" and the §4.A.3 `version_mismatch` row: `version_mismatch` applies only when `protocol_version` is a JSON integer in 0..2⁶⁴−1 other than 1 (including values above u32, as an explicit exception to the range rule). Missing, duplicated, non-number, negative, fractional/exponent form, or ≥ 2⁶⁴ is `protocol_error` (matches `decode_payload`).
4. §4.A.2 "Unknown fields are ignored": define "unknown" as "not in the field table of the message's `type`". Add: "An unknown field's value MUST be syntactically valid JSON; receivers need not validate it further. Whether an out-of-range number (`1e999`) or a lone surrogate escape inside an unknown field is accepted is implementation-defined; senders MUST NOT send either." and "There is no nesting-depth limit beyond the 4096 B cap; decoders MUST skip unknown values without unbounded recursion."
6. §3.3 after the table: "When `capture_mode = "mock"`, an omitted `[client.mock]` table means all defaults." (second half already in §3.2).
7. §4.B.3: checks run in this order and the first failure is reported: length < 24, length > 1400, magic, version, flags, sample_format, channels, reserved, frame_count, session_id, length mismatch; order matters only for diagnostics (all count as `malformed`).
8. §4.D at "timestamps each datagram with the monotonic clock": name `lanmixer_audio::monotonic_ns()` (process-wide, `Instant`-based, base captured at first call; prime it once at startup). Render and capture block timestamps (`BlockInfo::timestamp_ns`) use the same base; OS-reported timestamps are not mixed in while OI-3 is open.
9. §5.3.2 (keep "suggested packing" framing): strip row is one `AtomicU64`: generation bits 63–32, pan Q15 i16 (`round(pan×32767)`) bits 31–16, gain 15-bit two's-complement centi-dB bits 15–1, mute bit 0. Gain quantised to 0.01 dB, pan to 1/32767. Callers validate range before publishing; the cell clamps and encodes non-finite values as 0 dB / centre as a safety net.
10. §5.8 Meters: request/ack semantics — first read only arms; the render thread publishes at a block end when a request is pending; a reading spans from the previous answered request to that block end; no hold or decay; empty window reads 0.
11. §5.2 last bullet: exception — meter Σx² accumulates in f64.
12. §5.5.4: "The strip ramps the total per-channel gain (`lin(gain_db) × pan gain`, 0 when muted), so gain, mute and pan changes all ramp…"; §5.8 Pan says "ramped (§5.5.4)".
13. §9 Testing: replace `proptest` with "seeded in-test PRNG loops (SplitMix64; no property-test dependency)"; keep `cargo-fuzz` and `loom`.

Limiter (§5.9 only, wording; from 29b102's handoff):
- L1: new step before master gain — each bus sample NaN → 0, otherwise clamped to ±32768 (defence in depth beyond §5.2).
- L2: release — when `g_t = 0` and `g > −1e-6 dB`, `g` snaps to exactly 0.
- L3: the −6 dBFS transparency claim holds only for C > −4 dB, 0 dB master gain and a limiter at rest.
- L4: not a gap (§4.C bounds fs_out ≤ 192 kHz); add only "(`fs_out` per §4.C)" at the release formula.
- Optional: master gain fixed at start (no ramp); gain-reduction telemetry is the per-block maximum.

## Out of scope

- Item 5 (separate code story) and item 14 (e103f6 owns it; add a Skald note on e103f6 that the analyzer blind zone and minimum FFT size per scenario must be covered there).
- §5.5.1, §5.6.2–§5.6.4, §5.7, §5.11, OI-3..OI-6 (e103f6). Sections are disjoint, so merge order with e103f6 does not matter; e103f6 should reference the §4.D time-base text.
- Ingest gaps from 42cc2c (follow-up story); foreign-key decoder behaviour (PR #29 follow-up); any code.

## [fable] 2026-12-01 16:59 UTC
From PR #23 Gate 2: items 7 and 8 rest on notes in PRs #13/#15 — fold after they merge. Item 5 is a behaviour change (config accepts any IPv4 server_addr today; 17cd03 covered only bind_ip) — fold must pair with a config code change or a code story. Item 6 second half is already in SPEC §3.2.

## [fable] 2026-12-01 16:59 UTC · decision
Gate 2 for PR #23 (Fable): APPROVE.

## [claude] 2026-12-01 17:11 UTC
Add to SPEC gaps (from 29b102 Gate 2): upper bound on fs_out for the limiter release coefficient (f32 release_a rounds to 1.0 above ~3e8 Hz). Also the limiter's own SPEC gaps listed in 29b102's handoff note: release snap threshold, ±32768 bus bound, bus non-finite rule, 'transparent <= -6 dBFS' holds only for C > -4 dB.

## [fable] 2026-12-01 17:42 UTC · decision
Gate 1: APPROVE WITH CHANGES. Item 5 split into code story 3bd533 (orchestrator: open PR #19 also edits config.rs). Item 14 handed to e103f6. Sections disjoint from e103f6.
