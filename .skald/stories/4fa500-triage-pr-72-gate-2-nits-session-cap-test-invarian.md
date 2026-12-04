---
title: "Triage: PR #72 Gate 2 nits (session cap test, invariants, SPEC session wording)"
status: "backlog"
rank: 180
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-02T13:17:52Z"
updated_at: "2026-12-04T15:56:27Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #72 (0547d7, session manager), Fable:

Code:
1. Pin 'parked connections do not count toward the AwaitHello cap of 4': in `at_most_4_connections_await_hello`, add one parked connection plus four AwaitHello and assert all four accepts succeed (the mutant counting Parked in `awaiting_hello()` survives today).
2. Property test: add leak/bound invariants — Active-slot count == session count; parked <= max_clients; connection_count() <= 4 + 2*max_clients.
3. `server_welcome` (or any non-hello) with a bad version in AwaitHello gets `version_mismatch`; SPEC §4.A.5 step 1 says a non-hello first frame is `protocol_error`. Map to VersionMismatch only for `client_hello`.
4. Demote pre-welcome refusal logs from `info!` to `debug!` (peers can drive logging at connection rate).
5. Clamp `SessionConfig.heartbeat_interval_ms` to 100..=10000 in `new` (0 times every session out).

SPEC (§1.3, §3.2/§5.3.4, §4.A.5/§4.A.6):
6. The AwaitHello cap excludes parked admissions; parked is bounded by max_clients.
7. A hello whose UUID matches a parked connection supersedes it (`goodbye replaced` without session_id; fresh 200 ms).
8. The client MUST NOT send before `server_welcome`; a frame from a parked connection is `protocol_error`.
9. Invalid saved strip defaults at admit: neutral strip plus a warning.
10. Consider extending the reconnect deferral to a client whose old connection hit EOF before its new hello (its slot may still be Releasing on a full server).

## Acceptance

- [ ] Items 1-9 applied (10 decided and either applied or recorded); new tests kill their mutants; checks green

## [claude] 2026-12-02 20:49 UTC · decision
Human decision 2026-12-02 (made directly in the orchestrator session): only items that affect correctness or the SPEC's accuracy stay in 0.1.0. Items 3, 4, 5 moved to fcf759 and 6-9 to 839bba; the rest (1, 2, 10) moves to 0.2.0.
