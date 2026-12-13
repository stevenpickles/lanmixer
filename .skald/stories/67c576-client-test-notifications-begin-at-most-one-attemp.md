---
title: "Client test: notifications_begin_at_most_one_attempt_per_gap saw a 96.6 ms gap on CI"
status: "done"
rank: 590
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-12T23:50:18Z"
updated_at: "2026-12-13T02:26:47Z"
---
## Found by

CI run 49034368065 (PR #164, head 9f2bd46, story-only commit), `check (ubuntu-latest)`, 2026-12-12. It is the only failure of this test in the last 30 failed CI runs.

## Requirements

Gate 1 (Fable, 2026-12-12) rewrote this section; the finding and the decisions are in the Gate 1 note. One sonnet worker does this story and fabce7 in one PR on `feature/triage-m2b/reopen-cap-and-gap-test`. Line numbers are as on `dev` at 832c616.

**Finding (Gate 1, from the code): the test measures from the wrong instant. The production gap cannot fall below 100 ms. SPEC is right and does not change.**

* The client spaces attempts from `began`: `Capture::reopen` reads `Instant::now()` into `previous` just before it calls `open_capture` (`crates/lanmixer/src/client/supervisor.rs`, the line `previous = Some((Instant::now(), self.events()));`, about line 561). `wait_attempt` (lines 522-545) returns `ReopenTrigger::Notification` only when a later `Instant::now()` is `>= began + NOTIFY_REOPEN_GAP`, and the next `began` is read after that. `Instant` is monotonic, so two consecutive `began` are at least 100 ms apart. That is the SPEC §6.2 rule ("since the previous attempt began").
* The mock records later, on the same thread: `Script::open` (`crates/lanmixer/src/client/tests.rs:1463-1464`) pushes `Instant::now()` after the supervisor has read `began`, read the event count, called the opener through `open_capture` and taken the `calls` mutex. Call that delay d (d >= 0, and a preemption between the two clock reads makes it large).
* So `calls[k+1] - calls[k] = (began[k+1] - began[k]) + d[k+1] - d[k] >= 100 ms - d[k]`. The test asserts `>= 100 ms` on it (`tests.rs`, `for w in calls[1..].windows(2)`), which fails whenever d[k] is larger than the wake lateness plus d[k+1]. On the CI run d[1] was at least 3.4 ms (a preempted supervisor thread on a busy runner). The printed offsets saturate at 0, which hid where `calls[1]` was.
* `a_notification_ends_the_retry_wait` has the same flaw in its lower bound (`(100 ms..=400 ms).contains(&(calls[2] - calls[1]))`). The second half of the failing test (`150 ms..300 ms` after the slow attempt) does not: the 150 ms sleep comes after the record on the same thread.
* Nothing outside the supervisor can see `began`, so an outside test cannot assert the exact 100 ms. R1 pins it without a clock; R2 keeps the threaded tests as storm tests with a stated slack.

**R1. Pin the exact gap without a clock** (`client/supervisor.rs`). Move the decision of `wait_attempt` into a pure function and make `wait_attempt` a loop over it. Behaviour must be identical. Suggested shape:

```rust
enum Wait { Begin(ReopenTrigger), Park(Duration) }
/// `poll`: `Some(RetryTiming::poll)` with a watch. `notified`: the
/// event count differs from its value when the previous attempt began.
fn attempt_wait(now: Instant, next: Instant, began: Instant,
                notified: bool, poll: Option<Duration>) -> Wait
```

New test `a_notification_attempt_waits_the_whole_gap` (in `client/tests.rs` or a `tests` module of `supervisor.rs`), with `began = t0`, `next = t0 + 30 s`, `poll = Some(50 ms)`:

* notified, `now = t0 + 100 ms - 1 µs`: `Park(1 µs)`;
* notified, `now = t0 + 100 ms`: `Begin(Notification)`;
* notified, `now = t0 + 10 ms`: `Park(50 ms)` (the poll bounds the park);
* not notified, `now = t0 + 10 s`: `Park(50 ms)`;
* `now = next`, notified or not: `Begin(Poll)` (the timed schedule wins, as now);
* `poll = None` (no watch), `now = t0 + 10 s`: `Park(next - now)`, whatever `notified` is.

**R2. Threaded tests: measure honestly** (`client/tests.rs`).

* Add `const CALL_RECORD_SLACK: Duration = Duration::from_millis(20);` with a doc comment that gives the reason above in two or three sentences (the script records a call after the supervisor read `began`; a preemption between the two shortens the recorded gap; the exact gap is pinned by `a_notification_attempt_waits_the_whole_gap`).
* `notifications_begin_at_most_one_attempt_per_gap`: the per-pair assertion becomes `>= NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK` (80 ms). Print the call times relative to `calls[1]` (not saturated at the burst's begin) so every gap can be read from a failure.
* `a_notification_ends_the_retry_wait`: the lower bound becomes `NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK`; the upper bound stays 400 ms.
* Use `NOTIFY_REOPEN_GAP` in both, not a literal 100 ms. Do not change any other bound in these tests. 20 ms is about six times the 3.4 ms seen; it still fails a halved gap (M4 below).

**R3. Reproduction and mutants**, each applied alone and reverted; results in the handoff note.

* Reproduction (test-side, not committed): in `Script::open`, before the push, busy-wait 18 ms (a spin on `Instant`, not a sleep) when `calls.len() == 1`. With `dev`'s assertions, run `notifications_begin_at_most_one_attempt_per_gap` 20 times and record how many fail and the gaps printed (expected: all fail, gaps of 82 to 98 ms). With R2's assertions the same 20 runs pass. If A does not show this, report what it shows; do not tune the numbers silently.
* M1: `now >= gap_end` becomes `now > gap_end`. Must fail `a_notification_attempt_waits_the_whole_gap`.
* M2: the gap end is `began + NOTIFY_REOPEN_GAP / 2`. Must fail the same test.
* M3: a notification begins an attempt at once (no gap test). Must fail the same test and `notifications_begin_at_most_one_attempt_per_gap`.
* M4: `NOTIFY_REOPEN_GAP` is 50 ms (`reopen_log.rs`). Must fail `notifications_begin_at_most_one_attempt_per_gap` and `a_notification_ends_the_retry_wait`; this shows the 80 ms bound still catches a halved gap. (Server tests may fail too; name them.)

**R4. Loop check on A.** Build once, then run the two threaded tests 200 times:

```
cargo test -p lanmixer --lib --no-run        # prints the test binary
for i in $(seq 200); do
  <binary> --exact --nocapture \
    client::tests::notifications_begin_at_most_one_attempt_per_gap \
    client::tests::a_notification_ends_the_retry_wait \
    > loop-$i.log 2>&1 || { echo "FAIL at $i"; break; }
done
```

Keep the logs out of the repository. Record in the handoff note: 200 of 200 passed, and the smallest and largest gap printed across the loops.

No SPEC change. No change to the server (`server/runtime.rs` counts attempts and does not assert a gap).

## Acceptance

- [x] Cause recorded (Gate 1 note): the client spaces attempts from `began`, read in `Capture::reopen` before the opener call; `Script::open` records later on the same thread; the production gap cannot be below 100 ms
- [x] R1: `wait_attempt` loops over a pure decision function; `a_notification_attempt_waits_the_whole_gap` passes with the six cases listed
- [x] R2: both threaded tests use `NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK` (20 ms, with its doc comment) as the lower bound; the failing test prints unsaturated call times; no other bound changed
- [x] R3: the handoff note gives the reproduction's result (old assertion: failures of 20 and the gaps; new assertion: 20 of 20 pass) and, for each of M1 to M4, the tests that failed
- [x] R4: 200 of 200 loops of the two threaded tests pass on A; smallest and largest gap recorded
- [x] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass on A; CI green

## [fable] 2026-12-13 00:23 UTC · decision
Gate 1 verdict: APPROVED with the requirements rewritten. Stays on 0.2.1. One sonnet worker, same PR as fabce7.

Finding, from reading the code (not measured; the CI run cannot be replayed): the test measures from the wrong instant, and the production gap cannot fall below 100 ms.
* The client spaces attempts from `began`, the `Instant::now()` that `Capture::reopen` reads just before `open_capture` (`client/supervisor.rs`, about line 561). `wait_attempt` begins a notification attempt only when a later clock read is `>= began + NOTIFY_REOPEN_GAP`, and the next `began` is read after that. So consecutive `began` are at least 100 ms apart, which is what SPEC §6.2 says.
* The mock `Script::open` records `calls` later on the same thread (`client/tests.rs:1464`), after the event-count read, the opener call and the `calls` mutex. With d the delay from `began` to the record, a recorded gap is at least 100 ms minus the first attempt's d. On the CI run that d was at least 3.4 ms, which a preempted thread on a busy runner explains. The printed offsets saturate at 0, so the exact figure is not known.
* `a_notification_ends_the_retry_wait` has the same lower-bound flaw and is fixed with it.

Decisions:
1. No production behaviour change and no SPEC change.
2. The exact 100 ms cannot be asserted from outside the supervisor, so it is pinned by a clockless test on a pure decision function taken out of `wait_attempt` (a refactor with identical behaviour, about 20 lines). Without this, loosening the threaded bound would leave the constant's exactness untested.
3. The threaded tests keep their purpose (no storm of attempts) with a 20 ms slack on the lower bound, `NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK`. Reason for 20 ms: about six times the 3.4 ms seen, and a halved gap (50 ms) still fails (mutant M4). A preemption longer than 20 ms between the two clock reads can still fail the test; that is accepted and stated in the constant's doc.
4. Reproduction: an 18 ms busy-wait before the record of the second call makes the old assertion fail and the new one pass. A busy-wait and 18 ms are chosen because a park on Windows can overshoot by up to about 16 ms.
5. 200 loops on A of both threaded tests, from one built binary.

No questions for the human.

## [sonnet-worker] 2026-12-13 00:39 UTC · handoff
Files: `client/supervisor.rs` (pure `attempt_wait` and `Wait`; `wait_attempt` loops over it, behaviour identical), `client/tests.rs` (`a_notification_attempt_waits_the_whole_gap` with the six cases; `CALL_RECORD_SLACK` (20 ms, documented) in both threaded tests, `NOTIFY_REOPEN_GAP` used instead of 100 ms; the failing test now prints call times relative to calls[1]). No SPEC or server change.

Reproduction (18 ms busy-wait in `Script::open` when one call is recorded, not committed; debug build on this Windows machine, 20 runs of `notifications_begin_at_most_one_attempt_per_gap`): dev's assertion (`>= 100 ms`): 20 of 20 failed, gaps 82.8 to 95.2 ms. R2's assertion (`>= 80 ms`): 20 of 20 passed, gaps 82.2 to 97.9 ms.

Mutants (each alone, `cargo test --workspace`):
* M1 (`now > gap_end`): fails `a_notification_attempt_waits_the_whole_gap` only.
* M2 (gap end `began + gap/2`): fails `a_notification_attempt_waits_the_whole_gap`, `a_notification_ends_the_retry_wait`, `notifications_begin_at_most_one_attempt_per_gap`.
* M3 (no gap test): fails the same three.
* M4 (`NOTIFY_REOPEN_GAP` = 50 ms): fails `a_notification_attempt_waits_the_whole_gap` and `server::runtime::tests::notifications_neither_overlap_nor_storm_reopens`. It does NOT fail the two threaded tests: R2 makes their bound `NOTIFY_REOPEN_GAP - CALL_RECORD_SLACK`, so it follows the mutated constant (gaps seen 59 to 65 ms, bound 30 ms). The story's expectation that M4 fails them conflicts with "use NOTIFY_REOPEN_GAP"; I followed R2 and did not tune. Fix if wanted: a literal 100 ms in the tests' bound.

Checks: fmt, clippy -D warnings, doc -D warnings clean; `cargo test --workspace --locked` all pass (lanmixer lib 208 passed).

Unmet: R4 (200 loops on A) not run, waiting for the go; and CI green.

## [sonnet-worker] 2026-12-13 02:17 UTC · handoff
R4 on A: 200 of 200 loops of both threaded tests passed (one debug binary). Smallest gap printed 100.13 ms, largest 117.25 ms (attempt gaps of both tests; the 150 ms slow-attempt line not counted). M4 bound unchanged, left to Gate 2.

## [orchestrator] 2026-12-13 02:26 UTC · review
Gate 2 (Fable, PR #170): APPROVE by reading (machine A was busy with c59652's measurement). The reviewer checked the sliding cap against SPEC 6.1, 6.2, B.1 and the docs, and found attempt_wait behaviour-identical. M4 ruling: accept the bound that scales with NOTIFY_REOPEN_GAP; the server test bounds the constant. CI green on a3aeaf5, all 10 checks. Nits: finding 1 (the CALL_RECORD_SLACK doc names the accepted preemption risk) and finding 3 (the duplicate heading in 3956a7) are fixed in the closing commit. Not done: the optional NOTIFY_REOPEN_GAP literal pin and two ragged SPEC wraps.
