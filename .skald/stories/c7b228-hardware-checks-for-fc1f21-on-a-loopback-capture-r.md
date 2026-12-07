---
title: "Hardware checks for fc1f21 on A: loopback capture rate change and device away"
status: "ready"
rank: 600
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: ["fc1f21"]
created_at: "2026-12-06T23:36:39Z"
updated_at: "2026-12-06T23:36:39Z"
---
## Requirements

Hardware checks for fc1f21 (FormatUpdate and sample-rate change handling) on machine A, split out at its Gate 1 (2026-12-06) so the code PR does not wait for them: fc1f21's acceptance is met with mock, unit and localhost tests. Machine C is away until about 2026-12-12; these checks need only A.

Setup on A (no feedback loop: the server must not render to the captured endpoint):
- Server: `output_backend = "wav"` (any path under a scratch directory), `bind_ip` 127.0.0.1, INFO logging.
- Client: `capture_mode = "loopback"`, `capture_device = "Realtek"` (A's output is "Speakers (Realtek(R) Audio)", 48000 Hz; the Mesh Card DAC is absent), server 127.0.0.1, INFO logging. Nothing needs to play: the keepalive makes the loopback deliver silence.
- Neither process is restarted during a check.

Checks:
1. Rate change. HUMAN STEP (or an agent with desktop control, after the human's OK; it changes an audio device setting on A): in mmsys.cpl change the Realtek endpoint's default format from 48000 Hz to 44100 Hz, wait 30 s, and change it back. Each time the client log shows the capture lost, then "capture reopened" with the new `fs_in` within 3 s, then `format_update` sent with the next epoch; the server log shows "format_update accepted" with that rate and epoch; the client's session count stays 1 (no reconnect); the server's slot is Streaming and locked within 15 s; `wrong_epoch` rises by at most 50 per change. Confirm the original format is restored (`lanmixer --list-devices` or the 06af49 `read-format.ps1`).
2. Device away. Agent-runnable alternative to an unplug, after the human's OK: the 06af49 `pnp-cycle.ps1` (Disable-PnpDevice then Enable-PnpDevice on the Realtek audio device, one UAC prompt, it always re-enables) with the device disabled for 20 s. The client log shows the capture lost, failed reopen attempts at the fc1f21 retry schedule (not more often), "capture reopened" within 6 s of the endpoint being active again, and a `format_update` (same format, next epoch); the session stays connected throughout (pings continue, session count 1).
3. If a second render endpoint is active on A: with `capture_device = "default"`, disabling the default endpoint (as in 2) moves the capture to the new default at the re-init. Otherwise record "not run: one endpoint".

Report as a Skald note with `docs/hw-report-template.md`, log excerpts with timestamps. These checks can share a session with 3d1352 (Hardware checks for 06af49 on A).

## Acceptance

- [ ] Rate-change check passed on A (48000 -> 44100 -> 48000), logs and numbers in a hardware report note, original format restored and confirmed
- [ ] Device-away check passed on A, logs and numbers in a hardware report note, device re-enabled and confirmed
- [ ] Default-endpoint check run, or recorded as not run with the reason
- [ ] Any failure filed as a bug story against fc1f21's code
