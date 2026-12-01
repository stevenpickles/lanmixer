---
title: "SPEC wording gaps collected from M1 reviews"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-specgaps"
created_at: "2026-12-01T16:54:25Z"
updated_at: "2026-12-01T17:38:22Z"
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

- [ ] Items 1–13 folded into SPEC.md with no unintended behaviour change; item 14 coordinated with e103f6
- [ ] Appendix A/B updated where relevant

## [fable] 2026-12-01 16:59 UTC
From PR #23 Gate 2: items 7 and 8 rest on notes in PRs #13/#15 — fold after they merge. Item 5 is a behaviour change (config accepts any IPv4 server_addr today; 17cd03 covered only bind_ip) — fold must pair with a config code change or a code story. Item 6 second half is already in SPEC §3.2.

## [fable] 2026-12-01 16:59 UTC · decision
Gate 2 for PR #23 (Fable): APPROVE.

## [claude] 2026-12-01 17:11 UTC
Add to SPEC gaps (from 29b102 Gate 2): upper bound on fs_out for the limiter release coefficient (f32 release_a rounds to 1.0 above ~3e8 Hz). Also the limiter's own SPEC gaps listed in 29b102's handoff note: release snap threshold, ±32768 bus bound, bus non-finite rule, 'transparent <= -6 dBFS' holds only for C > -4 dB.
