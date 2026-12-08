---
title: "Device-loss reopen under load: act on the reopen record (limit from the end of the lost sink's stop, or a reopen defect)"
status: "ready"
rank: 750
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: ["3148b6", "be2d1b"]
created_at: "2026-12-07T20:30:08Z"
updated_at: "2026-12-08T12:35:30Z"
---
## Requirements

Follow-up of 3148b6, filed at its Gate 1 (Fable, 2026-12-07). **Blocked by 3148b6 (the reopen record) and be2d1b (the shared loaded batch). It gets its own Gate 1 at claim time, with the batch's `REOPEN` lines in hand**; that Gate 1 replaces the acceptance below with the selected branch's items.

The question: `a_session_survives_device_loss_and_reopen` failed once ("not Streaming again after 5.0026084s") inside a host file-I/O episode in which eight device stops took 1.5 to 2.5 s (afbe54 loaded run 31). The test measures its 5 s from the loss request, and the request is followed, on the host thread, by the lost WAV sink's stop (join, flush, `sync_all`, close) before the 1 s reopen period starts. `device_loss_runs_service_passes_and_reopens_after_1_s` has the same exposure in its 2.5 s window.

Branches, decided in advance from the `REOPEN` records of be2d1b's batch (every record that printed as near its limit, 4 s or more in the session test and 2 s or more in the reopen test, and every failure):

1. **The lost sink's stop (or the new file's open) holds the excess**: the time from the end of the stop to Streaming again is within the normal range of the batch's other runs. The reopen logic has no defect. Then the two tests measure their limits from the end of the lost sink's stop as its `StopDelays` gives it (the device is lost when it has closed), keep the limits' values (5 s; 900 ms to 2500 ms), and print the record. The stop's own length stays bounded by the shutdown tests. If be2d1b removed the slow step, say so and still make the change, because a slow flush or close has the same effect.
2. **The time is after the reopen** (the device reopened on time and the session was not Streaming in a later sample): a server defect or a session-recovery limit. File it with the record as its own story; no test limit changes.
3. **The test's own sampling holds it** (the reopen was noticed late because the closure runs once per 1 Hz sample): fix the test to take the reopen time from the 10 ms poller of 3148b6; no limit changes.
4. **No record near its limit in the batch**: close with the distribution of `stop`, `after_stop` and the time to Streaming; the record stays in the tests and names the step at the next occurrence.

In every branch the limits' values are not raised.

## Acceptance

- [ ] Gate 1 of this story names the branch from the batch's `REOPEN` records (cited by run and test) and replaces this list with that branch's testable items
- [ ] If a code change: test code only unless branch 2; fmt, clippy `-D warnings`, doc `-D warnings`, `cargo test --workspace --locked` pass; CI green on both OSes
- [ ] Unit test of the rule that changed (for branch 1: a stop of 2.4 s followed by a normal reopen passes, and a reopen that is 5 s after the end of the stop fails)

## [orchestrator] 2026-12-08 12:35 UTC · decision
From be2d1b's Gate 2: in `device_loss_runs_service_passes_and_reopens_after_1_s`, `join after exit` was 100 to 400 ms in 223 of 300 batch runs, against under 50 ms in the sibling device-loss test. That is systematic to this test's path, not host noise, and this story should find its cause together with the test's `service passes >= 30` failures (regression runs 4, 50, 82 and 139 in `be2d1b-reg`). In regression runs 82, 130 and 184 the largest part of the loss stop is `driver exit` (312 to 505 ms), not `join after exit`. The be2d1b data from block 3 (runs 201 to 300) and from the regression batch was taken under heavier load than specified (1.6 to 1.9 times slower per run, cause not identified), so read the failure counts with that in mind.
