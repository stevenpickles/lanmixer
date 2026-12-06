---
title: "Triage: PR #97 Gate 2 nits (poll-path join, abandoned-thread cap, test margins)"
status: "backlog"
rank: 350
tags: ["epic:m2-windows", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T21:34:59Z"
updated_at: "2026-12-06T21:34:59Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #97 (06af49 (WASAPI device invalidation recovery), 2026-12-06):
1. `crates/lanmixer-audio/src/win_playback.rs` `resolve` joins the backend thread from `poll` on the `Ok(Err(e))` and `Disconnected` arms; the thread still runs `CoUninitialize`. Drop the `JoinHandle` in the poll path and join only in `wait()`.
2. With a hung audio service each timed-out attempt leaves one detached thread and a new attempt starts, so about 6 threads per minute accumulate without bound (accepted at Gate 1 as unchanged). Count live abandoned threads and begin no new attempt above a small cap.
3. `resolve` timeout-arm comment says the thread "finds both channels closed"; after a timeout `opened` is still open until the `PendingOpen` drops. Fix the wording.
4. Tight timing margins: `pending_open_of_an_unknown_device_fails_without_blocking` and `dropping_a_pending_open_does_not_wait` (< 50 ms around a thread spawn), `a_pending_reopen_does_not_pause_the_service_loop` ("still pending" after 450 ms in a 500 ms window). Loosen for loaded runners (e.g. 1 s stub delay).
5. The `need_default` branch of `win_common.rs` `active_endpoints` is verified by reading only (the enumerator cannot be stubbed); a failed `GetId` on the default endpoint is now tolerated for a named request.
6. `ReopenLog::failed` logs every attempt when two messages alternate (A, B, A, B); consider a per-minute cap regardless of message.
7. The hardware scripts (scratchpad hw-06af49) should, after the disable/enable cycle, confirm the endpoint is an active render endpoint again and the default endpoint is unchanged.

## Acceptance

To be written at Gate 1.
