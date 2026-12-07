---
title: "Wake-timer test assumes at most one queued datagram; small 495628 nits"
status: "done"
rank: 230
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-07T14:08:56Z"
updated_at: "2026-12-07T15:38:14Z"
---
## Requirements

Gate 1 (Fable, 2026-12-07) rewrote this section. From 495628 Gate 2, findings 3 and 5. Three small changes, tests and one log line only; no server behaviour, wait or bound changes. Paths are as on `dev` after v0.2.0 (the story first named `crates/lanmixer/src/runtime/net.rs`; the file is `crates/lanmixer/src/server/runtime/net.rs`).

### R1. `the_wake_timer_runs_until_the_network_thread_exits` (`crates/lanmixer/src/server/runtime/net.rs`, `mod tests`, near line 804)

The test asserts `record.wakes_sent >= 8` on the comment "at most one datagram was queued before the stop". That is not an invariant: the test's timer thread runs `run_wake_timer` from its spawn, before `stop_threads` reads `waker.wakes_sent()`, so every wake it sends before that read is received after the stop without being counted. If the fake network thread or the test thread is held back about 15 ms there (d2a788 measured 13 ms hold-backs on loaded A), three or more wakes queue and fewer than 8 are counted.

Make the count exact instead of loosening it:

* The test's timer thread waits until the `stop` flag is set (a 1 ms sleep loop on `stop.load(Ordering::Acquire)`), and only then calls `run_wake_timer(&w, &d)`. `request_stop` sets the flag after `stop_threads` has read the counter, so every wake of the timer is sent, and counted, inside the wait, and none is queued before it.
* The fake network thread is unchanged: it needs 10 receives after the stop. All 10 datagrams are then sent inside the wait (the stop wake and at least 9 of the timer), so assert `record.wakes_sent >= 10`, and rewrite the comment to say why this holds.
* Keep `record.joined`, `send_failures == 0` and `!record.returned`.
* Production code (`run_wake_timer`, `stop_threads`, `request_stop`, `Waker`) is not changed. What the test shows is unchanged: after a stop whose wake does not end the network thread, only the timer's later wakes can, and the timer runs until `done`.

### R2. Join warning text (`crates/lanmixer/src/server/runtime.rs`, `join_workers`, near line 1087)

The warning "the network thread did not stop within 1 s; left behind" hardcodes the limit. Take it from `net::JOIN_LIMIT`: either a field (`limit = ?net::JOIN_LIMIT`) with the message "the network thread did not stop within the join limit; left behind", or the limit formatted into the message. `JOIN_LIMIT` itself and the doc comments that say "1 s" in prose are not changed.

### R3. Test name in the tests' log lines (`crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`)

`SHUTDOWN SLOW`, `SHUTDOWN ALLOWANCE` (`check_shutdown`, `shutdown_verdict`) and the `IDLE` line (`check_idle_loop` in `server_runtime.rs`) take the test's name from `std::thread::current().name()`, which is "main" when libtest runs the test on the main thread (`--test-threads=1`) and missing on an unnamed thread, where the line prints "?".

* Add `#[track_caller] pub fn test_label() -> String` to `common/mod.rs`: the thread name followed by the caller's `file:line` in parentheses, for example `a_clean_shutdown_has_a_phase_record (crates/lanmixer/tests/server_runtime.rs:547)`; when the thread has no name or is named "main", the `file:line` alone. The call site names the test (or its helper) on any thread.
* Mark `stop_server`, `check_shutdown`, `shutdown_verdict` and `check_idle_loop` `#[track_caller]` so the location is the test's call, and use `test_label()` in the three places that read the thread name. The lines keep their shape: `SHUTDOWN SLOW <label>: ...`, `<label>: shutdown took ...`, `IDLE <label>: ...`.
* No limit, evidence rule or other text changes.

### Not included (decided at Gate 1)

* Finding 5's "`render_shutdown` not asserted in the clean-stop test": no assertion is added. That phase is a drop that can measure 0 on a coarse clock, and `phases_sum() <= total` already covers it.
* SPEC: no change (no behaviour, API or threshold changes).

## Acceptance

- [x] R1: the test's timer starts `run_wake_timer` only after `stop` is set, and the test asserts `wakes_sent >= 10`; `cargo test --locked -p lanmixer --lib the_wake_timer_runs_until_the_network_thread_exits` passes 200 times in a row on idle A (a shell loop; give the count in the handoff)
- [x] R1 under hold-back: with two temporary, uncommitted sleeps (50 ms in the fake network thread before its first receive, and 30 ms on the test thread between spawning the timer and `stop_threads`, so the timer's first wakes queue before the counter is read), the test as on `dev` fails its `wakes_sent >= 8` and the new test passes 20 of 20; the handoff quotes both
- [x] R1: `git diff origin/dev -- crates/lanmixer/src/server/runtime/net.rs` touches only `mod tests`
- [x] R2: the warning takes the limit from `net::JOIN_LIMIT`; `grep -n "within 1 s" crates/lanmixer/src/server/runtime.rs` finds no log string (doc comments may remain)
- [x] R3: unit test `test_label_names_the_call_site` (in `server_runtime.rs`, beside the `shutdown_verdict` tests): on a thread spawned with the name "main" and on an unnamed thread the label is the `file:line` of the call and contains neither "main" nor "?"; on a named thread it starts with the name and ends with the `file:line`
- [x] R3: one `server_runtime` test that calls `check_idle_loop`, run alone with `-- --test-threads=1 --nocapture`, prints an `IDLE` line whose label is a `file:line` and not "main" (command and line quoted in the handoff)
- [x] fmt, clippy -D warnings, doc -D warnings, `cargo test --workspace --locked` pass on A; CI green

## [fable] 2026-12-07 14:53 UTC · decision
Gate 1 (Fable): APPROVE with a rewritten body. Checked against the code on `dev` after v0.2.0 (`server/runtime/net.rs` `stop_threads` and the test near line 804, `server/runtime.rs` `join_workers`, `tests/common/mod.rs` `check_shutdown` and `shutdown_verdict`, `tests/server_runtime.rs` `check_idle_loop`), PLAN §5. No SPEC section applies: tests and one log string.

Decisions:

1. **R1 makes the count exact, it does not loosen it.** The uncounted wakes are the test timer's own, sent before `stop_threads` reads the counter. Holding the test's timer until the stop flag is set removes them, so all 10 receives are of wakes sent inside the wait and the assertion becomes `>= 10`. Rejected: lowering the bound (hides a timer that stops early) and draining the socket in the fake network thread (still a race with a send in flight). Production code is untouched.
2. **R3 uses the call site, not a name argument.** `#[track_caller]` gives `file:line` on any thread without changing the 26 call sites of `stop_server` and `check_shutdown`. The `IDLE` line has the same defect and is included (same helper, one line).
3. **`render_shutdown` gets no assertion** (finding 5, second nit): a drop can measure 0 on a coarse clock, and `phases_sum() <= total` covers the field.
4. The story's path `crates/lanmixer/src/runtime/net.rs` was stale; corrected to `crates/lanmixer/src/server/runtime/net.rs`.
5. Not split: one worker, one PR, `model:sonnet`. Finishable on A alone, all agent-run, no load batch and no exclusive slot needed. It touches `tests/common/mod.rs` and `runtime.rs`, which 11a734 also edits (different functions): merge whichever is second onto the first.
6. No question for the human.

## [sonnet-worker] 2026-12-07 15:05 UTC · handoff
Files: crates/lanmixer/src/server/runtime/net.rs (mod tests only: the test's timer thread waits on `stop` with a 1 ms sleep loop, then runs run_wake_timer; assert wakes_sent >= 10, comment rewritten), crates/lanmixer/src/server/runtime.rs (join warning: field `limit = ?net::JOIN_LIMIT`, message "did not stop within the join limit"), crates/lanmixer/tests/common/mod.rs (`#[track_caller] test_label()`; stop_server, check_shutdown, shutdown_verdict track_caller; SHUTDOWN SLOW/ALLOWANCE use it), crates/lanmixer/tests/server_runtime.rs (check_idle_loop track_caller + test_label; new test test_label_names_the_call_site).

Acceptance 2 (temporary uncommitted sleeps, 50 ms in the fake network thread before its first recv, 30 ms on the test thread before stop_threads): the test as on origin/dev failed 3 of 3 runs at `wakes_sent >= 8` (`NetStop { waited: 20.4ms, joined: true, ..., wakes_sent: 5, ... }`, also 5 twice more). New test with the same sleeps: 20 of 20 passed. Sleeps removed afterwards.
Acceptance 3: net.rs diff is two hunks at lines 821 and 835, both inside mod tests (starts line 499).
Acceptance 4: grep "within 1 s" in runtime.rs finds nothing.
Acceptance 5: test_label_names_the_call_site passes (threads named "main", unnamed, and "worker_x").
Acceptance 6: `cargo test --locked -p lanmixer --test server_runtime idle_network_loop_period_is_bounded -- --test-threads=1 --nocapture` printed `IDLE idle_network_loop_period_is_bounded (crates\lanmixer\tests\server_runtime.rs:1274): 187 passes, 5.35 ms each; ...`. Note: libtest still named the thread with the test name here (not "main"), so the label is "name (file:line)"; the file:line-only form is covered by the unit test.
Acceptance 7: fmt --check, clippy -D warnings, doc -D warnings, cargo test --workspace --locked all pass on A (shared, loaded). CI not yet run (not pushed).
UNMET: item 1 (200 consecutive runs on idle A) is waiting for an idle machine A; item 7 CI after push.

## [sonnet-worker] 2026-12-07 15:14 UTC · handoff
Acceptance 1: on idle A (no other workers or builds), a shell loop of 200 runs of 'cargo test --locked -p lanmixer --lib the_wake_timer_runs_until_the_network_thread_exits' passed 200 of 200, 0 failures.

## [fable] 2026-12-07 15:21 UTC · review
Gate 2 round 1 (Fable, fresh reviewer), PR #134 at afba815: CHANGES REQUIRED (test-only).

1. BLOCKING: `record.wakes_sent >= 10` (`net.rs` ~838) can still fail. `Waker::wake` does `send_to` then `fetch_add`; the fake network thread exits on the 9th datagram, `stop_threads` sees `is_finished()` within about 1 ms, joins and reads `waker.wakes_sent()` (~430) before the timer is joined (~438). If the timer is descheduled between `send_to` and `fetch_add` (likely right where the send readies the receiver), the record holds 9. Reasoned from the code, not reproduced. Fix: after `stop_threads` returns assert `waker.wakes_sent() >= 10` (exact: both threads joined); relax the record assertion to `>= 9` with a comment that the last send's count may land after the record is read; rewrite the comments at ~821-824 and ~835-837. `record.joined` still catches a timer that stops early.
2. NON-BLOCKING: `test_label_names_the_call_site` only checks `server_runtime.rs:` and calls `test_label()` directly; removing `#[track_caller]` from `stop_server`, `check_shutdown` or `shutdown_verdict` would pass. Fix: compare against `line!()` and add a case through a `#[track_caller]` helper (for example `shutdown_verdict` in the allowance range).

Fine: the `runtime.rs` change is only the warn line's field and text on the shutdown thread; both `net.rs` hunks are in `mod tests`; the `#[track_caller]` chain is all direct calls; the origin/dev merge keeps PR #131's edits intact; scope matches R1-R3. fmt and clippy clean; the wake-timer test, `test_label_names_the_call_site` and the IDLE line check pass locally.

## [sonnet-worker] 2026-12-07 15:27 UTC · handoff
Gate 2 round 1 fixes (test-only). Finding 1: net.rs test now asserts record.wakes_sent >= 9 (comment: the record is read before the timer is joined and Waker::wake counts after its send) and, after stop_threads returns with both threads joined, waker.wakes_sent() >= 10; comments around the timer spawn and the assertions rewritten. Finding 2: test_label_names_the_call_site compares against file!() and the line!() of the call (threads "main", unnamed, "worker_x"), and adds a case through shutdown_verdict (1200 ms, monitor overshoot before the return) asserting the allowance line starts with "t (<file>:<line of the call>): shutdown took"; the test is #[rustfmt::skip] so each call and its line!() stay on one line. With #[track_caller] temporarily removed from shutdown_verdict the test fails (server_runtime.rs:1094); restored, common/mod.rs unchanged. Results: wake-timer test 20 of 20 passed; fmt, clippy -D warnings, doc -D warnings, cargo test --workspace --locked pass (machine shared with a reviewer's builds). The 200-run loop (200 of 200 earlier, before this change) was not repeated, as instructed. Item 7 (CI) is the coordinator's.

## [fable] 2026-12-07 15:29 UTC · review
Gate 2 round 2 (Fable), PR #134 at 7efd226: APPROVE; no blocking findings. Finding 1 fixed: `record.wakes_sent >= 9` holds on any hold-back (the stop wake is counted on the stopping thread before the wait, and the timer's first eight counts land before its ninth send); `waker.wakes_sent() >= 10` asserted after `stop_threads` returns, both threads joined, so exact; comments correct; change still inside `mod tests`. Finding 2 fixed: label compared for equality with `file!()`:`line!()` of the call for "main", unnamed and "worker_x" threads, plus a case through `shutdown_verdict`; `#[rustfmt::skip]` justified and commented. Local: fmt and clippy clean; wake-timer test 10/10; `test_label_names_the_call_site` and `shutdown_verdict_uses_the_record_clock` pass. Non-blocking: `#[track_caller]` on `check_shutdown` and `stop_server` is still untested (would need a real slow shutdown); acceptable to leave.

## [orchestrator] 2026-12-07 15:37 UTC
CI run 47854644742 on 6547c4d: all 10 checks green, ci-ok success.
