---
title: "Client follows a default render endpoint change (capture_device = default)"
status: "ready"
rank: 580
tags: ["epic:m2-windows", "hw:win-a", "model:opus", "release:0.2.1"]
blocked_by: ["e89c32", "fc1f21"]
created_at: "2026-12-06T23:36:38Z"
updated_at: "2026-12-08T14:07:21Z"
---
## Requirements

Split from fc1f21 (FormatUpdate and sample-rate change handling) at its Gate 1 (2026-12-06). fc1f21 re-initializes the client's capture when the capture stream faults and sends `format_update`; this story adds the other half of SPEC §6.2: following a change of the default render endpoint when `client.capture_device = "default"`.

State after fc1f21: a default change does not fault the loopback stream, so the client keeps capturing the old endpoint. (If the old default endpoint disappears, the stream faults and fc1f21's re-init opens the new default already.)

- With `capture_device = "default"`, when the default console render endpoint changes while the capture runs, the client re-initializes the capture on the new default through fc1f21's re-init path (capture-lost ending with the EOS marker, reopen, `format_update` with the next epoch, even when the format is unchanged). The session stays connected.
- With a named `capture_device`, a default change does nothing.
- Detection reuses the `IMMNotificationClient` object that e89c32 (IMMNotificationClient: reopen on device notifications and follow the default endpoint) adds for the server (`OnDefaultDeviceChanged`, `eRender`/`eConsole`). The callback runs on a system thread: it only sets an atomic or sends on a bounded channel. No second COM callback implementation.
- While the capture is away (fc1f21's retry wait), a device-added, state-changed-to-active or default-changed notification starts a reopen attempt at once instead of waiting for the next retry.
- SPEC §6.2: replace the "not followed yet" sentence fc1f21 leaves there with the behaviour.
- No change for the mock capture or for other OSes.

Gate 1 (at claim time) fixes the API between the notifier and the client's capture supervisor and writes the full acceptance list.

## Acceptance

To be written at Gate 1. At least:
- [ ] A unit test with a stub notifier: a default-changed notification with `capture_device = "default"` produces the fc1f21 re-init sequence (EOS, EOS marker, `format_update`, new-epoch datagrams) on a fake server; with a named device it produces nothing
- [ ] A recorded hw:win-a run where switching the default render endpoint moves the capture to the new endpoint without a reconnect (needs two active render endpoints on A and the human's OK to switch the default; restore it afterwards)

## [fable] 2026-12-08 14:07 UTC
From the e89c32 Gate 1 (Fable, 2026-12-08): e89c32 will deliver the notifier as a public `lanmixer-audio` API, `device_watch::{DeviceSignal, DeviceWatch}`: an `events` counter (any endpoint notification), a `default_changes` counter and `default_render_id()` (the default console render endpoint's ID, looked up on the watch thread, `None` when there is none). The test seam is `DeviceSignal`'s writer (a stub notifier is a signal the test drives). This story's Gate 1 should build on that: compare `default_render_id()` with the open capture's endpoint ID when `capture_device = "default"`, and end the retry wait when `events` grows. No COM code here.
