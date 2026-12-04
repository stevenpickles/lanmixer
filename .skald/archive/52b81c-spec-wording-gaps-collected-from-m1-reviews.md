---
title: "SPEC wording gaps collected from M1 reviews"
status: "done"
rank: 100
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-specgaps"
released: "0.1.0"
created_at: "2026-12-01T16:54:25Z"
updated_at: "2026-12-04T15:04:21Z"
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

- [x] Merge current dev into the branch before editing
- [x] Items 1–4, 6, 7, 9–13 folded as ruled below, with no behaviour change
- [x] Item 8 folded into §4.D (not §5.6.2)
- [x] Limiter gaps L1–L4 folded into §5.9 only (re-check constants against `crates/lanmixer-dsp/src/limiter.rs` if PR #27 has merged)
- [x] No edits to §5.5.1, §5.6.2–§5.6.4, §5.7, §5.11, or Appendix B OI-3..OI-6
- [x] Item 14 handed to e103f6 with a Skald note; not folded here. Item 5 moved to its own code story (orchestrator); not folded here
- [x] Appendix B.1 gains rows for the new provisional constants (snap 1e-6 dB, bus bound ±32768, strip quantisation)
- [x] Appendix A row 10 unchanged apart from still pointing at §5.9
- [x] Only `docs/SPEC.md` and story files change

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

## [opus-specgaps] 2026-12-01 17:45 UTC · handoff
SPEC-only fold of the Gate 1 rulings into docs/SPEC.md. origin/dev (1791c47, PRs #19/#25) merged in before editing. No code changes.

Changes by section:
- §3.3 (after the key table), item 6: an omitted `[client.mock]` table means all defaults when `capture_mode = "mock"`.
- §4.A.2, items 1-4: "unknown" means not in the field table of the message's `type`; unknown values only need to be syntactically valid JSON (1e999 / lone surrogates implementation-defined, senders MUST NOT send them); no depth limit beyond the 4096 B cap, skip without unbounded recursion; duplicate rule narrowed to "a duplicate of a field declared for that message type", duplicate unknown keys accepted and ignored; `null` for an optional field (ping.last_rtt_us, goodbye.session_id, goodbye.message) is a wrong-type protocol_error; "Version first" rewritten: version_mismatch only for a JSON integer in 0..2^64-1 other than 1 (above-u32 values included as an exception to the range rule); missing, duplicated, non-number, negative, fraction/exponent or >= 2^64 is protocol_error.
- §4.A.3 reason table, item 3: `version_mismatch` row reworded to match.
- §4.B.3, item 7: check order paragraph (length<24, >1400, magic, version, flags, sample_format, channels, reserved, frame_count, session_id, length mismatch); order is diagnostic only.
- §4.D, item 8: new "Time base" bullet naming `lanmixer_audio::monotonic_ns()` (process-wide, Instant-based, base at first call, primed at startup); BlockInfo::timestamp_ns uses the same base; OS timestamps not mixed in while OI-3 is open.
- §5.2 last bullet, item 11: meter Σx² in f64 exception.
- §5.3.2, item 9: strip command word table after the shared-state table (still "suggested packing"): gen 63-32, pan Q15 31-16, gain 15-bit centi-dB 15-1, mute 0; quantisation; callers validate; cell clamps and maps non-finite to 0 dB / centre.
- §5.5.4, item 12: strip ramps total per-channel gain, so gain, mute and pan all ramp.
- §5.8, items 10 and 12: pan "ramped (§5.5.4)"; meters request/ack (first read arms, publish at block end when pending, window from previous answered request to that block end, no hold/decay, empty window reads 0).
- §5.9, L1-L4 plus the optional points: step 1 bus bound (NaN -> 0, else clamp ±32768) before master gain; master gain fixed at start, no ramp; release snap (g_t = 0 dB and g > -1e-6 dB -> g = 0); "(`fs_out` per §4.C)" at the release formula; -6 dBFS transparency only for C > -4 dB, 0 dB master gain, limiter at rest; gain-reduction telemetry is the per-block maximum.
- §9 Testing, item 13: proptest replaced by seeded in-test PRNG loops (SplitMix64); cargo-fuzz and loom kept.
- Appendix B.1: rows for the snap threshold (1e-6 dB, §5.9), bus bound (±32768, §5.9) and strip quantisation (0.01 dB / 1/32767, §5.3.2).

Verification:
- Control items checked against crates/lanmixer-protocol/src/control.rs on dev (decode_payload version probe, check_duplicates on declared fields only, Val::Other -> WrongType for null, IgnoredAny skipping). The UDP order was checked against packet.rs decode. Strip layout and meters were checked against crates/lanmixer-dsp/src/channel.rs, and monotonic_ns against lanmixer-audio/src/lib.rs.
- PR #27 is not on dev (limiter.rs is still the 1-line stub), so the limiter constants were checked against origin/feature/29b102/master-bus-limiter: BUS_BOUND = 32768.0, SNAP_DB = 1e-6, RELEASE_S = 0.1, KNEE_DB = 4.0.
- The diff touches only §3.3, §4.A.2, §4.A.3, §4.B.3, §4.D, §5.2, §5.3.2, §5.5.4, §5.8, §5.9, §9 and B.1. §5.5.1, §5.6.x, §5.7, §5.11, OI-3..6, Appendix A and §7 are untouched, and no headings were renumbered.
- The e103f6 hand-off note (item 14 plus the §4.D reference) was already present (17:42 UTC), so no new note was added. Item 5 is in code story 3bd533.

Left alone on purpose: §4.A.5 still says "protocol_version ≠ 1 (decoded first, §4.A.2)" in server step 2 and client step 2. It defers to §4.A.2, and the ruling named only "Version first" and the §4.A.3 row. §7 M1 still says "round-trip property test", which describes the kind of test, not the crate.

## [fable] 2026-12-01 17:48 UTC · decision
Gate 2 (Fable): APPROVE. Every folded item matches its ruling and the code (control.rs, packet.rs, channel.rs, monotonic_ns, limiter branch constants); scope disjoint from e103f6. Minor nits filed as 5bd3a9.
