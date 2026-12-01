---
title: "Write docs/SPEC.md v1 with approved amendments"
status: "in_progress"
rank: 10
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-01T15:13:56Z"
---
## Requirements

Turn the preliminary spec in story d10f08 into `docs/SPEC.md`, folding in every
amendment from docs/PLAN.md §6 that the human approved (see answered questions on d10f08)
and the numeric thresholds. This is the contract every Gate 1 review checks against.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] SPEC.md keeps the preliminary spec's section numbers 1–9 (PLAN cites SPEC §5, §7, §8), revised per PLAN §6
- [ ] Appendix table maps each of amendments 1–16 to the SPEC section that implements it; no superseded text remains (sub-10 ms, "bit-perfect", EMA fill, ±5000 ppm, Catmull-Rom, "true-peak", 64 KiB, ±15 % fill, root `tests/`)
- [ ] UDP header table gives offset/size/type for every field and sums to 24 B: `frame_index: u32` at offset 16, `stream_epoch: u8` at 22, `reserved: u8` at 23 (must be 0); flag bits enumerated, undefined bits must be 0; no SILENCE flag; `frame_count` ≥ 1
- [ ] Normative semantics for `seq`, `frame_index`, `stream_epoch`, RESET_STREAM and END_OF_STREAM, including receiver accept/drop rules and the FormatUpdate-vs-UDP race
- [ ] Packetizer rule stated as a formula (nominal packet frames per rate, max frames per datagram, even split) with worked examples for 44.1/48/96/192 kHz, mono and stereo
- [ ] Every control message: JSON type discriminator, direction, each field's type/range, unknown-field policy, 4 KiB frame cap, version-mismatch and server-full behaviour, timeouts
- [ ] Config schema table: every key with type, default, range, required/optional, role; `silence_gate_db` removed; `target_latency_ms` has no default and is documented as a floor to the adaptive target; both example TOMLs match the table
- [ ] Supported stream sample rates and channel counts listed; max rate × channels for slot pre-allocation is normative
- [ ] PLAN §6 numeric thresholds appear in §5/§7 as numbered, testable requirements, replacing the old M1 test numbers
- [ ] Slot lifecycle and ingest sections state the states, the transitions, 50 ms stall fade, 3 s slot free, and the sanitize rule (NaN/Inf→0, clamp ±4.0, on the network thread)
- [ ] Spike-dependent values are marked `TBD (spike Sx)` and collected in an "Open items" list; none are invented
- [ ] §8 rubric updated for amendment 11 wording and kept as a single table
- [ ] Worker handoff note lists any deviation from PLAN §6

## Gate 1 decisions (Fable)

1. Flags: bit 0 = RESET_STREAM, bit 1 = END_OF_STREAM; bits 2–7 must be 0 (else reject).
2. `frame_index`: stream-rate index of the packet's first frame, wrapping u32; next = `frame_index + frame_count`. Gap size from `frame_index` delta; `seq` for loss/dup/late detection. `seq` continuous for the session; `frame_index` may restart on epoch change or RESET.
3. `stream_epoch`: u8 in header and FormatUpdate (not u32). 0 at ClientHello, +1 (wrapping) per FormatUpdate. Server compares for equality only, drops + counts other epochs. No ack; unsupported format → Goodbye.
4. Gap > 50 ms or > ring free space = reset + re-prime, not zero-fill.
5. Packetizer: nominal = `round(rate × packet_duration_ms / 1000)`; max frames/datagram = `floor(1376 / (channels × 4))`; if nominal > max, split into `ceil(n / max)` packets differing by ≤ 1 frame. Replaces "cap at 160".
6. Control JSON: internally tagged `{"type":"client_hello",…}`, snake_case; ignore unknown fields. Unknown type / version mismatch → Goodbye with reason code (`version_mismatch`, `server_full`, `bad_format`, `timeout`), then close.
7. Ping/Pong: client sends Ping, server echoes Pong; interval from `ServerWelcome.heartbeat_interval_ms` (default 1000); 3 misses → disconnect.
8. `session_id` random nonzero u32; `client_id` = slot index < `max_clients`; `client_uuid` RFC 4122 string; UDP source IP must equal control peer IP (port not checked).
9. Rates: 44100, 48000, 88200, 96000, 176400, 192000. Channels 1 or 2. Slots sized for 192 kHz stereo.
10. Output mapping: mono → L+R, stereo → front L/R, other device channels silent.
11. `target_latency_ms`: optional, 2.0–50.0; effective target = `max(configured, observed_burst + render_period + 2 ms)`.
12. Describe DLL/PI architecture, clamps, sign convention, thresholds. Loop coefficients and rubato-vs-custom `TBD (S4)`; latency N `TBD (S1)`; macOS packaging `TBD (S2)`; PipeWire quantum `TBD (S3)`.
13. §2 tree: add `ingest.rs` and slot-state module; integration tests in `crates/lanmixer/tests/`.

## Out of scope

- No code, Cargo files, or example TOML files on disk (f504a9); examples stay inline in SPEC.md.
- No edits to PLAN.md or other stories; file discovered conflicts as notes.
- mDNS record format, HTTP API schema, PSK/HMAC: one-line placeholder each.
- No invented spike results.

## [fable] 2026-12-01 15:13 UTC · decision
Gate 1: APPROVE WITH CHANGES. Acceptance replaced; decisions and out-of-scope recorded in story body.
