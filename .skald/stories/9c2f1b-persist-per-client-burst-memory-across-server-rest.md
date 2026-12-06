---
title: "Persist per-client burst memory across server restarts"
status: "ready"
rank: 520
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T15:13:09Z"
updated_at: "2026-12-06T15:13:09Z"
---
## Requirements

Follow-up from c11f29 (human decision 2026-12-06): the per-client burst memory lives only in the server process, so a server restart forgets it and the first hold after a restart costs one dropout. Persist it to a small state file so it survives a restart: a fixed path under the server's data directory (never built from client names), a versioned format, atomic writes from the control thread, validation on load (bounded table, values <= 50 ms, unknown or corrupt file ignored with a warning).

## Acceptance

To be written at Gate 1.
