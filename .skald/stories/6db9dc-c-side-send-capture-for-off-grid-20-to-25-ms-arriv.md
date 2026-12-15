---
title: "C-side send capture for off-grid 20 to 25 ms arrival gaps on the C to A path"
status: "ready"
rank: 930
tags: ["epic:m2-windows", "hw:win-a", "hw:win-c", "model:opus"]
blocked_by: []
created_at: "2026-12-14T20:49:47Z"
updated_at: "2026-12-14T21:01:45Z"
---
## Found by

Story 315a83 (2026-12-14 C-to-A session, build `e280ac2`). A's Npcap capture of all of phase L showed C to A audio inter-arrival gaps of 20 to 25 ms off the 30 s grid of A's NIC holds. The datagram sequence is continuous across each gap, so the datagrams arrived late (they were not lost). Gaps: 20:35:27.059 (21.4 ms), 20:41:28.419 (21.5), 20:43:42.320 (20.6), 20:43:55.350 (21.1), 20:44:44.011 (23.7), 20:45:15.731 (22.6), and in D0 20:05:38.341 (22.4, with an underrun; see the sibling story), 20:05:41.431 (23.3), 20:06:07.401 (21.0) and others. C's client log is silent at those times (`send_errors=0`, `capture_faults=0`). 315a83's plan names this case: a gap upstream of A's NIC filter with a silent C log becomes a C-side send capture story.

On-grid gaps (A's NIC holds) were seen too: in L at :22.3 to :22.7 and :52.4 to :52.7 of each minute until the server restart at 20:42:00; in D0 at :26.6 and :56.6.

## Requirements

Hardware, C and A. Capture C's send side (pktmon at C's NIC, elevated, human-run; or an ETW trace of the client's send calls) for at least 20 min alongside A's Npcap capture with sequence numbers, and match each off-grid gap of 20 ms or more on A to C's NIC egress time. Classes: C's capture or send thread late (gap already at C's NIC egress), the path (gap between C's egress and A's capture), A below the filter. No product change here; file a story for any lanmixer cause.

## Acceptance

- [ ] Every off-grid gap of 20 ms or more in a 20 min run is placed in one class with C egress and A arrival times, or the run shows none.
- [ ] A lanmixer cause, if any, is filed as its own story; otherwise the note says where the gaps come from.

## [orchestrator] 2026-12-14 21:01 UTC · decision
The user's decision (2026-12-14, through the orchestrator): this story is not in 0.2.1. It moves to a later version; the release tag was removed and no new release tag was set.
