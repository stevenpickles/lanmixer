---
title: "Hardware check for e89c32 on A: a returning output device is reopened by its notification"
status: "ready"
rank: 760
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: ["e89c32"]
created_at: "2026-12-08T14:06:46Z"
updated_at: "2026-12-08T14:06:46Z"
---
## Requirements

Split from e89c32 (IMMNotificationClient: reopen on device notifications and follow the default endpoint) at its Gate 1 (Fable, 2026-12-08). e89c32 proves the notification-to-reopen path with unit tests and, on A, with a default-endpoint switch. It does not prove on hardware that an output device that comes back is reopened by its notification instead of by the 1 s poll, because that needs a device to leave and return: a USB replug (the Mesh Card is not on A this week) or a disable/enable of the endpoint (one UAC prompt). Neither may be done without the human.

Run this together with the device-away check of 3d1352 (Hardware checks for 06af49 on A: rate change, device away, Mesh Card): it is the same trigger, with the merged e89c32 build and a client streaming (mock tone client on A, INFO logging, a scratch `state_dir`).

- HUMAN STEP (one of): unplug the USB DAC for at least 5 s and replug it; or approve the UAC prompt of 3d1352's `pnp-cycle.ps1` (Disable-PnpDevice then Enable-PnpDevice on the output endpoint; it always re-enables and changes nothing else).
- Run it once with `output_device` naming the device and once with `output_device = "default"` while that device is the default (with the device away, Windows moves the default to another endpoint, so the server follows it and comes back when the device returns).

## Acceptance

- [ ] Named device: after the device returns, the log shows "output device reopened" with `trigger=notification`; the same session (no reconnect) is Streaming and locked within 15 s; numbers and log excerpts in a hardware report note (`docs/hw-report-template.md`)
- [ ] `output_device = "default"`: while the device is away the server plays on the endpoint Windows made the default (a "default output device changed; reopening" or "output device lost" line, then "reopened" naming the other endpoint), and returns to the device when it is the default again; the session stays connected throughout
- [ ] The time from the endpoint being active again to "output device reopened" is recorded (expected well under the 1 s poll period); if `trigger=poll` shows instead, a bug story is filed against e89c32's code
