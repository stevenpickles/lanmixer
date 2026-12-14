---
title: "Hardware checks for fc1f21 on A: loopback capture rate change and device away"
status: "done"
rank: 680
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: ["fc1f21"]
created_at: "2026-12-06T23:36:39Z"
updated_at: "2026-12-14T15:07:07Z"
---
## Requirements

Hardware checks for fc1f21 (FormatUpdate and sample-rate change handling; capture re-init, SPEC Â§6.2 and Â§4.B.5) on machine A, split out at its Gate 1 (2026-12-06). Gate 1 of this story (Fable, 2026-12-13) rewrote it for the session of 2026-12-13, run as ONE combined session with 3d1352 and cae983. No code changes; the result is a hardware report note.

Changed from the text of 2026-12-06: the captured endpoint is now "Speakers (Mesh Card)" (A's USB DAC and default render endpoint), not Realtek. Realtek is internal, so taking it away needs `pnp-cycle.ps1` and a UAC prompt; the Mesh Card can be unplugged by the human, who is at A. fc1f21's code does not depend on the endpoint, and the Mesh Card is the harder case (engine period 336, keepalive consumption check). `pnp-cycle.ps1` is not used. The device stays away about 70 s instead of 20 s (shared with 3d1352), which covers more of the retry schedule.

Run sheet, scripts and configs (scratch, not in the repo): the session's scratch folder `hw-a-session` (`RUNSHEET.md`, `session.ps1`, `endpoints.ps1`, `analyze.py`, `wake.py`). If the scratchpad is gone, the decision note of 2026-12-13 on this story has the plan and the human steps; the scripts are small and follow from it.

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

- [x] Rate change, each direction (pair l): the client logs "capture faulted; re-initializing", then "capture reopened" with the new `fs_in` within 3 s, then "format_update sent" with `stream_epoch` one higher; the server logs "format_update accepted" with that `fs_in` and epoch; first `state=streaming` within 15 s of that line; settled (48 → 44.1 kHz: later than 15 s, accepted as a known limit by the user's decision of 2026-12-14 on 20b6ac, SPEC §5.11); `wrong_epoch` rises by at most 50 per change
- [x] Original format restored and confirmed after H3 (`endpoints.ps1 -Cmd format` equals the reading before the session; `--list-devices` shows the original mix rate)
- [x] Device away (pair l): "capture faulted; re-initializing"; "capture reopen failed" lines follow SPEC Â§6.2 (at least one; the same message not twice within 60 s; at most 5 in any 60 s); the reopen line's `failed_attempts` is between `away_ms / 5000 - 1` and `2 x (2 + away_ms / 5000)` (the schedule "at once, 1 s, then every 5 s" gives about `2 + away_ms / 5000`; notifications may add a few); "capture reopened" within 6 s of the endpoint's return in `endpoint-watch.txt` (the time and `trigger` recorded); then "format_update sent" (48000 Hz, next epoch) and "format_update accepted"
- [x] Session kept (pairs l and f, whole run): each client log has exactly one "session started" and no "reconnecting", "session ended" or "no pong" line before the stop; each server log has exactly one "session admitted"
- [x] Default endpoint (pair f): after the unplug a "capture opened" line names the endpoint Windows made the default, followed by "format_update sent"; when the Mesh Card is the default again a "capture opened" line names Speakers (Mesh Card), followed by "format_update sent"; the server is `state=streaming` 15 s after each
- [x] Hardware report note (`docs/hw-report-template.md`) with log excerpts and times; the Mesh Card listed again and the defaults as before the session (shared with 3d1352)
- [x] Any failure filed as a bug story against fc1f21's code (after one rerun of that check with its pair alone, see the run sheet)

## [fable] 2026-12-13 19:30 UTC · decision
Gate 1 (Fable, 2026-12-13): APPROVE to run now, no split. Requirements and Acceptance rewritten; no code or SPEC change. Blocker fc1f21 is done.

Decisions:
- The loopback capture moves from Realtek to Speakers (Mesh Card). Realtek is internal, so its device-away needs `pnp-cycle.ps1` and a UAC prompt; the Mesh Card is unplugged by the human, who is at A. fc1f21's code does not depend on the endpoint, the Mesh Card is the harder endpoint (period 336, keepalive check), and one unplug and one format change then serve all three stories. `pnp-cycle.ps1` is not used.
- Away time about 70 s instead of 20 s (shared with 3d1352): more of the retry schedule and the 60 s log rule are seen.
- "Failed reopen attempts at the fc1f21 retry schedule (not more often)" was stale since 95f520: a device notification may begin an attempt early (100 ms gap), and attempts are not logged one by one. Acceptance now bounds `failed_attempts` of the reopen line from both sides and applies the Â§6.2 log rule.
- Check 3 (default endpoint) is now always run: A has other active render endpoints (Realtek, the DELL monitor endpoint), and the unplug of the default moves it. It is judged by the "capture opened" lines, which name the endpoint ("capture reopened" does not).
- "Session count stays 1" is judged from the logs: one "session started" per client, one "session admitted" per server, no reconnect, "session ended" or "no pong" line before the stop.
- The loopback clients capture whatever plays on the Mesh Card into WAV files; the stop deletes them (the human is asked to pause other audio).

Combined session plan (one run for 3d1352, c7b228 and cae983; machine A, 2026-12-13; run sheet `RUNSHEET.md` in the session's scratch folder `hw-a-session`):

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

## [opus-worker] 2026-12-13 21:38 UTC · handoff
Hardware report, c7b228 (fc1f21 loopback capture recovery), pair l (WAV server, loopback client capture_device = "Mesh Card") and pair f (WAV server, loopback client capture_device = "default").

Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro 10.0.26300
Audio device:           Speakers (Mesh Card), USB DAC, Windows USB Audio class driver, id {0.0.0.00000000}.{b0a206e8-f418-4f7d-84f3-abaab66b0e92}; default render endpoint for roles 0/1/2 (A has no capture endpoint: capture roles "none (0x80070490)")
Audio format:           mix 48000 Hz, 2 ch, 32-bit float (stored Default Format "32 bit, 48000 Hz (Studio Quality)": tag 0xFFFE, 32 valid bits); IAudioClient3 at the minimum period 336 frames (7.000 ms), buffer 738; at 44100 Hz: period 309 (7.007 ms), buffer 678
lanmixer commit:        origin/dev 96eedbd, release build (`cargo build --release --locked -p lanmixer`); worktree HEAD 6a52654 (.skald only, "code differs from origin/dev: False")
Commands run:           run sheet `RUNSHEET.md` in the session's scratch folder `hw-a-session`: `session.ps1 -Cmd start -Tag main` (pairs n, d, l, f on 127.0.0.1, scratch state_dir run\state-<pair>, wake logs on n and d), `endpoints.ps1 -Cmd watch|defaults|format`, `lanmixer --list-devices`, `analyze.py`, `wake.py`; stop by pid (`session.ps1 -Cmd stop`)
Duration:               main session 19:34:34Z - 21:31:03Z (the human steps took 19:37-19:41; the rest is steady running while the H6 answer was relayed)
Human steps (UTC):      H1 read format "32 bit, 48000 Hz (Studio Quality)"; H2 Apply "32 bit, 44100 Hz (Studio Quality)" -> loss lines 19:37:09.88; H3 Apply "32 bit, 48000 Hz (Studio Quality)" -> 19:38:35.10; H4 unplug -> 19:39:57.34 (watch DeviceState 0x4 at 19:39:57.379); H5 replug -> watch 0x1 at 19:41:33.506; H6 green tick on Speakers (Mesh Card) (Windows restored it; H6b not needed)
Label correction:       the run sheet named the 44.1 kHz entry "32 bit, 44100 Hz (CD Quality)"; the list on A labels it "32 bit, 44100 Hz (Studio Quality)" (CD Quality is 16 bit, 44100 Hz). That entry was used.
Single-pair rerun:      not done (coordinator decision), so the "filed after one rerun" item stays open; a worker note cannot waive it. The rerun is 20b6ac's first acceptance item. The one failure (no settle within 15 s at 44.1 kHz, on all four pairs) comes with a device-level pattern in the n and d wake logs: a +1 ms wake interval about every 1.02 s (period 309 frames = 7.007 ms on 1 ms USB frames; 82 odd intervals in that open, against 3-7 in each 48 kHz open before the replug). The other three pairs running alongside would not cause that pattern. The pattern explains the wakes, not the settle time. Confound: a lone -1.005 ms render-line step (66ca91) at 19:36:01.804 started a slew of about 8 ppm/s on all four pairs, and H2 landed 68 s into that transient of about 93 s. Over the full 84 s at 44.1 kHz every pair did settle, later than 15 s: n and d from 19:37:37.95, l from 19:37:42.76, f from 19:37:42.78 (details in 20b6ac). For l and f the result cannot be pinned on 44.1 kHz from this run (no capture-side wake log).
End state:              defaults (six lines), `--list-devices` and the stored format equal the "before" files after H6 and again after the smoke; no lanmixer process left; %LOCALAPPDATA%\lanmixer does not exist (untouched); the two loopback WAV files (2.5 GB each) were deleted at the stop.

Telemetry (pair l server / pair f server, whole run, 6988 lines each)
  Underruns:            1 / 1 (both at 19:37:10.76, the H2 change; none later)
  Overruns:             0 / 0
  Buffer fill:          while Streaming 22.06-73.86 ms / 22.16-61.59 ms (target rose to 60.6 ms after H2 and 73.0 ms after the replug on l, then came back down to 23.6 ms by the stop)
  Target and holds:     target_ms 22.96-73.00 / 22.96-60.73; burst_ms max 49.27 / 36.98; target_capped never true
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0 (both)
  Restarts:             0 (both)
  Trim (ppm):           final +11.4 / +13.9
  Added latency:        not measured
  Other:                wrong_epoch 0 throughout (both); duplicate rose 0 -> 6 (l) and 0 -> 8 (f) in steps of 2 at the format changes

Acceptance
1. Rate change (pair l): FAIL (one sub-item: settle at 44.1 kHz).
   H2: client 19:37:09.893 WARN "capture faulted; re-initializing ... GetNextPacketSize 0x88890004", 19:37:10.144 "capture reopened fs_in=44100 capture_block_frames=309 failed_attempts=0 away_ms=251 trigger=poll" (0.252 s), 19:37:10.145 "format_update sent stream_epoch=1 fs_in=44100"; server 19:37:10.146 "format_update accepted fs_in=44100 channels=2 epoch=1". First Streaming 0.6 s. Settle +15..+40 s: streaming, counters unchanged, delta_ppm -39.76 .. 34.81 = 74.6 ppm > 20 -> FAIL (bug 20b6ac). Settled later, from 19:37:42.76 (+32.6 s): 2.13 .. 18.89 ppm up to H3. H2 landed 68 s into a 66ca91 transient (see the rerun line above), so this run cannot pin the late settle on 44.1 kHz. wrong_epoch +0.
   H3: faulted 19:38:35.118, "capture reopened fs_in=48000 away_ms=255 trigger=poll" 19:38:35.374 (0.256 s), "format_update sent stream_epoch=2", server accepted 48000 epoch 2 at 19:38:35.378. First Streaming 0.4 s. Settle: 9.85 .. 15.36 = 5.5 ppm -> pass. wrong_epoch +0.
2. Format restored: PASS (shared with 3d1352: format-after-rate = format-before; --list-devices 48000 Hz on the Mesh Card).
3. Device away (pair l): PASS. Faulted 19:39:57.366. "capture reopen failed ... no active render endpoint matches "Mesh Card"" at 19:39:57.372 (attempts=1) and 19:40:58.513 (attempts=13): 2 lines, 61.1 s apart. Watch 0x1 at 19:41:33.506; "capture reopened fs_in=48000 failed_attempts=20 away_ms=96369 trigger=notification" at 19:41:33.735 (0.229 s after the return, limit 6 s). failed_attempts 20 is inside [96369/5000 - 1 = 18.3, 2 x (2 + 19.3) = 42.5]. "format_update sent stream_epoch=3 fs_in=48000" 19:41:33.736; server accepted 48000 epoch 3 at 19:41:33.739. First Streaming 1.0 s; settle 10.63 .. 14.79 = 4.2 ppm.
4. Session kept: PASS. l and f clients: one "session started" each (19:34:37.089 / 19:34:37.100), no "reconnecting" or "no pong"; "session ended" only at the stop (21:31:00.33 / 21:31:01.01). Servers: one "session admitted" each, gen=1 only.
5. Default endpoint (pair f): PASS. Unplug: faulted 19:39:57.366, "capture opened ... device=DELL U3225QE (NVIDIA High Definition Audio) default=true fs_in=48000" 19:39:57.401 (trigger=poll, away_ms=35), "format_update sent stream_epoch=3" 19:39:57.404, server accepted epoch 3 at 19:39:57.406; streaming at +15 s (settle 4.32 .. 17.94 = 13.6 ppm). Return: 19:41:33.514 "default capture device changed; reopening ... new_default={0.0.0.00000000}.{b0a206e8-...}", "capture opened device=Speakers (Mesh Card)" 19:41:33.736 (trigger=default, away_ms=221), "format_update sent stream_epoch=4", accepted at 19:41:33.740; streaming at +15 s (settle 5.2 ppm). Windows restored the default (H6b not needed). Pair f at H2 has the same 44.1 kHz settle swing as l (75.1 ppm); item 5 does not judge it.
6. This note; the Mesh Card listed again with the same id and the defaults as before (shared with 3d1352): PASS.
7. NOT MET (unticked at Gate 2): 20b6ac is filed, but the single-pair rerun before filing was not done; it is 20b6ac's first acceptance item, and this story is blocked by 20b6ac.

Settle windows: those after H3 and after the replug were judged at +15 to +40 s. They still pass up to the next event: from H3 + 15 s to the unplug, l 5.5 ppm and f 13.1 ppm; from the replug + 15 s to the 19:43:11 render-line burst, l 8.0 ppm and f 5.8 ppm. After that, the 66ca91 bursts (see the 3d1352 note) swing l and f by about -76 to +161 ppm for 40 to 90 s each, about every 12 min 9 s, with no counter moving.

Also seen (not judged; filed as 872f7a, triage): while client 0 is `state=idle` during the away period, the l server's telemetry `fill_ms` grows by 1000 ms per second (433.77 at 19:39:57.76 up to 95435.07 at 19:41:32.76), then drops to 19.86 in priming. It looks like the reported fill counts the missing time while no packets arrive; cosmetic, but analyze scripts that take a max fill over the whole log must skip idle lines.

Verdict:                FAIL (item 1's 44.1 kHz settle sub-item, bug 20b6ac; item 7 not met, rerun not done); everything else PASS

## [opus-worker] 2026-12-13 21:48 UTC · decision
Gate 2 (PR #177) changes: item 7 unticked. The single-pair rerun before filing was not done, and a worker note cannot waive it. This story is blocked by 20b6ac and back in ready: item 1's 44.1 kHz settle sub-item and item 7 wait on 20b6ac's rerun. The handoff note above was corrected in place: the confound is recorded (a 66ca91 step at 19:36:01.804, with H2 68 s into its transient), so the l result cannot be pinned on 44.1 kHz from this run. The late settle (from 19:37:43) is added, the settle windows are stated as judged at +15 to +40 s and as still passing up to the 19:43:11 burst, the idle fill_ms observation is filed as 872f7a, and the scratch paths are now relative.

## [opus-worker] 2026-12-14 14:43 UTC
Pointer: the 44.1 kHz rerun of 20b6ac (machine A, 2026-12-14) is done; the hardware report note is on 20b6ac. For this story's item 1 (pair l's 44.1 kHz settle) and item 7 (the rerun before filing):
- Pair l alone (with a server-only wake-log pair w), rate change 48 -> 44.1 kHz, both runs from a clean 150 s pre-window (no render-line step for over 6 min):
  - L1: settled at +22.5 s. The rule was missed.
  - Repeat L1' at H4: settled at +24.0 s. The rule was missed again.
- The 44.1 -> 48 kHz control settled at +0.8 s and met the rule.
- Verdict for the capture rate-change path: CONFIRMED. The first session's late l and f settle is due to 44.1 kHz, not only to the 66ca91 transient.
- l's acquisition at 44.1 kHz (L2, L3) locked at 26.0 s, against 9.0 s at 48 kHz (L0).
- The rest of the rate-change sequence held as before:
  - underrun +1 at each re-prime
  - wrong_epoch 8, 5, 0 and 7 per change (at most 50)
  - one session per run
- The fix-or-accept decision is 20b6ac's item 2, for the user. This story's items 1 and 7 stay as they are until then.

## [opus-worker] 2026-12-14 14:59 UTC · decision
Items 1 and 7 ticked after 20b6ac (user decision 2026-12-14). Item 1: the 44.1 kHz settle sub-item (pair l settled later than 15 s after H2) is accepted as a known limit by the user's decision on 20b6ac (SPEC 5.11 'Slow lock and settle at 44.1 kHz on 1 ms-frame USB DACs'; fixes d33276 and d488bf, no release tag). All other parts of item 1 are met as recorded in the hardware report note of 2026-12-13. Item 7: the failure was filed as 20b6ac, and the single-pair rerun was done there (20b6ac item 1, machine A, 2026-12-14). 20b6ac is removed from blocked_by; fc1f21 (done) stays.

## [orchestrator] 2026-12-14 15:06 UTC · review
Gate 2 (Fable, PR #178): round 1 CHANGES REQUIRED (two mechanisms, b2 lock time, pointer stated as fact, status); round 2 CHANGES REQUIRED (re-prime underrun overclaim, wake wording, item 1 text of 3d1352/c7b228); round 3 APPROVE on 33c1326. Every number re-derived from the raw logs. User decision 2026-12-14: known limit for 0.2.1 (SPEC 5.11 PROVISIONAL paragraph, release-notes line in the 20b6ac correction note); fixes filed as d33276 and d488bf.
