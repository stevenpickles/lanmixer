---
title: "Hardware checks for fc1f21 on A: loopback capture rate change and device away"
status: "in_progress"
rank: 20
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: ["fc1f21"]
assignee: "opus-worker"
created_at: "2026-12-06T23:36:39Z"
updated_at: "2026-12-13T19:31:44Z"
---
## Requirements

Hardware checks for fc1f21 (FormatUpdate and sample-rate change handling; capture re-init, SPEC Â§6.2 and Â§4.B.5) on machine A, split out at its Gate 1 (2026-12-06). Gate 1 of this story (Fable, 2026-12-13) rewrote it for the session of 2026-12-13, run as ONE combined session with 3d1352 and cae983. No code changes; the result is a hardware report note.

Changed from the text of 2026-12-06: the captured endpoint is now "Speakers (Mesh Card)" (A's USB DAC and default render endpoint), not Realtek. Realtek is internal, so taking it away needs `pnp-cycle.ps1` and a UAC prompt; the Mesh Card can be unplugged by the human, who is at A. fc1f21's code does not depend on the endpoint, and the Mesh Card is the harder case (engine period 336, keepalive consumption check). `pnp-cycle.ps1` is not used. The device stays away about 70 s instead of 20 s (shared with 3d1352), which covers more of the retry schedule.

Run sheet, scripts and configs (scratch, not in the repo): `C:\Users\Steven\AppData\Local\Temp\claude\9101e44ae487e235\59252222-3920-4241-ab8c-01b44b5ad8f5\scratchpad\hw-a-session\` (`RUNSHEET.md`, `session.ps1`, `endpoints.ps1`, `analyze.py`, `wake.py`). If the scratchpad is gone, the decision note of 2026-12-13 on this story has the plan and the human steps; the scripts are small and follow from it.

Setup (no feedback loop: these servers render to WAV files, deleted at the stop): one release build of origin/dev (96eedbd), INFO logging, 127.0.0.1, a scratch `state_dir` per server, processes stopped by pid, neither process restarted during the run.
- Pair l: server `output_backend = "wav"`; client `capture_mode = "loopback"`, `capture_device = "Mesh Card"`.
- Pair f: server `output_backend = "wav"`; client `capture_mode = "loopback"`, `capture_device = "default"` (the Mesh Card at the start).
- Nothing needs to play: the keepalive makes the loopback deliver (near) silence; the other pairs of the session play two tones at -120 dBFS on the same endpoint.

Checks (the human steps are the session's, shared with 3d1352 and cae983):
1. Rate change (pair l). HUMAN STEPS H2 and H3: in mmsys.cpl the Mesh Card's Default Format goes from its original 48000 Hz format to the same bit depth at 44100 Hz, Apply; 40 s later back, Apply. If the list has no 44100 Hz entry, another Â§4.C rate at the same bit depth; if it has one entry only, the rate check runs on Realtek after the main run (run sheet, 2 more human steps).
2. Device away (pair l). HUMAN STEPS H4 and H5: the human unplugs the Mesh Card, the agent waits until 70 s after the loss, the human replugs into the same port. The endpoint's return time is the `DeviceState` change to 1 in `run\endpoint-watch.txt`.
3. Default endpoint (pair f), same unplug: Windows moves the default render endpoint (Realtek and the DELL monitor endpoint are active), the capture must move with it and return when the Mesh Card is the default again (by Windows, or by the human at H6b).

"Settled" means: from 15 s after the named line until the next human step (at least 20 s of telemetry), client 0 is `state=streaming` on every line, `delta_ppm` max - min is at most 20 ppm, and `underrun`, `rebuffers`, `reacquires` and `render_faults` do not move. Telemetry has no lock flag, so this stands for "Streaming and locked within 15 s" (TH-6). Fill is not judged against TH-10: the Mesh Card's 1 ms render-line steps (66ca91, SPEC Â§5.11, Â§6.1) can move it; a step inside a window, shown by the wake log (a lone wake interval about 1.00 ms short, padding unchanged), is recorded and does not fail the item.

SPEC: no change expected; a contradiction with Â§6.2 is a bug story against fc1f21's code.

## Acceptance

- [ ] Rate change, each direction (pair l): the client logs "capture faulted; re-initializing", then "capture reopened" with the new `fs_in` within 3 s, then "format_update sent" with `stream_epoch` one higher; the server logs "format_update accepted" with that `fs_in` and epoch; first `state=streaming` within 15 s of that line; settled; `wrong_epoch` rises by at most 50 per change
- [ ] Original format restored and confirmed after H3 (`endpoints.ps1 -Cmd format` equals the reading before the session; `--list-devices` shows the original mix rate)
- [ ] Device away (pair l): "capture faulted; re-initializing"; "capture reopen failed" lines follow SPEC Â§6.2 (at least one; the same message not twice within 60 s; at most 5 in any 60 s); the reopen line's `failed_attempts` is between `away_ms / 5000 - 1` and `2 x (2 + away_ms / 5000)` (the schedule "at once, 1 s, then every 5 s" gives about `2 + away_ms / 5000`; notifications may add a few); "capture reopened" within 6 s of the endpoint's return in `endpoint-watch.txt` (the time and `trigger` recorded); then "format_update sent" (48000 Hz, next epoch) and "format_update accepted"
- [ ] Session kept (pairs l and f, whole run): each client log has exactly one "session started" and no "reconnecting", "session ended" or "no pong" line before the stop; each server log has exactly one "session admitted"
- [ ] Default endpoint (pair f): after the unplug a "capture opened" line names the endpoint Windows made the default, followed by "format_update sent"; when the Mesh Card is the default again a "capture opened" line names Speakers (Mesh Card), followed by "format_update sent"; the server is `state=streaming` 15 s after each
- [ ] Hardware report note (`docs/hw-report-template.md`) with log excerpts and times; the Mesh Card listed again and the defaults as before the session (shared with 3d1352)
- [ ] Any failure filed as a bug story against fc1f21's code (after one rerun of that check with its pair alone, see the run sheet)

## [fable] 2026-12-13 19:30 UTC · decision
Gate 1 (Fable, 2026-12-13): APPROVE to run now, no split. Requirements and Acceptance rewritten; no code or SPEC change. Blocker fc1f21 is done.

Decisions:
- The loopback capture moves from Realtek to Speakers (Mesh Card). Realtek is internal, so its device-away needs `pnp-cycle.ps1` and a UAC prompt; the Mesh Card is unplugged by the human, who is at A. fc1f21's code does not depend on the endpoint, the Mesh Card is the harder endpoint (period 336, keepalive check), and one unplug and one format change then serve all three stories. `pnp-cycle.ps1` is not used.
- Away time about 70 s instead of 20 s (shared with 3d1352): more of the retry schedule and the 60 s log rule are seen.
- "Failed reopen attempts at the fc1f21 retry schedule (not more often)" was stale since 95f520: a device notification may begin an attempt early (100 ms gap), and attempts are not logged one by one. Acceptance now bounds `failed_attempts` of the reopen line from both sides and applies the Â§6.2 log rule.
- Check 3 (default endpoint) is now always run: A has other active render endpoints (Realtek, the DELL monitor endpoint), and the unplug of the default moves it. It is judged by the "capture opened" lines, which name the endpoint ("capture reopened" does not).
- "Session count stays 1" is judged from the logs: one "session started" per client, one "session admitted" per server, no reconnect, "session ended" or "no pong" line before the stop.
- The loopback clients capture whatever plays on the Mesh Card into WAV files; the stop deletes them (the human is asked to pause other audio).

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
