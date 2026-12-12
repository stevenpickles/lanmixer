---
title: "Triage: PR #154 Gate 2 nits (95f520: SPEC §6.2 names the guard difference; session ended prints capture_default_follows)"
status: "done"
rank: 500
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-08T21:51:37Z"
updated_at: "2026-12-12T23:12:58Z"
---
## Found by

Gate 2 of 95f520 (PR #154), findings 4 and 5; see its review note.

## Requirements

Checked at Gate 1 on 2026-12-12 against `dev` 644bb14: both items are current. One worker does this in one PR with 47e5b3, 54134f, e28dc3 and a567ca (branch `feature/triage-m2/windows-nits`).

1. **SPEC §6.2, the guard difference.** In the "Following the default endpoint (`95f520`)" bullet (lines 4279-4301), after "an open that does not land on the default it was begun for is not left again for that same default, and a later change is followed", add one sentence: on the client this guard is cleared only by an open that lands on the default; on the server (§6.1) it is also cleared by any reopen that a default change did not begin. The code is `DefaultFollow` in `crates/lanmixer/src/client/supervisor.rs:122-153` (doc: "cleared only by an open landing on the default") and `WatchCursor::followed` in `crates/lanmixer/src/server/runtime.rs:810-815`, cleared at `:1307-1309` (a completed reopen whose trigger is not `Default`) and `:1411` (an open on the default). Read both before writing the sentence and make it match them; if the code differs from this description, say so in a note and write what the code does. No code change.
2. **`capture_default_follows` on `session ended`.** `crates/lanmixer/src/client/session.rs:330-340`: add `capture_default_follows = s.capture_default_follows` to the summary `info!`, after `capture_reopens`. The same field goes on the `session ended before start` variant that 47e5b3 adds (one `info!` with a chosen message, or both lines). No test pins this line today (the story text assumed one); the binary test gets the pin, see Acceptance. The line is not in the SPEC; no SPEC change for this item.

## Acceptance

- [x] Gate 1 decision
- [x] SPEC §6.2 has the sentence of item 1, and it matches `supervisor.rs` and `runtime.rs` as read (the handoff names the lines that clear each guard)
- [x] `binaries_reach_a_streaming_summary` (`crates/lanmixer/tests/skeleton.rs`), in its `cfg(unix)` part after the client's exit: the client's `session ended` line contains `capture_reopens=0` followed by `capture_default_follows=0` (Windows children are killed and print no such line, so the pin is unix only; CI runs it on Linux)
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`; `ci-ok` green on the PR

## [fable] 2026-12-12 22:37 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 644bb14): PASS, stays on 0.2.1, model:sonnet. One SPEC sentence and one log field on a control thread.

- Item 1 current: SPEC §6.2 (lines 4279-4301) states the guard without the difference; the code has it (client `followed` cleared only by an open on the default, `DefaultFollow`, supervisor.rs:122-153; server `WatchCursor::followed` also cleared by a completed reopen whose trigger is not `Default`, runtime.rs:1307-1309).
- Item 2 current: `session ended` (session.rs:330-340) prints `capture_faults`, `capture_reopens`, `capture_open_failures`, `format_updates` and not `capture_default_follows`.
- "Update the tests that pin that line": there are none. The client has no log capture in-process; the binary test `binaries_reach_a_streaming_summary` reads the client's stderr, and on unix the client exits cleanly and prints the line, so the pin goes there. Windows children are killed by the test, so no Windows pin.
- The line is edited by 47e5b3 too (the `before start` message) and `session started` by a567ca; one worker, one PR, so no conflict.

Size: very small (about 30 minutes).

## [sonnet-worker] 2026-12-12 23:01 UTC · handoff
Handoff (sonnet-worker), commit 84997f8.
SPEC §6.2: sentence added. Client guard cleared only by an open landing on the default: `DefaultFollow::leave` (client/supervisor.rs:122-153, `default == open` branch). Server guard `WatchCursor::followed` also cleared by a completed reopen whose trigger is not Default (server/runtime.rs:1307-1309) and by an open on the default (`default_moved`, :1411). The code matched the story; no discrepancy.
`capture_default_follows` added after `capture_reopens` on both `session ended` and `session ended before start`. The binary test pins `capture_reopens=0 capture_default_follows=0` (cfg(unix), not run here; the test now spawns children with NO_COLOR=1 so `field=value` matches in the log).
Results: fmt, clippy, doc, workspace tests green.
Unmet: nothing (unix pin unrun here).

## [orchestrator] 2026-12-12 23:12 UTC · review
Gate 2 (Fable, PR #166): APPROVE, no blocking findings; mutants re-checked (set_elevate removed; reopen window count forced off); Linux CI ran the unix-only binary pins. CI green on 4c3a4a5. Non-blocking findings filed as fabce7 (release:0.2.1, mainly the reopen-log cap wording: windows start at a logged line, so up to 8 lines can come in a row across a boundary).
