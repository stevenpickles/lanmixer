---
title: "Triage: PR #166 Gate 2 nits (reopen log cap wording vs window boundary, driver_priority doc, SPEC wraps)"
status: "done"
rank: 580
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-12T23:10:41Z"
updated_at: "2026-12-13T02:26:18Z"
---
## Found by

Gate 2 of PR #166 (Windows triage: 47e5b3, 54134f, e28dc3, a567ca, 9b69fc), 2026-12-12.

## Requirements

Gate 1 (Fable, 2026-12-12) rewrote this section; the decisions are in the Gate 1 note. One sonnet worker does this story and 67c576 in one PR on `feature/triage-m2b/reopen-cap-and-gap-test`. Line numbers are as on `dev` at 832c616.

**R1. Reopen-failure log cap: make the 60 s window sliding** (`crates/lanmixer/src/reopen_log.rs`, `ReopenLog::failed`). Decision: the code changes, and the sentence "at most 5 such lines in any 60 s window" stays as it is in SPEC §6.1 (line 4136), §6.2 (line 4294), the B.1 row (line 5053), `server/runtime.rs:51-53` and `client/supervisor.rs:56-58`.

* The fault on `dev`: a window begins at a logged line and keeps its count until a later line replaces it, so a window with 4 lines lets a 5th line through at or after its end, and that line begins a new window of 5. Probe: "a" at 0 s (logged), "a" every 1 s to 56 s (not logged), then alternating messages every 1 s from 57 s: `dev` logs 57, 58, 59, 60, 61, 62, 63 and 64 s, which is 8 lines in 8 s. (8 is the most: 3 at the end of one window and 5 at the start of the next. A window that already has 5 lines blocks until the once-a-minute line.)
* The new rule. A failed attempt at `now` is logged when
  * no failure line was logged yet, or the last one is 60 s or more before `now` (the once-a-minute line, unchanged), or
  * its message differs from the previous attempt's and fewer than `REOPEN_LOG_BURST` (5) lines were logged less than `REOPEN_LOG_INTERVAL` (60 s) before `now`. A line exactly 60 s old does not count.
  
  So any half-open span `[t, t + 60 s)` holds at most 5 failure lines. The once-a-minute line needs no exception: when it is due, no line is inside the last 60 s.
* Implementation: replace `window_began` and `window_lines` (and `last_line`, if the history covers it) with the times of the last `REOPEN_LOG_BURST` logged lines in a fixed array (no heap). The message-changed test passes when the oldest of those five is absent or `>= REOPEN_LOG_INTERVAL` before `now`. The return value (attempts since the last logged line), `reopened`, the callers and the log texts do not change.
* Docs in `reopen_log.rs` must state the new rule: the module doc (lines 1-6), `REOPEN_LOG_INTERVAL` (10-13), `REOPEN_LOG_BURST` (15-20: drop "a window begins at a logged line ..."), the struct fields and the `failed` doc (112-117, 128-129). In SPEC, B.1 and the two module docs, read each sentence against the new code and leave it if it is true; re-flow the two ragged short lines PR #166 left at SPEC 4136 and 4294.
* Tests in `reopen_log::tests` (no clock, as now):
  * New `cap_holds_across_a_window_boundary`, the probe above: "a" at 0 s gives `Some(1)`; "a" at 1..=56 s gives `None`; alternating messages at 57..=121 s are logged at exactly 57, 58, 59, 60, 61, 117, 118, 119, 120, 121 s, and the line at 117 s returns `Some(56)`. Run it against the unchanged `failed` first and record the lines it logs (expected 57..=64 s): that is the reproduction.
  * New `no_60_s_span_holds_more_than_the_burst`: attempts every 1 s for 600 s under several message patterns (alternating; a change every k attempts for k in 2..=7; the probe's 57 s of repeats then alternating, with the repeat length swept over 50..=64 s); for every run, each 6 consecutive logged times span at least 60 s, and no two consecutive logged times are more than 60 s apart.
  * Rewrite `alternating_reopen_failures_are_capped` for the sliding rule: lines at 1..=5 s; `None` at 6..=60 s; `Some(56)` at 61 s; `Some(1)` at 62..=65 s; `None` at 66..=120 s; a line at 121 s; `reopened` then reports every failed attempt.
  * `a_capped_window_still_logs_once_a_minute` and `reopen_failures_log_on_change_and_once_a_minute` must pass unchanged.
* Mutants, each applied alone, with the failing test named in the handoff note:
  * M1: the cap's age test `>=` becomes `>` (a line exactly 60 s old still counts). Must fail `alternating_reopen_failures_are_capped` at 61 s.
  * M2: the cap compares against the 4th most recent line (cap of 4). Must fail at the 5th line.
  * M3: the cap compares against a 6th most recent line (cap of 6). Must fail at 6 s and fail `no_60_s_span_holds_more_than_the_burst`.
  * M4: when the oldest of the five is 60 s old, the whole history is cleared (an expired window counts as empty). Must fail `cap_holds_across_a_window_boundary` or `no_60_s_span_holds_more_than_the_burst`; say which.

**R2. `driver_priority` docs** (`crates/lanmixer-audio/src/mock.rs:460-464`, `mock/engine.rs:849-852`, and `mock.rs:28-29` if it says the same). `start` waits at most `PRIORITY_REPORT_WAIT` (2 s) for the driver thread's report and succeeds either way; the thread stores its outcome whenever it gets there (`engine.rs:906`), so a late report still lands. Say: `None` before `start`, without `elevate`, with virtual pacing, and until the driver thread reports (`start` waits at most 2 s for that, so a slow thread's outcome can appear after `start` has returned). Docs only.

**R3. `capture_priority` on a session with no capture: keep** (decision; no behaviour change). `ClientStats::capture_priority` holds the outcome of the capture started last and is not cleared when the capture is lost, so a `session started` line with `sender_priority=none (no capture)` still shows the previous capture's `capture_priority`. Say so in one clause in each of: the field doc (`client/mod.rs:131-135`), the `session.rs` module doc step 3 (lines 17-19) and SPEC §6.5 (line 4396).

**R4. SPEC line wraps and two pasted story titles** (`docs/SPEC.md`).

* Re-wrap to 80 columns: §3.1 `mix format` bullet (line 322), §5.1 (line 1191), §6.2 (lines 4336-4337).
* §4.D lines 1109-1110 carry story titles pasted from `skald show` output (`` `1655a2 (Network thread priority ...)` `` and `` `3ad29e (Verify DSCP EF marking ...)` ``). Restore the bare ids `` `1655a2` `` and `` `3ad29e` `` as everywhere else in SPEC, then re-wrap.
* Also re-wrap the `session.rs` module doc line 19 (over 100 columns).
* No wording change in any of these beyond R3's clause.

**R5. `session ended before start` has no automated test.** Not in this story: filed as its own backlog story (see the Gate 1 note for the id).

## Acceptance

- [x] R1: `ReopenLog::failed` enforces the sliding rule; `cargo test -p lanmixer --lib reopen_log` passes with `cap_holds_across_a_window_boundary`, `no_60_s_span_holds_more_than_the_burst`, the rewritten `alternating_reopen_failures_are_capped` and the two unchanged tests
- [x] R1: the handoff note records what `cap_holds_across_a_window_boundary` logged against the unchanged code (expected 57..=64 s) and, for each of M1 to M4, the test that failed
- [x] R1: `reopen_log.rs` docs state the sliding rule; `grep -n "window_began\|window_lines\|begins at a logged line" crates/lanmixer/src/reopen_log.rs` prints nothing; SPEC §6.1, §6.2, B.1, `server/runtime.rs` and `client/supervisor.rs` still say "at most 5 such lines in any 60 s window"
- [x] R2: both `driver_priority` docs say `None` until the driver thread reports, with the 2 s wait of `start` named as a wait and not as a deadline
- [x] R3: the kept behaviour is stated in the `capture_priority` field doc, the `session.rs` module doc and SPEC §6.5; no code change in `session.rs` or `supervisor.rs` for it
- [x] R4: `git diff dev -- docs/SPEC.md | grep '^+' | awk 'length($0) > 81 && $0 !~ /^\+\|/'` prints nothing; SPEC lines 322, 1109-1110, 1191 and 4336-4337 are at most 80 columns; `grep -n "1655a2 (\|3ad29e (" docs/SPEC.md` prints nothing
- [x] `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` pass on A; CI green

## [fable] 2026-12-13 00:23 UTC · decision
Gate 1 verdict: APPROVED with the requirements rewritten. Stays on 0.2.1. One sonnet worker, same PR as 67c576.

Decisions:
1. Reopen log cap: make the window sliding; do not reword. The sentence "at most 5 such lines in any 60 s window" is in SPEC §6.1, §6.2, B.1 and two module docs, and it is the simpler rule to state and to read in a log. The other choice would put "a window begins at a logged line, up to 8 lines across a boundary" in five places. The change is confined to `ReopenLog::failed`, which is clockless and unit-tested, and it only decides whether a WARN line is written, so it is not a risky behaviour change and does not need its own story. Under alternating messages both rules log 5 lines a minute; the new one has no 8-line burst.
2. I checked the probe against the code: with "a" at 0 s, repeats to 56 s and alternating messages from 57 s, `dev` logs 57 to 64 s (8 lines). 8 is the most, because a window that already holds 5 lines blocks until the once-a-minute line. The story text's "up to 8" is right.
3. The cap counts lines less than 60 s old, so the bound is on half-open spans `[t, t + 60 s)`. This matches the once-a-minute rule, which logs at exactly 60 s.
4. Boundary test `cap_holds_across_a_window_boundary` plus a span sweep; mutants M1 to M4 are named in the requirements. The run against the unchanged code is the reproduction.
5. Item 3 (`capture_priority` on a session with no capture): keep. The value is "the capture started last" by SPEC, `sender_priority=none (no capture)` on the same line already says there is no capture, and only the mock capture has an outcome at all. Clearing it on loss would add a write on the fault path and change SPEC for no user. The kept behaviour gets one clause in three docs.
6. SPEC §4.D lines 1109-1110 are over 80 columns because PR #166 pasted story titles from `skald show` output into the id backticks. They go back to bare ids.
7. Item 5 (no test for `session ended before start`) is split off as backlog story 3956a7, with no release tag: it needs a seam and nothing is wrong with the path.

No questions for the human.

## [sonnet-worker] 2026-12-13 00:30 UTC · handoff
Files: `crates/lanmixer/src/reopen_log.rs` (sliding rule: `lines: [Option<Instant>; 5]` replaces `last_line`, `window_began`, `window_lines`; docs rewritten), `docs/SPEC.md` (re-flow of §6.1/§6.2 lines, §3.1 mix format, §4.D bare ids, §5.1, §6.2 default guard, §6.5 capture_priority clause), `mock.rs` and `mock/engine.rs` (`driver_priority` docs), `client/mod.rs` and `client/session.rs` (capture_priority clause, session.rs line re-flowed). No code change in session.rs or supervisor.rs.

Tests: new `cap_holds_across_a_window_boundary`, `no_60_s_span_holds_more_than_the_burst` (alternating; change every 2..=7; repeats 50..=64 s then alternating); `alternating_reopen_failures_are_capped` rewritten per the story; the other two unchanged. `cargo test -p lanmixer --lib reopen_log`: 5 passed. fmt, clippy -D warnings, doc -D warnings clean.

Reproduction (probe against the unchanged `failed`): logged at [57, 58, 59, 60, 61, 62, 63, 64] s, 8 lines in 8 s; the test failed on that. With the new code: [57, 58, 59, 60, 61, 117, 118, 119, 120, 121].

Mutants (each alone):
* M1 (cap age test `>=` to `>`): fails `alternating_reopen_failures_are_capped` (None instead of Some(56) at 61 s) and `cap_holds_across_a_window_boundary` (117 s not logged).
* M2 (cap of 4): fails `alternating_reopen_failures_are_capped` (no line at 5 s), `a_capped_window_still_logs_once_a_minute` and `cap_holds_across_a_window_boundary` (57 instead of 56 attempts).
* M3 (cap of 6, history of 6): fails `alternating_reopen_failures_are_capped` (logged at 6 s), `cap_holds_across_a_window_boundary` and `no_60_s_span_holds_more_than_the_burst` (6 lines in [0..5]).
* M4 (history cleared when the oldest of the five is expired): fails both `cap_holds_across_a_window_boundary` (logs 57..=65 s, then 121) and `no_60_s_span_holds_more_than_the_burst` (50 s of repeats case: 6 lines in [51, 52, 53, 54, 60, 61]).

Unmet: the "pass on A; CI green" part of the last acceptance item (full workspace test run is below in the 67c576 handoff; CI needs the push).

## [orchestrator] 2026-12-13 02:25 UTC · review
Gate 2 (Fable, PR #170): APPROVE by reading (machine A was busy with c59652's measurement). The reviewer checked the sliding cap against SPEC 6.1, 6.2, B.1 and the docs, and found attempt_wait behaviour-identical. M4 ruling: accept the bound that scales with NOTIFY_REOPEN_GAP; the server test bounds the constant. CI green on a3aeaf5, all 10 checks. Nits: finding 1 (the CALL_RECORD_SLACK doc names the accepted preemption risk) and finding 3 (the duplicate heading in 3956a7) are fixed in the closing commit. Not done: the optional NOTIFY_REOPEN_GAP literal pin and two ragged SPEC wraps.
