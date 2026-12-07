---
title: "Skeleton/server_runtime timing checks fail with every core busy (tone gap, 1 s shutdown)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: ["8e80f2"]
assignee: "claude"
created_at: "2026-12-04T17:24:38Z"
updated_at: "2026-12-07T03:39:31Z"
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

- [ ] Baseline on A before the change: 30 loaded runs (one busy loop per logical CPU) of `cargo test --locked -p lanmixer --test skeleton --test server_runtime`; a note gives, per check (tone gap, shutdown bound, any other), the number of failing runs and each message
- [ ] `send_tone_with` returns its worst pause and its count of pauses of `BREAKING_STALL` or more (designed holds excluded) and prints them; the gap length and gap count checks of `tone_session` use them as in B, and the WAV driver record is not used by those two checks
- [ ] Unit test `tone_gap_limit_needs_a_stall` (`server_runtime.rs`): with no monitor overshoot and no sender pause the limit is 80 ms; a 9 ms pause leaves it at 80 ms; a 930 ms sender pause with a 214 ms monitor overshoot gives 960 ms
- [ ] The tone test's retry goes through `common::host_stall` with the sender kind added; unit test `host_stall_names_the_sender` (`server_runtime.rs`): a 20 ms sender pause is evidence and its text names the sender, 19 ms is not, and a long render callback alone is still `None`; `host_stall_evidence_is_never_the_render_callback` (`skeleton.rs`) passes with its assertions unchanged
- [ ] One helper in `common/mod.rs` checks every server shutdown of the two files against `1 s + the sum of monitor overshoots of BREAKING_STALL or more during the call`; unit test `shutdown_limit_needs_a_stall`: no overshoot gives exactly 1 s, overshoots of 9 ms add nothing, overshoots of 300 ms and 500 ms give 1.8 s
- [ ] Negative checks, unloaded, by temporary patches that are not committed (the handoff note gives each patch and the failing message): a 1.2 s sleep in the server's stop sequence fails the shutdown check; 200 ms of silence forced into the rendered tone fails the gap length check; a gate that never opens fails with "no host stall" and is not retried
- [ ] After the change on A: 20 of 20 unloaded runs pass with no `RETRY` line from the tone test; 30 loaded runs are tabulated as in item 1, and every remaining failure of the two checks is listed with its evidence line (a failure whose stall no record shows stays a failure and is named as such)
- [ ] The test docs state the scope as in E; the 9a7ea3 sentence is untouched; `git diff dev --stat` shows only `crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`, `crates/lanmixer/tests/skeleton.rs`, `.skald/` (and `CONTRIBUTING.md` if its text had to change)
- [ ] No threshold listed under "Out of scope" changed (`git diff dev` shows it); `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; the `skeleton` CI job passes with its test counts unchanged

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
