---
title: "Loaded test run: the in-process server's audio bind failed with WSAENOBUFS (10055) once in 300 runs (a71b96 run 256)"
status: "backlog"
rank: 460
tags: ["epic:m1-foundation", "model:sonnet", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-09T00:50:21Z"
updated_at: "2026-12-09T00:50:21Z"
---
## Requirements

Found in a71b96's loaded batch on A (2026-12-08, `dev` at f0efa7f, debug test binary, 32 busy loops; block 3, run 256 of `a71b96-batch`; 1 in 300 whole-binary runs). `a_session_follows_a_default_change` failed before its sequence started: the in-process server could not bind its audio socket on an OS-chosen port.

```
thread 'a_session_follows_a_default_change' (57000) panicked at crates\lanmixer\tests\server_runtime.rs:2562:10:
server starts: Bind { key: "network.audio_port", addr: 127.0.0.1:0, source: Os { code: 10055, kind: Uncategorized, message: "An operation on a socket could not be performed because the system lacked sufficient buffer space or because a queue was full." } }
```

The other 38 tests of the run passed (`test result: FAILED. 38 passed; 1 failed; 1 ignored`); the run took 34 s. 10055 is `WSAENOBUFS`: on a bind to port 0 it usually means the ephemeral port range or the non-paged socket buffer pool was exhausted at that moment (about 40 tests start their servers at once, and each run of the batch opened and closed many sockets in the minutes before). No open story names it.

To decide: whether the test helper (`start`/`Server::start_with_device_signal` in the test code) retries a bind that fails with `WSAENOBUFS` (or `AddrInUse`) once, whether the server's own bind should, or whether this is accepted as a host limit of a loaded test run (record only). No product code path is known to hit it outside tests.
