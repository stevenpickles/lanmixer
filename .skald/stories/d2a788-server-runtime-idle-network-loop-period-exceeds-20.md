---
title: "server_runtime idle network loop period exceeds 20 ms under all-core load"
status: "done"
rank: 160
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T05:04:17Z"
updated_at: "2026-12-07T08:34:07Z"
---
## Requirements

### Problem

`server_runtime.rs` `idle_network_loop_period_is_bounded` failed in 1 of
30 loaded runs before e00bda (run 10: `idle network loop: 50 passes,
20.17 ms each; 50 polls, 20.17 ms each`, bound 20 ms). It has not failed
since: 0 of 30 loaded runs after e00bda, 0 of 6 at its Gate 2, 0 of 30
after 326842, 0 of 30 unloaded. Host: A (Windows 11, 32 logical CPUs,
debug build, one busy loop per logical CPU at normal priority).

SPEC §4.D says "The idle network-loop period, and so the stall-poll
period, is at most 20 ms on average, on Windows too", with no condition
on host load.

### What is known (Gate 1, from the code on dev at ddaf13b)

* An idle loop passes once per wake datagram. The wakes come from the
  `lanmixer-wake` thread (`runtime/net.rs`, `run_wake_timer`): a
  `std::thread::sleep(WAKE_INTERVAL)` (5 ms) per wake, at normal
  priority (decision D6 of 1655a2). The network thread itself is
  elevated (MMCSS) and is woken by the socket.
* On loaded A a normal-priority 2 ms sleep ends 10 to 18 ms late in most
  cases (326842: 245 to 1869 monitor overshoots of 10 ms or more per
  41 s, worst 15.6 to 25 ms). The wake thread is a sleeper of the same
  kind, so a mean idle period of 15 to 20 ms is what that delay
  predicts, and 20.17 ms is its edge. This is the likely cause; the
  measurement below must confirm it before any limit moves.
* The test never ran a monitor during its 1 s window, so today nothing
  measured ties the period to the host.

### Change (tests and SPEC only; nothing under `crates/*/src`)

A. **Measure during the window.** `check_idle_loop` runs the 2 ms monitor
   (`common::overshoots`, on its own thread as `ShutdownWatch` does; the
   watch may be renamed or reused) from just before the first
   `h.stats()` to just after the second. `Overshoots` gains what a mean
   needs (the number of sleeps and their summed length, or summed
   overshoot); existing users keep their behaviour.

B. **One uncaptured line per run**, pass or fail (written to stderr the
   way `SHUTDOWN ALLOWANCE` is, so it shows in a passing run):
   `IDLE <test>: <passes> passes, <ms> ms each; <polls> polls, <ms> ms
   each; monitor <n> sleeps, mean period <ms> ms, worst overshoot <ms>
   ms; limit <ms> ms`.

C. **Limit by measured evidence.** New pure helper in
   `tests/common/mod.rs` (name of the worker's choice, called
   `idle_period_limit` here):

   `limit = min(40 ms, max(20 ms, monitor mean period + (WAKE_INTERVAL −
   2 ms) + 2 ms))`

   where the monitor mean period is the mean length of its 2 ms sleeps
   in the window, `WAKE_INTERVAL` is imported from
   `lanmixer::server::runtime::net`, the last 2 ms is slack, and 40 ms is
   a cap. Reasons: the wake thread is a normal-priority sleeper like the
   monitor whose nap is 3 ms longer, so its period should not exceed the
   monitor's by more than that plus slack; on a host that runs sleeps on
   time (monitor period about 2 to 3 ms) the limit is exactly 20 ms as
   now; with the cap a period above 40 ms fails on every host (the stall
   timer is 50 ms, SPEC §5.3.4, so a poll period near it makes the 20 ms
   statement meaningless). The passes check and the polls check both use
   this limit. The lower bound (`>= 4.0` ms, "the idle loop spins") does
   not change. The per-sleep delay feeds this limit, unlike the shutdown,
   gap and retry rules of 326842, because here each wake is one sleep:
   say so in the doc comment.

D. **Measure before fixing the constants** (section "Runs").
   The premise is: in every loaded run, `period <= monitor mean period +
   5 ms`. If it holds, C stands as written. If some loaded runs exceed
   it by a little, the slack may be raised to at most 5 ms (`period <=
   monitor mean period + 8 ms`) with the table as the reason (decision
   note). If the period exceeds the monitor mean period by more than 8 ms
   in any run, the wake thread is delayed in a way the monitor
   does not see: stop, do not loosen further, write the table to a
   `--kind blocker` note and leave the 20 ms check as it is on dev (A and
   B are still delivered); Gate 1 then decides on a server change
   (elevating the wake thread reverses D6 of 1655a2).

E. **SPEC §4.D.** Replace the sentence "The idle network-loop period ...
   is at most 20 ms on average, on Windows too." with one that keeps
   20 ms for a host that runs normal-priority timed sleeps on time and
   states that the wake thread runs at normal priority, so on a host
   whose CPUs are all busy the period grows by that host's sleep delay
   (give the range measured on A in the runs below). §5.3.4 ("on the 5 ms
   wake") needs no change. Update the doc comments of `check_idle_loop`
   and the "Timing checks and host load" header of `server_runtime.rs`.

### Runs (A only, agent-run; no human step, no need for C)

Load: 32 `bash -c 'while :; do :; done'` loops started after the build
and stopped by the script (trap on exit), with a check that none is left;
CPU % before and with load in the summary (as
`326842-runs/loaded.sh` did; scratch scripts are not committed).
**Before every loaded or timed batch, check that no other timing or
CPU-heavy run is active on A** (`Get-Process cargo, rustc, clock_sim*,
pipeline_sim*, skeleton*, server_runtime*` from other worktrees; a
clock-sim batch was running at Gate 1) and wait for it; the orchestrator
confirms A is free. This story and 495628 never run batches at the same
time (`lane:a-load`).

1. Idle A, 30 runs: `cargo test --locked -p lanmixer --test
   server_runtime -- idle_network_loop`.
2. Loaded A, 100 runs of the same filtered command.
3. Loaded A, 30 runs of the whole binary (`cargo test --locked
   --no-fail-fast -p lanmixer --test server_runtime`): the original
   failure had the other 17 tests running beside it.
4. Negative check, temporary patch `WAKE_INTERVAL = 25 ms` (not
   committed): filtered command, 3 idle runs and 3 loaded runs.

### Out of scope

* Any change under `crates/*/src` (the wake thread's priority, the wake
  interval, a timer in the network thread).
* The shutdown rules, the tone gap and retry rules, `STALL`,
  `BREAKING_STALL`, the 1 s `SHUTDOWN_BOUND`.
* 495628 (slow shutdown): separate cause, separate story, after this one.

## Acceptance

- [x] `check_idle_loop` runs the 2 ms monitor over its 1 s window and every run writes one uncaptured `IDLE <test>:` line with passes, polls, both periods, the monitor's sleep count, mean period and worst overshoot, and the limit
- [ ] The limit is `min(40 ms, max(20 ms, monitor mean period + WAKE_INTERVAL − 2 ms + slack))`, slack 2 ms (or up to 5 ms with a decision note citing the table), in one pure helper used for both the passes and the polls check; the `>= 4.0` ms lower bound is unchanged
- [ ] Unit test `idle_limit_needs_a_slow_monitor` (in `server_runtime.rs`): monitor mean 2.5 ms gives 20 ms; 15 ms gives 20 ms; 15.6 ms gives 20.6 ms; 17 ms gives 22 ms; 40 ms and 200 ms give 40 ms (values for slack 2 ms; adjust if D raised it)
- [x] Idle A, 30 filtered runs: 30 pass, every `IDLE` line shows limit 20.00 ms; the note gives min, median and max of the period and of the monitor mean period
- [x] Loaded A, 100 filtered runs and 30 whole-binary runs: a note tabulates per run the period, the monitor mean period, their difference and the limit, states whether the premise of D holds (every run: period <= monitor mean period + 5 ms), and lists every run whose period is above 20 ms; all 130 idle-test results pass under the final limit, or the blocker path of D was taken
- [x] Negative check (`WAKE_INTERVAL = 25 ms`, not committed): the idle test fails 3 of 3 idle and 3 of 3 loaded; the six messages are in a note
- [x] Any other failure in the 30 whole-binary loaded runs is listed with its test, message and records (495628 named where it matches) and is not fixed here
- [ ] SPEC §4.D states the 20 ms period as conditional on the host running normal-priority sleeps on time and gives the range measured on loaded A; the test docs state the rule
- [x] `git diff origin/dev --stat` shows only `crates/lanmixer/tests/`, `docs/SPEC.md`, `.skald/` (and `CONTRIBUTING.md` only if its text had to change); nothing under `crates/*/src`
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [x] After the PR's CI run (orchestrator): CI green; the `IDLE` lines of the Windows and Ubuntu jobs are copied to a note, which says whether any runner's limit was above 20 ms

## [fable] 2026-12-07 07:08 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVE with the body rewritten. Checked against dev at ddaf13b (PR #115 merged), `runtime/net.rs`, `tests/server_runtime.rs`, `tests/common/mod.rs`, SPEC §4.D and §5.3.4, and the e00bda and 326842 logs.

1. **Two stories, not one with 495628.** The idle period has a known mechanism: one wake per 5 ms sleep of the normal-priority `lanmixer-wake` thread, and loaded A delays such sleeps by 10 to 18 ms, which predicts 15 to 20 ms. 495628's three slow shutdowns happened while the monitor's worst overshoot was 0.5 ms (no sleep delay at all at that moment), and a 15 ms wake delay cannot make a join take 1 s. No shared cause is shown; the fixes differ (test evidence rule and SPEC text here, a server investigation there).
2. **Order: this story first, 495628 blocked by it.** Both edit `tests/common/mod.rs` and `tests/server_runtime.rs`, and both need A alone for load batches. This one is short (about 1 h of batches, tests and SPEC only); 495628's long loaded batch then also prints the `IDLE` line 150 more times, which checks this rule for free.
3. **Host property, measured by the test; no server change.** The limit moves only by the monitor's mean sleep period in the same window: `min(40 ms, max(20 ms, mean + 3 ms + 2 ms))`. Unloaded it is exactly 20 ms. The per-sleep delay feeds a limit here (it does not for shutdown, gaps or retries, 326842) because each wake is one sleep. D6 of 1655a2 stands: the wake thread is not in the datagram path, and a later idle poll costs at most a few tens of ms on the 50 ms and 3 s stall timers while no traffic arrives. Rejected: elevating the wake thread (reverses D6 for a case with no audible effect; kept as the fallback if the premise fails); raising 20 ms outright (no evidence in the test).
4. **Cap 40 ms.** Without it the limit is proportional to the host's delay; near the 50 ms stall timer the SPEC statement means nothing. A 25 ms wake interval must fail idle and loaded (negative check).
5. **Premise checked before the constants are final** (130 loaded runs): slack 2 ms if every run has period <= monitor mean + 5 ms, up to 5 ms slack with the table as the reason; if the period exceeds the monitor's mean period by more than 8 ms in any run, the worker stops with a blocker note and the 20 ms check stays; that would be a server property and comes back to Gate 1.
6. **SPEC §4.D changes**: the 20 ms statement becomes conditional on the host, with the measured loaded range.
7. **Reproduction is rare** (1 failure in about 96 loaded runs), so acceptance does not ask to reproduce a failure: it asks for the period and the monitor record of every run, which show the mechanism whether or not 20 ms is crossed.
8. Finishable on A alone, all agent-run. Load batches must not overlap any other timing or CPU-heavy run on A (a clock-sim batch was running at Gate 1); tag `lane:a-load` shared with 495628. Tagged `model:opus` (evidence rules, like e00bda and 326842).

No question for the human.

## [opus-worker] 2026-12-07 07:45 UTC
Code, unit test and SPEC text committed (A, B, C with slack 2 ms, E without the loaded range yet). MonitorWatch (renamed from ShutdownWatch) runs over the idle window; Overshoots gains sleeps and slept (mean_period); idle_period_limit in tests/common/mod.rs. Workspace tests green on idle-ish A (IDLE line: 192 passes, 5.21 ms each; monitor mean 2.08 ms; limit 20.00 ms). Waiting for the A timing slot before batches 1 to 4; SPEC range filled after.

## [opus-worker] 2026-12-07 08:24 UTC · blocker
**Premise of D fails: blocker path taken.** In 3 of 130 loaded runs the idle period was more than 8 ms above the 2 ms monitor's mean period. The worst was +13.32 ms (whole-binary run 23: period 15.41 ms, monitor mean 2.09 ms, worst monitor overshoot 0.45 ms). So the wake thread is delayed in a way the monitor does not see. Per D, the 20 ms check stays as it is on dev and is not loosened. A and B are delivered: the monitor runs over the window and every run prints an `IDLE` line. C (`idle_period_limit`), its unit test and the SPEC §4.D change are withdrawn, and Gate 1 decides on a server change (elevating the wake thread reverses D6 of 1655a2).

Second finding, for Gate 1: rule C as written cannot fail its own negative check on an idle host. It adds `WAKE_INTERVAL` itself, so with `WAKE_INTERVAL = 25 ms` the limit becomes monitor mean + 25 ms. On idle A, at 3e1245e with the 25 ms patch, 3 of 3 runs passed: period 25.01 ms against limits 27.22, 27.24 and 27.26 ms. A rule built on the monitor would need the 5 ms design value as a constant, not the imported one.

No run crossed 20 ms. Over the 130 loaded runs the period was at most 15.41 ms, and the 20 ms check passed in all of them. The 20.17 ms failure before e00bda was not reproduced; Gate 1 expected that.

Host A (Windows 11, 32 logical CPUs), debug build, branch at 3e1245e. Load: 32 `bash -c 'while :; do :; done'` loops started after the build and stopped by a trap. CPU was 7 % before and 100 % with load for the filtered batch; for the whole-binary batch it was 20 % before (measured right after the build) and 100 % with load. 0 loops were left after either batch. Windows bash count: filtered batch 12 at start, 18 at end. The 6 extra were my own monitor and waiter shells; afterwards 10, with no `while :` process. Whole-binary batch: 20 at start, 9 at end (two waiter shells ended). The negative batches had 7 at start and 7 at end. Scripts and logs: session scratch `d2a788-runs/`.

Summary:

| Batch | Runs | Pass | Period ms min/med/max | Monitor mean ms min/med/max | Diff > 5 ms | Diff > 8 ms | Period > 20 ms |
| :-- | --: | --: | :-- | :-- | --: | --: | :-- |
| Idle, filtered | 30 | 30 | 5.18 / 5.21 / 5.29 | 2.18 / 2.21 / 2.29 | 0 | 0 | none |
| Loaded, filtered | 100 | 100 | 7.72 / 9.96 / 14.51 | 4.98 / 6.93 / 11.81 | 13 | 1 (run 26: +8.58) | none |
| Loaded, whole binary | 30 | 30 | 5.21 / 5.24 / 15.41 | 2.09 / 2.10 / 5.79 | 2 | 2 (run 23: +13.32, run 25: +8.78) | none |

In the whole binary the monitor's mean was about 2.10 ms in 27 of 30 runs even though all 32 CPUs were busy, and the idle loop also ran at its unloaded 5.2 ms in 27 of 30. In runs 23 and 25 the loop alone was slow (15.41 and 10.88 ms) while the monitor ran on time (worst overshoot 0.45 and 0.58 ms). Under the formula the limit would have been 20.00 ms in all 160 runs, because the monitor mean never reached 15 ms.

Per-run tables: diff = period − monitor mean. The polls period equalled the passes period in every run. Limit = the limit that 3e1245e printed (20.00 ms in every run).

**Loaded, filtered (100 runs)**

| Run | Period ms | Monitor mean ms | Diff ms | Worst overshoot ms | Limit ms |
| --: | --: | --: | --: | --: | --: |
| 1 | 9.64 | 5.94 | +3.70 | 11.34 | 20.00 |
| 2 | 11.25 | 6.63 | +4.62 | 14.94 | 20.00 |
| 3 | 7.96 | 5.96 | +2.00 | 10.25 | 20.00 |
| 4 | 13.30 | 7.53 | +5.77 | 14.51 | 20.00 |
| 5 | 9.62 | 6.68 | +2.94 | 11.93 | 20.00 |
| 6 | 9.27 | 6.43 | +2.84 | 14.03 | 20.00 |
| 7 | 10.14 | 5.53 | +4.61 | 10.63 | 20.00 |
| 8 | 8.80 | 7.13 | +1.67 | 14.40 | 20.00 |
| 9 | 7.72 | 6.34 | +1.38 | 12.83 | 20.00 |
| 10 | 10.12 | 7.24 | +2.88 | 14.40 | 20.00 |
| 11 | 14.15 | 6.65 | +7.50 | 14.03 | 20.00 |
| 12 | 8.74 | 7.02 | +1.72 | 15.09 | 20.00 |
| 13 | 8.86 | 5.40 | +3.46 | 11.33 | 20.00 |
| 14 | 10.03 | 8.24 | +1.79 | 14.44 | 20.00 |
| 15 | 9.49 | 9.36 | +0.13 | 15.05 | 20.00 |
| 16 | 10.76 | 8.02 | +2.74 | 16.16 | 20.00 |
| 17 | 9.55 | 7.16 | +2.39 | 14.14 | 20.00 |
| 18 | 10.46 | 6.96 | +3.50 | 14.84 | 20.00 |
| 19 | 10.10 | 7.63 | +2.47 | 13.76 | 20.00 |
| 20 | 11.49 | 7.78 | +3.71 | 16.32 | 20.00 |
| 21 | 10.66 | 7.78 | +2.88 | 19.52 | 20.00 |
| 22 | 11.37 | 8.04 | +3.33 | 16.25 | 20.00 |
| 23 | 9.94 | 7.20 | +2.74 | 16.64 | 20.00 |
| 24 | 9.27 | 7.17 | +2.10 | 14.06 | 20.00 |
| 25 | 11.16 | 6.61 | +4.55 | 12.56 | 20.00 |
| 26 | 14.51 | 5.93 | +8.58 | 16.03 | 20.00 |
| 27 | 9.00 | 6.96 | +2.04 | 12.37 | 20.00 |
| 28 | 11.65 | 7.15 | +4.50 | 14.81 | 20.00 |
| 29 | 9.57 | 7.01 | +2.56 | 12.98 | 20.00 |
| 30 | 11.97 | 5.99 | +5.98 | 15.20 | 20.00 |
| 31 | 9.64 | 5.98 | +3.66 | 14.06 | 20.00 |
| 32 | 9.28 | 7.59 | +1.69 | 14.44 | 20.00 |
| 33 | 10.42 | 7.55 | +2.87 | 15.74 | 20.00 |
| 34 | 10.43 | 6.01 | +4.42 | 10.90 | 20.00 |
| 35 | 10.33 | 6.53 | +3.80 | 17.63 | 20.00 |
| 36 | 11.52 | 8.16 | +3.36 | 17.61 | 20.00 |
| 37 | 9.19 | 8.38 | +0.81 | 14.04 | 20.00 |
| 38 | 9.08 | 6.18 | +2.90 | 10.65 | 20.00 |
| 39 | 10.88 | 7.09 | +3.79 | 16.04 | 20.00 |
| 40 | 14.09 | 8.26 | +5.83 | 14.06 | 20.00 |
| 41 | 11.97 | 6.80 | +5.17 | 14.00 | 20.00 |
| 42 | 9.46 | 6.70 | +2.76 | 14.03 | 20.00 |
| 43 | 9.27 | 6.89 | +2.38 | 13.54 | 20.00 |
| 44 | 10.07 | 7.40 | +2.67 | 24.01 | 20.00 |
| 45 | 8.91 | 5.04 | +3.87 | 7.88 | 20.00 |
| 46 | 9.91 | 6.25 | +3.66 | 14.03 | 20.00 |
| 47 | 11.23 | 5.62 | +5.61 | 10.30 | 20.00 |
| 48 | 11.25 | 7.99 | +3.26 | 15.25 | 20.00 |
| 49 | 8.88 | 7.54 | +1.34 | 15.25 | 20.00 |
| 50 | 9.44 | 8.05 | +1.39 | 20.38 | 20.00 |
| 51 | 12.99 | 5.96 | +7.03 | 14.09 | 20.00 |
| 52 | 11.26 | 7.00 | +4.26 | 16.61 | 20.00 |
| 53 | 9.34 | 11.81 | -2.47 | 17.20 | 20.00 |
| 54 | 9.45 | 6.33 | +3.12 | 11.10 | 20.00 |
| 55 | 11.96 | 5.92 | +6.04 | 14.19 | 20.00 |
| 56 | 9.10 | 5.97 | +3.13 | 11.65 | 20.00 |
| 57 | 9.74 | 8.98 | +0.76 | 15.15 | 20.00 |
| 58 | 8.93 | 4.98 | +3.95 | 8.00 | 20.00 |
| 59 | 10.23 | 6.54 | +3.69 | 15.32 | 20.00 |
| 60 | 9.78 | 6.46 | +3.32 | 12.39 | 20.00 |
| 61 | 13.53 | 6.19 | +7.34 | 12.56 | 20.00 |
| 62 | 8.34 | 6.16 | +2.18 | 14.07 | 20.00 |
| 63 | 8.80 | 6.87 | +1.93 | 14.66 | 20.00 |
| 64 | 10.42 | 6.19 | +4.23 | 11.32 | 20.00 |
| 65 | 10.83 | 8.41 | +2.42 | 16.73 | 20.00 |
| 66 | 9.05 | 7.07 | +1.98 | 15.45 | 20.00 |
| 67 | 12.03 | 9.15 | +2.88 | 15.36 | 20.00 |
| 68 | 9.28 | 6.08 | +3.20 | 11.30 | 20.00 |
| 69 | 9.55 | 6.37 | +3.18 | 11.32 | 20.00 |
| 70 | 12.02 | 7.42 | +4.60 | 13.28 | 20.00 |
| 71 | 13.18 | 8.23 | +4.95 | 14.70 | 20.00 |
| 72 | 8.95 | 5.83 | +3.12 | 13.77 | 20.00 |
| 73 | 11.92 | 7.45 | +4.47 | 15.17 | 20.00 |
| 74 | 9.22 | 5.78 | +3.44 | 11.38 | 20.00 |
| 75 | 9.47 | 7.90 | +1.57 | 15.51 | 20.00 |
| 76 | 9.32 | 5.20 | +4.12 | 8.24 | 20.00 |
| 77 | 12.21 | 8.30 | +3.91 | 16.38 | 20.00 |
| 78 | 11.37 | 8.79 | +2.58 | 16.04 | 20.00 |
| 79 | 11.41 | 5.71 | +5.70 | 14.63 | 20.00 |
| 80 | 9.93 | 7.85 | +2.08 | 15.25 | 20.00 |
| 81 | 8.35 | 7.17 | +1.18 | 11.79 | 20.00 |
| 82 | 11.38 | 9.73 | +1.65 | 15.75 | 20.00 |
| 83 | 8.68 | 6.46 | +2.22 | 13.76 | 20.00 |
| 84 | 9.20 | 6.02 | +3.18 | 14.03 | 20.00 |
| 85 | 9.30 | 6.76 | +2.54 | 14.03 | 20.00 |
| 86 | 13.46 | 9.84 | +3.62 | 15.76 | 20.00 |
| 87 | 9.22 | 5.21 | +4.01 | 12.29 | 20.00 |
| 88 | 10.29 | 7.84 | +2.45 | 14.46 | 20.00 |
| 89 | 10.53 | 5.33 | +5.20 | 11.14 | 20.00 |
| 90 | 11.14 | 7.17 | +3.97 | 15.49 | 20.00 |
| 91 | 8.44 | 6.31 | +2.13 | 13.02 | 20.00 |
| 92 | 9.99 | 8.07 | +1.92 | 15.11 | 20.00 |
| 93 | 9.65 | 6.58 | +3.07 | 14.99 | 20.00 |
| 94 | 11.25 | 5.70 | +5.55 | 11.69 | 20.00 |
| 95 | 11.37 | 7.07 | +4.30 | 14.03 | 20.00 |
| 96 | 8.80 | 6.90 | +1.90 | 14.01 | 20.00 |
| 97 | 11.00 | 6.80 | +4.20 | 14.18 | 20.00 |
| 98 | 8.73 | 7.29 | +1.44 | 14.32 | 20.00 |
| 99 | 8.84 | 5.25 | +3.59 | 10.43 | 20.00 |
| 100 | 10.09 | 6.99 | +3.10 | 16.06 | 20.00 |

**Loaded, whole binary (30 runs); no test failed in any run, no `SHUTDOWN ALLOWANCE` or `RETRY` line**

| Run | Period ms | Monitor mean ms | Diff ms | Worst overshoot ms | Limit ms |
| --: | --: | --: | --: | --: | --: |
| 1 | 5.25 | 2.09 | +3.16 | 0.51 | 20.00 |
| 2 | 5.24 | 2.10 | +3.14 | 0.47 | 20.00 |
| 3 | 5.24 | 2.10 | +3.14 | 0.23 | 20.00 |
| 4 | 5.22 | 2.10 | +3.12 | 0.61 | 20.00 |
| 5 | 5.21 | 2.10 | +3.11 | 0.55 | 20.00 |
| 6 | 5.24 | 2.09 | +3.15 | 0.22 | 20.00 |
| 7 | 5.24 | 2.10 | +3.14 | 0.21 | 20.00 |
| 8 | 5.22 | 2.10 | +3.12 | 0.60 | 20.00 |
| 9 | 5.24 | 2.10 | +3.14 | 0.21 | 20.00 |
| 10 | 5.23 | 2.10 | +3.13 | 0.58 | 20.00 |
| 11 | 5.24 | 2.10 | +3.14 | 0.48 | 20.00 |
| 12 | 5.24 | 2.09 | +3.15 | 0.19 | 20.00 |
| 13 | 5.22 | 3.82 | +1.40 | 10.19 | 20.00 |
| 14 | 5.24 | 2.10 | +3.14 | 0.54 | 20.00 |
| 15 | 5.24 | 2.09 | +3.15 | 0.26 | 20.00 |
| 16 | 5.24 | 2.10 | +3.14 | 0.23 | 20.00 |
| 17 | 5.25 | 2.10 | +3.15 | 0.55 | 20.00 |
| 18 | 5.23 | 2.09 | +3.14 | 0.18 | 20.00 |
| 19 | 5.25 | 2.10 | +3.15 | 0.32 | 20.00 |
| 20 | 5.22 | 2.10 | +3.12 | 0.59 | 20.00 |
| 21 | 5.24 | 2.10 | +3.14 | 0.45 | 20.00 |
| 22 | 5.26 | 2.10 | +3.16 | 0.53 | 20.00 |
| 23 | 15.41 | 2.09 | +13.32 | 0.45 | 20.00 |
| 24 | 5.25 | 2.10 | +3.15 | 0.53 | 20.00 |
| 25 | 10.88 | 2.10 | +8.78 | 0.58 | 20.00 |
| 26 | 5.26 | 2.10 | +3.16 | 0.62 | 20.00 |
| 27 | 5.25 | 2.10 | +3.15 | 0.18 | 20.00 |
| 28 | 5.25 | 5.79 | -0.54 | 15.72 | 20.00 |
| 29 | 5.24 | 2.10 | +3.14 | 0.46 | 20.00 |
| 30 | 5.24 | 4.06 | +1.18 | 16.03 | 20.00 |

## [opus-worker] 2026-12-07 08:24 UTC
Measurements on A (acceptance 4, 6, 7), debug build, 3e1245e (the monitor over the window, `IDLE` line, rule C in place; C was withdrawn afterwards, see the blocker note).

**Idle A, 30 filtered runs** (`cargo test --locked -p lanmixer --test server_runtime -- idle_network_loop`, CPU 6 % before): 30 of 30 pass, and every `IDLE` line shows limit 20.00 ms. Period min / median / max 5.18 / 5.21 / 5.29 ms (polls the same). Monitor mean period 2.18 / 2.21 / 2.29 ms. Period − monitor mean at most +3.04 ms.

**Negative check, `WAKE_INTERVAL = 25 ms`** (temporary patch in `runtime/net.rs`, reverted; the tree was clean before the commit):

Final code (flat 20 ms check), filtered command. The idle test fails 3 of 3 idle and 3 of 3 loaded:

1. idle: `idle period 25.00 ms above the limit; IDLE idle_network_loop_period_is_bounded: 40 passes, 25.00 ms each; 40 polls, 25.00 ms each; monitor 447 sleeps, mean period 2.24 ms, worst overshoot 0.94 ms; limit 20.00 ms;`
2. idle: `idle period 25.02 ms above the limit; IDLE idle_network_loop_period_is_bounded: 40 passes, 25.02 ms each; 40 polls, 25.02 ms each; monitor 439 sleeps, mean period 2.28 ms, worst overshoot 1.72 ms; limit 20.00 ms;`
3. idle: `idle period 25.01 ms above the limit; IDLE idle_network_loop_period_is_bounded: 40 passes, 25.01 ms each; 40 polls, 25.01 ms each; monitor 452 sleeps, mean period 2.22 ms, worst overshoot 0.67 ms; limit 20.00 ms;`
4. loaded: `idle period 32.32 ms above the limit; IDLE idle_network_loop_period_is_bounded: 31 passes, 32.32 ms each; 31 polls, 32.32 ms each; monitor 138 sleeps, mean period 7.28 ms, worst overshoot 15.18 ms; limit 20.00 ms; STALL at 339 over 11, STALL at 354 over 11, STALL at 418 over 10, STALL at 661 over 10, STALL at 677 over 10, STALL at 693 over 10, STALL at 714 over 15, STALL at 748 over 13, STALL at 809 over 13`
5. loaded: `idle period 31.49 ms above the limit; IDLE idle_network_loop_period_is_bounded: 32 passes, 31.49 ms each; 32 polls, 31.49 ms each; monitor 167 sleeps, mean period 6.04 ms, worst overshoot 14.04 ms; limit 20.00 ms; STALL at 491 over 14`
6. loaded: `idle period 30.52 ms above the limit; IDLE idle_network_loop_period_is_bounded: 33 passes, 30.52 ms each; 33 polls, 30.52 ms each; monitor 175 sleeps, mean period 5.78 ms, worst overshoot 10.02 ms; limit 20.00 ms; STALL at 910 over 10`

Load for 4 to 6: 32 busy loops, 100 % CPU, 0 left after the stop. Windows bash count 7 at start and 7 at end, for both the idle and the loaded batch.

Rule C (3e1245e) with the same patch, 3 idle runs: all 3 **passed**, period 25.01 ms against limits of 27.22, 27.24 and 27.26 ms. C imports `WAKE_INTERVAL`, so its limit follows the interval. This is the second reason, beside the premise, that C was not kept.

**Acceptance 7 (other failures in the 30 whole-binary loaded runs):** none. All 30 runs had rc 0, with no failed test, no `SHUTDOWN ALLOWANCE` line and no `RETRY` line, so nothing matched 495628 in this batch.

## [opus-worker] 2026-12-07 08:24 UTC · handoff
Handoff (opus-worker). **The blocker path of D was taken**: see the blocker note for the reason and the tables. A and B are delivered and C, E and the unit test of acceptance 3 are withdrawn. Gate 1 must decide what comes next (the wake thread's priority, or a rule that is not based on the monitor), and acceptance 2, 3 and 8 are unmet by design.

Files (diff against the branch base a3c80ff: `crates/lanmixer/tests/` and `.skald/` only; nothing under `crates/*/src`, and `docs/SPEC.md` is unchanged because the 20 ms statement and check stay):
- `crates/lanmixer/tests/common/mod.rs`:
  - `ShutdownWatch` is renamed `MonitorWatch`, since the idle check now uses it too.
  - `Overshoots` gains `sleeps` and `slept` (counted by the 2 ms monitor; 0 in sender and hand-made records) and `mean_period()`.
  - New `IDLE_PERIOD` (20 ms) with the reason why the monitor feeds no limit.
- `crates/lanmixer/tests/server_runtime.rs`:
  - `check_idle_loop` runs the monitor from just before the first `h.stats()` to just after the second. It writes one uncaptured `IDLE <test>: <passes> passes, <ms> ms each; <polls> polls, <ms> ms each; monitor <n> sleeps, mean period <ms> ms, worst overshoot <ms> ms; limit <ms> ms` line per run, and a failure message carries the line and the monitor's STALL list.
  - The bound is still 20 ms for both passes and polls, and `>= 4.0` ms is unchanged.
  - The header doc ("Timing checks and host load") and the doc of `check_idle_loop` state this.
  - New unit test `monitor_mean_period_is_the_mean_sleep`.
- `crates/lanmixer/tests/skeleton.rs`: the rename only.

Results: idle 30/30, loaded filtered 100/100, loaded whole binary 30/30 with no other failure; no period above 20 ms (max 15.41 ms). Negative check 6/6 fail on the final code; rule C would have passed it idle (3/3). See the measurement and blocker notes. `cargo fmt --check`, clippy `-D warnings`, `cargo doc` with `-D warnings` and `cargo test --workspace` are green (server_runtime 23 passed).

Commits: 3e1245e (rule C, measured), then this commit (C withdrawn, blocker path). Rule C remains in 3e1245e if Gate 1 wants it back with a fixed constant.

Unmet:
- 2, 3, 8: by the blocker path.
- 11: CI and its `IDLE` lines are the orchestrator's.

## [fable] 2026-12-07 08:33 UTC · review
Gate 2 (Fable, fresh reviewer), PR #120: APPROVE, no blocking findings; CI green on head 414811f. Diff is test files and the story only. Local: fmt and clippy clean; three idle runs pass (5.21 ms, monitor mean 2.09-2.23 ms). The logs in d2a788-runs/ match the story tables; the blocker call is correct per requirement D. The monitor being on time in the whole binary is plausible, not an instrument flaw (sleep counts consistent; the tone test's monitor in the same run saw 511 overshoots of 10 ms or more), so one monitor thread does not represent another thread of the same priority. Findings: (1) docs stated as fact that the monitor does not see what delays the wake thread; the wake thread is not measured. Fixed by the orchestrator ("what slows the idle loop"). (2) send failures not in the IDLE line, (3) dangling "; " in the failure message, (4) sleeps > 0 not asserted: in follow-up 498115.

Item 11, CI (head 414811f): Ubuntu : 197 passes, 5.08 ms each; 197 polls; monitor 485 sleeps, mean 2.06 ms, worst overshoot 0.14 ms; limit 20.00 ms. Ubuntu : 197 passes 5.08 ms; 196 polls 5.10 ms; monitor mean 2.06 ms, worst 0.14 ms. Windows : 189 passes, 5.29 ms each; monitor 452 sleeps, mean 2.22 ms, worst 0.75 ms; limit 20.00 ms.

## [agent] 2026-12-07 08:33 UTC · decision
Blocker path of requirement D taken. Acceptance 2, 3 and 8 are withdrawn, not met: the host-scaled limit, its unit test and the SPEC §4.D change were dropped with it. Superseded by story 498115. The instrument (monitor over the idle window, IDLE line, MonitorWatch, mean_period) merges with the flat 20 ms check unchanged.

## [agent] 2026-12-07 08:34 UTC
Correction to the Gate 2 note above: three test names were lost from its item 11 paragraph (shell quoting). The lines are: Ubuntu `idle_network_loop_period_is_bounded` (197 passes, 5.08 ms each; monitor mean 2.06 ms, worst 0.14 ms; limit 20.00 ms); Ubuntu `idle_network_loop_period_is_bounded_on_0_0_0_0` (197 passes 5.08 ms, 196 polls 5.10 ms; monitor mean 2.06 ms, worst 0.14 ms); Windows `idle_network_loop_period_is_bounded` (189 passes, 5.29 ms each; monitor 452 sleeps, mean 2.22 ms, worst 0.75 ms; limit 20.00 ms). No runner's limit was above 20 ms.
