---
title: "Triage: PR #165 Gate 2 nits (clock triage: wording, SPEC §5.6.2 scope, H3 table)"
status: "backlog"
rank: 500
tags: ["epic:m1-core", "model:sonnet", "triage"]
blocked_by: []
created_at: "2026-12-12T23:01:35Z"
updated_at: "2026-12-12T23:01:35Z"
---
## Found by

Gate 2 of PR #165 (98ae83, 64c5e5, 4d3693), 2026-12-12. All non-blocking.

## Requirements

1. 4d3693 handoff: its "passes 102 (the other new tests are listed above)" is garbled. Add a correction note: 98 on dev + 3 (4d3693) + 1 (98ae83, `fill_bound_spacing_survives_a_device_open`); 64c5e5's `fs_in` case extends an existing test.
2. `CONTRIBUTING.md:218-223` and `crates/lanmixer/tests/server_runtime.rs:377-381`: fold the old prediction sentences ("instead of the chain that failed 2 of 200 loaded runs", "which now ends in a counted re-buffer ... priming term") into the a71b96 measurement, e.g. "in a71b96's batch 50 such attempts gave `restart (n)` within the limit".
3. `docs/SPEC.md` §5.6.2 (about 2646-2653): "Not a regression (the rule before `3c5627` fails these too)" now reads as covering the seed-16 case, which was not measured against the old rule. Say "fails the G1/G2 cases too", or move the seed-16 sentences after it.
4. `crates/lanmixer-dsp/tests/clock_sim/prelock_hold.rs:324-340`: print `clamp_beyond_rises` as a table column so a drift in the loosely bound seed 13 (9.27 s against 12.0 s) is visible. No bound change.
5. `prelock_hold.rs:370-377`: build the checks vector in order instead of splicing after the "TH-6 lock (s)" label by string match (silent fallback to index 0).

## Acceptance

- [ ] Items 1-5 done; tables otherwise identical; fmt, clippy, tests; CI green
