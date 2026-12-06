---
title: "Triage: PR #75 Gate 2 nits (wake self-check, stop_threads return, 997 counter in SPEC)"
status: "backlog"
rank: 200
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T16:26:15Z"
updated_at: "2026-12-04T15:56:34Z"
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

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Item 2 moved to fcf759, item 3 to 839bba; items 1, 4, 5 move to 0.2.0.
