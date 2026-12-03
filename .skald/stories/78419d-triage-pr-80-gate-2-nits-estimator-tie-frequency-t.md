---
title: "Triage: PR #80 Gate 2 nits (estimator tie, frequency tolerance, CI filter)"
status: "backlog"
rank: 270
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.0", "triage"]
blocked_by: []
created_at: "2026-12-03T05:48:31Z"
updated_at: "2026-12-03T05:48:31Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #80 (9d54f9), Fable.

1. `crates/lanmixer-testkit/src/analysis.rs` `tone_frequency_hz`: the `b > a && b > c` assert would panic with a misleading message on an exact tie between two bins (a tone exactly on a half bin). Not provoked in practice; use `>=` on one side.
2. The ±20 ppm frequency check adds little beyond the gate (record averages at most 6.68 ppm); consider tightening once more CI history exists.
3. Trim margin: largest |trim − drift| in a passed gate 8.12 ppm (10.99 in one mutant run) against 16 ppm. Watch CI for `RETRY` lines or gate-time growth; revisit if seen.
4. Cosmetic: missing blank line before `sine_fit_singular_panics`; `--skip two_clients_track_opposing_drift` is a substring match (would also skip a future test whose name contains it).

## Acceptance

- [ ] Each item fixed, or closed with a recorded reason
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
