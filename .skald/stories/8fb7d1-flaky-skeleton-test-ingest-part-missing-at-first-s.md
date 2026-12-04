---
title: "Flaky skeleton test: ingest part missing at first streaming sample (stopped_clients_free_their_slots)"
status: "ready"
rank: 470
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-04T15:03:28Z"
updated_at: "2026-12-04T15:15:25Z"
---
## Requirements

`stopped_clients_free_their_slots` (`crates/lanmixer/tests/skeleton.rs`, about line 836) failed once on windows-latest in PR #84 (a README-only change; run 47358129202, 2026-12-04):

```
assertion `left == right` failed: cycle 3: ingest counters
  left: None
  right: Some(IngestCounters { wrong_epoch: 0, lost: 0, ... })
```

The cycle loop waits until slot 0 is Active and its render part reports Streaming, collecting the first `render` and `ingest` parts it sees. In cycle 3 no telemetry sample up to and including the first Streaming one carried an ingest part for the new generation. The render part (host thread) and the ingest part (network thread) are published independently, so a sample can show the new generation streaming before the network thread's ingest part for it is published. This is most likely a race in the test, not in the product. It did not occur in the 60 previous CI runs, and a rerun passed.

Find the cause and fix it: either the test keeps sampling until both parts are present (bounded by `ACTIVE_WITHIN`), or, if the ingest part can legitimately be missing for a whole streaming sample, document that in SPEC §5.12 and the telemetry docs.

## Acceptance

- [ ] Root cause stated in the handoff, with the publish order of the render and ingest parts for a new generation
- [ ] Test or product fixed so the race cannot fail the test; no weakening of the counter checks
- [ ] Stress run: the skeleton test target in release mode at least 50 times on Windows with no failure
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`

## [claude] 2026-12-04 15:14 UTC · context
Gate 3 (Fable, PR #85) re-reading of the failure, which replaces the hypothesis in Requirements: the failing sample was steady state (`gen=4 state=streaming fill_ms=51.95 target_ms=52.00 ... ingest=n/a`), at least 52 ms into streaming, and the network thread publishes the ingest part after every datagram and every 5 ms poll (`runtime/net.rs`, `SlotNet::publish`), so "not yet published" is ruled out. Most likely the reader's seqlock retries ran out while overlapping an ingest write (`SEQLOCK_RETRIES = 4`, `SeqCell::read` in `crates/lanmixer-dsp/src/telemetry.rs`). SPEC §5.12 allows an absent part when "the retries ran out", so this is a test bug: `skeleton.rs:836` assumes the first Streaming sample always has an ingest part, and the same assumption is in `render.expect("a render part")` and `b_start.ingest.expect(...)` (about line 805). Fix: keep sampling until both parts are present; optionally review whether the retry bound is enough in debug builds. Product impact: at worst one `ingest=n/a` in a 1 Hz log line. Not reproduced.

## [claude] 2026-12-04 15:15 UTC · context
Correction to the Gate 3 note above (PR #86 Gate 2): `SEQLOCK_RETRIES` is defined at `crates/lanmixer-dsp/src/clock.rs:153`; only `SeqCell::read` is in `crates/lanmixer-dsp/src/telemetry.rs`. `SlotNet::publish` is in `crates/lanmixer/src/server/runtime/net.rs`.
