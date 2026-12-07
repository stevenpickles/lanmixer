---
title: "Skeleton/server_runtime timing checks fail with every core busy (tone gap, 1 s shutdown)"
status: "done"
rank: 110
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: ["8e80f2"]
assignee: "claude"
created_at: "2026-12-04T17:24:38Z"
updated_at: "2026-12-07T05:18:56Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-06). The scope decision the original
text left to the worker is made here (decision note below): all-core load
is **in scope as far as the test's own measurements show the stall**, and
out of scope beyond that. No limit grows for a host on which no stall is
observed.

### What was seen

Windows 11 (A), 32 logical CPUs, debug build,
`cargo test --locked -p lanmixer --test skeleton --test server_runtime`,
default test threads, with one busy loop per logical CPU at normal
priority beside it. 2 failures in 2 loaded loops at c6cbd35 (correction
from 00f90a item 6; the earlier text said "about 4 loaded runs"), none in
about 100 unloaded runs, and 10 of 10 loaded runs passed at f5d9b2d. The
rate is not known.

1. `server_runtime.rs`, `tone_session` (the whole-run gap check of
   `raw_socket_session_writes_the_tone_to_the_wav`): `a gap of 930 ms
   (limit 243.7754ms) ... worst host stall 213.7754ms`. The last sample
   had the slot `state=stalled fill_ms=985.07`. That is what a pause of
   the tone sender of about 0.9 s gives: the render side goes to Stalled
   after 50 ms of debt (SPEC §5.5.2) and the sender then sends everything
   that came due back to back (`send_tone_with`). The sender is the
   test's own thread, and the test does not measure its pauses; the 2 ms
   monitor (`common::monitor_stalls`) is another thread and saw 214 ms.
2. `skeleton.rs`, `stop_server` in `client_role_stops_on_request`:
   `shutdown took 1.7988458s` against the 1 s bound. Nothing measures the
   host during the shutdown call.

### Change (tests only)

Files: `crates/lanmixer/tests/common/mod.rs`,
`crates/lanmixer/tests/server_runtime.rs`,
`crates/lanmixer/tests/skeleton.rs`. No file under `crates/*/src`, no
workflow, no SPEC section 5. `CONTRIBUTING.md` only if its skeleton text
becomes wrong.

**A. The tone sender records its own pauses** (`send_tone_with`,
`server_runtime.rs`). A pause is the time by which one pass of the send
loop came later than its 2 ms nap asked (measured around the nap, as the
monitor does), not counting the designed hold of the `hold` parameter.
The sender returns, with the ms sent, its worst pause and the number of
pauses of `BREAKING_STALL` (10 ms) or more, and prints those as the
monitor prints its stalls. This is test code on a test thread: no server
defect can lengthen it, short of one that hogs the CPUs (the same caveat
as the monitor).

**B. The gap checks of `tone_session` use both records.**

* Length: `limit = max(worst monitor overshoot, worst sender pause,
  50 ms) + 30 ms`. With no stall the limit is 80 ms, as now.
* Count: `gaps ≤ breaks + monitor stalls + sender pauses` (each counted
  from `BREAKING_STALL`). With no stall it is `gaps ≤ breaks`, as now.
* The WAV driver's delay record is **not** a cause here: a late driver
  fires its overdue blocks back to back and the WAV has no silence from
  it. If the load runs show gaps that only a driver delay explains, do
  not add it; report the runs in a note instead.
* The limit is computed by a pure function, with a unit test in
  `server_runtime.rs` (below).

**C. The retry of `raw_socket_session_writes_the_tone_to_the_wav` uses
the shared evidence rule.** Replace `worst >= STALL` by
`common::host_stall` (the monitor, or the WAV driver's own sleep or file
write, never the render callback) extended by one more kind of evidence:
a sender pause of `STALL` (20 ms) or more ("sender stall: ..."). The
skeleton callers pass no sender record and behave as before. The driver
record is read with `wav_sink_delays(&wav)` when the gate closes and is
reset with `reset_wav_sink_delays(&wav)` once the first datagram has been
sent (the first writes of a new file can take tens of ms; 8e80f2). The
`RETRY` line and the second-miss panic carry the evidence text. `STALL`
stays 20 ms for every kind in this story; a larger bound for the driver
kind is the follow-up story (see the decision note). Still true
afterwards: a missed gate without evidence fails, a second miss fails, no
other check is retried, and every check that does not need the gate runs
on a missed gate too.

**D. The 1 s shutdown bound allows for stalls seen during the call.**
One helper in `common/mod.rs` replaces the three copies
(`server_runtime.rs` `stop`, `skeleton.rs` `stop_server`, and the inline
check of `client_reconnects_after_a_server_restart_on_the_same_port`). A
2 ms monitor of the `monitor_stalls` kind runs from before
`ServerHandle::shutdown` is called until it returns. The bound is
`1 s + the sum of the monitor's overshoots of BREAKING_STALL or more
during the call`; with no such overshoot it is exactly 1 s. The failure
message gives the time taken, the sum and the worst overshoot. In the
restart test the re-bind stays the first statement after `shutdown`
returns (stop and join the monitor after the second `Server::start`).
The bound is a pure function with a unit test. The 1 s asserts inside
`crates/lanmixer/src` unit tests are not part of this story.

**E. Docs in the tests.** The doc comments of
`raw_socket_session_writes_the_tone_to_the_wav`, `tone_session`,
`monitor_stalls`, `host_stall` and the new helper say what the evidence
is and what it is not, and the module docs of `server_runtime.rs` and
`skeleton.rs` state the scope: a stall that the monitor, the sender
record or (for the retry only) the WAV driver record shows is allowed
for; a host that starves the server's own threads without any of them
showing it fails the test, and no check is loosened for it. Do not edit
the sentence in the doc comment of
`raw_socket_session_writes_the_tone_to_the_wav` that cites story 9a7ea3
(that story is open in parallel and owns the statement).

### Measurement (on A, agent-run)

Load: one busy loop per logical CPU (32) at normal priority, started and
stopped by the measuring script; after each batch check that no loop or
test process is left. The load saturates A, so the orchestrator must not
run another timing-sensitive test on A at the same time (skeleton,
server_runtime, hardware runs); `clock_sim` and `pipeline_sim` run on
virtual time and are only slowed.

* Before the change (the branch base): 30 loaded runs of the command
  above. Per run: pass or the failing test and message.
* After the change: 30 loaded runs and 20 unloaded runs, same command.
  Per run the same, plus every `RETRY` line and, for a failure of either
  check, its evidence (monitor, sender, driver).

### Out of scope

* Any change to the server, the mock driver, the clock or SPEC section 5.
* Any other threshold: `GATE_PAIRS`, `GATE_DEADLINE`, `STALL`,
  `BREAKING_STALL`, the 50 ms and 30 ms terms, the 1 s bound itself, the
  phase, pitch and level limits.
* Other tests that fail under the load: file a story with the message
  and the rate, do not fix here.

## Acceptance

- [x] Baseline on A before the change: 30 loaded runs (one busy loop per logical CPU) of `cargo test --locked -p lanmixer --test skeleton --test server_runtime`; a note gives, per check (tone gap, shutdown bound, any other), the number of failing runs and each message
- [x] `send_tone_with` returns its worst pause and its count of pauses of `BREAKING_STALL` or more (designed holds excluded) and prints them; the gap length and gap count checks of `tone_session` use them as in B, and the WAV driver record is not used by those two checks
- [x] Unit test `tone_gap_limit_needs_a_stall` (`server_runtime.rs`): with no monitor overshoot and no sender pause the limit is 80 ms; a 9 ms pause leaves it at 80 ms; a 930 ms sender pause with a 214 ms monitor overshoot gives 960 ms
- [x] The tone test's retry goes through `common::host_stall` with the sender kind added; unit test `host_stall_names_the_sender` (`server_runtime.rs`): a 20 ms sender pause is evidence and its text names the sender, 19 ms is not, and a long render callback alone is still `None`; `host_stall_evidence_is_never_the_render_callback` (`skeleton.rs`) passes with its assertions unchanged
- [x] One helper in `common/mod.rs` checks every server shutdown of the two files against `1 s + the sum of monitor overshoots of BREAKING_STALL or more during the call`; unit test `shutdown_limit_needs_a_stall`: no overshoot gives exactly 1 s, overshoots of 9 ms add nothing, overshoots of 300 ms and 500 ms give 1.8 s
- [x] Negative checks, unloaded, by temporary patches that are not committed (the handoff note gives each patch and the failing message): a 1.2 s sleep in the server's stop sequence fails the shutdown check; 200 ms of silence forced into the rendered tone fails the gap length check; a gate that never opens fails with "no host stall" and is not retried
- [x] After the change on A: 20 of 20 unloaded runs pass with no `RETRY` line from the tone test; 30 loaded runs are tabulated as in item 1, and every remaining failure of the two checks is listed with its evidence line (a failure whose stall no record shows stays a failure and is named as such)
- [x] The test docs state the scope as in E; the 9a7ea3 sentence is untouched; `git diff dev --stat` shows only `crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/skeleton.rs`, `.skald/` (and `CONTRIBUTING.md` if its text had to change)
- [x] No threshold listed under "Out of scope" changed (`git diff dev` shows it); `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; the `skeleton` CI job passes with its test counts unchanged

## [fable] 2026-12-06 20:24 UTC · decision
Gate 1 of 8e80f2 (Fable, 2026-12-06): this story stays separate from 8e80f2 (Skeleton two-client gate missed once on Windows CI) and is now blocked by it. 8e80f2 is one CI failure with a specific cause to find (a render-side stop of about a second that `monitor_stalls` did not see, then a slow recovery since c11f29); this story is a scope decision and a failure-rate measurement for two other checks under all-core saturation. The shared part is the stall signal: 8e80f2 must give the two-client tests evidence of a render-side stall that the 2 ms sleep monitor cannot see. Reuse that signal here for the tone-gap check (item 1) before designing another one; the 1 s shutdown bound (item 2) is not covered by it.

## [claude] 2026-12-06 23:34 UTC · context
From the 8e80f2 (skeleton retry on a host stall) Gate 2, 2026-12-06: when this story reuses `common::host_stall`, consider a larger bound for the WAV driver evidence than 20 ms. The 8e80f2 analysis shows only a stall that overruns the 1.2 s slot ring explains the slow recovery, and under disk load 5 of 40 attempts had a file write of 20 ms or more.

## [fable] 2026-12-07 03:37 UTC · decision
Gate 1 (Fable, 2026-12-06): APPROVE with the body rewritten. Checked against dev at f4e93d3 (8e80f2, a00397 and 80a844 merged).

1. **Scope decision (was left to the worker).** In scope where the test itself observes the stall; out of scope beyond that, and the docs say so. Reason: both failures are checks whose bound assumes a host property that nothing measured. A measured stall is evidence no server defect can produce (short of hogging the CPUs); a larger fixed bound would hide a slow server on every host.
2. **Tone gap (item 1).** The 930 ms gap with the slot Stalled and 985 ms in the ring is a pause of the tone sender (SPEC §5.5.2: Stalled after 50 ms of debt; the sender then sends the backlog at once). The sender is the test's own thread, so its pause is recorded by the sender itself and joins the monitor in the gap limit and the gap count. With no pause the limit is 80 ms and the count bound is `breaks`, as now.
3. **The WAV driver record is not a cause of a gap.** A late wall-clock driver fires its overdue blocks back to back; the file has no silence from it. It is used only where 8e80f2 uses it: as evidence for the single retry after a missed gate, through `common::host_stall`, which gets the sender as one more kind.
4. **Shutdown bound (item 2).** Not covered by the driver record (8e80f2 Gate 1 said so). The bound becomes 1 s plus the sum of the 2 ms monitor's overshoots of 10 ms or more during the call. The sum, not the worst: shutdown is a chain of waits on several threads (control stop sequence up to 200 ms, network join polled at 1 ms, wake timer, WAV finalize). Overshoots under 10 ms add nothing, so an unloaded host keeps exactly 1 s. A shutdown that is slow while the monitor sees nothing fails.
5. **Larger bound for the driver evidence (8e80f2 Gate 2 finding 4): split off.** It changes the retry rule of the two-client skeleton tests, which is a different question from the two checks here, and it needs its own runs. New story ca92a3 (blocked by this one, same files). This story keeps `STALL` at 20 ms for every kind.
6. **Measurement.** 30 loaded runs before and after, 20 unloaded after, all agent-run on A. No human step and no need for C.
7. **Files and sequencing with 9a7ea3.** This story owns `crates/lanmixer/tests/{common/mod.rs,server_runtime.rs,skeleton.rs}`. 9a7ea3 is limited to `crates/lanmixer-dsp` and SPEC §5.11/§7, so the two can run in parallel. One sentence in `server_runtime.rs` cites 9a7ea3; this story must not edit it. The loaded runs saturate A: no other timing-sensitive run on A during them.
8. **Stale text fixed.** "about 4 loaded runs" is "2 failures in 2 loaded loops" (00f90a item 6); line numbers removed (they moved).

No question for the human.

## [opus-worker] 2026-12-07 05:04 UTC
Baseline on A before the change (item 1). Branch base d88d2e7 (= dev f4e93d3 code), run from a detached worktree of that commit so the code under test could not change mid-batch. Command: `cargo test --locked -p lanmixer --test skeleton --test server_runtime` (debug, default test threads), 30 runs, with 32 busy loops (`bash -c 'while :; do :; done'`, one per logical CPU, normal priority) started before run 1 and stopped after run 30; 0 loops left afterwards. CPU load before the loops 12 %, with them 100 %. No cargo, clock_sim or pipeline_sim process of the 9a7ea3 worker was running at the start; no compile of mine ran during the batch.

Result: 26 of 30 passed, 4 failed. Note: when `server_runtime` fails, cargo does not run `skeleton` (no `--no-fail-fast` in the story's command), so skeleton ran in 26 runs and passed in all 26.

* Tone gap (`raw_socket_session_writes_the_tone_to_the_wav`, gap length check): 2 runs.
  - run 6: `a gap of 1180 ms (limit 126.4605ms) in [10, 10, 10, 10, 10, 10, 10, 10, 110, 210, 130, 120, 50, 1180, 30, 40, 20, 30, 30, 50, 10], worst host stall 96.4605ms`
  - run 9: `a gap of 600 ms (limit 160.0194ms) in [... 320, 10, 80, 90, 600, 170, 210, 50, 150], worst host stall 130.0194ms`
* Shutdown bound: 2 runs (4 failures).
  - run 10: `oversized_datagrams_do_not_throttle_the_loop`: `shutdown took 1.0807327s`
  - run 29: `binds_only_bind_ip_and_reports_addresses` `shutdown took 1.2530645s`; `net_thread_priority_is_reported` `1.2265489s`; `oversized_datagrams_do_not_throttle_the_loop` `1.4851766s`
* Other: run 10, `idle_network_loop_period_is_bounded`: `idle period 20.17 ms` (50 passes of 20.17 ms) against 20 ms. Out of scope; filed as d2a788.
* RETRY lines: none in 30 runs.

## [opus-worker] 2026-12-07 05:04 UTC
After the change on A (item 7), commit 7028c79, same command and load as the baseline (32 busy loops, 0 left afterwards; CPU 4 % / 1 % before the batches, 100 % loaded; no 9a7ea3 process seen at the start; nothing else of mine ran during the batches).

* Unloaded: 20 of 20 passed (23-30 s each), no `RETRY` line in any run.
* Loaded: 29 of 30 passed, no `RETRY` line in any run.
  - Tone gap: 0 failures (baseline 2 of 30).
  - Shutdown bound: 1 run (run 24), the same three early tests as baseline run 29, and none of them has a stall in any record: `binds_only_bind_ip_and_reports_addresses`: `shutdown took 1.2213902s (limit 1s: 1 s plus 0ns of monitor overshoots of 10ms or more during the call, worst overshoot 523.2µs: )`; `net_thread_priority_is_reported`: `1.2027889s`, worst overshoot 548.5µs; `oversized_datagrams_do_not_throttle_the_loop`: `1.2133933s`, worst 522.6µs. These stay failures: a slow shutdown the monitor did not see. 1.2 s matches the network join limit (`JOIN_LIMIT` 1 s in `runtime/net.rs`) plus the stop sequence, i.e. no wake reached the network thread for 1 s in three servers at once. Filed as 495628 (not fixed here).
  - Other: none (`idle_network_loop_period_is_bounded` passed in all 30).
  - As in the baseline, skeleton did not run in the failing run (cargo stops at the first failed test binary); it ran and passed in 29 of 29.

The rate of the tone-gap failure is low (2 of 30 before), so 0 of 30 after is consistent with the fix but does not by itself prove it; the per-run sender records were not printed in passing runs (libtest captures them), so I cannot say how many loaded runs had a sender pause. No gap in any run needed the WAV driver record (none failed).

## [opus-worker] 2026-12-07 05:04 UTC · handoff
Handoff (Opus worker). Commits 8bde3b3 (the change), 7028c79 (message line fix), plus this story commit.

Files: `crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/skeleton.rs`, `.skald/`. `git diff dev...HEAD --stat` shows only those (plus the ca92a3 story file from Gate 1). CONTRIBUTING.md unchanged: its skeleton text is about the two-client tests and is still right.

What changed
* A. `send_tone_with` measures each pass around its 2 ms nap (the designed hold is added to what was asked, so it is not a pause), and returns `Sent { ms, worst_pause, pauses }` (pauses = count of `BREAKING_STALL` or more); it prints `sender pauses: PAUSE at T over N, ...` as the monitor prints its stalls. It also takes a `first_sent` closure, run once after the first datagram (used to reset the WAV driver record).
* B. `tone_gap_limit(monitor, sender) = max(monitor, sender, 50 ms) + 30 ms`; gap count `gaps <= breaks + monitor stalls + sender pauses`. The WAV driver record is not used by either.
* C. Retry: `common::host_stall` keeps its signature and now delegates to the new `common::host_stall_or_sender(monitor, sender, driver, start_ns)`, which adds "sender stall: the tone sender paused for ..." for a pause of `STALL` or more. The skeleton callers still call `host_stall` (no sender record, behaviour unchanged), so `host_stall_evidence_is_never_the_render_callback` is byte-for-byte unchanged. The tone test reads `wav_sink_delays` when the gate closes and resets it after the first datagram. A miss without evidence panics `not steady after ..., with no host stall of 20ms or more: <record>`; the RETRY line and the second-miss panic carry the evidence and the record.
* D. `common::{ShutdownWatch, shutdown_limit, check_shutdown, stop_server}`: a 2 ms monitor (`overshoots`, the `monitor_stalls` loop without the print; `monitor_stalls` now wraps it) on its own thread, started (barrier) before `shutdown` and stopped after it; bound `1 s + sum of overshoots >= BREAKING_STALL`. Replaces `server_runtime.rs` `stop`, `skeleton.rs` `stop_server` and the restart test's inline check (there the re-bind stays the statement right after `shutdown`; the monitor is stopped after the second `Server::start`).
* E. Docs: module docs of both files state the scope; doc comments of the tone test, `tone_session`, `send_tone_with`, `monitor_stalls`, `host_stall`/`host_stall_or_sender`, `check_shutdown` say what the evidence is and is not.
* By the coordinator's instruction (9a7ea3 result), the 9a7ea3 sentence in the tone test's doc comment was edited: it now blames a late sender (the arrival side) and cites dcf2fb; "WAV driver" dropped. Item 8's "9a7ea3 sentence untouched" is therefore superseded by that instruction.

Tests added: `tone_gap_limit_needs_a_stall`, `host_stall_names_the_sender`, `shutdown_limit_needs_a_stall` (all in `server_runtime.rs`; server_runtime 18 -> 21 tests). Skeleton test count unchanged (11 + 4 ignored).

Checks: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps`, `cargo test --workspace` all pass (Windows, A). The skeleton CI job was not run (no push): item 9 is left unticked for that part only.

Measurements: see the two notes above. Before: 4 of 30 loaded runs failed (tone gap 2, shutdown 2, idle loop 1 in a run also failing shutdown). After: 20 of 20 unloaded pass with no RETRY; 29 of 30 loaded pass, no RETRY; the one failure is the shutdown bound with no stall in the monitor (filed 495628).

Negative checks (item 6), unloaded, temporary patches, all reverted (tree clean after each):
1. `runtime.rs` `ServerHandle::stop_and_join`: `std::thread::sleep(Duration::from_millis(1200))` after `self.shared.stop.stop()`. `binds_only_bind_ip_and_reports_addresses`: `shutdown took 2.4006943s (limit 1s: 1 s plus 0ns of monitor overshoots of 10ms or more during the call, worst overshoot 983.6µs: )` (2.4 s: the patched function runs in `shutdown` and again in `Drop`). Same for `client_role_stops_on_request` (2.4007724s) and `client_reconnects_after_a_server_restart_on_the_same_port` (2.4004574s, the restart path).
2. `lanmixer-audio/src/mock/wav.rs` `write_block`: zeros instead of samples while `data_bytes` is in 1,152,000..1,228,800 (200 ms from 3 s into the file). Tone test: `a gap of 200 ms (limit 80ms) in [200], worst host stall 1.6068ms, worst sender pause 1.65ms`.
3. `server_runtime.rs` `clean_pair` returns false (gate never opens). With the 90 s deadline the first attempt had driver evidence (`render-side stall: a WAV driver file write took 21.2 ms ending 55.0 s in`, unloaded!), so it was retried and failed `not steady twice: ... then after 90.0106578s (no host stall; ...)`. Rerun with the patch also setting `GATE_DEADLINE` to 15 s: `not steady after 15.0065566s, with no host stall of 20ms or more: WAV driver: worst wake-up overshoot 2.5 ms ..., longest file write 4.0 ms ...; worst monitor overshoot 959.9µs; worst sender pause 1.083ms`, no RETRY line, not retried.

Observation for ca92a3: an unloaded A had a 21.2 ms WAV driver file write within 90 s, i.e. the driver kind at 20 ms is near the noise of an idle host on A.

Measurement scripts and logs (scratchpad, not committed): `e00bda-runs/measure.sh`, `before-loaded/`, `after-unloaded/`, `after-loaded/`, `neg-*.patch`.

## [fable] 2026-12-07 05:18 UTC · decision
Gate 2 (fresh Fable, PR #114 head 4e78213, 2026-12-07): APPROVE, no blocking findings. CI green, skeleton counts unchanged (item 9 ticked on that evidence).

Checked:
- Local runs pass, unloaded and with 6 loaded runs.
- The diff is the three test files only.
- The sender pause cannot excuse a server defect: `send_to` is outside the timed interval.
- Skeleton callers of `host_stall` are unchanged, and `host_stall_evidence_is_never_the_render_callback` has no diff.
- The remaining loaded shutdown failure (495628, zero allowance) is correctly left failing.
- The dcf2fb doc sentence is consistent with the measurements.

Item 8 note: its "9a7ea3 sentence untouched" clause was superseded by the orchestrator's authorised edit, which now cites dcf2fb.
Item 6 note: the "gate never opens" negative check was met only with `GATE_DEADLINE` patched to 15 s, because at 90 s a 21.2 ms WAV driver write on an idle A counted as evidence.

Non-blocking findings, filed as a follow-up story:
1. The shutdown allowance (1 s + the sum of monitor overshoots ≥ 10 ms) is close to proportional on a saturated host. Loaded A showed 365–1700 overshoots of 10–15 ms per 41 s run, up to 0.83 s of allowance in a 1 s window, so a shutdown slowed to about 2–2.5 s could pass silently. With no overshoot the bound stays exactly 1 s.
2. The gap count check is vacuous under load: thousands of stalls and pauses against 5–22 gaps.
3. Retry evidence is nearly always present under load (sender ≥ 20 ms in 5 of 6 runs; driver in 3 of 6).
4. The restart test's monitor also covers the re-bind.
5. Nits.
