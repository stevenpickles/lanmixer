---
title: "Walking skeleton over localhost"
status: "ready"
rank: 260
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["2bacdb", "5380bb", "891428", "8edbf8", "a34ce8", "c2fa21", "f504a9"]
created_at: "2026-12-01T15:03:20Z"
updated_at: "2026-12-02T04:39:33Z"
---
## Requirements

Real server and client runtimes with mock audio: mock client → TCP handshake → UDP on
localhost → server ingest/mixer → WAV file sink. Runs in CI on all three OSes.

Context: docs/PLAN.md (§6 amendments, thresholds) and docs/SPEC.md once it exists.

## Acceptance

- [ ] `lanmixer --config` runs server and client roles with mock backends
- [ ] CI test streams 10 s over localhost and verifies WAV output THD+N and zero underruns after warm-up
- [ ] Client reconnects after server restart
- [ ] Passes on Windows, macOS and Linux runners

## [claude] 2026-12-02 02:35 UTC · context
From a34ce8 Gate 1: 9e8f77 owns the telemetry runtime — 1 Hz control-thread timer calling summary_line, the network-thread publish call after each datagram/rebind, counting malformed/unknown_session drops, and 'zero underruns' checks via ControlSlots::telemetry().

## [claude] 2026-12-02 02:56 UTC · context
From PR #61 Gate 2 (Fable): publish ingest telemetry UNCONDITIONALLY after every on_datagram (whatever the outcome — no early continue on Dropped(WrongEpoch|Late|Duplicate)) and after every poll; add a test that a Dropped outcome just before a rebind does not appear in the next session. Use NetSlots::into_parts (not into_slots, which drops DropCounters). Treat render == None as 'no data', not as a pass, in zero-underrun checks.

## [opus-spec3] 2026-12-02 03:07 UTC
From 13ce22 (SPEC follow-ups from renderer and slot-lifecycle reviews): contract changes for the network thread and runtime. (1) §5.3.2 'Network snapshot' + §5.4 step 1: a torn snapshot (state_gen re-read differs) is a not-Active slot: drop and count unknown_session, no retry loop. (2) §5.12 publish contract (normative): publish ingest telemetry after EVERY SlotIngest::on_datagram for a slot whatever the outcome, and after every SlotIngest::poll; counts made after the last old-session publish go to the new session. (3) §5.12: readers treat an absent part (never published, tag mismatch, retries exhausted) as 'no data', never zero. (4) §5.12 meters: report meters only with a current-generation render part and discard the first meter reading after the render part's generation changes. (5) Limiter GR: single reader (the control thread; the 1 Hz log takes it from there). (6) §3.2: saved strip defaults are rejected at config load (already so in config.rs), admit re-validates.

## [opus-spec4] 2026-12-02 04:39 UTC
From ac71ec (SPEC follow-ups from Mixer review): reader-visible change in §5.12. A Release(g) the render gate never bound (release with no bind, e.g. after the safety valve) publishes its render part with gate_off = true under the tag of the generation the gate bound last, so the control-thread reader of g sees g's render part as absent ("no data", never zero counts). §5.3.4 also now specifies the render-side park/drain filter: no audio, event or fade of one session reaches the next.
