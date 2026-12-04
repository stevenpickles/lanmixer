---
title: "Flaky skeleton test: ingest part missing at first streaming sample (stopped_clients_free_their_slots)"
status: "ready"
rank: 470
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
created_at: "2026-12-04T15:03:28Z"
updated_at: "2026-12-04T15:03:44Z"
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
