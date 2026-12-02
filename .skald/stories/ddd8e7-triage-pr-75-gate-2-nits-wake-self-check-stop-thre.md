---
title: "Triage: PR #75 Gate 2 nits (wake self-check, stop_threads return, 997 counter in SPEC)"
status: "backlog"
rank: 200
tags: ["epic:m1-foundation", "model:sonnet", "release:0.1.0", "triage"]
blocked_by: []
created_at: "2026-12-02T16:26:15Z"
updated_at: "2026-12-02T16:26:15Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #75 (eaf952), Fable, plus the worker's own follow-ups:

1. No test asserts the `false` return of `net::stop_threads` or the "left behind" warning (mutant survives).
2. Startup self-check: passes advance within about 100 ms of start, otherwise warn at runtime (today undeliverable wakes are reported only at shutdown, and the 50 ms / 3 s stall rules wait for traffic).
3. SPEC §5.12: a counter for receive error 997 (`recv_io_pending`), and whether it joins the 1 Hz summary.
4. Optional: §8 security row "A missing read timeout" could say "read deadline".
5. Optional: make the client's `send` generic over `Write` so the partial-write mutant is killed on Windows too.

## Acceptance

- [ ] Items 1-3 applied (4-5 decided); new tests kill their mutants; checks green
