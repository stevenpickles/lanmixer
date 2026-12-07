---
title: "Server shutdown takes over 1 s under all-core load with no stall seen: find the slow phase"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["d2a788", "f181a5"]
assignee: "agent"
created_at: "2026-12-07T05:04:17Z"
updated_at: "2026-12-07T10:12:05Z"
---
## Requirements

### Problem

Found by e00bda's load runs on A (Windows 11, 32 logical CPUs, debug,
`cargo test --locked -p lanmixer --test skeleton --test server_runtime`,
one busy loop per logical CPU at normal priority).

| Run | Tests | `shutdown took` | Monitor during the call |
| :--- | :--- | :--- | :--- |
| before e00bda, loaded run 10 | `oversized_datagrams_do_not_throttle_the_loop` | 1.0807327 s | none yet |
| before e00bda, loaded run 29 | `binds_only_bind_ip_and_reports_addresses`, `net_thread_priority_is_reported`, `oversized_datagrams_do_not_throttle_the_loop` | 1.2530645 s, 1.2265489 s, 1.4851766 s | none yet |
| after e00bda, loaded run 24 | the same three | 1.2213902 s, 1.2027889 s, 1.2133933 s | worst overshoot 523.2 µs, 548.5 µs, 522.6 µs: no stall |

Not seen since: 0 of 6 loaded runs at e00bda's Gate 2, 0 of 30 loaded
runs after 326842, none unloaded (20 runs after e00bda, 10 after
326842). So 3 loaded runs in 96.

The 2 ms monitor saw no stall, so the rule of 326842 (1 s plus monitor
overshoots of 20 ms or more, capped at 500 ms) does not excuse these, and
it should not: the bound is the contract.

### What is known and what is not (Gate 1, code on dev at ddaf13b)

* **The slow phase is not known.** The old text and title said the
  network join limit was hit (`JOIN_LIMIT`, 1 s, `runtime/net.rs`
  `stop_threads`). Nothing measured says so: the times are 1.08, 1.20 to
  1.25 and 1.49 s, not a fixed 1 s plus a constant, and the server's
  `warn!("the network thread did not stop ...")` is not visible in a
  test. The shutdown is a chain (`runtime.rs` `Server::run` after the
  loop, `join_workers`, `net::stop_threads`): join the control thread
  (its stop sequence waits up to `SHUTDOWN_WAIT`, 200 ms, and saves the
  burst memory), stop and join the network thread (at most
  `JOIN_LIMIT`), join the wake thread, `RenderHost::device_lost` (stops
  the WAV driver and finalizes the file), `RenderHost::shutdown`.
* **What the three tests share.** They are the only tests of the binary
  that stop their server within milliseconds of `Server::start`. libtest
  starts all tests at once on A (32 threads), so these three shutdowns
  run while about 18 other servers in the same process are starting
  (WAV files created, sockets bound, threads spawned, each network
  thread registering with MMCSS). The network thread's exit also runs
  `AvRevertMmThreadCharacteristics` (the priority guard) and closes the
  socket before `JoinHandle::is_finished` turns true, so "the loop
  returned" and "the thread finished" are different moments.
* **During run 24 the monitor's worst overshoot was 0.5 ms**, where
  loaded A normally delays most 2 ms sleeps by 10 ms or more. A test
  thread's sleeps were on time while the shutdown was slow.
* Candidate causes, none shown: no wake reached the receive (stop wake
  and 5 ms wakes lost, or `send_to` failing: `Waker::send_failures`);
  the loop returned but the thread's exit was slow (MMCSS revert, socket
  close, drop of the ingest state); the control thread's stop sequence
  or burst save; the WAV finalize or file close (new files, other files
  being created at the same moment); a process-wide lock.
* d2a788 (idle loop period) is a different mechanism (the wake thread's
  sleeps are late by the host's per-sleep delay); it is handled first and
  this story is blocked by it.

### Change

A. **Shutdown phase record (server).** The host thread measures each
   phase of the shutdown with `Instant` and keeps the result where a
   caller can read it after `ServerHandle::shutdown` returns:
   * control join; network stop (time waited, whether the thread was
     joined or left behind); wake thread join; device stop
     (`device_lost`); render host shutdown; total from the stop signal
     being seen by the host loop;
   * for the network stop also: `NetStats::passes` at the stop request
     and at the end of the wait (did any receive return?), the wake send
     failures in that time, and whether `net::run` had returned when the
     wait ended (one atomic store by the network thread right after
     `net::run` returns; no allocation, lock or log on that thread:
     PLAN §6 item 11, `CONTRIBUTING.md` "Real-time rules").
   The shape is the worker's choice (a `ShutdownTimings` value returned
   by a new `ServerHandle` method beside `shutdown`, or kept in the
   shared state behind a handle that outlives the call); `shutdown`'s
   signature and behaviour stay. The existing `server stopped` log line
   (host thread) gains the phase times as fields, and stays `info`.
   Document it in the "Shutdown" part of the `runtime.rs` module docs.
   No timing constant changes (`JOIN_LIMIT`, `SHUTDOWN_WAIT`,
   `CLOSE_DEADLINE`, `WAKE_INTERVAL`).

B. **The tests show it.** `common::stop_server` reads the record:
   `check_shutdown`'s failure message and the `SHUTDOWN ALLOWANCE` line
   carry the phases, and a shutdown of 500 ms or more that passes writes
   one uncaptured `SHUTDOWN SLOW <test>:` line with the time, the phases
   and the monitor's worst overshoot. The limit rule of 326842
   (`shutdown_limit`) does not change.

C. **Reproduce on loaded A** (section "Runs") and classify by the phase
   record:
   * **Server-controlled wait**: the time is in a wait the server chose
     (`JOIN_LIMIT` ran out because no receive returned, or the 200 ms or
     1 s control waits). That is a server defect. Find why (for a lost
     wake: send failures, passes, whether the datagram could have been
     consumed before the flag was set). Fix it in this PR if the fix
     stays within `crates/lanmixer/src/server/runtime.rs`,
     `runtime/net.rs`, `runtime/control.rs` or
     `crates/lanmixer-audio/src/{thread_priority,win_common}.rs`, has a
     regression test, and changes no SPEC behaviour beyond wording;
     otherwise file a story with the record and leave the test failing
     as it does today.
   * **One OS call**: the time is inside a single call the server must
     make (file close, thread exit, MMCSS revert, socket close). Record
     which, with the phase record of every occurrence. Do not change a
     bound here. If the server can avoid or reorder the call cheaply
     (same file limits as above), do it with a test; if not, file a story
     that proposes what a test could measure for it (Gate 1 decides
     there).
   * **Not reproduced**: A and B are the result. The next occurrence,
     here or in CI, names its phase.

D. **SPEC.** No change unless a fix alters behaviour stated in §4.D or
   the real-time section (line "shutdown waits at most 1 s for the
   thread before it goes on without it"); then the same PR updates it.

### Runs (A only, agent-run; no human step, no need for C)

Load: 32 `bash -c 'while :; do :; done'` loops started after the build
and stopped by the script (trap on exit), with a check that none is left;
CPU % before and with load in the summary (as `326842-runs/loaded.sh`
did; scratch scripts are not committed). **Before every loaded or timed
batch, check that no other timing or CPU-heavy run is active on A**
(`Get-Process cargo, rustc, clock_sim*, pipeline_sim*, skeleton*,
server_runtime*` from other worktrees) and wait for it; the orchestrator
confirms A is free. This story and d2a788 never run batches at the same
time (`lane:a-load`). Batch 1 takes about 2 h.

1. Loaded A, **150 runs** of the whole binary: `cargo test --locked
   --no-fail-fast -p lanmixer --test server_runtime` (the `skeleton`
   binary ran before it in e00bda's command and is not needed: the
   binaries run one after the other).
2. Loaded A, **500 runs** of the three tests alone: `cargo test --locked
   -p lanmixer --test server_runtime -- binds_only_bind_ip
   net_thread_priority oversized_datagrams_do_not_throttle`.
3. Optional, if 1 and 2 show nothing or to speed up a diagnosis: a
   temporary stress test that starts about 20 servers at once and stops
   three of them at once, in a loop, loaded. Not committed unless it
   becomes the regression test of a fix.
4. Idle A, 10 runs of the whole binary.
5. If a fix was made: batch 1 again (150 runs), and whichever of 2 or 3
   reproduced, at the same count.

**Reproduced** means: at least one shutdown of 1 s or more with no
credited monitor overshoot (a `check_shutdown` failure), with its phase
record. A `SHUTDOWN SLOW` line of 500 ms or more is a near miss: listed,
and used for the diagnosis, but it is not a reproduction. **Not
reproduced** means: none in batches 1 and 2 (at 3 runs in 96, the chance
of none in the 150 runs of batch 1 alone is under 1 %).

### Out of scope

* Raising `SHUTDOWN_BOUND`, `SHUTDOWN_ALLOWANCE_CAP` or `JOIN_LIMIT`, or
  adding a kind of evidence to `shutdown_limit`.
* The idle loop period (d2a788), the wake thread's priority, the tone
  and two-client rules.
* f181a5 (Gate 2 triage of PR #115) items.

## Acceptance

- [ ] A shutdown phase record exists (control join, network stop with joined or left behind, wake join, device stop, render host shutdown, total; for the network stop also passes before and after, wake send failures, and whether `net::run` had returned) and a test can read it after `ServerHandle::shutdown`; `shutdown`'s signature is unchanged; the `server stopped` line carries the phase times
- [ ] The network thread's part is one atomic store after `net::run` returns; the no-alloc tests of `runtime/net.rs` and `cargo test -p lanmixer --lib` pass
- [ ] Unit test `shutdown_is_bounded_and_finalizes_the_wav_when_no_wake_arrives` (`runtime.rs`) also asserts the record: network stop at least `JOIN_LIMIT`, left behind, `net::run` not returned, passes unchanged
- [ ] A test of a normal stop (`server_runtime.rs`, name of the worker's choice) asserts the record of a clean shutdown: joined, `net::run` returned, every phase present and their sum within the total
- [ ] `check_shutdown`'s failure message and the `SHUTDOWN ALLOWANCE` line give the phases; a passing shutdown of 500 ms or more writes one uncaptured `SHUTDOWN SLOW <test>:` line; `shutdown_limit` and `shutdown_limit_needs_a_stall` are unchanged
- [ ] Instrument check (temporary patch, not committed): a 1.2 s sleep before the WAV finalize fails `binds_only_bind_ip_and_reports_addresses` on idle A with a message that names the device stop phase; the message is in a note
- [ ] Loaded A, 150 whole-binary runs and 500 three-test runs: a note gives per batch the number of runs, failures by test, every `check_shutdown` failure and every `SHUTDOWN SLOW` line with its phase record, and says "reproduced" or "not reproduced" by the definition above
- [ ] If reproduced: a `--kind decision` note names the slow phase for each occurrence, classifies it (server-controlled wait, or one OS call) with the evidence, and says what was done: a fix with a named regression test, or a filed story id. If fixed: batch 1 again (150 runs) and the batch that reproduced show no shutdown of 1 s or more without credited overshoot, and the numbers are in the note
- [ ] If not reproduced: the note says so with the two tables and the slowest phase seen per phase; no bound, constant or SPEC text changed
- [ ] Idle A, 10 whole-binary runs pass; any `SHUTDOWN SLOW` or `SHUTDOWN ALLOWANCE` line in them is listed
- [ ] Other failures in the loaded batches are listed with test, message and records (d2a788 named where it matches) and not fixed here
- [ ] `git diff origin/dev --stat` shows only `crates/lanmixer/src/server/runtime.rs`, `runtime/net.rs`, `crates/lanmixer/tests/`, `.skald/`, plus the files of a fix within the limits of C and `docs/SPEC.md` only under D; `JOIN_LIMIT`, `SHUTDOWN_WAIT`, `CLOSE_DEADLINE`, `WAKE_INTERVAL`, `SHUTDOWN_BOUND` and `SHUTDOWN_ALLOWANCE_CAP` are unchanged
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` pass
- [ ] After the PR's CI run (orchestrator): CI green; any `SHUTDOWN SLOW` line of the Windows and Ubuntu jobs is copied to a note with its phases

## [fable] 2026-12-07 07:08 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVE with the body rewritten and the title changed. Checked against dev at ddaf13b (PR #115 merged), `runtime.rs`, `runtime/net.rs`, `runtime/control.rs`, `lanmixer-audio` `thread_priority.rs`, `tests/common/mod.rs`, `tests/server_runtime.rs`, SPEC §4.D and the real-time section, and the e00bda logs (before-loaded runs 10 and 29, after-loaded run 24).

1. **The premise "the network join limit was hit" is not established**, so the title no longer says it. The four log lines give 1.08, 1.20 to 1.25 and 1.49 s; a 1 s `JOIN_LIMIT` plus a fixed stop sequence would not spread like that, and nothing in a test shows which phase was slow (the server's warning is not captured). The first deliverable is a phase record of the shutdown that the tests print.
2. **What the three tests share** is that they stop within milliseconds of start, while about 18 other servers of the same test process are starting (libtest starts every test at once on 32 CPUs). The causes to tell apart are a lost wake, a slow exit of the network thread after its loop returned (MMCSS revert, socket close), the control stop sequence, and the WAV finalize. The record separates all four; "loop returned" and "thread finished" are recorded separately for that reason.
3. **Not the same cause as d2a788, two stories.** In run 24 the monitor's worst overshoot during the slow shutdowns was 0.5 ms, so the per-sleep delay behind d2a788 was absent at that moment, and it could not make a join take 1 s anyway. d2a788 is tests and SPEC only; this one changes the server.
4. **Order: d2a788 first; this story is blocked by it** (`skald block`). Shared test files, and A must be alone for each load batch. This story's 150-run batch then also exercises d2a788's `IDLE` line.
5. **Reproduction is rare (3 loaded runs in 96, none in the last 36), so acceptance fixes the counts and the definition**: 150 whole-binary and 500 three-test loaded runs; reproduced means a shutdown of 1 s or more with no credited monitor overshoot, with its phase record; a 500 ms `SHUTDOWN SLOW` line is a near miss only. "Not reproduced" is an accepted outcome: the instrument merges, no bound or constant changes, and the next occurrence names its phase.
6. **No bound is raised and no evidence kind is added here.** A server-controlled wait that runs out is a defect and is fixed here only if small (file limits in the body) with a regression test; a slow OS call is recorded and, unless cheaply avoidable, goes to a new story for a Gate 1 decision on what a test could measure.
7. **Real-time rules**: the network thread gets one atomic store after `net::run` returns; all timing and logging is on the host thread.
8. **Security (PLAN §6 item 15)**: no new input, socket or message; the record is local counters and durations.
9. Finishable on A alone, all agent-run; batch 1 is about 2 h and must not overlap any other timing or CPU-heavy run on A (a clock-sim batch was running at Gate 1). Tags `model:opus` (runtime, concurrency) and `lane:a-load`.

No question for the human.

## [agent] 2026-12-07 07:50 UTC
Occurrence on CI, not under load (orchestrator, 2026-12-07): PR #117 (story 1b66e7, clock-sim test code only) run 47773947753, job `check (ubuntu-latest)`, `server_runtime` test `raw_socket_session_writes_the_tone_to_the_wav` failed at `common/mod.rs:316`: "shutdown took 2.519918435s (limit 1s ...); 0 monitor overshoots of 20ms or more during the call credited ...; 0 overshoots of 10ms or more, ... worst overshoot 151.847µs". The tone attempt's STALLS line was clean (monitor worst 1.2 ms, sender 0.8 ms, WAV driver wake 0.4 ms, write 0.3 ms). The last telemetry line printed before the panic shows the slot `state=stalled fill_ms=995.29 underrun=1` (the sender had stopped). So a 2.5 s shutdown happened on a hosted Ubuntu runner with no host stall seen by the 2 ms monitor: the slow phase is in the server, and it is not specific to Windows or to all-core load. The full failed-job log is saved in the session scratchpad as `ci-47773947753-failed.log`. The failed job was re-run.

## [fable] 2026-12-07 08:34 UTC · decision
Amendments from the Gate 2 of PR #120 (d2a788, Fable), binding on the worker alongside the Gate 1 text:
1. The Requirements bullet that calls d2a788 "a different mechanism (the wake thread's sleeps are late by the host's per-sleep delay)" is disproven as stated: d2a788 found the idle loop slowed by up to 13 ms while the 2 ms monitor was on time. So "no monitor stall" does not clear thread scheduling in general; one thread of the process can be held back while a same-priority monitor thread is on time.
2. The stop wake is sent by the stopping thread (`request_stop` in `runtime/net.rs` `stop_threads`), not by the wake thread, so the wake thread matters only if that datagram is lost, and for its own join. No shared cause with d2a788 is shown.
3. Add "wakes sent during the network-stop wait" to the phase record, sharing one counter with story 498115 (the wake-thread instrument), so a record separates "no wake was sent" from "sent but the receive did not return".
4. Batch 1's note also tabulates the `IDLE` lines (runs with a loop period above 10 ms while the monitor is on time), giving 498115 a rate.
5. The CI occurrence (note above) was `raw_socket_session_writes_the_tone_to_the_wav`, a session with a stalled slot, not one of the three quick-stop tests; batch 2 (those three alone) does not cover that shape, batch 1 does.
The order d2a788, then f181a5, then 495628 stands (f181a5 also edits `check_shutdown` and `stop_server`).

## [agent] 2026-12-07 08:59 UTC
Second occurrence on an idle CI runner (orchestrator): PR #122 (story f181a5, test code only) run 47784957975, job 146512756977, `check (ubuntu-latest)`: `raw_socket_session_writes_the_tone_to_the_wav` failed at `common/mod.rs:374`, "shutdown took 1.106957514s (limit 1s ...); 0 monitor overshoots of 20ms or more ...; 0 overshoots of 10ms or more, ... worst overshoot 67.901µs". No `STALLS tone` line (the attempt failed at the shutdown, before the line is printed). Log saved in the session scratchpad as `f181a5-ci-check-ubuntu.log`. Together with run 47773947753 (2.52 s), the same test failed this way in 2 of the last few Ubuntu check runs, so this is now a CI flake for every PR and the priority of this story rises. Both occurrences are the tone-session test (a session whose slot is stalled after the sender stops), not the quick-stop tests.

## [opus-worker] 2026-12-07 10:01 UTC
Instrument in place (opus-worker). `ServerHandle::shutdown_with_timings` returns `(Result, Option<ShutdownTimings>)`; `ShutdownTimings` = control join, `net: NetStop` (waited, joined, `net::run` returned, passes before/after, wakes sent, wake send failures, wake join), device stop, render shutdown, total from the host loop seeing the stop. The `server stopped` line carries every field. The shared wake counter for 498115 is `Waker::wakes_sent()` (successful sends by the wake thread and `request_stop`; with `send_failures()` every `wake()` counts once); the record uses its difference over the network-stop wait (`NetStop::wakes_sent`).

Instrument check (acceptance 6, temporary patch not committed: `std::thread::sleep(1200 ms)` before `w.finalize()` in `lanmixer-audio/src/mock/engine.rs` `Stream::stop`), idle A, `binds_only_bind_ip_and_reports_addresses` failed with:

> shutdown took 1.2220698s (limit 1s: ...); 0 monitor overshoots of 20ms or more during the call credited ..., worst overshoot 2.0384ms: ; phases: control join 5.1µs; network stop 1.5666ms (joined, net::run returned, passes 2 -> 2, wakes sent 2, wake send failures 0); wake join 4.6191ms; device stop 1.2059474s; render shutdown 270µs; total 1.2124149s; outside the record 9.6549ms

With 600 ms instead the test passes and writes:

> SHUTDOWN SLOW binds_only_bind_ip_and_reports_addresses: shutdown took 621.7337ms; phases: ... device stop 605.1961ms; ... total 612.0095ms; outside the record 9.7242ms; worst monitor overshoot 994.1µs

Reading of the two CI occurrences (before any run): in both Ubuntu logs (runs 47773947753 and 47784957975) `raw_socket_session_writes_the_tone_to_the_wav` was the last test still running in `server_runtime` (every other test had reported `ok` 6 to 8 s earlier), so no other server of the process was starting or stopping. The 2.52 s case is longer than every server-chosen wait of the chain together (`SHUTDOWN_WAIT` 200 ms plus `JOIN_LIMIT` 1 s plus ticks), so at least 1.3 s of it was spent outside those waits. The only unbounded call in the chain on the WAV path is the finalize's `file.sync_all()` (`lanmixer-audio` `mock/wav.rs` `patch_sizes`) inside the device stop; on ext4 an fsync can wait for the writeback of other dirty data (cargo had just linked the test binaries). This is a hypothesis, not a measurement: the next CI occurrence's phase record (device stop vs network stop) decides it, and the PR's own CI run will print any `SHUTDOWN SLOW` line.

## [opus-worker] 2026-12-07 10:12 UTC
Idle reproduction on A (before the loaded batches; A was quiet at the start, 8 % CPU and no cargo or test process, but other workers may have built during the loop, so read it as "mostly idle"): 40 runs of `cargo test --locked -p lanmixer --test server_runtime -- raw_socket_session_writes_the_tone_to_the_wav --exact` at 3924a6c, with a temporary uncommitted patch that printed the time of the WAV finalize's `file.sync_all()` (`lanmixer-audio` `mock/wav.rs` `patch_sizes`). Result: 40 pass, 0 fail, no `SHUTDOWN SLOW` (>= 500 ms) or `SHUTDOWN ALLOWANCE` line. `sync_all` of the 5.4 MB WAV: 0.85 to 6.0 ms (median about 4.5 ms). So the tone-test shape does not reproduce on Windows/NTFS when idle, and fsync on A is fast; the fsync hypothesis for the Ubuntu cases (ext4 fsync waiting on other writeback right after cargo linked the binaries) is neither shown nor ruled out here. The phase record on this PR's own CI runs, and any later Ubuntu occurrence, decides it. Loaded batches 1 and 2 not started: waiting for the exclusive slot on A. Scripts: session scratchpad `495628-runs/loaded.sh` (326842's script, plus counts of `SHUTDOWN SLOW` and `IDLE` lines) and `495628-runs/tone-loop.sh`.
