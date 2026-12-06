---
title: "IMMNotificationClient: reopen on device notifications and follow the default endpoint"
status: "ready"
rank: 560
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["06af49"]
created_at: "2026-12-06T20:20:23Z"
updated_at: "2026-12-06T20:20:23Z"
---
## Requirements

Split from 06af49 (WASAPI device invalidation recovery) at Gate 1 (2026-12-06). 06af49 keeps the 1 s reopen poll and makes it non-blocking; this story adds the `IMMNotificationClient` half of SPEC §6.1 ("reopen every 1 s or on an `IMMNotificationClient` callback").

- Register an `IMMNotificationClient` (`IMMDeviceEnumerator::RegisterEndpointNotificationCallback`) for the WASAPI output backend and unregister it on shutdown. The callbacks run on a system thread: they only set atomics or send on a bounded channel (no COM calls back into the enumerator, no blocking, no logging).
- While no device is open, a device-added, state-changed-to-active or default-changed notification starts a reopen attempt at once, not at the next 1 s poll (at most one attempt in flight; the 1 s poll stays as the fallback).
- `output_device = "default"`: when the default console render endpoint changes while a device is open, the server closes the stream and reopens on the new default. Today the stream keeps playing on the old endpoint, because a default change does not invalidate it. State this in SPEC §6.1.
- No change for the WAV backend or for other OSes.

Gate 1 (at claim time) decides where the COM object lives (it needs the `windows` crate's `implement` support and its own `unsafe` review) and writes the tests.

## Acceptance

To be written at Gate 1. At least: a unit test of the notification-to-reopen path with a stub notifier; a recorded hw:win-a run where a default-endpoint switch moves the output; replug recovery faster than the 1 s poll.
