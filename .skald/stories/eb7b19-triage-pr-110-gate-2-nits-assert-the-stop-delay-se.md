---
title: "Triage: PR #110 Gate 2 nits (assert the stop delay, settle deadline after a00397)"
status: "done"
rank: 150
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T03:04:54Z"
updated_at: "2026-12-07T07:46:26Z"
---
## Requirements

Non-blocking findings from the PR #110 Gate 2, 2026-12-07 (80a844, settled pitch window in `client_rate_change_keeps_the_session`). Rewritten at Gate 1 against `dev` ddaf13b; the line numbers are those of ddaf13b. Test code only: `crates/lanmixer/tests/skeleton.rs` (section 5, the rate-change test and the items beside it) and the two workflow counts. Nothing under `crates/*/src`, `tests/common/`, the gate section of `skeleton.rs` or SPEC changes (no SPEC sentence describes this test's window).

1. **Assert the stop delay.**
   - Where: `client_rate_change_keeps_the_session`, after `stop_server(h)` (about line 1716), where the delay is only printed today (`stopped {:?} after the last sample of the settled window`).
   - Why: the analysed tail is 2^16 frames ending 0.5 s before the end of the WAV. The tone ends when the client stops and the WAV ends during the server shutdown, so a stop that takes 0.5 s or more puts silence, or audio from after the settled window, into the tail. That fails later as a level or pitch miss that does not name the cause.
   - Change:
     - Name the 0.5 s: `const TAIL_GAP: Duration = Duration::from_millis(500)`, used where the tail is cut (`fs * 0.5` today, about line 1731).
     - `const STOP_WITHIN: Duration = Duration::from_millis(400)`, with a `const` assertion that it is below `TAIL_GAP`.
     - A pure helper in the style of `tone_miss`: `fn stop_miss(delay: Duration) -> Option<String>`, `None` below `STOP_WITHIN`. The message names the delay, the limit and the reason (the tail ends `TAIL_GAP` before the end of the WAV and would leave the settled window).
     - The test takes `t_settled.elapsed()` once after `stop_server(h)`, prints the existing line and panics with the message if `stop_miss` returns one. This comes before `read_wav`, so it wins over the level check.
   - No allowance for host stalls: the limit is physical (the 0.5 s gap), and `stop_server` already fails a shutdown over its own bound. Measured so far: 19 to 47 ms on CI (12 job logs, below), 21 to 38 ms on idle A and 51 to 130 ms on A with 32 busy-loop processes (80a844).
   - Unit test `stop_delay_keeps_the_tail_in_the_settled_window` (plain `#[test]`, beside `tone_miss_keeps_the_one_hertz_bound`): 0, 130 and 399 ms pass; 400 ms, 500 ms and 2 s fail, and the message contains the delay and the limit.
2. **`SETTLE_DEADLINE` stays 25 s** (decided at Gate 1, see the decision note).
   - The waits printed after a00397 merged (six `dev` CI runs, f4e93d3 to ddaf13b, both skeleton jobs) are 4.0 to 10.0 s; before it, A gave 4.0 to 7.0 s idle and 4.0 to 10.0 s loaded. The render-gap rule did not change them. 25 s is 2.5 times the largest wait; a tighter value would trade that margin for flakes on a noisy runner.
   - Change: only the doc comment of `SETTLE_DEADLINE` (about line 1515), which gains the measured range and the margin.
   - Owed: 5 runs on A after a00397 (acceptance 3), to confirm the range on A.
3. **Dropped: a test of the live deadline closure.** The closure is `SETTLE_DEADLINE.checked_sub(t_back.elapsed())?` followed by `samples.until(left, ...)`. Both return `None` at the deadline, which is the dry source that `settle_fails_at_the_deadline_with_the_samples` already covers. Extracting it would add a clock abstraction to test two lines of `std`.
4. **Workflow counts.** The new unit test raises the first skeleton step's count: `.github/workflows/ci.yml` (line 177) and `.github/workflows/macos-nightly.yml` (line 85) go from `12 passed` to `13 passed`, and "twelve" to "thirteen" in the comment above each. If another story has changed the count first, add 1 to what is there.

Runs on A are timing runs: they must not overlap with a load batch (clock-sim, pipeline-sim, busy-loop runs) or with another timing run on A. Ask the orchestrator for a free slot before starting them. No human step, and machine C is not needed.

## Acceptance

- [x] `stop_miss` exists and the test panics with its message when the stop took `STOP_WITHIN` (400 ms) or more, before the WAV is read. `TAIL_GAP` (0.5 s) is the constant used to cut the tail, and a `const` assertion keeps `STOP_WITHIN` below it.
- [x] `stop_delay_keeps_the_tail_in_the_settled_window` passes: 0, 130 and 399 ms give no miss; 400 ms, 500 ms and 2 s give a message that contains the delay and the limit.
- [x] On A, release, with no load batch or other timing run on A: `cargo test --release -p lanmixer --test skeleton -- --exact client_rate_change_keeps_the_session --test-threads=1 --nocapture` passes 5 times in a row. The handoff note lists, per run, the settle wait (`settled window after ...`) and the stop delay (`stopped ... after the last sample`). Every wait is 12.5 s or less and every stop delay is under 200 ms; otherwise the worker stops and writes a blocker note with the lines instead of changing a limit.
- [x] `SETTLE_DEADLINE` is still 25 s and its doc comment gives the measured waits (4 to 10 s) and the margin.
- [x] `.github/workflows/ci.yml` and `.github/workflows/macos-nightly.yml`: the first skeleton step expects one more test than before (13 from 12), and the comments say so.
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass. The diff touches only `crates/lanmixer/tests/skeleton.rs`, the two workflow files and `.skald/`.
- [x] CI is green on the PR, with the skeleton job green on Windows and Ubuntu; the settle wait and the stop delay from both skeleton logs are recorded in a note (for the orchestrator, after the PR is open).

## [fable] 2026-12-07 07:08 UTC · decision
Gate 1 (Fable, 2026-12-07, against dev ddaf13b): APPROVE to start, as rewritten. One PR, Sonnet, test code only, finishable on A alone with agent-run checks. No split and no question for the human.

Decisions:

1. **Stop delay: a hard limit of 400 ms, no host-stall allowance.** The limit follows from the 0.5 s between the tail and the end of the WAV, so it is not a tuning value. The delay as measured (to the return of the server shutdown) is an upper bound on what matters (the time from the last settled sample to the end of the WAV), so the check can only be stricter than needed. It is three times the worst loaded value on A (130 ms, 80a844) and eight times the worst CI value (47 ms). The check goes through a pure `stop_miss` helper so that it has a unit test, as `tone_miss` does.
2. **`SETTLE_DEADLINE` stays 25 s.** The story asked for the waits after a00397 from at least 3 CI runs. Read at Gate 1 from the six `dev` push runs since a00397 merged (`gh run view <id> --log`, lines `settled window after` and `stopped ... after the last sample`):

   | Run | Commit | Ubuntu wait / stop | Windows wait / stop |
   | :--- | :--- | :--- | :--- |
   | 47742685721 | f4e93d3 | 4.0 s / 22 ms | 4.0 s / 20 ms |
   | 47745720004 | 64ec276 | 4.0 s / 25 ms | 5.0 s / 20 ms |
   | 47749576990 | 20182da | 4.0 s / 19 ms | 10.0 s / 24 ms |
   | 47750476298 | af6e6dd | 5.0 s / 41 ms | 5.0 s / 20 ms |
   | 47756208919 | 8277d17 | 5.0 s / 47 ms | 5.0 s / 20 ms |
   | 47768060615 | ddaf13b | 5.0 s / 26 ms | 4.0 s / 23 ms |

   - The waits are 4.0 to 10.0 s, the same range as before a00397 (A idle 4.0 to 7.0 s, A loaded 4.0 to 10.0 s; PR #110 CI 4.0 and 5.0 s). The 4 s floor is `AFTER_FAULT` less the second it takes to stream again. The 10.0 s run had a burst of 31.7 ms and a 60 ms target, which is the loaded pattern.
   - 25 s is 2.5 times the largest wait. 20 s would be 2 times it and would catch only settles between 2 and 2.5 times today's worst, at the price of a flake when a runner raises the burst twice. Kept; the doc comment records the numbers.
   - The 5 runs on A that the story also asked for stay in acceptance, with a stop rule (a wait over 12.5 s or a stop delay of 200 ms or more is reported, not absorbed).
3. **No loaded batch on A for this story.** Stopping did not change since 80a844 measured it under 32 busy loops (10 runs, 51 to 130 ms). A new loaded batch would saturate A while other work needs it.
4. **Item 3 (cover the live closure) is dropped**, with the reason in the body.
5. **Workflow counts.** A new plain `#[test]` in `skeleton.rs` raises the `12 passed` of the first skeleton step in both workflows; this was missing from the story.
6. **Sequencing.** The story filed from 9d75c4 for the retry gate's unit test also adds a test to `skeleton.rs` and changes the same count lines; it is blocked by this story so that the two do not collide. 9d75c4 itself is now in `crates/lanmixer-dsp` and SPEC only.

## [sonnet-worker] 2026-12-07 07:37 UTC · handoff
Files: crates/lanmixer/tests/skeleton.rs (TAIL_GAP, STOP_WITHIN + const assert, stop_miss, panic before read_wav, SETTLE_DEADLINE doc comment with measured range), .github/workflows/ci.yml and macos-nightly.yml (12 -> 13 passed, twelve -> thirteen). Test added: stop_delay_keeps_the_tail_in_the_settled_window (passes). fmt --check, clippy -D warnings, cargo test --workspace, cargo doc -D warnings all green. Commit 1e9bf3a (coordinator fixed a lost line continuation in the stop_miss message).

Acceptance 3, A idle, release, 5 runs of client_rate_change_keeps_the_session, all passed (run via cargo test --release ... client_rate_change_keeps_the_session --nocapture, one test selected):
1. wait 4.0 s, stop 31.1 ms
2. wait 4.0 s, stop 31.9 ms
3. wait 4.0 s, stop 33.2 ms
4. wait 5.0 s, stop 36.0 ms
5. wait 4.0 s, stop 24.3 ms
Waits 4.0-5.0 s (limit 12.5), stops 24-36 ms (limit 200). No load on A during the runs.
Unmet: acceptance 7 (CI on the PR), for the orchestrator after the PR is open.

## [fable] 2026-12-07 07:46 UTC · review
Gate 2 (Fable, fresh reviewer), PR #119: APPROVE, no blocking findings. Diff scope is skeleton.rs, the two workflows and the story. The count of 13 is right (16 tests, 3 skipped) and CI shows `13 passed ... 3 filtered out` on both jobs; the `\` continuations are intact. The reviewer's local release run: settle wait 3.998 s, stop delay 21.6 ms.

Item 7, CI run 47773399059 (all 10 checks green), first skeleton step, `client_rate_change_keeps_the_session`: Ubuntu settle wait 4.9995 s, stop delay 51.04 ms; Windows settle wait 4.9986 s, stop delay 21.99 ms.

Non-blocking findings, fixed by the orchestrator in this branch: (1) the STOP_WITHIN doc range widened to 19 to 51 ms on CI; (2) the unit test adds a 401 ms case, since at 400 ms the delay and the limit print the same; (3) the tail-cut comment names `TAIL_GAP` instead of "0.5 s"; (4) the `stop_miss` doc says the bound is short by the telemetry delivery latency, which the 100 ms margin absorbs.
