---
title: "Triage: PR #89 Gate 2 nits (SPEC retry number, timing wording, parts tests)"
status: "backlog"
rank: 310
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-04T18:23:58Z"
updated_at: "2026-12-04T18:23:58Z"
---
## Requirements

Non-blocking items from the Gate 2 review of PR #89 (8fb7d1, Fable, 2026-12-04). Nit 1, the `tone_session` limit, was applied in the Done commit.

1. SPEC §5.12 hard-codes "16384 retries in the implementation". Drop the number or refer to `TELEMETRY_READ_RETRIES` so it cannot drift.
2. `TELEMETRY_READ_RETRIES` doc and the `telemetry.rs` module doc give machine-specific timings ("about 20 ns" per attempt, "about 0.3 ms"). Say they are typical, not guaranteed (`spin_loop` is slower on some CPUs).
3. `telemetry.rs` module doc: "at most two parts" is the typical case, not a hard bound (a repeatedly preempted writer could cost up to 2 x max_clients x the spin). Reword.
4. `tests/telemetry_parts.rs`: add cases for an absent render part and for `ready` false at the limit.
5. `skeleton.rs` two-client check (`mix`): add a comment that a part absent in the first two samples of a session cannot happen in practice (publishes within about 5 ms or one block).
6. e00bda: "failed in about 4 loaded runs" should say 2 failures in 2 loaded loops.

## Acceptance

- [ ] Items 1-6 done, or each declined with a reason in the handoff
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, all `--locked`
