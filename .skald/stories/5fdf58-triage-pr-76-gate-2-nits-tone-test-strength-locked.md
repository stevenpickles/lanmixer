---
title: "Triage: PR #76 Gate 2 nits (tone test strength, locked flag, retry visibility)"
status: "backlog"
rank: 220
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T20:59:25Z"
updated_at: "2026-12-04T15:56:27Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #76 (0e1b25), Fable. The SPEC items are in 839bba.

1. The tone test trusts counted underruns without a cause; on a quiet host a defect that underruns often is caught only by the gate (+0.3 % ratio mutant: 134 underruns). Consider "no underruns when no stall >= 10 ms was seen".
2. The gate shows "steady", not "locked": a never-lock mutant passes. A `locked` or mode field in telemetry would make it exact.
3. A single dropped frame outside the judged 3 s is mostly missed (survived 2 of 3).
4. L2 margin: one 80 ms gap after a 63 ms worst stall (limit 93). If L2 fails on the unmodified server, treat it as a monitor-proxy miss first; do not widen without data.
5. Emit a `::warning::` for the RETRY line under GitHub Actions.
6. Steady `abs(pitch) <= 500 ppm` is redundant with the gate; about 150 ppm would mean something.
7. `one_pass_reads_at_most_the_read_cap` depends on the pongs for two passes staying under the 64 KiB out-buffer.
8. Tone-test header doc line runs past 100 columns.

## Acceptance

- [ ] Items 1-8 applied or recorded as declined; new checks fail against their mutants; checks green
