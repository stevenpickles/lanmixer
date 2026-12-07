---
title: "Tests: busy-host evidence rules (shutdown allowance, gap count, retry evidence per kind incl. WAV driver at 100 ms)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-07T05:18:46Z"
updated_at: "2026-12-07T05:33:03Z"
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

- [ ] Premise run on A (release, idle, 5 runs, 90 ms WAV driver stall every 10 s): a note gives each run's gate time, driver record and `RETRY` lines and says whether the premise holds (all 5 open the gate within 40 s, every check passes, no `RETRY`)
- [ ] `shutdown_limit` is 1 s plus the sum of monitor overshoots of `STALL` (20 ms) or more whose sleep began during the call, capped at `SHUTDOWN_ALLOWANCE_CAP` (500 ms); unit test `shutdown_limit_needs_a_stall` covers: none gives 1 s, 19 ms entries add nothing, 20 ms and 30 ms give 1.05 s, 300 ms and 500 ms give 1.5 s, an overshoot after the call adds nothing
- [ ] A shutdown of 1 s or more that passes writes an uncaptured line (and a `::warning` under `GITHUB_ACTIONS`) with the time, the limit and the credited overshoots; the failure message also gives the count and sum of overshoots of 10 ms or more
- [ ] Slow shutdown (temporary patch, 1.9 to 2.1 s idle) fails `binds_only_bind_ip_and_reports_addresses` on loaded A (32 busy loops) 3 of 3 with the new rule; the three messages and the branch-base comparison (3 loaded runs, pass or fail) are in a note; the patch is not committed
- [ ] The gap count check is `gaps <= breaks + events`, events being distinct stalls of 20 ms or more of the monitor and the sender with overlapping ones counted once; a unit test covers 0 events, 19 ms not counted, an overlapping pair counted once and a separate pair counted twice
- [ ] Retry evidence: `SENDER_STALL` = 50 ms for the tone sender (`host_stall_names_the_sender`: 49 ms no, 50 ms yes); the monitor stays at 20 ms (19 ms no, 20 ms yes); the render callback is never evidence
- [ ] If the premise holds: `DRIVER_STALL` = 100 ms for the driver's sleep overrun and file write, doc comment tied to `RENDER_GAP_NS`; `host_stall_evidence_is_never_the_render_callback` covers 99 ms (no) and 100 ms (yes) for both. If it does not hold: the driver kind stays at 20 ms, the runs are in a note and a clock story is filed
- [ ] Gate never opens (e00bda `neg-c.patch`, idle A, unmodified 90 s deadline): the tone test fails with "no host stall" and no `RETRY` line; the message is in a note; the patch is not committed
- [ ] Each attempt of the tone test and of the two-client tests writes one uncaptured `STALLS <attempt>:` line (monitor count of 10 ms or more, count of 20 ms or more, worst; the sender's same three for the tone test; driver worst wake and write)
- [ ] After the change on A: 10 of 10 idle runs pass, and any `RETRY` or shutdown-allowance line in them is listed with its evidence; 30 loaded runs (`--no-fail-fast`) are tabulated per run, and each failure is listed with its test, message and records (495628 and d2a788 named where they match)
- [ ] Release, idle A: `two_clients_retry_after_a_render_stall` passes 3 of 3 with exactly one `RETRY` line that names a WAV driver file write; `two_clients_mix_to_the_wav` and `two_clients_track_opposing_drift` pass 10 of 10 (any `RETRY` line is listed with its evidence); a note on 9d75c4 says whether "repeated stalls no longer fit" was printed in each retry-test run
- [ ] Docs in the tests state the new rules (section E); `git diff dev --stat` shows only the three test files, `.skald/` and `CONTRIBUTING.md` if its text had to change; nothing under "Out of scope" changed
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [ ] After the PR's CI run (orchestrator, or the worker with `gh` once the PR exists): CI green with the `skeleton` test counts unchanged; the `STALLS` lines of the `check` and `skeleton` jobs on Windows and Ubuntu are copied to a note, which says whether any runner showed a monitor overshoot of 10 ms or more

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
