---
title: "Triage: PR #97 Gate 2 nits (timeout-arm comment, test margins, cap on reopen-failure lines)"
status: "done"
rank: 480
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-06T21:34:59Z"
updated_at: "2026-12-12T23:12:06Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #97 (06af49, 2026-12-06), re-checked at Gate 1 on 2026-12-12 against `dev` 644bb14. One worker does this in one PR with 47e5b3, 54134f, a567ca and 9b69fc (branch `feature/triage-m2/windows-nits`). Original items 1 and 2 moved to 08e4d9 (off 0.2.1), item 7 to a note on 3d1352, item 5 is closed (see the Gate 1 note). What remains touches comments, test margins and the log rule only; the WASAPI open and reopen behaviour does not change.

What remains:

1. **Timeout-arm comment (original item 3).** `crates/lanmixer-audio/src/win_playback.rs` `PendingOpen::resolve`, the `Timeout` arm (lines 372-374) says "Not joined: the thread finds both channels closed and releases what it opened." After a timeout only the command channel is closed (`rest` is dropped when `resolve` returns); the `opened` channel stays open until the `PendingOpen` itself drops, and the thread's one result fits its buffer (`sync_channel(1)`), so the send does not block. Reword the comment to say that. The doc of `PendingOpen` (lines 287-290) describes a drop while pending, where both are closed; it is right and stays.
2. **Test margins (original item 4).** Loosen three timing bounds that a loaded runner can miss. None of them changes what the test shows.
   * `win_playback.rs` `pending_open_of_an_unknown_device_fails_without_blocking` (line 844): `began < Duration::from_millis(50)` becomes `< Duration::from_secs(1)`. (A `begin_open` that waited for the open would be caught by the hardware tests, not by this bound: in CI the open fails in milliseconds.)
   * `win_playback.rs` `dropping_a_pending_open_does_not_wait` (line 879): `< Duration::from_millis(50)` becomes `< Duration::from_secs(1)`.
   * `crates/lanmixer/src/server/runtime.rs` `a_pending_reopen_does_not_pause_the_service_loop` (line 2004): the stub delay `slow_factory(Some(Duration::from_millis(500)), ...)` becomes 2 s, the comment "Inside the 500 ms" follows, the 450 ms sample window and the `passes >= 15` bound stay, and the final `until(Duration::from_secs(2), ... device_opens == 2)` becomes 5 s. "Still pending" then has 1.5 s of margin in place of 50 ms.
3. **A cap on reopen-failure lines (original item 6).** `crates/lanmixer/src/reopen_log.rs` `ReopenLog::failed` logs an attempt whenever its message differs from the previous attempt's, so two alternating errors (A, B, A, B) log every attempt: 60 WARN lines a minute on the server (1 s poll), without end. Add a cap that does not depend on the message:
   * New `pub const REOPEN_LOG_BURST: u32 = 5`: the most failure lines in one window of `REOPEN_LOG_INTERVAL` (60 s).
   * A window begins at a logged line when no window is open or the open one began 60 s or more before. The line that begins a window is its first.
   * `failed` returns `Some` when (the message differs from the previous attempt's, and the open window has had fewer than `REOPEN_LOG_BURST` lines) or no line was logged for `REOPEN_LOG_INTERVAL`. The second case always logs: the last line is never before its window's begin, so that window has ended.
   * A suppressed attempt still counts in the number returned with the next line, as today. `last_message` is updated on every attempt, as today.
   * Both callers (`server/runtime.rs:1457`, `client/supervisor.rs:582`, and the startup retry in `client/mod.rs:782`) get the rule with no change of their own.
   * SPEC: §6.1 (lines 4098-4101) and §6.2 (lines 4255-4257) each add "and at most 5 such lines in any 60 s window"; the Appendix B.1 row "Client capture re-init schedule and log rule" (line 4969) and the server's row, if it states the rule, add the same. Update the module docs that restate the rule (`reopen_log.rs`, `server/runtime.rs` "Output device").

No hardware. Do not run the 06af49 hardware scripts and do not disable, enable or change any device.

## Acceptance

- [x] The `Timeout` arm comment in `PendingOpen::resolve` says that only the command channel is closed at that point and that the `opened` channel closes when the `PendingOpen` drops; no other line of `resolve` changes (`git diff` of `win_playback.rs` outside `#[cfg(test)]` shows the comment only)
- [x] The three bounds are as in item 2; `cargo test -p lanmixer-audio --locked pending_open` and `cargo test -p lanmixer --locked a_pending_reopen_does_not_pause_the_service_loop` pass on A 10 times in a row (the handoff gives the "service passes" figures printed)
- [x] `reopen_failures_log_on_change_and_once_a_minute` (`reopen_log.rs`) passes with its assertions unchanged (its lines at 1, 61, 63 and 64 s are inside the cap)
- [x] New unit test `alternating_reopen_failures_are_capped`: attempts every 1 s from 1 s with messages alternating "a", "b": `Some` at 1, 2, 3, 4 and 5 s, `None` from 6 s to 64 s, `Some(60)` at 65 s (the 60 attempts since the line at 5 s), `Some` at 66, 67, 68 and 69 s, `None` at 70 s; and `reopened` still returns every failed attempt since the loss
- [x] New unit test `a_capped_window_still_logs_once_a_minute`: after 5 lines of alternating messages in the first 5 s, one unchanged message repeated every 1 s is logged exactly at 65 s
- [x] SPEC §6.1, §6.2 and Appendix B.1 state the cap of 5 lines per 60 s; `grep -n "REOPEN_LOG_BURST" crates/lanmixer/src/reopen_log.rs` finds the constant and its doc
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`; `ci-ok` green on the PR

## [fable] 2026-12-12 22:37 UTC · decision
Gate 1 (Fable, 2026-12-12, dev 644bb14): PASS after a split; what remains stays on 0.2.1 and is retagged model:sonnet (the opus part moved out). No hardware, no change to the open or reopen behaviour.

- Items 1 (poll-path join; win_playback.rs:369 and :385 still join inside `resolve`, which `poll` reaches) and 2 (no cap on abandoned threads) are current. Both change the lifetime of WASAPI backend threads in the reopen path, which only a slow or hung audio service exercises: device-behaviour risk, so they come off 0.2.1 as 08e4d9 (model:opus, hw:win-a, backlog, Gate 1 of its own).
- Item 3 current (win_playback.rs:372-374). Kept: comment only.
- Item 4 current (50 ms at win_playback.rs:849 and :883; 450 ms in a 500 ms stub delay at runtime.rs:2006-2018). Kept, with the new numbers fixed here: 1 s, 1 s, and a 2 s stub delay with the 450 ms window unchanged.
- Item 5 closed, nothing to do: the `need_default` branch of `active_endpoints` (win_common.rs:400-424) is documented in its doc comment, the tolerated `GetId` failure for a named request is the intended R3 behaviour, and the enumerator cannot be stubbed. An observation, not a defect.
- Item 6 current (reopen_log.rs `failed`; the existing test pins "a change back is logged at once"). Kept, and the rule decided here: at most 5 failure lines per 60 s window, the once-a-minute line always passing. Log volume only; the retry schedule is untouched. The 3d1352 hardware check ("the reopen-failure WARN at most once per 60 s after the first", one unchanged error) still holds under the new rule.
- Item 7 moved to a note on 3d1352 (the hardware story that runs those scripts, owner:human): after the disable/enable cycle, confirm the endpoint is an active render endpoint again and the default endpoint is unchanged. The scripts live in the orchestrator's scratchpad, not in the repository, and an agent must not disable a device.

Size: small (about 2 hours).

## [sonnet-worker] 2026-12-12 23:00 UTC · handoff
Handoff (sonnet-worker), commit 732c3d5.
Files: lanmixer-audio win_playback.rs (Timeout-arm comment; two 50 ms bounds -> 1 s), lanmixer server/runtime.rs (stub delay 500 ms -> 2 s, final until 5 s; docs; re-export REOPEN_LOG_BURST), reopen_log.rs (REOPEN_LOG_BURST = 5, window_began/window_lines, 2 new tests), client/supervisor.rs doc, docs/SPEC.md §6.1, §6.2, Appendix B.1 (one combined row).
Rule detail: the open window keeps its count until the next logged line replaces it (a line 60 s or more after the window began); a 60 s expiry of the count would log at 61 s, against the story's table (None through 64 s).
Tests: reopen_failures_log_on_change_and_once_a_minute unchanged and passing; alternating_reopen_failures_are_capped and a_capped_window_still_logs_once_a_minute pass.
10x on A (`pending_open` in lanmixer-audio, and `a_pending_reopen_does_not_pause_the_service_loop`): 10/10 passed. Service passes printed: 44 in 450.08 to 450.48 ms every run (10 runs: 450.084, 450.133, 450.155, 450.167, 450.191, 450.256, 450.352, 450.407, 450.437, 450.483 ms). No concurrent cargo/sim failures seen.
Unmet: nothing.

## [orchestrator] 2026-12-12 23:11 UTC · review
Gate 2 (Fable, PR #166): APPROVE, no blocking findings; mutants re-checked (set_elevate removed; reopen window count forced off); Linux CI ran the unix-only binary pins. CI green on 4c3a4a5. Non-blocking findings filed as fabce7 (release:0.2.1, mainly the reopen-log cap wording: windows start at a logged line, so up to 8 lines can come in a row across a boundary).
