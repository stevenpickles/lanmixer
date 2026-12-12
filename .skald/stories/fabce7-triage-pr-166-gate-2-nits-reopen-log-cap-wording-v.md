---
title: "Triage: PR #166 Gate 2 nits (reopen log cap wording vs window boundary, driver_priority doc, SPEC wraps)"
status: "backlog"
rank: 510
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1", "triage"]
blocked_by: []
created_at: "2026-12-12T23:10:41Z"
updated_at: "2026-12-12T23:10:41Z"
---
## Found by

Gate 2 of PR #166 (Windows triage: 47e5b3, 54134f, e28dc3, a567ca, 9b69fc), 2026-12-12.

## Requirements

1. Reopen-failure log cap (e28dc3): SPEC §6.1 (about line 4108), §6.2 (about 4265), the B.1 row, `server/runtime.rs:51-53` and `client/supervisor.rs:57` say "at most 5 such lines in any 60 s window", but windows begin at a logged line and do not slide. A probe logged 8 in a row across a window boundary (57-64 s after a line at 0 s and repeats to 56 s). Decide at Gate 1: either reword to "at most 5 lines per window, a window beginning at a logged line" (and state the up-to-8 burst across a boundary), or make an expired window count as empty and bound a sliding 60 s. Either way add a boundary test reproducing the probe.
2. `mock.rs:460-464` and `mock/engine.rs:849-852`: `driver_priority` is `None` "until the driver reports", not "when it did not report within 2 s" (a late report still lands after `start` returns).
3. Optional: `session.rs:687-690` shows the previous capture's `capture_priority` on a session with no capture (matches SPEC "the capture started last"); keep or clear on capture loss, with a decision note.
4. Re-wrap the SPEC lines edited by PR #166 that are now over 80 columns: §3.1 `mix format` bullet, §4.D (about 1109-1110), §5.1 (about 1191), §6.2 (about 4308-4309).
5. Record: the `session ended before start` path has no automated test (needs a seam); keep visible, no change required.

## Acceptance

- [ ] Gate 1 decision on item 1; SPEC, B.1 and both module docs state the rule the code enforces; boundary test added (with its mutant)
- [ ] Items 2 and 4 done; item 3 decided
- [ ] fmt, clippy, workspace tests; CI green
