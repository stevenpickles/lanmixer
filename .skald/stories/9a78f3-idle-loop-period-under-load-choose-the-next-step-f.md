---
title: "Idle loop period under load: choose the next step from the wake-thread record (498115)"
status: "ready"
rank: 840
tags: ["epic:m1-foundation", "lane:a-load", "model:opus"]
blocked_by: ["498115"]
created_at: "2026-12-13T03:46:30Z"
updated_at: "2026-12-13T05:05:01Z"
---
## Requirements

Split from 498115 at its Gate 1 (Fable, 2026-12-12); this was item 5 of that story. Blocked by 498115, whose note gives the reading this story acts on.

On machine A with all cores loaded, the idle network-loop period reaches 10 to 15 ms while a 2 ms monitor thread of the same priority runs on time, and SPEC Â§4.D's "at most 20 ms on average" was missed once (20.17 ms, about 1 loaded run in 250). No audible effect is known: a later idle pass delays the 50 ms and 3 s stall timers by a few tens of ms while no traffic arrives. 498115 measures the `lanmixer-wake` thread and says which holds: the wake thread is late (its 5 ms sleep, or time outside the sleep), or the wakes are sent and the network thread's passes are missing.

This story's Gate 1 reads that note and chooses one of:

1. **Leave it.** The record stays as the diagnosis; SPEC unchanged. Fits if no run is above 20 ms and the reading shows only the host's per-sleep delay.
2. **Make SPEC Â§4.D's 20 ms sentence conditional** (for example "on a host that runs the server's threads on time"), with the test's limit built on the wake-thread record. The limit uses the 5 ms design value as a constant of the test, not the imported `WAKE_INTERVAL`, and has a negative check that fails with `WAKE_INTERVAL` at 25 ms on an idle host (in d2a788 a rule built on `WAKE_INTERVAL` passed that check).
3. **Drive the idle tick another way** (a waitable timer the loop waits on with the socket, a different sleep call, a timer-resolution request), if the reading is "sleep late" and a cheaper wait is on time under the same load. A resolution request is process-wide or system-wide and needs a decision note on its cost.
4. **Elevate the wake thread.** This reverses D6 of 1655a2 (only the network receive thread and the sender thread are elevated) and so needs the human's answer: a `--kind question` note, and the story waits.

If the reading is "passes missing", none of 2 to 4 fits as written: the network thread is already elevated, and Gate 1 scopes a measurement of the receive instead.

A change of behaviour updates SPEC Â§4.D and the real-time section in the same PR. Any loaded run needs exclusive use of A (`lane:a-load`) and follows the batch rules of 498115 (processes started and stopped by id, no server outside the test binary, nothing written under `%LOCALAPPDATA%\lanmixer`).

Not tagged for a release: nothing here must ship.

## Acceptance

- [ ] Gate 1 has rewritten this section from 498115's reading, with the option chosen and why (a `--kind decision` note), or a `--kind question` note for the human if the choice reverses D6 of 1655a2

## [fable] 2026-12-13 03:47 UTC
Filed at the Gate 1 of 498115 (Fable, 2026-12-12). Scope is set by this story's own Gate 1 once 498115's reading note exists; until then the acceptance list is a placeholder.

## [orchestrator] 2026-12-13 05:05 UTC · decision
From Gate 2 of PR #172 (Fable), for this story's Gate 1: 498115's loaded runs are two populations. Filtered runs (batch 2): the 2 ms monitor is late too, median +4.3 ms. Whole-binary runs (batches 3 and 3b): 56 of 60 show no effect (period about 5.27 ms, monitor 2.11 ms); the 4 slow ones have the monitor on time while the wake sleep is 12.7 to 16.7 ms. The d2a788 "monitor on time, wake late" pattern appears only in whole-binary runs; the pooled 180-run medians hide this, so read the batches separately.
