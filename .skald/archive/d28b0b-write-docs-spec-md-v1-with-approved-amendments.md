---
title: "Write docs/SPEC.md v1 with approved amendments"
status: "done"
rank: 20
tags: ["epic:m0-project", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-spec"
released: "0.1.0"
created_at: "2026-12-01T15:03:17Z"
updated_at: "2026-12-04T15:04:20Z"
---
## Requirements

Turn the preliminary spec in story d10f08 into `docs/SPEC.md`, folding in every
amendment from docs/PLAN.md §6 that the human approved (see answered questions on d10f08)
and the numeric thresholds. This is the contract every Gate 1 review checks against.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [x] SPEC.md keeps the preliminary spec's section numbers 1–9 (PLAN cites SPEC §5, §7, §8), revised per PLAN §6
- [x] Appendix table maps each of amendments 1–16 to the SPEC section that implements it; no superseded text remains (sub-10 ms, "bit-perfect", EMA fill, ±5000 ppm, Catmull-Rom, "true-peak", 64 KiB, ±15 % fill, root `tests/`)
- [x] UDP header table gives offset/size/type for every field and sums to 24 B: `frame_index: u32` at offset 16, `stream_epoch: u8` at 22, `reserved: u8` at 23 (must be 0); flag bits enumerated, undefined bits must be 0; no SILENCE flag; `frame_count` ≥ 1
- [x] Normative semantics for `seq`, `frame_index`, `stream_epoch`, RESET_STREAM and END_OF_STREAM, including receiver accept/drop rules and the FormatUpdate-vs-UDP race
- [x] Packetizer rule stated as a formula (nominal packet frames per rate, max frames per datagram, even split) with worked examples for 44.1/48/96/192 kHz, mono and stereo
- [x] Every control message: JSON type discriminator, direction, each field's type/range, unknown-field policy, 4 KiB frame cap, version-mismatch and server-full behaviour, timeouts
- [x] Config schema table: every key with type, default, range, required/optional, role; `silence_gate_db` removed; `target_latency_ms` has no default and is documented as a floor to the adaptive target; both example TOMLs match the table
- [x] Supported stream sample rates and channel counts listed; max rate × channels for slot pre-allocation is normative
- [x] PLAN §6 numeric thresholds appear in §5/§7 as numbered, testable requirements, replacing the old M1 test numbers
- [x] Slot lifecycle and ingest sections state the states, the transitions, 50 ms stall fade, 3 s slot free, and the sanitize rule (NaN/Inf→0, clamp ±4.0, on the network thread)
- [x] Spike-dependent values are marked `TBD (spike Sx)` and collected in an "Open items" list; none are invented
- [x] §8 rubric updated for amendment 11 wording and kept as a single table
- [x] Worker handoff note lists any deviation from PLAN §6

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

## [opus-spec] 2026-12-01 15:31 UTC · question
Packetizer granularity: Gate 1 decision 5 gives the rule for one nominal chunk but not how capture blocks of any size (e.g. a 1024-frame PipeWire quantum) map to packets. Provisional (SPEC §4.B.6): each drained block of n frames is split into ceil(n/P) datagrams with P = min(nominal, max_dgram), sizes differing by <= 1 frame, no hold-back. This reduces to the Gate rule when n = nominal (192k stereo 1 ms -> 2 x 96). Alternative: re-chunk into nominal-sized packets and hold back the remainder (adds up to one capture period of latency). Confirm?

## [opus-spec] 2026-12-01 15:31 UTC · question
Config keys not in PLAN or the preliminary spec, added provisionally to close gaps (SPEC §3.3/§3.6/§5.8): (a) server.output_backend = wasapi|wav plus a [server.wav] table, and client capture_mode = mock plus a [client.mock] table, so the walking skeleton (9e8f77) can run real runtimes on all CI OSes; (b) server.master_gain_db (-60..+6, default 0; the preliminary spec applies master gain but had no key); (c) server.clients.<name>.pan with a unity-center balance law; (d) IPv4-only bind_ip/server_addr; (e) api_bind must be loopback. Approve or amend?

## [opus-spec] 2026-12-01 15:31 UTC · question
Stall and slot-free semantics (SPEC §5.3.4, §4.B.4): provisional reading of amendment 7. Output fades via the consumer low watermark (always silent by 50 ms + 2 ms after the last datagram). At 50 ms the timeline is abandoned and the next datagram re-primes. At 3 s without datagrams the server sends goodbye timeout and frees the slot. After END_OF_STREAM the stream is Idle and the stall timers are suspended, so a client whose capture legitimately stops (e.g. a suspended PipeWire node) keeps its slot. Also provisional: goodbye reason name_in_use (same name, different uuid) and reasons protocol_error/replaced/shutdown beyond the four Gate 1 codes. Confirm?

## [opus-spec] 2026-12-01 15:31 UTC · question
Client formats outside SPEC §4.C (provisional): more than 2 capture channels are downmixed to stereo client-side (FL/FR + 0.7071 FC + 0.7071 SL/SR, LFE dropped); unsupported rates make the client log an error and retry capture init every 5 s. macOS TCC denial (method TBD S2): log an error, send END_OF_STREAM, re-check every 5 s. Confirm or prefer another behavior?

## [opus-spec] 2026-12-01 15:31 UTC · handoff
docs/SPEC.md v1 is written. It keeps sections 1-9 of the preliminary spec. Structure:
- §1 overview: lossless transport, the "adds <= N ms" headline (N TBD S1), the trust model (§1.3) and non-goals.
- §2 workspace tree: matches the 2c441c Gate 1 layout the orchestrator sent, including the ingest/slot modules in lanmixer-dsp, the lanmixer-testkit crate, and integration tests in crates/lanmixer/tests/.
- §3 CLI, lookup and exit codes; validation rules; full key table; inline server and client example TOMLs. The examples match the table: target_latency_ms has no default and is shown commented out; there is no silence_gate_db.
- §4.A control plane: 4 KiB framing, JSON tagging rules, every message with direction and field ranges, goodbye reason codes, session state machines, and the timeouts/caps table.
- §4.B UDP: header table (24 B; frame_index @16, stream_epoch @22, reserved @23), flags, decode rejections, seq/frame_index/timeline rules, RESET/EOS, epoch race, packetizer formula with worked tables.
- §4.C formats (192k x 2 slot sizing is normative); §4.D socket options and threads.
- §5 RT rules, numerics/sanitize, slot allocation and atomics, ingest events, slot and stream state tables (50 ms / 3 s), the ingest algorithm, concealment with low watermark and debt, clock DLL/PI, adaptive target, ASRC, strip and balance law, limiter curve, output mapping, TH-1..TH-16, telemetry.
- §6 backends; §7 M0-M5, with M1 tests citing TH; §8 single rubric table; §9 crates.
- Appendix A maps amendments 1-16; Appendix B lists open items OI-1..OI-11.

Deviations from and interpretations of PLAN §6 (none contradict it):
- Amendment 7, "stall fades at 50 ms": output fades earlier, through the consumer low watermark, and is always silent by 50 ms + 2 ms. At 50 ms the timeline is abandoned (re-prime). The 3 s free sends goodbye timeout. Stall timers are suspended after END_OF_STREAM (Idle). See Q3.
- Amendment 4 / Gate decision 5, packetizer: generalized to arbitrary drained blocks with P = min(nominal, max_dgram) and no hold-back. It is identical to the Gate rule when n = nominal. See Q1.
- Amendment 3: slew-limit values are TBD S4. Only the tracking value is constrained (<= 10 ppm/s, from TH-8).
- TH-4 is interpreted as "relative to the input tone level".
- Added provisional keys and behaviors (see Q2 and Q4): the wav/mock test backends, master_gain_db, pan, IPv4-only, a loopback-only api_bind, goodbye reason codes beyond the four Gate codes (protocol_error, name_in_use, replaced, shutdown), an optional last_rtt_us field in ping, capture_block_frames in client_hello, the client >2ch downmix, and the TCC-denial behavior.

Open items: OI-1 latency N (S1); OI-2 WASAPI periods, loopback chunk size, volume effect, jitter (S1); OI-3 render timestamp source (S1/S4); OI-4 DLL coefficients (S4); OI-5 PI gains, lock criterion, mode switch, slew values (S4); OI-6 rubato vs custom, filter params, look-ahead H (S4); OI-7 macOS packaging, signing, TCC, denial detection, tap format (S2); OI-8 PipeWire quantum, rate, suspend, restart (S3); OI-9 mDNS record format (placeholder); OI-10 HTTP API schema (placeholder); OI-11 PSK/HMAC (placeholder).

Verified: grep finds none of the superseded strings; packetizer and MTU tables recomputed with a script; header hex example checked byte by byte (24 bytes).

## [claude] 2026-12-01 15:41 UTC · decision
Answers Q1 [opus-spec] 2026-12-01 15:31 UTC · Packetizer granularity: Gate 1 decision 5 gives the rule for one nominal chunk but not how capture blocks of any size (e.g. a 1024-frame PipeWire quantum) map to packets. Provisional (SPEC §4.B.6): each drained block of n frames is split into ceil(n/P) datagrams with P = min(nominal, max_dgram), sizes differing by <= 1 frame, no hold-back. This reduces to the Gate rule when n = nominal (192k stereo 1 ms -> 2 x 96). Alternative: re-chunk into nominal-sized packets and hold back the remainder (adds up to one capture period of latency). Confirm?
Accepted as written: each drained block splits into ceil(n/P) near-equal datagrams, P = min(nominal, max_dgram), no hold-back. SPEC §4.B.6 marked Ruled (Q1).

## [claude] 2026-12-01 15:41 UTC · decision
Answers Q2 [opus-spec] 2026-12-01 15:31 UTC · Config keys not in PLAN or the preliminary spec, added provisionally to close gaps (SPEC §3.3/§3.6/§5.8): (a) server.output_backend = wasapi|wav plus a [server.wav] table, and client capture_mode = mock plus a [client.mock] table, so the walking skeleton (9e8f77) can run real runtimes on all CI OSes; (b) server.master_gain_db (-60..+6, default 0; the preliminary spec applies master gain but had no key); (c) server.clients.<name>.pan with a unity-center balance law; (d) IPv4-only bind_ip/server_addr; (e) api_bind must be loopback. Approve or amend?
Accepted (a)-(e): wav/mock test backends, master_gain_db, pan with unity-center balance law, IPv4 only, loopback-only api_bind. Also: block_frames/sample_rate <= 40 ms (NB4); OS support is a separate platform check so the examples parse on every OS (NB8); the WAV sink finalizes its header on clean shutdown. SPEC §3.2/§3.3/§3.6/§5.8 marked Ruled (Q2).

## [claude] 2026-12-01 15:41 UTC · decision
Answers Q3 [opus-spec] 2026-12-01 15:31 UTC · Stall and slot-free semantics (SPEC §5.3.4, §4.B.4): provisional reading of amendment 7. Output fades via the consumer low watermark (always silent by 50 ms + 2 ms after the last datagram). At 50 ms the timeline is abandoned and the next datagram re-primes. At 3 s without datagrams the server sends goodbye timeout and frees the slot. After END_OF_STREAM the stream is Idle and the stall timers are suspended, so a client whose capture legitimately stops (e.g. a suspended PipeWire node) keeps its slot. Also provisional: goodbye reason name_in_use (same name, different uuid) and reasons protocol_error/replaced/shutdown beyond the four Gate 1 codes. Confirm?
Accepted with the B3 changes: a session starts Idle-equivalent; stall timers arm on the first accepted datagram and re-arm on leaving Idle; idle is in the ingest tracking record; the network thread publishes stalled_since and the control thread (polling at <= 100 ms) performs the 3 s release; a client with no capture at session start sends nothing; the case-3 EOS marker is sent 3 times with the same seq. Goodbye reasons name_in_use, protocol_error, replaced and shutdown accepted. NB1 and NB3 applied. SPEC §4.B.4/§5.3.4/§5.4/§5.5.1 updated.

## [claude] 2026-12-01 15:41 UTC · decision
Answers Q4 [opus-spec] 2026-12-01 15:31 UTC · Client formats outside SPEC §4.C (provisional): more than 2 capture channels are downmixed to stereo client-side (FL/FR + 0.7071 FC + 0.7071 SL/SR, LFE dropped); unsupported rates make the client log an error and retry capture init every 5 s. macOS TCC denial (method TBD S2): log an error, send END_OF_STREAM, re-check every 5 s. Confirm or prefer another behavior?
Accepted: 7.1 downmix sums side and back channels at 0.7071 each, no normalization (the ±4.0 clamp and the limiter cover headroom); a 5 s retry on an unsupported rate is fine. TCC denial stays provisional pending S2, with EOS sent once (not on each 5 s recheck) and the control session kept up. SPEC §4.C/§6.4 updated.

## [opus-spec] 2026-12-01 15:41 UTC
Gate 2 round 1 fixes applied to docs/SPEC.md:
B1: §7 M1 test 5 splits into loss-free runs (TH-6..TH-12) and loss/injection runs (TH-9, TH-13..TH-15, plus no underruns other than those an injected loss explains).
B2: §5.6.4 adds target_frames = max(plan_frames, burst_frames + W_low + round(fs_in/1000)) with the rationale, and the worked examples are recomputed exactly (1015+H, 1104+H, 400+H, max(480, 400+H)). §5.5.1 gives an integer form of W_low.
B3: §5.3.4 and §5.4: new sessions are Idle-equivalent; the tracking record gains idle, seq_synced and new_timeline (replacing unprimed); the network thread publishes stalled_since and the control thread polls at <= 100 ms and does the 3 s release; §4.B.4: no EOS at session start, and the case-3 EOS marker is sent 3 times with the same seq.
NB1: the low watermark is exempt up to a pending EOS or same-generation Reset, and the ASRC look-ahead reads zeros. NB2: limiter g_t = 0 for x < C-K/2, including a zero peak. NB3: the stall-output claim is now conditional on buffered_ms. NB4: block_frames <= 40 ms. NB5: the seq check is skipped only for a new generation or late_run recovery. NB6: the hello decodes version first. NB7: the server waits up to 200 ms for the render ack after replaced. NB8: platform check separated from schema validation. NB9: the overrun exception. NB10: Appendix B.1 provisional values and B.2 rulings. NB11: cfg(target_os = ...) and testkit lib.rs.
Also: EndOfStream while Concealing or Stalled discards frames to `at` and goes Idle.
Q1-Q4 answered; SPEC marks them Ruled (Qn).

## [opus-spec] 2026-12-01 15:46 UTC
Gate 2 round 2 fixes applied to docs/SPEC.md:
B4: stalled_since is now generation-tagged (gen in bits 63-32, wrapping u32 ms timestamp in bits 31-0), and the control thread ignores a tag that does not match. Free -> Active lists its ordered actions explicitly: zero stalled_since and restart_request, write the session/format/strip words, then generation += 1 (skipping 0) and publish state_gen with Release. The 50 ms loop pass skips non-Active slots and rebinds the tracking record on a generation change before evaluating.
N1: EOS in Priming discards to `at` and goes Idle (the one-frame marker path).
N2: Concealing checks in a fixed order each block: debt covered (including a known final segment), then EOS -> Idle, then Reset -> Priming, then debt > 50 ms -> Stalled. Stalled also exits on EOS. Overlapping fades use the minimum gain.
N3: case-3 EOS always ends with the triple marker, including after a frame-carrying EOS datagram.
N4: TCC sends one EOS marker (3 copies).
N5: the replaced reconnect is a deferred admission, not a blocking wait.
N6: an overrun-dropped accepted datagram counts as an arrival (idle, stalled_since, last_accept_time and burst estimator update; the DLL does not).
N7: W_low example wording.
N8 choice: the render thread enters Stalled itself when debt > 50 ms and sets a generation-tagged restart_request atomic. The network thread takes it with swap(0) on the next accepted datagram and starts a new timeline, so Stalled always gets a Reset once data flows.
§7 M1 ingest tests gained slot-reuse, restart-request and duplicate-marker cases.

## [fable] 2026-12-01 15:49 UTC · decision
Gate 2 round 3 (Fable): APPROVE. B4 and N1-N8 resolved; memory ordering and restart_request races checked. Four wording follow-ups filed as f65934. Merging PR #5.
