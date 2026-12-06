---
title: "Triage: PR #99 Gate 2 nits (Windows DSCP wording, session-start log, guard test)"
status: "backlog"
rank: 350
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-06T21:41:00Z"
updated_at: "2026-12-06T21:41:00Z"
---
## Requirements

Non-blocking Gate 2 findings from PR #99 (1655a2 (Network thread priority (MMCSS) and DSCP EF marking, server and client), 2026-12-06):
1. README (QoS note) and SPEC §4.D state that without a QoS policy Windows sends packets unmarked, but the 1655a2 S3 capture showed 0xB8 on loopback with no policy. Soften to "may ignore" until 3ad29e measures a real wire, and correct 3ad29e's expectation of 0x00.
2. `crates/lanmixer/src/client/session.rs` (about lines 241-248): `session started` is logged after `spawn_sender`; if `open_udp` or the spawn fails, `session ended` is logged with no `session started`, and `stats.sessions` is already incremented.
3. No CI test catches a priority guard dropped early (e.g. `let (_, outcome) = ...`); Windows tests accept `Failed`. Consider an `#[ignore]` hardware test that checks the thread priority while held.
4. 1655a2 acceptance items 6 and 7 say `cfg(unix)` but the tests run on every OS (stronger); fix the wording in the story history if touched again.
5. If the priority report times out, the log says `failed` while stats hold `None`; document in SPEC.
6. The S4 flood used one Python sender on a 32-CPU host; it cannot show starvation on a 2-4 core server. Note the limit; consider a constrained-affinity rerun.

## Acceptance

To be written at Gate 1.
