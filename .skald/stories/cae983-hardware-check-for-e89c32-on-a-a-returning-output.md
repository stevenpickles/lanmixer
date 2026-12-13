---
title: "Hardware check for e89c32 on A: a returning output device is reopened by its notification"
status: "in_progress"
rank: 30
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: ["e89c32"]
assignee: "opus-worker"
created_at: "2026-12-08T14:06:46Z"
updated_at: "2026-12-13T19:31:54Z"
---
## Requirements

Split from e89c32 (IMMNotificationClient: reopen on device notifications and follow the default endpoint, SPEC Â§6.1) at its Gate 1 (Fable, 2026-12-08). e89c32 proved the notification-to-reopen path with unit tests and, on A, with a default-endpoint switch. It did not prove on hardware that an output device that comes back is reopened by its notification instead of by the 1 s poll, because that needs a device to leave and return.

Gate 1 of this story (Fable, 2026-12-13) rewrote it for the session of 2026-12-13: the Mesh Card USB DAC is back on A and is the default render endpoint, and the human is at A, so the device leaves and returns by a USB unplug and replug (no `pnp-cycle.ps1`, no UAC prompt). It runs in ONE combined session with 3d1352 and c7b228, on the same unplug as 3d1352's device-away check (away about 70 s). No code changes; the result is a hardware report note.

Run sheet, scripts and configs (scratch, not in the repo): `C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\hw-a-session\` (`RUNSHEET.md`, `session.ps1`, `endpoints.ps1`, `analyze.py`, `wake.py`). If the scratchpad is gone, the decision note of 2026-12-13 on this story has the plan and the human steps; the scripts are small and follow from it.

Setup: one release build of origin/dev (96eedbd), INFO logging, 127.0.0.1, a scratch `state_dir` per server, mock tone clients at -120 dBFS (nothing audible on any endpoint), processes stopped by pid. Both arms run at the same time:
- Named arm, pair n: server `output_device = "Mesh Card"`.
- Default arm, pair d: server `output_device = "default"` (the Mesh Card at the start). With the Mesh Card away Windows moves the default to another active endpoint (Realtek or the DELL monitor endpoint), the server follows it, and it returns when the Mesh Card is the default again.

HUMAN STEPS (the session's H4 to H6): unplug the Mesh Card's USB cable; replug it into the same port when told (70 s after the loss); say which Playback device is the default. If Windows did not make the Mesh Card the default again, the human sets it (H6b), which is then the event the default arm follows; no script sets a default.

The endpoint's return time is the `DeviceState` change to 1 in `run\endpoint-watch.txt` (a 50 ms registry poll, read-only). It need not coincide with the notification, so the measured time is approximate; the `trigger` field is the evidence for the path taken. On the Mesh Card an open takes about 0.26 s (consumption check, SPEC Â§6.1), so the expected time is about 0.3 to 0.6 s.

"Settled" means: from 15 s after the named line until the next human step (at least 20 s of telemetry), client 0 is `state=streaming` on every line, `delta_ppm` max - min is at most 20 ppm, and `underrun`, `rebuffers`, `reacquires` and `render_faults` do not move. Telemetry has no lock flag, so this stands for "Streaming and locked within 15 s" (TH-6). Fill is not judged against TH-10: the Mesh Card's 1 ms render-line steps (66ca91, SPEC Â§5.11, Â§6.1) can move it; a step inside a window, shown by the wake log (a lone wake interval about 1.00 ms short, padding unchanged), is recorded and does not fail the item.

SPEC: no change expected; `trigger=poll` on the return, or a default that is not followed, is a bug story against e89c32's code.

## Acceptance

- [ ] Named device (pair n): after the replug the server logs "output device reopened" with `device=Speakers (Mesh Card)` and `trigger=notification`; exactly one "session admitted" and one `gen` in the whole run (no reconnect); first `state=streaming` within 15 s of the reopen line; settled
- [ ] `output_device = "default"` (pair d), device away: a "default output device changed; reopening" or "output device lost" line, then "output device reopened" naming another endpoint (name and `trigger` recorded), and client 0 is `state=streaming` on it 15 s later
- [ ] `output_device = "default"` (pair d), device back: once the Mesh Card is the default again (by Windows or by the human at H6b, recorded which), "default output device changed; reopening", then "output device reopened" with `device=Speakers (Mesh Card)`; exactly one "session admitted" and one `gen` in the whole run
- [ ] The time from the endpoint's return in `endpoint-watch.txt` to pair n's "output device reopened" is recorded (expected under 1 s), with `failed_attempts`; if `trigger=poll` shows instead, the failed-attempt lines are recorded and a bug story is filed against e89c32's code
- [ ] Hardware report note (`docs/hw-report-template.md`) with log excerpts and times; the Mesh Card listed again and the defaults as before the session (shared with 3d1352)

## [fable] 2026-12-13 19:30 UTC · decision
Gate 1 (Fable, 2026-12-13): APPROVE to run now, no split. Requirements and Acceptance rewritten; no code or SPEC change. Blocker e89c32 is done.

Decisions:
- The trigger is a USB unplug and replug of the Mesh Card by the human ("the Mesh Card is not on A this week" no longer holds); the UAC alternative is dropped.
- Both arms run at the same time on the same unplug as 3d1352's device-away check (away about 70 s, not 5 s): pair n names the device, pair d follows the default. One unplug instead of two.
- Acceptance 2 is split in two items (away, back) and says what counts as "back": the Mesh Card being the default again, by Windows at the replug or by the human setting it (H6b). No script sets a default.
- The time "from the endpoint being active again" is taken from a read-only 50 ms poll of the endpoint's `DeviceState` registry value. It is approximate (the registry write and the notification need not coincide); `trigger=notification` is the evidence. Expected about 0.3 to 0.6 s, since an open on the Mesh Card takes about 0.26 s (consumption check).
- A notification can come before the endpoint can be opened; the attempt then fails and the 1 s poll may win (`trigger=poll`). The story keeps its rule: record the failed-attempt lines and file a bug story against e89c32's code, where triage decides.

Combined session plan (one run for 3d1352, c7b228 and cae983; machine A, 2026-12-13; run sheet `...\scratchpad\hw-a-session\RUNSHEET.md`):

Setup. One release build of origin/dev 96eedbd (`wt\a-hw\target\release\lanmixer.exe`). Four pairs on 127.0.0.1 run at once, so one format change and one unplug serve all three stories: n (WASAPI server on "Mesh Card" + mock client: 3d1352, cae983 named), d (WASAPI server on "default" + mock client: cae983 default), l (WAV server + loopback client on "Mesh Card": c7b228), f (WAV server + loopback client on "default": c7b228 default endpoint). Mock tones at -120 dBFS; a scratch `state_dir` per server (clients keep no state); stop by pid; no script changes a device, format or default (`endpoints.ps1` only reads the registry and the default ids).

Order (A agent alone 3 min; B with the human about 10 min; C agent alone 10 min; reports 10 min; about 35 min in all):
A. No stray lanmixer process; configs; `--list-devices` (Mesh Card listed once, is the `*`, 48000 Hz), default ids of all roles and the stored format saved as "before"; a 10 s self-test of start/stop with pair n.
B. Human steps, each one instruction, the agent waits 40 s after each change and checks the expected lines before the next:
  H1 "Pause anything that plays sound and stay off calls for 10 minutes. Win+R, mmsys.cpl, Playback, double-click Speakers (Mesh Card), Advanced, and read me the Default Format line." (the agent then starts the endpoint watch and the four pairs and waits 40 s for all to stream)
  H2 "Choose '<same bit depth>, 44100 Hz' and click Apply; if Windows warns the device is in use click Yes; tell me when applied (if there is no 44100 Hz entry, read me the list)."
  H3 "Set Default Format back to '<original>', Apply, then OK to close Properties; leave the Sound window open; tell me when done." (the agent confirms the stored format and the mix rate equal "before")
  H4 "Unplug the Mesh Card's USB cable and leave it out until I say, about 80 seconds." (the agent waits until 70 s after the server's "output device lost" line)
  H5 "Plug the Mesh Card back into the same USB port and tell me when it is in." (40 s)
  H6 "On the Playback tab, which device has the green tick, and does Speakers (Mesh Card) say Default Device? Then close the Sound window." (the agent compares the default ids of all roles, the listing and the stored format with "before")
  H6b, only if the default did not return: "Right-click Speakers (Mesh Card), Set as Default Device" (the agent never sets it).
  Then the agent stops the pairs by pid.
C. Analysis of the eight logs; `wasapi_hw` tests with `LANMIXER_HW_DAC="Mesh Card"`; 60 s smoke with pair n; end-state check; one hardware report note per story.

Restore and confirm: the format by the human at H3, confirmed from the registry (`PKEY_AudioEngine_DeviceFormat`) and `--list-devices` after H3 and again after the replug; the default endpoint by Windows at the replug or by the human at H6b, confirmed by the default ids of all roles and the `*` line.

Fallbacks: no 44100 Hz entry -> another Â§4.C rate at the same bit depth, or (one entry only) the rate checks on Realtek afterwards, 2 more human steps; a criterion that fails in the combined run is rerun once with its pair alone (2 more human steps) before a bug story is filed, and a pass alone after a fail with four streams is still filed as a finding.

Not judged: fill against TH-10 (Mesh Card 1 ms render-line steps, 66ca91, SPEC Â§5.11). The WASAPI servers write a wake log so that a step inside a settle window can be told from a fault.
