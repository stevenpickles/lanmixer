---
title: "server_runtime idle network loop period exceeds 20 ms under all-core load"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "agent"
created_at: "2026-12-07T05:04:17Z"
updated_at: "2026-12-07T07:45:44Z"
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

- [ ] `check_idle_loop` runs the 2 ms monitor over its 1 s window and every run writes one uncaptured `IDLE <test>:` line with passes, polls, both periods, the monitor's sleep count, mean period and worst overshoot, and the limit
- [ ] The limit is `min(40 ms, max(20 ms, monitor mean period + WAKE_INTERVAL − 2 ms + slack))`, slack 2 ms (or up to 5 ms with a decision note citing the table), in one pure helper used for both the passes and the polls check; the `>= 4.0` ms lower bound is unchanged
- [ ] Unit test `idle_limit_needs_a_slow_monitor` (in `server_runtime.rs`): monitor mean 2.5 ms gives 20 ms; 15 ms gives 20 ms; 15.6 ms gives 20.6 ms; 17 ms gives 22 ms; 40 ms and 200 ms give 40 ms (values for slack 2 ms; adjust if D raised it)
- [ ] Idle A, 30 filtered runs: 30 pass, every `IDLE` line shows limit 20.00 ms; the note gives min, median and max of the period and of the monitor mean period
- [ ] Loaded A, 100 filtered runs and 30 whole-binary runs: a note tabulates per run the period, the monitor mean period, their difference and the limit, states whether the premise of D holds (every run: period <= monitor mean period + 5 ms), and lists every run whose period is above 20 ms; all 130 idle-test results pass under the final limit, or the blocker path of D was taken
- [ ] Negative check (`WAKE_INTERVAL = 25 ms`, not committed): the idle test fails 3 of 3 idle and 3 of 3 loaded; the six messages are in a note
- [ ] Any other failure in the 30 whole-binary loaded runs is listed with its test, message and records (495628 named where it matches) and is not fixed here
- [ ] SPEC §4.D states the 20 ms period as conditional on the host running normal-priority sleeps on time and gives the range measured on loaded A; the test docs state the rule
- [ ] `git diff origin/dev --stat` shows only `crates/lanmixer/tests/`, `docs/SPEC.md`, `.skald/` (and `CONTRIBUTING.md` only if its text had to change); nothing under `crates/*/src`
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [ ] After the PR's CI run (orchestrator): CI green; the `IDLE` lines of the Windows and Ubuntu jobs are copied to a note, which says whether any runner's limit was above 20 ms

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
