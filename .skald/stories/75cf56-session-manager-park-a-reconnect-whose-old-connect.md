---
title: "Session manager: park a reconnect whose old connection already closed while its slot is still Releasing (4fa500 item 10)"
status: "backlog"
rank: 490
tags: ["epic:m1-foundation", "model:opus"]
blocked_by: []
created_at: "2026-12-12T23:13:37Z"
updated_at: "2026-12-12T23:21:11Z"
---
## Requirements

From 4fa500 item 10 (Gate 2 of PR #72, session manager), taken off 0.2.1 at Gate 1 on 2026-12-12 because it changes admission behaviour.

Today (`crates/lanmixer/src/server/session.rs`, the hello's step "same client_uuid", SPEC §4.A.5 step 2): a reconnect is parked for up to 200 ms only while a **live session** or a parked admission holds its `client_uuid`. If the client's old connection reached EOF (or was closed for a timeout) before the new hello arrives, the old session is already gone and its slot is Releasing until the render ack (normally one block, 100 ms by the valve without a device). On a full server the new hello then finds no Free slot and gets `server_full`, and the client comes back only after its reconnect backoff.

Decide and, if accepted, implement: the hello of a `client_uuid` whose last session's slot is still Releasing is parked on that slot exactly like a replace (same 200 ms deadline, same supersede rule, same `protocol_error` for a frame while parked), instead of running the `server_full` check at once.

Open points for this story's own Gate 1:

* How the manager remembers the UUID of a Releasing slot (it is dropped with the session today), and that the memory ends with the slot's Free.
* Whether the deferral applies only when no Free slot exists (the narrow reading) or always (the client then gets its old slot index back).
* SPEC §4.A.5 step 2 and §4.A.6 (`server_full` row) wording.
* The bounds of 4fa500 item 2 must still hold: parked connections <= `max_clients`, at most one per slot.

## Acceptance

- [ ] Gate 1 has settled the open points and replaced this list with testable items (named tests in `session_tests.rs`, each with its mutant; SPEC sections updated)

## [fable] 2026-12-12 23:21 UTC
Filed at Gate 1 of 4fa500 (Fable, 2026-12-12): item 10 taken off 0.2.1 as a behaviour change. Needs its own Gate 1 before work.
