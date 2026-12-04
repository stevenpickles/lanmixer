---
title: "Replace timed receives: Windows SO_RCVTIMEO can lose data (error 997)"
status: "done"
rank: 380
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-recv"
released: "0.1.0"
created_at: "2026-12-02T15:11:11Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

On Windows a receive whose `SO_RCVTIMEO` expires as data arrives can return raw error 997 (`WSA_IO_PENDING`) and lose that data. Found by the fa9678 worker (TCP 6 errors in about 460k messages; UDP 9 datagrams in 1.87M) and reproduced by Fable in PR #73 round 3 (UDP: 1 error, exactly 1 missing datagram in 48,018; 0 missing with a blocking receive). Impact: client control session drops (estimated about one per 15-25 hours per client), an occasional lost audio datagram on the server, and a 1 ms error sleep that delays arrival stamps.

Design (Fable, no new dependencies, no `unsafe`):

1. **Server network thread:** blocking `recv_from` with no timeout, plus a small timer thread that sleeps 5 ms and sends a 1-2 byte wake datagram to the socket's own address (loopback when bound to 0.0.0.0). A datagram from that source is a tick: no counters, then the existing time-gated poll. It must never be counted as `malformed` or `unknown_session`. A spoofed or dropped wake is harmless (the poll is time-gated; a full buffer means data is already waking the loop). Stop: set the flag and send one wake. Do not use non-blocking plus `sleep(1 ms)` here: measured arrival p99 1.56 ms, over the SPEC §5.11 0.6 ms budget.
2. **Client control session:** non-blocking TCP with `thread::sleep(2 ms)`, in the session poll and the `close_with` linger loop. This also closes fa9678 N6.
3. **Windows idle-loop bound:** return it to ≤ 20 ms (Fable measured 5.97 ms max with the wake) in the test, SPEC §4.D, and 0a9415 acceptance wording. The 35 ms relaxation was a human decision of 2026-12-02 made because of timer granularity; this only tightens it.
4. Raw error 997 becomes a counted anomaly, not a silent `Other`; remove the 1 ms sleep on that path.

## Acceptance

- [x] No `SO_RCVTIMEO` on any runtime receive path (server UDP, client TCP)
- [x] Server: wake datagrams never counted; spoofed wake and stop tests; idle loop period ≤ 20 ms on Windows and Linux; no allocation, lock or log on the per-datagram path; arrival stamps not delayed (report p99 against the current code)
- [x] Client: session poll and linger loops work non-blocking; existing client tests pass; ping cadence reported
- [x] Windows soak test (ignored by default, run in release) with traffic timed to race the old timeout: zero lost datagrams, zero 997
- [x] SPEC §4.D wording updated (only that sentence); 1-line note on 0a9415
- [x] fmt, clippy -D warnings, test (debug + release), doc -D warnings, `cargo deny check`, all `--locked`; `cargo test -p lanmixer` on Linux

## [claude] 2026-12-02 15:11 UTC · decision
Gate 1: design authored by Fable in PR #73 round 3 (measured comparison of three designs); treated as pre-reviewed (PLAN section 3).

## [opus-recv] 2026-12-02 15:47 UTC · handoff
Implemented the Gate 1 design. No new dependency, no `unsafe`. Not pushed.

## What changed
- `server/runtime/net.rs`: blocking `recv_from` without a timeout. `Waker` (own socket; target = the audio address, or loopback when bound to 0.0.0.0), `run_wake_timer` (thread `lanmixer-wake`, 5 ms), `request_stop` (flag + one wake). A wake is a datagram with the waker's exact source address and port AND the exact 2-byte payload; it is matched after the arrival stamp, touches no counter, slot or clock, and only leads to the existing gated poll. Anything else (same bytes from another socket, or the wake source with other bytes or sizes) is handled as before. The wake timer runs until the network thread has exited, so a lost stop wake is made up for within about 5 ms.
- Error 997 counts `NetStats::io_pending`, without the sleep; `RuntimeStats::recv_io_pending`, and one `warn` at shutdown if not 0. `WouldBlock`/`TimedOut` are now unexpected, so they take the 1 ms sleep (no spin). `RuntimeStats::network_polls` is new.
- `client/session.rs`: non-blocking TCP, 2 ms sleep in the poll and the linger loop. `SO_SNDTIMEO` does nothing on a non-blocking socket, so `send` retries on `WouldBlock` and fails after 2 s without progress. Closes fa9678 N6.

## Finding: the loss is larger than recorded, and mostly has no error code
The server calls `recv_from`. With a timeout, `recv_from` lost data as an ordinary timeout, with NO 997. Error 997 appears with `recv`, which the r3 probe used. Probe (p.rs), random 0-20 ms gaps, 8 pairs, 60 s, 48,018 datagrams: `recv` 3 missing with 3 x 997; `recv_from` 102 missing with 0 x 997; `recv_from` + wake 0 missing. So the 997 counter would not have seen most of the old server losses. Removing the timeout removes both kinds.

## Measurements (Windows 11, release unless noted)
- Soak `soak_receives_lose_nothing` (16 loops, 120 s): 191,667 sent, 191,667 received, 0 lost, 0 x 997, 557,746 passes. Control (same test, 5 ms read timeout put back, no wake timer): 191,171 received, 496 lost, 0 x 997, test fails. One run of each.
- Arrival stamp minus send time, real loop (temporary instrumentation, 4 loops, 30 s, one run each), before -> after. Random gaps (11,903 sent): p50 20 -> 18 us, p99 48 -> 39, p99.9 156 -> 105, max 293 -> 219; received 11,877 -> 11,903. Bursts of 10 per 10 ms (120,000 sent): p50 19 -> 19, p99 63 -> 43, p99.9 108 -> 99, max 263 -> 310; received 119,998 -> 120,000. Budget 600 us p99. Single machine, unloaded.
- Idle loop (debug): 15.39 ms -> 5.16-5.21 ms per pass on Windows, polls the same. Linux (Docker, WSL2): 5.10 ms, also bound to 0.0.0.0.
- Ping spacing at 500 ms (debug, Windows): before, mean 501.1-503.0 ms, gaps 490.0-511.0 (3 runs); after, mean 500.02-500.63 ms, gaps 498.4-502.0 (10 runs). Linux after: mean 500.3 ms, gaps 498.4-501.3.

## Verification
- `--locked`: fmt, clippy -D warnings, doc -D warnings, `cargo deny check`; workspace tests on Windows 637 passed, 0 failed in debug and in release. After those test runs only a comment in net.rs changed (fmt, clippy and doc were run again).
- Linux Docker rust:1.100: `cargo test --locked -p lanmixer` green, then lib + server_runtime 4 more times, 0 failures.
- Windows, debug, nothing else building: `server_runtime` 10 times and the client lib tests 10 times, 0 failures for every test. Not repeated 10 times in release.
- Mutants killed on Windows: wake counted as malformed; wake skips the poll; wake resets the gate; wake bypasses the gate; stop without a wake; read timeout on the server socket (behavioural and static test); wake matched by payload only; by source only; no wake timer; 997 as Other; send gives up at once on WouldBlock; send never times out; linger ends at WouldBlock. Client read timeout instead of non-blocking: 10 tests failed, and the run was ended at 150 s because others hung. Client partial write dropped: SURVIVED on Windows (no partial write occurred there), KILLED on Linux.
- Not tested: error 997 reaching the counter in the live loop (only its classification is), and 0.0.0.0 on Windows (firewall prompt).

## SPEC gaps (not edited; only the 4.D loop-period sentence was)
1. 4.D "blocking receive with a 5 ms read timeout" and 5.1 "exactly one bounded blocking call: the receive with its 5 ms timeout" are now wrong: the receive has no timeout and is bounded by the 5 ms wake. CONTRIBUTING and PLAN item 11 were not changed.
2. 4.A.6 "Send timeout 2 s (`SO_SNDTIMEO`)": the client (as already the server) applies it in the send loop, per 2 s without progress.
3. 5.12 has no counter for 997; it is not in the 1 Hz summary.
4. If the host blocks the wake datagrams (a firewall that filters a host's own traffic), an idle loop does not poll and a shutdown without UDP traffic hangs, because the network thread is joined without a limit. Not seen here; a startup self-check or a bounded join would close it.

## [opus-recv] 2026-12-02 16:14 UTC · handoff
Gate 2 round 1 (PR #75, CHANGES REQUIRED): B1, B2, B3, N1 and N3 addressed. `origin/dev` was already merged.

- B1: the test now wakes in a loop until a poll has run. Every new or changed test was run alone (one exact filter per process), 6 times in debug and 6 times in release on Windows: 17 tests, 0 failures. On Linux the five loop, stop and shutdown tests ran alone 3 times each, 0 failures.
- B2: `net::stop_threads` waits at most 1 s (`JOIN_LIMIT`) for the network thread, then the host warns and leaves it behind; `device_lost()` runs and the WAV is finalized. `Waker::send_failures` is in `RuntimeStats::wake_send_failures`, with one `warn` at shutdown if not 0. Seam: `bind_inner` takes an optional `Waker`; the test one sends to the broadcast address without `SO_BROADCAST`, so every send fails in the OS and nothing reaches the network.
  - Normal path: unchanged (under 1 s, asserted by every `server_runtime` test). Worst case: the 200 ms release wait + 1 s + ticks, about 1.3 s plus the device stop (computed). Measured without connections and without wakes: 1.01 s on Windows, 1.02 s on Linux. This is the only case over 1 s.
  - A left-behind thread keeps the audio socket until a datagram arrives or the process exits, so an in-process restart on the same port fails until then.
- B3: SPEC 4.D, 5.1, 5.3.4 and 4.A.6 sentences updated. This goes beyond acceptance item 5 ("only that sentence"); the orchestrator, who set that limit, extended it at Gate 2. The section 8 real-time row needs no change: it is about audio threads and, for the network thread, only priority and allocation.
- N1: `the_wake_timer_runs_until_the_network_thread_exits` (a stand-in network thread that needs 10 wakes after the stop).
- N3: the static scan covers `crates/lanmixer/src` only, and its doc says so. Test-only timed receives remain in `tests/server_runtime.rs` and `tests/config_cli.rs` (TCP, their own sockets).

Mutants, all KILLED: unbounded join (test reports a hang at 10 s); send failures not counted; device not stopped (WAV not finalized); timer joined before the network thread.

Verification, `--locked`: fmt, clippy, doc, deny; workspace tests 639 passed, 0 failed in debug and in release; `server_runtime` 10 times on Windows (debug, nothing else building), 0 failures, idle loop 5.16-5.24 ms; Linux Docker rust:1.100 `cargo test -p lanmixer` green. The soak and the arrival-stamp measurements were not repeated: the receive loop itself did not change.

Follow-ups, not done: a startup self-check that a wake arrives (today a failure is only reported at shutdown); a 997 counter in SPEC 5.12 and the 1 Hz summary. SPEC section 8, security row, "A missing read timeout": left as is; it can only mean the control-plane deadlines of 4.A.6 now.

## [fable] 2026-12-02 16:26 UTC · decision
Gate 2 round 2 (Fable): APPROVE. Every new test passes alone; shutdown without wakes 1.01 s; 120 same-port restarts with 0 failures; detach safe; SPEC diff is exactly the four sentences; 7/8 mutants killed (survivor filed). Follow-up: ddd8e7.
