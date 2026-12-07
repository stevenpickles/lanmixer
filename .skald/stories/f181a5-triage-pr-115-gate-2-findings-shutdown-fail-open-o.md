---
title: "Triage: PR #115 Gate 2 findings (shutdown fail-open, on_clock test, credited residual, event count)"
status: "done"
rank: 170
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: ["d2a788"]
assignee: "agent"
created_at: "2026-12-07T06:51:25Z"
updated_at: "2026-12-07T09:07:16Z"
---
## Requirements

Non-blocking Gate 2 findings on PR #115 (story 326842) and one from PR #116 (story 9a5119). Test code only: `crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/skeleton.rs`. No server code, no SPEC change (SPEC does not state the shutdown allowance or the `STALLS` line; checked at Gate 1), no timing constant changes (`STALL`, `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP`, `NAP` stay).

**Order.** Blocked by d2a788, which renames `ShutdownWatch` to `MonitorWatch` and adds `sleeps` and `slept` to `Overshoots` in the same file. Start from `dev` after d2a788 is merged and use its names (build hand-made records with `..Overshoots::default()`). 495628 will also edit `check_shutdown` and `stop_server` (it adds a phase record to the messages); it is blocked by d2a788 too. This story is the small one and should merge first; whichever comes second merges `dev` and keeps both changes. Keep the edits inside `check_shutdown` as small as item 1 needs.

Line numbers below are `dev` at ad25531.

1. **`check_shutdown` fails closed (mod.rs 287-291).** Today a record with `start: None` maps `returned` to `Duration::MAX`, so every overshoot of 20 ms or more is credited, and no test drives the `Instant` conversion.
   * Split the decision from the output: a pure function (suggested `shutdown_verdict(took: Duration, returned: Instant, during: &Overshoots) -> Result<Option<String>, String>`: `Ok(None)` under `SHUTDOWN_BOUND`, `Ok(Some(line))` when the allowance was used, `Err(message)` over the limit). `check_shutdown` keeps its signature and does the printing (`SHUTDOWN ALLOWANCE`, the `::warning` under GitHub Actions) and the panic. The split is needed because a test that calls `check_shutdown` on a passing over-1-s case would write a real `::warning` into the CI log.
   * A record without a start is an error: the verdict is `Err` naming the missing start, whatever `took` is. `Overshoots::start` stays `Option` (the hand-made records of `shutdown_limit_needs_a_stall` use `None` with `shutdown_limit`, which takes the time on the record's clock and is not affected).
   * Tests in `server_runtime.rs`, beside `shutdown_limit_needs_a_stall`:
     * `monitor_record_has_a_start`: `common::overshoots` (stop flag already set) and `MonitorWatch::start().stop()` both return `start: Some(_)`.
     * `shutdown_verdict_uses_the_record_clock`: a record with `start: Some(s)` and one overshoot of 300 ms ending 3400 ms into the record. `took` 1200 ms with `returned = s + 3000 ms` is `Err` (the sleep began after the return); with `returned = s + 3350 ms` it is `Ok(Some(_))` (limit 1252 ms under item 3's rule); `took` 900 ms is `Ok(None)`; the same record with `start: None` is `Err` for `took` 900 ms and 1200 ms.
2. **`Overshoots::on_clock` (mod.rs 126-134) has no unit test.** Add `on_clock_shifts_by_the_record_start` in `server_runtime.rs`: with an origin `o`, record A `start: Some(o)` with one entry (end 1000 ms, length 25 ms) and record B `start: Some(o + 500 ms)` with one entry (end 490 ms, length 22 ms). `stall_events` of the raw `breaking` lists is 2; of `a.on_clock(o)` and `b.on_clock(o)` it is 1, and `b.on_clock(o)` is `[(990 ms, 22 ms)]`. Also the converse (entries that overlap raw and not after the shift: 2 events), a record with `start: None` (unshifted), and an origin after the start (shift 0, as the doc comment's precondition says).
3. **`credited` (mod.rs 219-225) credits a whole overshoot whose sleep began before `returned`, even when the stall fell after it.** Fix it (decision D1): for an entry `(at, over)` with `over >= STALL`, the credit is `min(over, returned - begin)` with `begin = at - (over + NAP)` (saturating; 0 when `begin >= returned`, and such an entry is not counted in the "credited" count of the message). The stall can lie anywhere in the sleep, so the part of the sleep before the return is the most that can have been before it. `shutdown_limit`, the printed count, sum and worst of `check_shutdown`, and the doc comments of `credited`, `shutdown_limit` and `check_shutdown` follow (they now say "the part before the call returned"). Update `shutdown_limit_needs_a_stall`: the `late` record gives 1030 ms at `returned` 3000 and 3097 ms, 1031 ms at 3099 ms, 1132 ms at 3200 ms, 1330 ms at 3400 ms and later; every other row is unchanged (their overshoots end before the return). The comment in `skeleton.rs` 1338-1339 ("only the overshoots whose sleep began before `shutdown` returned count") is reworded to match.
4. **The `STALLS tone` line carries the counts.** `stalls_line` and `print_stalls` (mod.rs 417-450) take one more optional argument with the tone test's counts; with it the line ends `; <E> stall events, <G> gaps, <B> underruns` (E = `stall_events`, G = `gaps.len()`, B = `breaks`, the three numbers of the gap-count assertion in `tone_session`, `server_runtime.rs` about 770-790). `tone_session` prints the line once, after the gaps are known and before the two gap assertions (today it prints at line 667, before `stop_server` and the WAV read; a panic before the new place leaves the details in the captured output, which libtest prints for a failed test). The `skeleton.rs` callers pass `None` and their lines do not change. Update the doc comment of `stalls_line` and the "one `STALLS` line per attempt" comments if their wording changes. Add `stalls_line_carries_the_tone_counts` (the exact text with and without the counts).
5. **Counter deltas use wrapping subtraction (PR #116 Gate 2).** `skeleton.rs` 980-982 computes `q.underrun - p.underrun`, `q.rebuffers - p.rebuffers` and `q.render_faults - p.render_faults` with plain `-`; SPEC §5.12 says differences of published counters use wrapping subtraction. Use `wrapping_sub`. Grep `crates/lanmixer/tests` for other plain differences of two published counter samples and change those too; list what was found in the handoff.

Runs: machine A only, agent-run, no human step, no machine C. The two test binaries are timing tests: before running them, check that no other timing or CPU-heavy run is active on A (the orchestrator confirms the slot). No load runs are needed.

## Acceptance

- [x] `monitor_record_has_a_start` and `shutdown_verdict_uses_the_record_clock` exist and pass; with the old `Duration::MAX` mapping restored by a temporary patch, `shutdown_verdict_uses_the_record_clock` fails (failure text in the handoff, patch not committed)
- [x] A record with `start: None` makes the shutdown verdict an error for any `took`; `check_shutdown` and `stop_server` keep their signatures
- [x] `on_clock_shifts_by_the_record_start` exists and passes; with the shift forced to zero by a temporary patch it fails (failure text in the handoff)
- [x] `credited` credits `min(over, returned - begin)`; `shutdown_limit_needs_a_stall` asserts 1030, 1030, 1031, 1132 and 1330 ms for the `late` record at 3000, 3097, 3099, 3200 and 3400 ms, and its other rows are unchanged
- [x] `stalls_line_carries_the_tone_counts` passes, and a passing `cargo test --locked -p lanmixer --test server_runtime` shows one `STALLS tone:` line ending in `N stall events, N gaps, N underruns` (line pasted in the handoff); the `STALLS` lines of `skeleton` are unchanged
- [x] `skeleton.rs` counter deltas use `wrapping_sub`; no plain `-` between two published counter samples is left in `crates/lanmixer/tests` (grep result in the handoff)
- [x] The diff touches only `crates/lanmixer/tests/` and `.skald/`; no timing constant changed
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A; CI green

## [agent] 2026-12-07 07:05 UTC
From Gate 2 of PR #116 (9a5119): `crates/lanmixer/tests/skeleton.rs` about lines 980-982 computes deltas of published counters with plain `-`; SPEC §5.12 says differences use wrapping subtraction. Switch to `wrapping_sub` in this story, since it touches the same test code.

## [fable] 2026-12-07 08:21 UTC · decision
Gate 1 verdict: APPROVE with the requirements rewritten (dev at ad25531). One PR, no split. Sonnet is right: test utilities, fully specified.

Decisions:
* D1 (item 3): fix, not document. The credit of an overshoot is the part of its sleep before the call returned, at most the overshoot: `min(over, returned - (at - over - NAP))`. Cheap, and it closes the case that matters: `stop_server` stops the monitor only after its in-flight sleep ends, so a stall that begins just after `shutdown` returns was credited whole (up to the 500 ms cap).
* D2 (item 1): `Overshoots::start` stays `Option` (hand-made records are used with `shutdown_limit`, `count_sum` and `summary`); `check_shutdown` fails on a record without a start instead of crediting everything. The decision is split into a pure verdict function so the `Instant` path can be tested without writing a real `::warning` line into CI logs.
* D3 (item 4): one line, printed after the gaps are known (it moves below `stop_server` and the WAV read in `tone_session`). On a panic before that point the line is missing; the captured output of the failed test has the full lists. No script greps `STALLS` (checked `.github`, `docs`, `crates`).
* D4: no SPEC change. SPEC does not state the allowance or the `STALLS` line; §5.12 already requires wrapping differences (item 5 makes the test follow it).
* D5 (order): blocked_by d2a788 (renames `ShutdownWatch`, adds `Overshoots` fields; in progress). 495628 also edits `check_shutdown`/`stop_server` and is itself blocked by d2a788; no blocker is set between the two because 495628's Gate 1 lives on its own branch. Recommended order: d2a788, f181a5, 495628.

No question for the human.

## [sonnet-worker] 2026-12-07 08:54 UTC · handoff
Files: crates/lanmixer/tests/common/mod.rs, server_runtime.rs, skeleton.rs (tests only; no timing constant changed).
Done: shutdown_verdict (pure; Err for a record without start, any took); check_shutdown/stop_server keep signatures. credited = min(over, returned - begin), begin = at - (over+NAP) saturating, skipped when begin >= returned; docs follow; skeleton.rs comment reworded. shutdown_limit_needs_a_stall late record: 1030 at 3000/3097, 1031 at 3099, 1132 at 3200, 1330 at 3400 (and 5000). New ToneCounts struct; stalls_line/print_stalls take Option<ToneCounts>; tone_session prints once after the gaps are known; skeleton callers pass None. skeleton.rs counter deltas use wrapping_sub.
Tests added (server_runtime.rs): monitor_record_has_a_start, shutdown_verdict_uses_the_record_clock, on_clock_shifts_by_the_record_start, stalls_line_carries_the_tone_counts.
Mutations (not committed): start None mapped to a far-past origin (credit everything) -> shutdown_verdict_uses_the_record_clock panics "a record without a start is an error: None"; on_clock shift * 0 -> on_clock_shifts_by_the_record_start fails left [(490ms, 22ms)] right [(990ms, 22ms)].
STALLS line: STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 1.0 ms; sender 0 >= 10ms, 0 >= 20ms, worst 0.9 ms; WAV driver worst wake 2.0 ms, worst write 0.2 ms; 0 stall events, 0 gaps, 0 underruns
Counter-delta grep of crates/lanmixer/tests: only skeleton.rs 980-982 were published counter differences (fixed); other plain differences are at_ns timestamps (server_runtime 372, skeleton 352, 901) and float ppm values, left alone.
Results on A: fmt, clippy -D warnings, doc -D warnings, cargo test --workspace all pass (server_runtime 27 passed); no timing flake seen. CI not yet run (not pushed).

## [fable] 2026-12-07 08:59 UTC · review
Gate 2 (Fable, fresh reviewer), PR #122: APPROVE on the diff, no blocking findings. No rule is looser than on dev: each credit is at most the old one, a record without a start is now an error, and no timing constant changed. The new tests fail on the bugs they name (checked by reading). Nothing outside `crates/lanmixer/tests` greps `STALLS`; the suffix keeps `STALLS tone:` prefix matches working, and the skeleton callers' lines are unchanged. Local: fmt clean; debug server_runtime 27 passed. Findings fixed by the orchestrator: (1) a lost `\` continuation in the "no start" message (literal run of spaces); (2) the comments now say only an attempt that reaches the gap checks prints a STALLS line; (3) `shutdown_verdict_uses_the_record_clock` now pins the partial credit (1260 ms fails with "limit 1.252s"). Not acted on: (4) the printed word "underruns" counts breaks (underruns plus rebuffers), as the field doc says.

CI on the first push (run 47784957975): `check (ubuntu-latest)` failed on `raw_socket_session_writes_the_tone_to_the_wav`, shutdown 1.107 s with no overshoot of 10 ms or more (worst 68 µs). Not caused by this PR (with no overshoot the limit is 1 s on dev too); recorded on 495628.

## [agent] 2026-12-07 09:07 UTC
Item 8: CI run 47785474740 on 1b6daac green on all 10 checks. STALLS tone lines:
check (ubuntu-latest): STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 4.6 ms; sender 0 >= 10ms, 0 >= 20ms, worst 5.8 ms; WAV driver worst wake 6.2 ms, worst write 0.1 ms; 0 stall events, 0 gaps, 0 underruns
check (windows-latest): STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 0.8 ms; sender 0 >= 10ms, 0 >= 20ms, worst 0.7 ms; WAV driver worst wake 1.0 ms, worst write 81.0 ms; 0 stall events, 0 gaps, 0 underruns
