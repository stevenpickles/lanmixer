---
title: "Hardware checks for 06af49 on A: rate change, device away, Mesh Card"
status: "done"
rank: 670
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-06T21:34:59Z"
updated_at: "2026-12-14T15:06:54Z"
---
## Requirements

Hardware checks for 06af49 (WASAPI output device recovery, SPEC Â§6.1) that were not run before its merge (human decision 2026-12-06: merge now, test later). Gate 1 (Fable, 2026-12-13) rewrote this for the session of 2026-12-13: the Mesh Card USB DAC is back on A and is the default render endpoint ("Speakers (Mesh Card)", engine period minimum 336, default 480), the human is at A, and the checks run in ONE combined session with c7b228 and cae983. No code changes; the result is hardware report notes.

Run sheet, scripts and configs (scratch, not in the repo): the session's scratch folder `hw-a-session` (`RUNSHEET.md`, `session.ps1`, `endpoints.ps1`, `analyze.py`, `wake.py`). If the scratchpad is gone, the decision note of 2026-12-13 on this story has the plan and the human steps; the scripts are small and follow from it.

Setup (shared by the three stories): one release build of origin/dev (96eedbd, v0.2.0 plus later merges), four server/client pairs on 127.0.0.1 running at once. This story is judged on pair n: server `output_backend = "wasapi"`, `output_device = "Mesh Card"`, one mock client (997 Hz, -120 dBFS so nothing is audible, +100 ppm). Every server has a scratch `state_dir`; nothing touches `%LOCALAPPDATA%\lanmixer`; processes are stopped by pid. No script changes a device, a format or a default endpoint: the human does (replaces the Realtek-only plan and `pnp-cycle.ps1`, which is not used).

Checks:
1. Rate change with the client streaming (06af49 acceptance 12). HUMAN STEPS H2 and H3: in mmsys.cpl the human sets the Mesh Card's Default Format from its original 48000 Hz format to the same bit depth at 44100 Hz, Apply; 40 s later back to the original, Apply. The agent reads the stored format before and after (`endpoints.ps1 -Cmd format`, registry, read-only) and the mix format from `lanmixer --list-devices`.
2. Device away for at least 65 s with the client streaming (06af49 acceptance 13). HUMAN STEPS H4 and H5: the human unplugs the Mesh Card's USB cable, the agent waits until 70 s after the server's "output device lost" line, the human replugs into the same port. The endpoint's return time is the `DeviceState` change to 1 in `run\endpoint-watch.txt` (a 50 ms registry poll, read-only).
3. Default endpoint after the replug (from e28dc3, PR #97 Gate 2 finding 7; note of 2026-12-12 below). Unplugging the default endpoint makes Windows move the default. HUMAN STEP H6: the human looks at the Playback tab; the agent compares `lanmixer --list-devices` (the `*` line and the endpoint id) and the default endpoint ids of all roles (`endpoints.ps1 -Cmd defaults`) with the values taken before the session. If the default did not return, the human sets it back (H6b); no script sets a default.
4. Agent alone, after the human steps: the `wasapi_hw` tests with `LANMIXER_HW_DAC="Mesh Card"` (06af49 acceptance 9) and a 60 s smoke on the Mesh Card with pair n alone.

"Settled" means: from 15 s after the named line until the next human step (at least 20 s of telemetry), client 0 is `state=streaming` on every line, `delta_ppm` max - min is at most 20 ppm, and `underrun`, `rebuffers`, `reacquires` and `render_faults` do not move. Telemetry has no lock flag, so this stands for "Streaming and locked within 15 s" (TH-6). Fill is not judged against TH-10: the Mesh Card's 1 ms render-line steps (66ca91, SPEC Â§5.11, Â§6.1) can move it; a step inside a window, shown by the wake log (a lone wake interval about 1.00 ms short, padding unchanged), is recorded and does not fail the item.

SPEC: no change expected. A measured behaviour that contradicts Â§6.1 is a bug story against 06af49's code (or a SPEC story), not an edit here.

## Acceptance

- [x] Rate change, each direction (48000 -> 44100 at H2, 44100 -> 48000 at H3): pair n's server logs "output device lost", then "output device reopened" with the new `fs_out` within 3 s; exactly one "session admitted" and one `gen` for client 0 in the whole run; first `state=streaming` within 15 s of the reopen line; settled (48 → 44.1 kHz: later than 15 s, accepted as a known limit by the user's decision of 2026-12-14 on 20b6ac, SPEC §5.11)
- [x] Original format restored and confirmed: `endpoints.ps1 -Cmd format` after H3 equals the reading before the session, and `--list-devices` shows the original mix rate on Speakers (Mesh Card)
- [x] Device away (H4-H5): the reopen line's `away_ms` is at least 65000; telemetry lines at 1 Hz throughout (largest gap at most 1.5 s); "output device reopen failed" lines follow SPEC Â§6.1 (at least one; the same message not twice within 60 s; at most 5 lines in any 60 s); "output device reopened" within 3 s of the endpoint's return in `endpoint-watch.txt`, with `failed_attempts` recorded; one session, one `gen`; first `state=streaming` within 15 s; settled
- [x] After the replug: Speakers (Mesh Card) is listed with its original id and format, and the default render and capture endpoints of every role equal the values before the session (set back by the human at H6b if Windows did not; recorded which)
- [x] `LANMIXER_HW_DAC="Mesh Card"` `cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw`: all 8 tests pass (output saved)
- [x] 60 s smoke on the Mesh Card (pair n alone): from 15 s after the start no `underrun`, `rebuffers`, `reacquires` or `render_faults` moves and the log has no WARN or ERROR line
- [x] Hardware report note (`docs/hw-report-template.md`) with the commit, commands, log excerpts with times and the numbers above; at the end no lanmixer process of the session runs
- [x] Any failure filed as a bug story against 06af49's code (after one rerun of that check with pair n alone, see the run sheet)

## [fable] 2026-12-12 22:37 UTC
From e28dc3 (PR #97 Gate 2, finding 7), moved here at its Gate 1 on 2026-12-12: the hardware scripts (`hw-06af49\`, `pnp-cycle.ps1`) should, after the disable/enable cycle, confirm two things before the run counts: the endpoint is an active render endpoint again (`lanmixer --list-devices --config <server config>` lists it), and the default console render endpoint is the same as before the cycle (the `*` line of the same listing, taken before and after). Record both in the hardware report. If the default moved, stop and tell the human; do not set it back from a script.

## [fable] 2026-12-13 19:30 UTC · decision
Gate 1 (Fable, 2026-12-13): APPROVE to run now, no split. Requirements and Acceptance rewritten; no code or SPEC change.

Decisions:
- Device: all checks run on Speakers (Mesh Card), now A's default render endpoint, not on Realtek (the 2026-12-06 decision was made because the Mesh Card was away). This also covers the deferred "when the Mesh Card is back" item.
- Human actions replace scripts: the rate change is done by the human in mmsys.cpl, the device-away by a USB unplug of at least 65 s (the agent waits 70 s from the server's loss line). `pnp-cycle.ps1` and its UAC prompt are not used.
- "The reopen-failure WARN at most once per 60 s after the first" was stale: SPEC Â§6.1 (e28dc3, fabce7) logs a failure when its message differs, else once per 60 s, and at most 5 lines in any 60 s. The not-found message lists the active endpoints, so it can change while Windows rearranges them. Acceptance now states the SPEC rule.
- "Reopened within 3 s of the endpoint returning" needs a return time that an unplug does not log: a read-only 50 ms poll of the endpoint's `DeviceState` registry value supplies it.
- "Streaming and locked within 15 s": telemetry has no lock flag, so the story defines "settled" (Streaming on every line from 15 s, `delta_ppm` range at most 20 ppm, no counter moving). `delta_ppm` is not compared with its value before a rate change, since a DAC may clock 44100 Hz from another oscillator.
- The e28dc3 finding (note of 2026-12-12) is acceptance item 4: endpoint listed and defaults of every role as before; the human sets a moved default back, never a script.
- The 60 s smoke and the `wasapi_hw` tests stay (agent only, after the human steps), although afeb67 and 3e2d19 already ran the Mesh Card on earlier builds: they are cheap and are on the release candidate's code.
- Running four pairs on one endpoint is more than the story asked. It is legitimate use (SPEC Â§6.1 measured a second stream on this DAC), and a failure is rerun with pair n alone before it is filed.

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
Hardware report, 3d1352 (06af49 output device recovery), pair n: WASAPI server output_device = "Mesh Card", mock client 997 Hz -120 dBFS +100 ppm.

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

Telemetry (pair n server, whole run 19:34:36-21:30:58, 6986 lines)
  Underruns:            1 (19:39:57.95, the unplug; none at the rate changes, none after)
  Overruns:             0
  Buffer fill:          target 24.62-24.71 ms / observed 23.74-25.55 ms (while Streaming)
  Target and holds:     target_ms 24.62-24.71; setpoint = target; burst_ms max 12.22; target_capped never true
  Re-buffers/re-acq.:   rebuffers 0; reacquires 0
  Restarts:             0
  Trim (ppm):           final +88.0 (client set +100 ppm); see the windows below
  Added latency:        not measured (inaudible tone; not part of this story)

Acceptance
1. Rate change: FAIL (one sub-item). The recovery lines pass, the settle rule does not at 44.1 kHz.
   H2 19:37:09.883 ERROR "output device failed ... GetCurrentPadding 0x88890004 (AUDCLNT_E_DEVICE_INVALIDATED)", 19:37:09.884 WARN "output device lost; reopening every 1 s", 19:37:11.131 "output device reopened device=Speakers (Mesh Card) fs_out=44100 trigger=poll failed_attempts=0 away_ms=1247" (1.247 s). First Streaming 0.8 s after. Settle +15..+40 s: streaming, counters unchanged, delta_ppm 83.03 .. 131.33 = 48.3 ppm > 20 -> FAIL (wake log: +1 ms interval about every 1.02 s, 82 odd intervals, padding unchanged; bug 20b6ac). Settled later, from 19:37:37.95 (+26.8 s, likely the lock switch): 87.25 .. 98.24 ppm up to H3.
   H3 19:38:35.104 "output device lost", 19:38:36.354 "reopened ... fs_out=48000 trigger=poll away_ms=1249" (1.250 s). First Streaming 0.6 s. Settle: delta_ppm 82.51 .. 91.40 = 8.9 ppm, counters unchanged -> pass.
   One "session admitted" (19:34:36.803, generation=1), client 0 gen=1 only in the whole run.
2. Format restored: PASS. format-after-rate = format-before (tag 0xFFFE, 2 ch, 48000 Hz, 32/32 bits); --list-devices: * Speakers (Mesh Card), same id, 48000 Hz 32-bit float.
3. Device away: PASS. Lost 19:39:57.337. "output device reopen failed ... no active render endpoint matches "Mesh Card"; active render endpoints: "Speakers (Realtek(R) Audio)", "DELL U3225QE (NVIDIA High Definition Audio)"" at 19:39:57.357 (attempts=1) and 19:40:57.719 (attempts=60): 2 lines, 60.4 s apart. Watch 0x1 at 19:41:33.506; "output device reopened device=Speakers (Mesh Card) fs_out=48000 trigger=notification failed_attempts=96 away_ms=96389" at 19:41:33.726 (0.220 s after the return). away_ms 96389 >= 65000. Telemetry largest gap 1.005 s. One session, gen=1. First Streaming 0.2 s. Settle: delta_ppm 84.58 .. 90.26 = 5.7 ppm, counters unchanged.
4. After the replug: PASS. Windows made the Mesh Card the default again by itself (H6 green tick; H6b not needed). defaults-after = defaults-before (six lines), devices-after = devices-before (same id, *), format-after-replug = format-before.
5. wasapi_hw tests: PASS. `$env:LANMIXER_HW_DAC='Mesh Card'; cargo test -p lanmixer-audio --release --locked -- --ignored wasapi_hw --nocapture`: 8 passed, 0 failed, 23.20 s (run\hw-tests.txt).
6. Smoke (pair n alone, tag smoke, 21:32:50-21:34:13, 80 s): PASS. Telemetry 83 lines, largest gap 1.004 s, gen 1; 66 lines from +15 s all streaming with every counter 0; no WARN or ERROR line; both exited 0.
7. This note; no lanmixer process at the end: PASS.
8. NOT MET (unticked at Gate 2): 20b6ac is filed, but the run sheet's single-pair rerun before filing was not done; it is 20b6ac's first acceptance item, and this story is blocked by 20b6ac.

Also seen (not judged): n's wake log has 908 odd intervals in the fourth open (after the replug, 48 kHz, 1 h 49 min; d's has 907). They are 66ca91 render-line steps in 9 bursts plus a few lone ones. The first burst is at 19:43:11 (163 odd intervals in 39 s). The other 8 run from 19:58:54 to 21:24:55; the gaps from the first burst on are 943, 775, 742, 727, 730, 731, 728 and 728 s apart (about 729 s = 12 min 9 s from 20:11:49 on). Each burst swings delta_ppm about -25 to +176 ppm (n) and -76 to +161 ppm (l, f) for 40 to 90 s (one l/f swing, at 19:58, lasted about 150 s). No counter moved. This 12-minute period is new evidence for 66ca91's soak rule.

Settle windows: those after H3 and after the replug were judged at +15 to +40 s, as analyze.py prints them. They still pass up to the next event: from H3 + 15 s to the unplug, n 8.9 ppm and d 8.8 ppm; from the replug + 15 s to the 19:43:11 burst, n 6.6 ppm and d 5.3 ppm.

Verdict:                FAIL (item 1's 44.1 kHz settle sub-item, bug 20b6ac; item 8 not met, rerun not done); everything else PASS

## [opus-worker] 2026-12-13 21:48 UTC · decision
Gate 2 (PR #177) changes: item 8 unticked. The single-pair rerun before filing was not done, and a worker note cannot waive it. This story is blocked by 20b6ac and back in ready: item 1's 44.1 kHz settle sub-item and item 8 wait on 20b6ac's rerun. The handoff note above was corrected in place: n's odd-interval count is 908, the burst timing is added, the confound is recorded (a 66ca91 step at 19:36:01.804, with H2 68 s into its transient), the late settle times are added, the settle windows are stated as judged at +15 to +40 s and as still passing up to the next event, and the scratch paths are now relative.

## [opus-worker] 2026-12-14 14:43 UTC
Pointer: the 44.1 kHz rerun of 20b6ac (machine A, 2026-12-14) is done; the hardware report note is on 20b6ac. For this story's item 1 (pair n's 44.1 kHz settle) and item 8 (the rerun before filing):
- Pair n alone at 44.1 kHz: cold starts n#1 and n#2 both locked 25.0 s after first Streaming and missed the settle rule (settle +24.2 s and +21.2 s).
- At 48 kHz: b1 and b3 locked at 6.0 s and 9.0 s, meeting the rule. b2 was late: lock about 24 to 30 s (inferred from the slew), settle +93.2 s, with 8 of its 11 1 ms render-line wakes inside the acquisition.
- Verdict for the render acquisition path: MIXED by the plan's rule. The worker's reading, resting on one 48 kHz run (b2), is that the late lock follows the 1 ms wake jumps (always present at 44.1 kHz on this DAC: one every 1.02 s) rather than the rate itself. That is not shown yet.
- n's own rate change (N3, N4) was not run. Under the plan's branch the second pair of format changes went to pair l.
- The fix-or-accept decision is 20b6ac's item 2, for the user. This story's items 1 and 8 stay as they are until then.

## [opus-worker] 2026-12-14 14:59 UTC · decision
Items 1 and 8 ticked after 20b6ac (user decision 2026-12-14). Item 1: the 44.1 kHz settle sub-item (pair n settled later than 15 s after H2) is accepted as a known limit by the user's decision on 20b6ac (SPEC 5.11 'Slow lock and settle at 44.1 kHz on 1 ms-frame USB DACs'; fixes d33276 and d488bf, no release tag). All other parts of item 1 are met as recorded in the hardware report note of 2026-12-13. Item 8: the failure was filed as 20b6ac, and the single-pair rerun was done there (20b6ac item 1, machine A, 2026-12-14). For pair n that rerun was two 44.1 kHz cold starts (n#1, n#2), not the rate change itself: N4 was not run. That rests on Gate 1's argument that an output reopen restarts acquisition with I = delta = 0, exactly as a cold start does (SPEC 5.6.3). 20b6ac is removed from blocked_by.

## [orchestrator] 2026-12-14 15:06 UTC · review
Gate 2 (Fable, PR #178): round 1 CHANGES REQUIRED (two mechanisms, b2 lock time, pointer stated as fact, status); round 2 CHANGES REQUIRED (re-prime underrun overclaim, wake wording, item 1 text of 3d1352/c7b228); round 3 APPROVE on 33c1326. Every number re-derived from the raw logs. User decision 2026-12-14: known limit for 0.2.1 (SPEC 5.11 PROVISIONAL paragraph, release-notes line in the 20b6ac correction note); fixes filed as d33276 and d488bf.
