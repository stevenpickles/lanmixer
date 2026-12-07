---
title: "Tests: busy-host evidence rules (shutdown allowance, gap count, retry evidence per kind incl. WAV driver at 100 ms)"
status: "done"
rank: 130
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-07T05:18:46Z"
updated_at: "2026-12-07T06:51:43Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-07) against dev at 8277d17 (PR #114,
e00bda merged). This story now also carries ca92a3 (WAV driver evidence
at 100 ms), which is closed as merged into it: both change the same
rules in the same three files, so one worker delivers them in one PR.
Source: the PR #114 Gate 2 non-blocking findings 1 to 4 and ca92a3
(8e80f2 Gate 2 finding 4).

Tests only. Files: `crates/lanmixer/tests/common/mod.rs`,
`crates/lanmixer/tests/server_runtime.rs`,
`crates/lanmixer/tests/skeleton.rs`, `.skald/`, and `CONTRIBUTING.md`
only where its skeleton text states a bound or becomes wrong. No change
under `crates/*/src`. SPEC: no section states these test bounds (§3.6
describes the driver record without a number), so no SPEC change is
expected; check with a search and say so in the handoff.

### Principle (unchanged)

No limit grows and no retry is granted on a host where the test did not
measure a stall of the chosen size. Each size below is tied to a SPEC
number or to the measurements; none is chosen to make a loaded run pass.

### Measurements this is based on

Six loaded runs of the tone test on A (32 busy loops, debug, logs in the
e00bda Gate 2 scratch directory `e00bda-g2-loaded`; values in ms):

| Run | Monitor ≥ 10 (count, sum) | Monitor ≥ 20 | Monitor worst | Sender ≥ 10 | Sender ≥ 20 | Sender worst | Driver wake worst | Driver write worst | Gaps / underruns |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| 1 | 612, 7.3 s | 0 | 19.4 | 691 | 1 | 22.4 | 16.8 | 14.6 | 6 / 6 |
| 2 | 1700, 20.6 s | 2 | 21.4 | 1669 | 2 | 20.9 | 21.0 | 14.2 | 5 / 5 |
| 3 | 365, 4.1 s | 0 | 15.3 | 1555 | 1 | 22.0 | 17.0 | 14.3 | 10 / 10 |
| 4 | 558, 6.4 s | 0 | 17.6 | 988 | 2 | 27.4 | 20.6 | 11.5 | 5 / 5 |
| 5 | 657, 7.4 s | 1 | 22.4 | 1307 | 0 | 17.2 | 29.0 | 15.6 | 12 / 12 |
| 6 | 467, 5.1 s | 0 | 15.4 | 1140 | 1 | 20.3 | 16.2 | 14.8 | 22 / 22 |

Each run is about 41 s of tone. Read from it:

* Monitor overshoots of 10 to 15 ms are a per-sleep delay of the loaded
  host (10 to 50 % of the wall time when summed), not discrete stalls.
  Only 3 overshoots in six runs reach 20 ms, the worst 22.4 ms.
* No sender pause reaches 30 ms; 5 of 6 runs have one of 20 ms or more.
* No driver wake overshoot or file write reaches 30 ms; 3 of 6 runs have
  a wake overshoot of 20 ms or more.
* In every run each gap is 10 ms and the number of gaps equals the
  number of counted underruns: the stall and pause terms of the gap
  count were needed by none of them.
* Idle A: one 21.2 ms WAV driver file write within 90 s (e00bda
  negative check 3). Under disk load (8e80f2 acceptance 7): 5 of 40
  attempts had a file write of 20 ms or more and none missed its gate.
* The pause that the sender kind exists for was 930 ms (e00bda); the
  baseline gap failures were 600 and 1180 ms.

### A. Shutdown allowance (`common/mod.rs`)

Today: `shutdown_limit` = 1 s + the sum of the 2 ms monitor's overshoots
of `BREAKING_STALL` (10 ms) or more during the call. On loaded A that is
proportional to the time waited, so a slow shutdown buys its own
allowance.

New rule: `shutdown_limit` = `SHUTDOWN_BOUND` + min(the sum of the
monitor's overshoots of `STALL` (20 ms) or more during the call,
`SHUTDOWN_ALLOWANCE_CAP`), with `SHUTDOWN_ALLOWANCE_CAP` = 500 ms.

* Why 20 ms: a stop sequence is a handful of waits (the 200 ms release
  wait, the network join polled at 1 ms, the timer join, the WAV
  finalize), about 0.3 s in all. A per-sleep delay of 10 to 15 ms makes
  each of them that much late once; it cannot add up to the 0.7 s of
  margin that the 1 s bound already has. Only a discrete stall can, and
  the monitor shows those as overshoots of 20 ms or more (3 in 246 s on
  loaded A).
* Why a cap: without one, a host whose sleeps are all 20 ms late would
  make the allowance proportional again. With 500 ms the limit is never
  above 1.5 s, so a shutdown of 2 s fails on every host. The cap only
  lowers a limit.
* Count only overshoots of the call: the monitor of
  `client_reconnects_after_a_server_restart_on_the_same_port` also runs
  through the second `Server::start` (Gate 2 finding 4). Credit only
  overshoots whose sleep began before `shutdown` returned (the monitor
  records when each ended and how long it was; the re-bind stays the
  statement right after `shutdown`).
* A shutdown that took `SHUTDOWN_BOUND` or more and passes writes one
  line with `writeln!(std::io::stderr(), ..)` (not captured by libtest,
  like `RETRY`): the time taken, the limit, the number and sum of the
  credited overshoots and the worst. With `GITHUB_ACTIONS` set, also a
  `::warning title=shutdown allowance::` line, as `two_clients` does for
  a retry.
* The failure message gives, besides the above, the count and sum of the
  overshoots of 10 ms or more, so a failure under a per-sleep delay is
  recognisable.
* `BREAKING_STALL` stays as the size that the monitor and the sender
  record and print. It no longer feeds any limit; say so in its doc
  comment and remove `breaking_sum` or rename it for the message.

### B. Gap count of the tone test (`server_runtime.rs`, `tone_session`)

Today: `gaps.len() <= breaks + stalls + pauses`, with `stalls` and
`pauses` the counts of 10 ms or more (977 to 3369 per loaded run against
5 to 22 gaps), and one host stall counted in both.

New rule: `gaps.len() <= breaks + events`, where `events` is the number
of distinct stall events of `STALL` (20 ms) or more: the monitor's
overshoots and the sender's pauses of that size, with intervals that
overlap in time counted once. A pure function in `common/mod.rs` takes
the two interval lists on one clock and returns the count.

* Why: a silence that telemetry does not count needs the stream's
  timeline to end, which takes 50 ms without audio (SPEC §5.5.2, debt
  above 50 ms). 20 ms is below that, so no cause is lost at the edge of
  the measurement, and on loaded A it gives 0 to 4 events per run where
  every gap was already a counted underrun.
* The sender must return its pauses as intervals (it prints them as
  text today); the monitor already has them.
* `tone_gap_limit` (the gap length) is unchanged.

### C. Retry evidence (`common::host_stall_or_sender`, both files)

One bound per kind, each a named constant with a doc comment that gives
its reason:

| Kind | Bound | Reason |
| :-- | :-- | :-- |
| 2 ms monitor | `STALL` = 20 ms (unchanged) | The rule of 9e8f77: a host-wide stall hits the clients, the senders and the server together. Not part of either finding; on loaded A it is present in 2 of 6 runs. |
| Tone sender pause | `SENDER_STALL` = 50 ms (was 20 ms) | SPEC §5.5.2: only 50 ms without audio ends the timeline and restarts the stream through Priming. A shorter pause costs at most one counted underrun, as any of the 5 to 22 underruns of a loaded run that still opened its gate. Loaded A: worst 27.4 ms, so the 20 ms bound was met in 5 of 6 runs by pauses that explain nothing. |
| WAV driver sleep overrun or file write | `DRIVER_STALL` = 100 ms (was 20 ms), if the premise run below holds | SPEC §5.6.2: a render interval below the render gap (100 ms, `RENDER_GAP_NS`) changes nothing in the server. Idle A reaches 21.2 ms, loaded A 29.0 ms, disk-loaded A had 5 of 40 attempts at 20 ms or more with no missed gate. |

The render callback is still never evidence. `Evidence::Monitor` of the
recover test is unchanged.

**Premise run for the driver bound, before the change** (from ca92a3):
a temporary, uncommitted variant of `two_clients_mix_to_the_wav` with
`Stalls { len: 90 ms, every: Some(10 s), gate_within: None }` (the WAV
driver stalled for 90 ms every 10 s from 15 s after both slots stream).
Release, on an idle A, 5 runs. The premise holds if all 5 open the gate
within 40 s with every check passing and no `RETRY` line.

* If it holds: `DRIVER_STALL` = 100 ms as in the table.
* If it does not: the driver kind stays at `STALL`, sections A, B, D and
  the sender bound are still delivered, the runs are recorded, and a
  clock story is filed with the numbers (a render delay below the gap
  bound costs the gate). The gate-never-opens and retry-test acceptance
  items then apply with the driver kind at 20 ms and say so.

Messages: the "no host stall of {STALL:?} or more" panics of both files
name the three bounds instead of one.

### D. One summary line per attempt (CI visibility)

Passing output is captured in the `check` job, so nothing shows whether
CI runners have overshoots of 10 ms or more. Each attempt of the tone
test and of the two-client tests writes one uncaptured line
(`writeln!(std::io::stderr(), ..)`) that starts with `STALLS <attempt
name>:` and gives: the monitor's count of overshoots of 10 ms or more,
its count of 20 ms or more and its worst; for the tone test the same
three numbers of the sender; and the driver's worst wake overshoot and
file write. One line, no list of events (the lists stay in the captured
output).

### E. Tests and docs

* `shutdown_limit_needs_a_stall`: no overshoot gives 1 s; overshoots of
  19 ms (any number) add nothing; 20 ms and 30 ms give 1.05 s; 300 ms and
  500 ms give 1.5 s (the cap); an overshoot whose sleep began after the
  call returned adds nothing.
* A new unit test of the event count (in `server_runtime.rs`, so the
  `skeleton` test counts stay as they are): no event of 20 ms gives 0; 19 ms
  entries are not counted; a monitor overshoot and a sender pause that
  overlap count once; two that do not overlap count twice.
* `host_stall_names_the_sender`: 50 ms is evidence and names the sender,
  49 ms is not; the render callback alone is still `None`.
* `host_stall_evidence_is_never_the_render_callback` (`skeleton.rs`): a
  file write and a wake overshoot of 99 ms are not evidence, 100 ms are;
  the monitor at 19 ms is not, at 20 ms is.
* The module docs of both test files and the doc comments of `STALL`,
  `BREAKING_STALL`, `monitor_stalls`, `shutdown_limit`, `check_shutdown`,
  `host_stall`, `host_stall_or_sender`, `send_tone_with`, `tone_session`
  and the two-client tests state the new rules; no comment still says
  "of `STALL`" for the sender or the driver, or "10 ms" for an allowance.

### Measurement (on A, agent-run, no human step)

Load as in e00bda: 32 busy loops at normal priority, started and stopped
by the script (`e00bda-runs/measure.sh` in the session scratch directory
is the model; copy it, do not depend on it), with a check that none is
left. The load saturates A: no other timing-sensitive run on A during a
loaded batch. Use `--no-fail-fast`, so that `skeleton` runs when
`server_runtime` fails.

1. Premise run (C), release, idle A, 5 runs.
2. Slow shutdown, loaded: a temporary, uncommitted sleep in
   `ServerHandle::stop_and_join` (it runs twice per shutdown, in
   `shutdown` and in `Drop`; e00bda's `neg-a.patch` is the model) sized
   so that an idle shutdown takes 1.9 to 2.1 s. With the new rule,
   `binds_only_bind_ip_and_reports_addresses` fails 3 of 3 under load;
   record each message. For comparison only, the same patch at the
   branch base, 3 loaded runs: record pass or fail.
3. Gate never opens, idle: e00bda's `neg-c.patch` at the unmodified 90 s
   `GATE_DEADLINE`: the tone test fails "no host stall" with no `RETRY`
   line (if the driver bound stayed at 20 ms, record what happened
   instead).
4. After the change: 30 loaded runs and 10 idle runs of `cargo test
   --locked --no-fail-fast -p lanmixer --test skeleton --test
   server_runtime`, tabulated per run: pass or each failing test and
   message, every `RETRY`, `STALLS` and shutdown-allowance line.
5. Release, idle A: `two_clients_retry_after_a_render_stall` 3 runs;
   `two_clients_mix_to_the_wav` and `two_clients_track_opposing_drift`
   10 runs each. For 9d75c4 item 3, say for each retry-test run whether
   "repeated stalls no longer fit" was printed, and copy that to a note
   on 9d75c4.

A loaded failure that the new rules no longer excuse is a result, not a
defect of this story: list it with its records. Do not widen a bound to
remove it. 495628 (lost network wake, no stall seen) and d2a788 (idle
loop period) stay separate stories.

### Out of scope

* Any change under `crates/*/src`, to the clock, the mock driver or SPEC
  section 5.
* `GATE_PAIRS`, `GATE_DEADLINE`, `SETTLE`, `tone_gap_limit` and its
  50 ms and 30 ms terms, the 1 s `SHUTDOWN_BOUND`, the monitor's 20 ms,
  the phase, pitch and level limits.
* 9d75c4 item 3's unit test of the early-miss rule in `gate()`, and
  eb7b19 (rate-change settle deadline): see the Gate 1 note for the
  order.

## Acceptance

- [x] Premise run on A (release, idle, 5 runs, 90 ms WAV driver stall every 10 s): a note gives each run's gate time, driver record and `RETRY` lines and says whether the premise holds (all 5 open the gate within 40 s, every check passes, no `RETRY`)
- [x] `shutdown_limit` is 1 s plus the sum of monitor overshoots of `STALL` (20 ms) or more whose sleep began during the call, capped at `SHUTDOWN_ALLOWANCE_CAP` (500 ms); unit test `shutdown_limit_needs_a_stall` covers: none gives 1 s, 19 ms entries add nothing, 20 ms and 30 ms give 1.05 s, 300 ms and 500 ms give 1.5 s, an overshoot after the call adds nothing
- [x] A shutdown of 1 s or more that passes writes an uncaptured line (and a `::warning` under `GITHUB_ACTIONS`) with the time, the limit and the credited overshoots; the failure message also gives the count and sum of overshoots of 10 ms or more
- [x] Slow shutdown (temporary patch, 1.9 to 2.1 s idle) fails `binds_only_bind_ip_and_reports_addresses` on loaded A (32 busy loops) 3 of 3 with the new rule; the three messages and the branch-base comparison (3 loaded runs, pass or fail) are in a note; the patch is not committed
- [x] The gap count check is `gaps <= breaks + events`, events being distinct stalls of 20 ms or more of the monitor and the sender with overlapping ones counted once; a unit test covers 0 events, 19 ms not counted, an overlapping pair counted once and a separate pair counted twice
- [x] Retry evidence: `SENDER_STALL` = 50 ms for the tone sender (`host_stall_names_the_sender`: 49 ms no, 50 ms yes); the monitor stays at 20 ms (19 ms no, 20 ms yes); the render callback is never evidence
- [x] If the premise holds: `DRIVER_STALL` = 100 ms for the driver's sleep overrun and file write, doc comment tied to `RENDER_GAP_NS`; `host_stall_evidence_is_never_the_render_callback` covers 99 ms (no) and 100 ms (yes) for both. If it does not hold: the driver kind stays at 20 ms, the runs are in a note and a clock story is filed
- [x] Gate never opens (e00bda `neg-c.patch`, idle A, unmodified 90 s deadline): the tone test fails with "no host stall" and no `RETRY` line; the message is in a note; the patch is not committed
- [x] Each attempt of the tone test and of the two-client tests writes one uncaptured `STALLS <attempt>:` line (monitor count of 10 ms or more, count of 20 ms or more, worst; the sender's same three for the tone test; driver worst wake and write)
- [x] After the change on A: 10 of 10 idle runs pass, and any `RETRY` or shutdown-allowance line in them is listed with its evidence; 30 loaded runs (`--no-fail-fast`) are tabulated per run, and each failure is listed with its test, message and records (495628 and d2a788 named where they match)
- [x] Release, idle A: `two_clients_retry_after_a_render_stall` passes 3 of 3 with exactly one `RETRY` line that names a WAV driver file write; `two_clients_mix_to_the_wav` and `two_clients_track_opposing_drift` pass 10 of 10 (any `RETRY` line is listed with its evidence); a note on 9d75c4 says whether "repeated stalls no longer fit" was printed in each retry-test run
- [x] Docs in the tests state the new rules (section E); `git diff dev --stat` shows only the three test files, `.skald/` and `CONTRIBUTING.md` if its text had to change; nothing under "Out of scope" changed
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [x] After the PR's CI run (orchestrator, or the worker with `gh` once the PR exists): CI green with the `skeleton` test counts unchanged; the `STALLS` lines of the `check` and `skeleton` jobs on Windows and Ubuntu are copied to a note, which says whether any runner showed a monitor overshoot of 10 ms or more

## [fable] 2026-12-07 05:32 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVE with the body rewritten. Checked against dev at 8277d17 (PR #114 merged) and the six loaded logs of the e00bda Gate 2 (tabulated in the body).

1. **ca92a3 is merged into this story and closed.** Both stories change the retry evidence in `common::host_stall_or_sender` and its tests; ca92a3's negative check (gate never opens, 90 s deadline) only makes sense with this story's sender bound. One worker (Opus), one PR, one `Skald-Story` trailer. ca92a3's premise run, its `DRIVER_STALL` change and its three acceptance runs are items 1, 7, 8 and 11 here.
2. **Shutdown allowance: overshoots of 20 ms or more, capped at 500 ms.** The 10 to 15 ms overshoots on loaded A are a per-sleep delay (365 to 1700 per 41 s, 4 to 21 s summed), and a stop sequence of a few waits cannot collect them: each wait is late once. Only 3 overshoots in 246 s reached 20 ms (worst 22.4 ms), so the allowance on loaded A is about 0 to 41 ms per 41 s instead of up to 0.8 s per second. The cap is there because the 20 ms rule alone is proportional again on a host whose sleeps are all 20 ms late; 500 ms keeps every limit at or below 1.5 s, so a 2 s shutdown fails everywhere. Both parts only lower limits. Rejected: "credit at most the waits the stop sequence has" (the test would have to know the server's stop sequence).
3. **Only overshoots of the call count** (Gate 2 finding 4, not in the old body): the restart test's monitor also covers the second `Server::start`.
4. **Gap count: distinct events of 20 ms or more, overlapping ones once.** In all six loaded runs the gaps equal the counted underruns (5 to 22), so the stall and pause terms were never needed; with the new rule they are 0 to 4 per run instead of 977 to 3369. 20 ms, not 50 ms (the timeline end of SPEC §5.5.2), to keep a margin at the edge of what the two records measure.
5. **Sender evidence for the retry: 50 ms** (was 20 ms). A pause below 50 ms cannot end the timeline (SPEC §5.5.2) and costs at most one counted underrun; loaded runs with 5 to 22 underruns still opened the gate in about 41 s. Worst loaded pause 27.4 ms, so at 20 ms the kind was met in 5 of 6 runs by pauses that explain no miss. The pause it was made for was 930 ms.
6. **Driver evidence: 100 ms, if the premise run holds** (ca92a3 unchanged): tied to the render gap of SPEC §5.6.2. Idle A reaches 21.2 ms, loaded A 29.0 ms. If the premise fails, the driver kind stays at 20 ms, the rest is delivered and a clock story is filed.
7. **Monitor evidence stays at 20 ms.** It is the rule of 9e8f77 and neither finding is about it. On loaded A it is met in 2 of 6 runs. No run so far shows it granting a retry that the host did not cause (no `RETRY` line in 36 loaded runs), so there is no measurement to change it on. The `STALLS` lines will show what CI runners see.
8. **CI visibility:** one uncaptured `STALLS` line per attempt; the CI numbers are read after the PR's run (acceptance 14, for the orchestrator).
9. **A loaded failure that is no longer excused is a result.** The new shutdown rule may fail loaded runs that the 10 ms sum excused. They are listed with their records and not fixed by widening; 495628 and d2a788 stay separate.
10. **Finishable on A alone**, all agent-run: no human step, no need for C. The loaded batches saturate A, so no other timing run on A during them.
11. **Sequencing.**
    - 9d75c4 (backlog): items 1 and 2 are in `crates/lanmixer-dsp` and do not touch these files. Item 3 owes a unit test of the early-miss rule in `skeleton.rs` `gate()` (a pure helper beside `stalls_end_before_the_gate_deadline`) or a run that shows the path. This story does not edit `gate()`, `Stalls` or `stall_fits`, so the only overlap is a possible conflict where tests are added at the end of `skeleton.rs`. Order: this story first; 9d75c4 branches from dev after it merges, or rebases. Acceptance 11 here also reports whether the early-miss line appeared in the three retry-test runs on A, which may settle the "3/3 on A" that 9d75c4 item 3 still owes.
    - eb7b19 (backlog): `client_rate_change_keeps_the_session`, `SETTLE_DEADLINE` and the stop-delay assert, all in the rate-change part of `skeleton.rs`. It uses `stop_server` from `common`, whose signature does not change. No overlap in content; it can run in parallel on its own branch, but its 5 timing runs on A must not coincide with this story's loaded batches. Simplest: after this story.
    - 495628 and d2a788 may add to `server_runtime.rs` later; they should start after this merges, and the new shutdown line helps 495628.
12. **Stale text fixed:** "up to 0.83 s of allowance in a 1 s window" kept as Gate 2's figure in this note only; the body gives the per-run sums from the logs. The title now names the driver bound.

No question for the human.

## [opus-worker] 2026-12-07 06:42 UTC
Premise run for `DRIVER_STALL` = 100 ms (acceptance 1), before the change, on A at 5b611f8: a temporary, uncommitted variant of `two_clients_mix_to_the_wav` with `Stalls { len: 90 ms, every: Some(STALL_EVERY), gate_within: None }` (90 ms WAV driver stall every 10 s from 15 s after both slots stream). Release, idle A, 5 runs (`--ignored --exact two_clients_mix_to_the_wav --nocapture --test-threads=1`).

| Run | Stalls injected before the gate (s after both streamed) | Gate after | Driver record (worst wake, longest callback, longest file write) | Worst monitor overshoot | `RETRY` | Result |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| 1 | 15.0, 26.0 | 33.0 s | 2.2 ms, 0.1 ms, 90.5 ms (28.1 s in) | 2.2 ms | none | pass |
| 2 | 16.0, 26.0 | 34.0 s | 2.6 ms, 0.2 ms, 90.4 ms (18.1 s in) | 2.1 ms | none | pass |
| 3 | 15.0, 26.0 | 33.0 s | 2.2 ms, 0.1 ms, 90.3 ms (17.1 s in) | 1.4 ms | none | pass |
| 4 | 15.0, 25.0 | 33.0 s | 1.2 ms, 0.1 ms, 90.5 ms (17.1 s in) | 1.0 ms | none | pass |
| 5 | 15.0, 26.0 | 34.0 s | 1.6 ms, 0.2 ms, 90.5 ms (28.1 s in) | 1.2 ms | none | pass |

The premise holds: all 5 opened the gate within 40 s (33 to 34 s, the same as an unstalled attempt), every check passed, no `RETRY` line. The 12 gate pairs of each run spanned the second 90 ms stall, so a render delay below the render gap did not even make a pair unclean. `DRIVER_STALL` = 100 ms (`RENDER_GAP_NS`) is used; no clock story is needed. The patch was reverted (tree clean before the change). Logs: session scratch `326842-runs/premise/`.

## [opus-worker] 2026-12-07 06:42 UTC
Measurements on A after the change (commit 911a76e), all agent-run. Load: 32 busy loops (`bash -c 'while :; do :; done'`, normal priority) started and stopped by the script, CPU 100 % with load; after each batch "busy loops left after stop: 0", and the Windows `bash` process count was back to its pre-batch value (5). No other timing run on A during the loaded batches. Logs: session scratch `326842-runs/`.

**Slow shutdown (acceptance 4).** Temporary, uncommitted `std::thread::sleep(1000 ms)` at the top of `ServerHandle::stop_and_join` (runs twice per shutdown). Idle: 2.001 s and 2.001 s (fails, limit 1 s, no overshoot of 10 ms or more). Loaded, new rule, `binds_only_bind_ip_and_reports_addresses` fails 3 of 3:

1. `shutdown took 2.0053054s (limit 1s: 1s plus at most 500ms of monitor overshoots of 20ms or more during the call); 0 monitor overshoots of 20ms or more during the call credited, sum 0ns, worst 0ns; 45 overshoots of 10ms or more, sum 492.7685ms, worst overshoot 14.0289ms: STALL at 27 over 10, ...`
2. `shutdown took 2.0049729s (limit 1s: ...); 0 monitor overshoots of 20ms or more during the call credited, sum 0ns, worst 0ns; 13 overshoots of 10ms or more, sum 144.5836ms, worst overshoot 13.2479ms: ...`
3. `shutdown took 2.010993s (limit 1s: ...); 0 monitor overshoots of 20ms or more during the call credited, sum 0ns, worst 0ns; 43 overshoots of 10ms or more, sum 485.6826ms, worst overshoot 14.0221ms: ...`

Branch base (8277d17) with the same patch, 3 loaded runs, for comparison: fail 3 of 3 as well, with limits 1.2405 s, 1.3497 s and 1.1607 s (1 s plus 240.5, 349.7 and 160.7 ms of 10 ms overshoots, worst 12.3 to 14.9 ms). So at 2 s neither rule passes; the new limit is 1 s exactly where the old one had grown by 0.16 to 0.35 s from the per-sleep delay. The patch was reverted.

**Gate never opens (acceptance 8).** e00bda `neg-c.patch` (`clean_pair` returns false after the first sample), unmodified 90 s `GATE_DEADLINE`, idle A, debug: the tone test fails with no `RETRY` line:
`not steady after 90.009798s, with no host stall (a 2 ms monitor overshoot of 20ms, a tone sender pause of 50ms or a WAV driver sleep overrun or file write of 100ms or more): WAV driver: worst wake-up overshoot 1.6 ms ending 84.0 s in, longest render callback 1.8 ms ending 10.9 s in, longest file write 1.2 ms ending 0.2 s in; worst monitor overshoot 1.5742ms; worst sender pause 1.4743ms`
with `STALLS tone: monitor 0 >= 10ms, 0 >= 20ms, worst 1.6 ms; sender 0 >= 10ms, 0 >= 20ms, worst 1.5 ms; WAV driver worst wake 1.6 ms, worst write 1.2 ms`. The patch was reverted.

**Idle, 10 runs** of `cargo test --locked --no-fail-fast -p lanmixer --test skeleton --test server_runtime` (debug): 10 of 10 pass (23 to 27 s each), no `RETRY` and no `SHUTDOWN ALLOWANCE` line. Every `STALLS tone` line: monitor 0 >= 10 ms, sender 0 >= 10 ms, worst monitor 1.0 to 2.4 ms, driver worst wake up to 2.3 ms, worst write 0.2 ms.

**Loaded, 30 runs**, same command: 30 of 30 pass (48 to 62 s each), no `RETRY` and no `SHUTDOWN ALLOWANCE` line, no failure, so nothing matched 495628 or d2a788 in this batch. `STALLS tone` per run (monitor count >= 10 ms, >= 20 ms, worst; sender the same; driver worst wake, worst write; ms):

| Run | Monitor | Sender | Driver wake, write |
| :-- | :-- | :-- | :-- |
| 1 | 1333, 1, 22.6 | 1608, 1, 21.7 | 26.3, 15.9 |
| 2 | 1134, 0, 18.2 | 1455, 1, 24.2 | 17.3, 13.3 |
| 3 | 686, 0, 18.5 | 730, 0, 17.8 | 16.4, 11.9 |
| 4 | 1268, 0, 18.9 | 561, 0, 18.0 | 18.1, 13.2 |
| 5 | 1436, 0, 18.2 | 1371, 0, 18.2 | 15.9, 13.3 |
| 6 | 1110, 1, 20.2 | 1376, 1, 20.3 | 18.4, 10.3 |
| 7 | 488, 0, 15.7 | 1204, 1, 20.7 | 16.1, 13.2 |
| 8 | 557, 3, 24.9 | 1005, 0, 16.2 | 23.9, 15.4 |
| 9 | 546, 0, 15.8 | 1756, 0, 18.3 | 28.1, 14.3 |
| 10 | 948, 0, 19.5 | 1093, 0, 17.7 | 16.4, 14.8 |
| 11 | 568, 0, 18.0 | 1326, 1, 22.1 | 23.1, 14.5 |
| 12 | 541, 0, 16.5 | 1161, 0, 17.4 | 16.3, 14.1 |
| 13 | 896, 0, 18.0 | 1137, 0, 17.6 | 19.0, 14.3 |
| 14 | 1154, 4, 22.4 | 1276, 7, 23.5 | 15.9, 12.2 |
| 15 | 467, 0, 16.2 | 1869, 0, 18.0 | 17.7, 14.2 |
| 16 | 278, 0, 15.6 | 1042, 0, 16.1 | 18.0, 12.5 |
| 17 | 245, 0, 15.7 | 880, 0, 16.2 | 22.6, 14.3 |
| 18 | 553, 0, 15.9 | 1592, 0, 15.8 | 15.8, 13.7 |
| 19 | 768, 0, 15.7 | 1220, 0, 16.0 | 15.9, 14.3 |
| 20 | 1455, 0, 16.0 | 1799, 0, 17.3 | 16.5, 11.2 |
| 21 | 1291, 0, 17.4 | 1573, 0, 16.6 | 15.5, 17.8 |
| 22 | 696, 3, 23.8 | 1071, 0, 17.1 | 17.3, 9.9 |
| 23 | 978, 0, 16.1 | 911, 0, 15.7 | 21.0, 15.1 |
| 24 | 1095, 2, 25.0 | 1218, 2, 27.6 | 16.4, 13.1 |
| 25 | 1339, 0, 16.0 | 1558, 0, 19.3 | 16.0, 13.3 |
| 26 | 332, 0, 16.1 | 1665, 0, 17.5 | 16.7, 15.4 |
| 27 | 369, 0, 17.6 | 1630, 0, 16.2 | 30.3, 14.9 |
| 28 | 364, 0, 17.2 | 1758, 1, 30.4 | 18.1, 15.0 |
| 29 | 1058, 1, 21.0 | 1272, 1, 21.0 | 18.1, 15.1 |
| 30 | 453, 0, 16.1 | 1244, 0, 16.6 | 16.8, 13.8 |

Read from it: the per-sleep delay is 245 to 1869 overshoots/pauses of 10 ms or more per run; 20 ms or more at most 4 (monitor) and 7 (sender) per run. Worst sender pause 30.4 ms, below `SENDER_STALL` (50 ms); worst driver wake 30.3 ms and worst write 17.8 ms, far below `DRIVER_STALL` (100 ms): under the new bounds none of the 30 loaded runs would have had sender or driver evidence for a retry, and the monitor kind (20 ms) was met in 7 of 30 runs (no run needed a retry). The gap check (`gaps <= breaks + events`) passed in all 30 runs; the per-run gap and event counts are in the captured output only, which a passing run does not print.

**Release, idle A (acceptance 11).** `two_clients_retry_after_a_render_stall` 3 of 3 pass (158 s each), each with exactly one `RETRY` line naming a WAV driver file write: `gate missed after 120.0012247s; render-side stall: a WAV driver file write took 2000.5 ms ending 114.0 s in` (run 1; runs 2 and 3: 120.007 s / 71.0 s in, 120.008 s / 41.0 s in). The retry attempts' `STALLS stall_retry` lines show monitor 0 >= 10 ms and worst write 0.2 to 1.1 ms. "repeated stalls no longer fit" was printed in none of the 3 runs: in each the last stall was injected 110 to 111 s after both slots streamed, and the 120 s gate deadline came before the next was due, so the miss came from the deadline. `two_clients_mix_to_the_wav` 10 of 10 and `two_clients_track_opposing_drift` 10 of 10 pass (35 to 37 s each), no `RETRY` line; their `STALLS` lines all show monitor 0 >= 10 ms, worst monitor 1.9 to 2.8 ms, worst driver write 0.2 to 2.3 ms.

## [opus-worker] 2026-12-07 06:42 UTC · handoff
Handoff (opus-worker). Code commit 911a76e; files changed: `crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/skeleton.rs` (plus `.skald/`). Nothing under `crates/*/src`, no SPEC or CONTRIBUTING change: a search of `docs/SPEC.md` finds no test bound (§3.6 and the 1 s network-join wait at line 1157 are server behaviour), and CONTRIBUTING's skeleton text names the kinds of stall without a number, so it stays correct.

What changed:
* `common`: `SENDER_STALL` = 50 ms (SPEC §5.5.2), `DRIVER_STALL` = `RENDER_GAP_NS` = 100 ms (SPEC §5.6.2; premise held, see the premise note), `STALL` = 20 ms for the monitor; `BREAKING_STALL` documented as feeding no limit, `breaking_sum` removed. `Overshoots` gained `start` (its clock), `count_sum`, `on_clock`; `monitor_stalls` returns the whole `Overshoots`. `stall_events` (pure, two (end, length) lists on one clock, 20 ms or more, overlaps merged). `shutdown_limit(during, returned)` = 1 s + min(sum of overshoots of 20 ms or more whose sleep began before `returned`, `SHUTDOWN_ALLOWANCE_CAP` = 500 ms); `check_shutdown(took, returned, during)` writes an uncaptured `SHUTDOWN ALLOWANCE <test>: ...` line (and `::warning title=shutdown allowance::` under `GITHUB_ACTIONS`) for a passing shutdown of 1 s or more, and its failure message adds the count and sum of 10 ms overshoots. `stalls_line`/`print_stalls` (one uncaptured `STALLS <attempt>:` line), `evidence_bounds` (the three bounds for the "no host stall" panics).
* `server_runtime.rs`: the sender returns its pauses as `Overshoots`; `tone_session` checks `gaps <= breaks + events` and prints `STALLS`; new unit test `stall_events_count_overlaps_once`; `shutdown_limit_needs_a_stall` and `host_stall_names_the_sender` rewritten for the new rules (server_runtime: 22 tests, was 21).
* `skeleton.rs`: `mix` prints `STALLS`; the restart test passes when `shutdown` returned, so overshoots during the second `Server::start` are not credited; `host_stall_evidence_is_never_the_render_callback` covers 99/100 ms for wake and write and 19/20 ms for the monitor. Test count unchanged (15, 4 ignored).

Results (details in the two measurement notes): premise 5/5 (gate 33 to 34 s, no RETRY); slow shutdown 3/3 fail loaded with the new rule (0 credited, 13 to 45 overshoots of 10 ms) and 3/3 fail at the base too (limits 1.16 to 1.35 s); gate-never-opens fails with "no host stall (...)" and no RETRY; idle 10/10 pass; loaded 30/30 pass, no RETRY, no shutdown-allowance line, worst sender pause 30.4 ms, worst driver wake 30.3 ms; release retry test 3/3 with one RETRY naming a 2000.5 ms file write, mix 10/10 and drift 10/10 with no RETRY. fmt, clippy -D warnings, doc -D warnings and `cargo test --workspace` pass.

Unmet / for the orchestrator: acceptance 14 (CI `STALLS` lines after the PR's run). All negative-check patches were reverted and the tree is clean; every busy loop was stopped (0 left after each batch).

## [agent] 2026-12-07 06:51 UTC
Item 14, PR #115 CI run 47766071082 (all 10 checks green; the skeleton steps assert their test counts, so the counts are unchanged). `STALLS` lines:

- check (ubuntu-latest), tone: monitor 0 >= 10ms, worst 1.1 ms; sender 0 >= 10ms, worst 1.4 ms; WAV driver wake 0.1 ms, write 0.1 ms
- check (windows-latest), tone: monitor 0 >= 10ms, worst 0.8 ms; sender 0 >= 10ms, worst 0.8 ms; WAV driver wake 1.0 ms, write 0.3 ms
- skeleton (ubuntu-latest): mix monitor worst 0.7 ms; drift 0.2 ms; recover 0.1 ms (driver write 2000.1 ms, the injected stall); stall 1.3 ms (write 2000.1 ms); stall_retry 1.2 ms. All monitor counts 0 >= 10ms.
- skeleton (windows-latest): mix 0.8 ms; drift 0.8 ms; recover 9.6 ms (write 2000.4 ms); stall: **monitor 2 >= 10ms, 0 >= 20ms, worst 11.1 ms**, driver wake 12.4 ms (write 2000.5 ms); stall_retry 0.9 ms.

Only the Windows skeleton runner showed monitor overshoots of 10 ms or more (2, in the `stall` attempt, worst 11.1 ms), below the 20 ms evidence bound. On both runners `two_clients_retry_after_a_render_stall` took one RETRY, on the injected 2000 ms driver write, and both first attempts ended at the 120 s deadline (no "repeated stalls no longer fit" line), as on A; 9d75c4 item 3 is still owed.

## [agent] 2026-12-07 06:51 UTC
Provenance (Gate 2 finding 4): the slow-shutdown runs in `326842-runs/neg-shutdown-new/` record `commit=5b611f8 dirty=4`. They ran on the uncommitted working tree about a minute before 911a76e was committed. Their messages are in the new format, so the new rule was in effect; the heading "after the change (commit 911a76e)" means the code that became 911a76e.

## [fable] 2026-12-07 06:51 UTC · review
Gate 2 (Fable, fresh reviewer), PR #115: APPROVE, no blocking findings. CI green on all 10 checks. Diff is the three test files and `.skald/` only. Every change lowers a limit or raises an evidence bound; none widens one. The unit tests would fail on the plausible slips checked (crediting 10 ms overshoots, dropping the cap or the after-call rule, dropping the 20 ms filter or the overlap merge, moving any per-kind bound). The measured numbers match the worker's logs where sampled. Non-blocking findings: (1) `check_shutdown` fails open when a record has `start: None`, and its Instant conversion is untested; (2) `Overshoots::on_clock` has no unit test; (3) `credited` credits a whole overshoot whose sleep began before the return even if the stall fell after it; (4) provenance of the slow-shutdown runs (noted above); (5) the per-run merged event count is not printed. 1, 2, 3 and 5 are filed as a triage story.
