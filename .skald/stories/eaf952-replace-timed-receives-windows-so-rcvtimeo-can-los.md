---
title: "Replace timed receives: Windows SO_RCVTIMEO can lose data (error 997)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: []
assignee: "opus-recv"
created_at: "2026-12-02T15:11:11Z"
updated_at: "2026-12-02T15:16:58Z"
---
## Requirements

On Windows a receive whose `SO_RCVTIMEO` expires as data arrives can return raw error 997 (`WSA_IO_PENDING`) and lose that data. Found by the fa9678 worker (TCP 6 errors in about 460k messages; UDP 9 datagrams in 1.87M) and reproduced by Fable in PR #73 round 3 (UDP: 1 error, exactly 1 missing datagram in 48,018; 0 missing with a blocking receive). Impact: client control session drops (estimated about one per 15-25 hours per client), an occasional lost audio datagram on the server, and a 1 ms error sleep that delays arrival stamps.

Design (Fable, no new dependencies, no `unsafe`):

1. **Server network thread:** blocking `recv_from` with no timeout, plus a small timer thread that sleeps 5 ms and sends a 1-2 byte wake datagram to the socket's own address (loopback when bound to 0.0.0.0). A datagram from that source is a tick: no counters, then the existing time-gated poll. It must never be counted as `malformed` or `unknown_session`. A spoofed or dropped wake is harmless (the poll is time-gated; a full buffer means data is already waking the loop). Stop: set the flag and send one wake. Do not use non-blocking plus `sleep(1 ms)` here: measured arrival p99 1.56 ms, over the SPEC §5.11 0.6 ms budget.
2. **Client control session:** non-blocking TCP with `thread::sleep(2 ms)`, in the session poll and the `close_with` linger loop. This also closes fa9678 N6.
3. **Windows idle-loop bound:** return it to ≤ 20 ms (Fable measured 5.97 ms max with the wake) in the test, SPEC §4.D, and 0a9415 acceptance wording. The 35 ms relaxation was a human decision of 2026-12-02 made because of timer granularity; this only tightens it.
4. Raw error 997 becomes a counted anomaly, not a silent `Other`; remove the 1 ms sleep on that path.

## Acceptance

- [ ] No `SO_RCVTIMEO` on any runtime receive path (server UDP, client TCP)
- [ ] Server: wake datagrams never counted; spoofed wake and stop tests; idle loop period ≤ 20 ms on Windows and Linux; no allocation, lock or log on the per-datagram path; arrival stamps not delayed (report p99 against the current code)
- [ ] Client: session poll and linger loops work non-blocking; existing client tests pass; ping cadence reported
- [ ] Windows soak test (ignored by default, run in release) with traffic timed to race the old timeout: zero lost datagrams, zero 997
- [ ] SPEC §4.D wording updated (only that sentence); 1-line note on 0a9415
- [ ] fmt, clippy -D warnings, test (debug + release), doc -D warnings, `cargo deny check`, all `--locked`; `cargo test -p lanmixer` on Linux

## [claude] 2026-12-02 15:11 UTC · decision
Gate 1: design authored by Fable in PR #73 round 3 (measured comparison of three designs); treated as pre-reviewed (PLAN section 3).
