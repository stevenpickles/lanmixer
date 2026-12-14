---
title: "Lock/settle later than 15 s after a rate change to 44.1 kHz on the Mesh Card (A)"
status: "done"
rank: 660
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: []
created_at: "2026-12-13T21:37:42Z"
updated_at: "2026-12-14T15:06:42Z"
---
## Requirements

Found in the combined machine A hardware session of 2026-12-13 (stories 3d1352 and c7b228; build origin/dev 96eedbd). At 19:37:09Z (human step H2) the Mesh Card's Default Format changed from 32 bit, 48000 Hz to 32 bit, 44100 Hz. Every pair recovered correctly: the output reopened in 1.25 s, the capture reopened in 0.25 s, format_update was sent and accepted, there was no new session, and Streaming came back within 1 s. No counter moved. But no pair met the "settled" rule of the hardware stories, which asks for a delta_ppm max - min of at most 20 ppm from 15 s after the anchor line. In the +15 to +40 s window the ranges were 48.3 ppm (n), 64.3 (d), 74.6 (l) and 75.1 (f).

Over the full 84 s of 44.1 kHz telemetry (up to H3 at 19:38:35) every pair did settle, only later than the 15 s rule allows. The table gives the first second from which the range stays at most 20 ppm, up to H3:

| Pair | Role | Settled from | delta_ppm after that |
| :-- | :-- | :-- | :-- |
| n | WASAPI server, `output_device = "Mesh Card"` (06af49) | 19:37:37.95 (+26.8 s after the reopen; looks like the lock switch) | 87.25 .. 98.24 (11.0 ppm) |
| d | WASAPI server, `output_device = "default"` | 19:37:37.95 (the same second) | 89.82 .. 97.36 (7.5 ppm) |
| l | WAV server fed by loopback capture of the Mesh Card (fc1f21) | 19:37:42.76 (+32.6 s after "format_update accepted") | 2.13 .. 18.89 (16.8 ppm) |
| f | WAV server fed by default-endpoint loopback | 19:37:42.78 (+32.6 s) | -0.42 .. 17.36 (17.8 ppm) |

So the finding is a lock/settle time later than 15 s (TH-6) after a rate change to 44.1 kHz, not a failure to settle.

Wake pattern. At 44100 Hz the shared-mode period is 309 frames (7.007 ms) on 1 ms USB frames. The n server's wake log (`LANMIXER_WAKE_LOG`, read with `wake.py`) shows a wake interval of about +1.0 ms (8.0 ms instead of 7.0 ms) about every 1.02 s, with the padding unchanged. That is 82 odd intervals in that open, and they carry on for the whole 84 s, also after every pair had settled. At 48 kHz there were 3 to 7 odd intervals in each open before the replug, and bursts of render-line steps after it (908 odd intervals in the fourth open; see the 3d1352 note). The d wake log is the same. This device-level pattern explains the wakes. It does not by itself explain the settle time.

Confound. The change did not start from a steady state. A lone -1.005 ms wake at 19:36:01.804 (padding 402 -> 402) is a 66ca91 render-line step. From 19:36:02 all four pairs were slewing at about 8 ppm/s: n swung between -35 and +194 ppm (d -35 to +197), and l and f between -99 and +136 ppm. They were still slewing when H2 landed at 19:37:09, 68 s into a transient that takes about 93 s. Part of the late settle at 44.1 kHz may therefore be the tail of that transient. For l and f in particular, this run cannot pin the result on 44.1 kHz: their servers write no wake log, and no capture-side wake evidence exists.

The run sheet's single-pair rerun was not done in that session (coordinator decision), so the 44.1 kHz sub-items of 3d1352 (item 1) and c7b228 (item 1), and their "filed after one rerun" items, stay open and are blocked by this story.

Evidence: the session's scratch run folder (`main-analysis.txt`, `main-n-wake.csv`, `main-d-wake.csv`, `main-*-server.log`, `main-*-client.log`). The hardware report notes are on 3d1352 and c7b228.

Decide after the rerun: either (a) a fix to the acquisition/lock criterion, so that lock is declared within TH-6 under a periodic 1 ms render or capture step at a 7.007 ms period; or (b) accept the slower settle at 44.1 kHz on a USB DAC with 1 ms frames as a known limit (SPEC 5.11/6.1 note and the 0.2.1 release notes).

### Rerun plan (Gate 1, Fable, 2026-12-13; replaces the wording of acceptance item 1)

What the first session's logs and SPEC already settle (read at Gate 1, build unchanged: `git diff 96eedbd c6bd9dd -- . ':!.skald'` is empty, so the release binary of the first session is the code of origin/dev c6bd9dd):

* The two paths are different loops. An output device reopen (pair n) starts the loop in acquisition with `I = delta = 0`, exactly as a cold start does (SPEC 5.6.3; n's telemetry at H2: `priming`, `delta_ppm=0.00`, then -1065 ppm). A capture format update (pair l) is a re-prime within the session and resumes in tracking with the last locked trim (SPEC 5.6.3; l's `delta_ppm` moves by exactly 8.00 ppm per line after H2, the tracking slew).
* So for n the 66ca91 transient cannot explain the late lock: nothing of the tracking state survives the reopen. n's trace is acquisition noise (10 to 40 ppm from line to line) up to 19:37:36 and a snap to 93 ppm at 19:37:37, an inferred lock about 26 s after the first Streaming line. A cold start at 44.1 kHz is the same experiment as the rate change for n, and needs no steady state before it.
* For l the confound is open. At H2 its loop was in mid-transient (`delta_ppm` 84 and rising 8 ppm per line) and resumed in tracking, from 18.96 ppm, then swung between +67 and -40 ppm for 33 s. The first session's H3 (44.1 to 48 kHz, after 52 s of settled telemetry) resumed the same way, peaked at +33 ppm and met the settle rule. The logs cannot say whether the larger swing at H2 is the transient's state or the 44.1 kHz capture. A cold start does not exercise that path. Only a rate change to 44.1 kHz from a verified steady state does.
* The wake pattern at 44.1 kHz is arithmetic, not a fault: 309 frames are 7.0068 ms, the USB frames are 1 ms, so the wake slips 0.0068 ms per period and wraps by 1 ms every 147 periods (1.03 s; measured 1.02 s). It is there in every 44.1 kHz stream on this DAC. For the same reason the wake log cannot show a 66ca91 render-line step at 44.1 kHz (a 1 ms step is one wrap of that sawtooth).
* Telemetry has no lock flag and nothing logs the lock switch. The lock time is inferred from `delta_ppm` (below) to about 1 s.

Changes against the item as filed: (1) "no odd wake interval" for 150 s is not usable: `wake.py` lists 0.6 ms scheduling wakes every 15 to 30 s at 48 kHz that move no phase; the pre-window rule is "no render-line step" (below). (2) The order is l first, since its rate change has no substitute, then the n cold starts, then n's own rate change as a replicate if time allows. (3) Two format changes are the minimum and four the plan; the session can end after any return to 48000 Hz.

Definitions.

* Anchor: "format_update accepted" (l server), "output device reopened" (n server), or "session admitted" for a cold start. Times of human steps are taken from the log's loss lines, not from the human's message.
* First Streaming: the first telemetry line with `state=streaming` at or after the anchor.
* Settle time: the first telemetry line from which `delta_ppm` max - min is at most 20 ppm up to the end of the run's post-window, with at least 30 s of telemetry after it; counted from the anchor. The hardware stories' settle rule ("settled") is: settle time at most 15 s, Streaming on every line from then on, and `underrun`, `rebuffers`, `restarts`, `reacquires`, `render_faults` unchanged.
* Inferred lock time (acquisition paths only: n, and l's cold start): the first telemetry line from which the next 20 line-to-line changes of `delta_ppm` are all at most 5 ppm; counted from first Streaming (TH-6). Report it as inferred, with every `target_ms` change before it (a target change restarts the lock hold, SPEC 5.6.3).
* Clean 48 kHz pre-window: the 150 s before the loss line, with client 0 Streaming, a `delta_ppm` range of at most 20 ppm, no counter moving, and no render-line step in the WASAPI server's wake log. Live check: no wake interval 0.8 ms or more off the median in those 150 s and the ppm range. Check afterwards, which decides: the SPEC 5.11 identification (off-period wakes of 0.5 ms or more, grouped within 10 s; a step if the 5 s phase medians before and after differ by 0.5 ms or more). Off-period wakes without a phase move are counted and reported and do not void. The loopback capture follows the render line (l and f slewed with n and d at 19:36:02), so the wake log of a WASAPI server on the Mesh Card is the evidence for l too.
* Void: a step in a pre-window voids that run; it is repeated, never passed or failed. After a step the next pre-window starts 100 s after the step's last off-period wake (so the change is at least 250 s after it). At 44.1 kHz a step cannot be seen in the wake log; a `delta_ppm` slew of 8 ppm per line for 5 lines or more after a run had settled is reported as a suspected step.

Setup (scratch, not in the repo; a new folder beside the first session's `hw-a-session`, whose `session.ps1`, `endpoints.ps1`, `ctrlc.ps1`, `analyze.py` and `wake.py` are the base). Additions: a server-only pair w (the n server config on its own ports, wake log on, no client; it renders silence and keeps a wake log while l runs); a fresh `state_dir` per run where the plan says "fresh"; an analysis that prints the definitions above over the whole post-window (the old one stops at +40 s). Everything else as in the first session: processes started hidden and stopped by pid, nothing audible (mock tone at -120 dBFS), no script changes a device, a format or a default, the loopback WAV is deleted at each stop, nothing under %LOCALAPPDATA%\lanmixer.

Agent steps before the human (A0; no human time; start them at once):

1. No `lanmixer` process running. Binary: the first session's release build if `git diff --quiet 96eedbd HEAD -- . ':!.skald'` holds in the worktree, else `cargo build --release --locked -p lanmixer`. `--list-devices`: one "Mesh Card", default (`*`), 48000 Hz. Save the stored format (`endpoints.ps1 -Cmd format`), the six default lines and the device list as the "before" files.
2. Start w, then pair l (fresh state) at 48 kHz: run L0. This is also l's 48 kHz cold start baseline.
3. Wait for a clean pre-window on L0 (l settled and 150 s clean, about 3 min; after a step, 250 s from it). Only then ask for H2.

Human steps (the Sound window stays open on the Advanced tab from H1 to the end; each later step is one list choice and Apply):

* H1 (while A0.3 runs): "Please pause everything that plays sound on this PC and stay off calls for the next 20 minutes. Press Win+R, type mmsys.cpl, Enter; on the Playback tab double-click Speakers (Mesh Card), open the Advanced tab, read me the Default Format line, and leave that window open." Expected: "32 bit, 48000 Hz (Studio Quality)", agreeing with the stored format.
* H2 (pre-window clean): "Choose '32 bit, 44100 Hz (Studio Quality)' and click Apply; if Windows warns that the device is in use, click Yes. Tell me when it is applied." Run L1: l alone (with w), rate change to 44.1 kHz from steady state. The agent waits 125 s from "format_update accepted".
  * Then, agent alone, about 5 min at 44.1 kHz: stop the l pair (w stays), start l again with a fresh state for 75 s (L2, l's cold start at 44.1 kHz), stop l and w. Start n alone with a fresh state for 75 s (n#1), stop it. Start n alone again on n#1's state (n#2) and leave it running. A cold run that has not settled 45 s after its anchor runs to 120 s.
* H3 (n#2 has its inferred lock and 90 s of telemetry after it with a range of at most 20 ppm): "Set it back to '32 bit, 48000 Hz (Studio Quality)' and click Apply. Tell me when." Run N3: n alone, reopen at 48 kHz (the control for the reopen path). The agent confirms the stored format equals the "before" file. From here the PC is in its original state, and the session can end at any point with no further human step.
* H4 (only if at least 6 min of the human's time are left; N3 settled and a clean 150 s pre-window, about 3 min after H3): "Choose '32 bit, 44100 Hz (Studio Quality)' again and click Apply. Tell me when." Run N4: n alone, rate change to 44.1 kHz from steady state, 125 s.
  * If L1 was void or did not meet the settle rule, H3 and H4 go to l instead: after n#2's 90 s stop n, start w and l at 44.1 kHz, and run H3 (l's 48 kHz control) and H4 (L1 again) with them. n's rate change is then covered by n#1 and n#2 alone.
* H5 (after H4 only): "Set it back to '32 bit, 48000 Hz (Studio Quality)', click Apply, then OK, and close the Sound window. Thank you, that is all." Without H4 the closing words are said after H3.

Agent steps after the human: stop everything by pid. The stored format, the six default lines and the device list equal the "before" files (if the format does not, ask the human for one more Apply; never set it from a script). Then, alone at 48 kHz, the baselines: n cold start with a fresh state and again on that state (75 s each). Analysis, then one hardware report note on this story (`docs/hw-report-template.md`) with the table below and log excerpts with times, and notes on 3d1352 and c7b228 pointing to it.

Time: H2 to H5 is about 12 min when nothing is void (L1 2 min, L2 and n#1 3 min, n#2 2 min, N3 with the next pre-window 3 min, N4 2 min), 4 Apply clicks, with H1 and the wait for the first pre-window before it. Each void costs about 4 min. Order of what is dropped when time is short: H4/H5 first, then L2, then n#1 (n#2 alone is then the cold start). The minimum that still answers the question is H2 (L1), n#2 and H3: two format changes.

Records, one row per run (L0, L1, L2, n#1, n#2, N3, N4, 48 kHz baselines): anchor time; time to first Streaming; inferred lock time (acquisition runs); settle time and whether the settle rule is met; `delta_ppm` range from +15 s to the end; peak excursion from the settled value; `target_ms` changes with times; counters; from the wake log: median interval, count of off-period wakes, their spacing, steps identified; whether the pre-window was clean; void or not.

What the result means.

* Render acquisition (pair n). CONFIRMED, "44.1 kHz itself delays lock on this DAC": every 44.1 kHz acquisition run on n (n#1, n#2, and N4 if run) has an inferred lock later than 15 s after first Streaming or misses the settle rule, every 48 kHz one (N3 and the baselines) locks within 15 s and meets it, and the wake logs show the 1 ms wrap about every 1.0 s at 44.1 kHz only. REFUTED: every 44.1 kHz run locks within 15 s and meets the settle rule; the first session's n and d result then came from the session (four pairs on one endpoint) and is not reproduced. MIXED: some 44.1 kHz runs late and no 48 kHz run late is reported as "intermittent at 44.1 kHz" with all the times; any late 48 kHz run means the effect is not specific to 44.1 kHz.
* Capture rate change (pair l). L1 meets the settle rule: the first session's l and f result is attributed to the 66ca91 transient carried through the resume in tracking, and 44.1 kHz is REFUTED as its cause. L1 misses it from a clean pre-window: 44.1 kHz delays the settle on the capture path too; CONFIRMED if the repeat at H4 agrees, otherwise reported as one run. L2 says, separately, whether an acquisition on a 44.1 kHz capture locks within 15 s.
* The 66ca91 transient is separated by construction: no run counts unless its pre-window is clean, and the cold starts have no earlier state at all.

## Acceptance

- [x] Rerun on A at 44.1 kHz by the rerun plan above (human session, 2 to 4 Default Format changes; build of origin/dev c6bd9dd's code). Not void, each from a clean state as the plan defines it: L1 (pair l with the wake-log server w, rate change to 44.1 kHz from 150 s of steady state) and n#2 (pair n alone, cold start at 44.1 kHz), and N3 (n alone, reopen at 48 kHz). Run, or recorded as dropped for time with the reason: L2, n#1, N4 (pair n alone, rate change to 44.1 kHz from 150 s of steady state) and the 48 kHz baselines. A hardware report note on this story has one row per run (first Streaming, inferred lock time, settle time, `delta_ppm` range, `target_ms` changes, counters, wake-log pattern, pre-window clean or void) and the verdict for each path by the plan's rules: render acquisition CONFIRMED, REFUTED or MIXED; capture rate change CONFIRMED, REFUTED or one run only. A run with a render-line step in its pre-window is void and repeated, not judged. At the end the stored Default Format, the six default-endpoint lines and the device list equal the files saved before H1, and no `lanmixer` process is left.
- [x] Decision recorded by the user: a fix (item 3) or the slower settle accepted as a known limit in the 0.2.1 release notes (and a SPEC 5.11/6.1 note)
- [x] Not applicable: the user accepted the known limit (decision 2026-12-14); the fixes are d33276 and d488bf

## [orchestrator] 2026-12-13 21:47 UTC · decision
User decision 2026-12-13: 20b6ac is tagged release:0.2.1. A human re-run on machine A (acceptance item 1) comes first. After it, the user decides between a fix (item 3) and accepting the slower settle as a known limit in the 0.2.1 release notes.

## [fable] 2026-12-14 02:17 UTC · decision
Gate 1 (Fable), 2026-12-13, round for acceptance item 1 only (the human re-run on A). Items 2 and 3 were not reviewed and are unchanged.

Verdict: APPROVE WITH CHANGES. Item 1 as filed was not runnable as written and its order was not the decisive one. The body now has a "Rerun plan" section and item 1 is reworded to it. With the plan the re-run takes about 12 min of the human's time from the first format change (4 Apply clicks; 2 is the minimum that still answers the question) and is decisive for the render path, and for the capture path unless its one run is late and there is no time to repeat it.

Decisions and why:

1. The two pairs test different loops. An output reopen (n) restarts acquisition with I = delta = 0, as a cold start does (SPEC 5.6.3; n's telemetry at H2 shows priming, 0.00, then -1065 ppm). A capture format update (l) resumes in tracking (SPEC 5.6.3; l moves 8.00 ppm per line after H2). So the 66ca91 transient cannot be what delayed n: no tracking state survives the reopen. For n a cold start at 44.1 kHz is the same experiment as the rate change and needs no steady state. For l only a rate change from steady state will do.
2. Order: l first (L1, with a server-only WASAPI pair w for the wake log), then l's cold start (L2), then two n cold starts at 44.1 kHz (n#1 fresh state, n#2 on that state), then the return to 48 kHz with n running (N3, the control), then n's own rate change to 44.1 kHz (N4) and the last return. This differs from the order filed (n, l, control): the run that has no substitute goes first, and the replicate goes last, where it can be dropped.
3. Format changes: 4 planned (48 -> 44.1 -> 48 -> 44.1 -> 48), 2 the minimum. After the first return (H3) the PC is in its original state, so the session can stop at any time from there. If L1 is void or late, the second pair of changes goes to l again instead of N4.
4. Steady state: "no odd wake interval for 150 s" is replaced by "no render-line step in the 150 s before the loss line" (SPEC 5.11 identification on the wake log, plus a delta_ppm range of at most 20 ppm). The first session's 48 kHz log has a 0.6 ms scheduling wake every 15 to 30 s with no phase move; the filed rule would never have been met. A step in a pre-window voids the run, and the next pre-window starts 100 s after the step, so the change comes at least 250 s after it. The agent starts the first pre-window before the human is asked for anything.
5. At 44.1 kHz the wake log cannot show a render-line step: the 1 ms wake about every 1.02 s is the 7.0068 ms period wrapping on 1 ms USB frames (1 ms every 147 periods, 1.03 s), and a 1 ms step is one wrap. Post-windows at 44.1 kHz are therefore judged by telemetry, and a late L1 is repeated if time allows.
6. Lock time: telemetry has no lock flag and nothing logs the lock switch. The plan defines an inferred lock time from delta_ppm (first line from which 20 line-to-line changes are at most 5 ppm), good to about 1 s, and requires the target_ms changes before it to be reported. A lock flag in telemetry would be a code change and belongs to item 3 or a later story, not to this round.
7. Build: `git diff 96eedbd c6bd9dd -- . ':!.skald'` is empty, so the first session's release binary may be reused; the worker checks the same against its HEAD.
8. What confirms or refutes is in the plan's last section. Short form: render path CONFIRMED if every 44.1 kHz acquisition on n alone locks later than 15 s or misses the settle rule while every 48 kHz one meets it; REFUTED if every 44.1 kHz one meets it; capture path REFUTED if L1 meets the settle rule from a clean pre-window, CONFIRMED if it misses it twice.

Not decided here: nothing needs the human before the run except the usual consent (no sound and no calls for about 20 min; the loopback capture of the Mesh Card goes into a WAV file that is deleted at each stop). No code changes; scratch scripts stay out of the repo.

## [opus-worker] 2026-12-14 14:43 UTC · handoff
Hardware report, 20b6ac acceptance item 1: the machine A rerun at 44.1 kHz, following the Gate 1 "Rerun plan".

Machine (hw:* tag):     hw:win-a
OS and build:           Windows 11 Pro 10.0.26300.10253
Audio device:           Speakers (Mesh Card), USB DAC, Windows USB Audio class driver, id {0.0.0.00000000}.{b0a206e8-f418-4f7d-84f3-abaab66b0e92}; the default render endpoint for roles 0/1/2 (A has no capture endpoint)
Audio format:           stored Default Format "32 bit, 48000 Hz (Studio Quality)" (tag 0xFFFE, 32 valid bits), mix 32-bit float 2 ch; IAudioClient3 at the minimum period: 336 frames (7.000 ms) at 48000 Hz, 309 frames (7.007 ms) at 44100 Hz
lanmixer commit:        the release binary of the first session (scratch wt\a-hw, origin/dev 96eedbd). `git diff 96eedbd c6bd9dd -- . ':!.skald'` and `git diff 96eedbd HEAD -- . ':!.skald'` (HEAD 970fab7) are both empty, so this is the code of c6bd9dd.
Commands run:           scratch folder `hw-a-rerun` (beside `hw-a-session`): `session.ps1 -Cmd start|stop -Tag <t> -Pairs <w|l|n> [-StateFrom <t0>]`, `endpoints.ps1 -Cmd defaults|format`, `lanmixer --list-devices`, `analyze.py runs|pre|live`, `wake.py` (SPEC 5.11 identification), `status.sh` (live pre-window check). Pairs on 127.0.0.1: w = WASAPI server on the Mesh Card with the wake log and no client; l = WAV server with a loopback client of the Mesh Card; n = WASAPI server on the Mesh Card with the wake log and a mock client (997 Hz, -120 dBFS, +100 ppm). Every server had a scratch state_dir under hw-a-rerun\run (all 12 "burst memory" lines point there). Processes were started hidden and stopped by pid; the loopback WAVs were deleted at each stop. %LOCALAPPDATA%\lanmixer does not exist, before or after.
Duration:               2026-12-14 13:53:34Z to 14:41:19Z (human steps 14:00 to 14:36)
Human steps (UTC, from the loss lines):
  H1 format read as "32 bit, 48000 Hz (Studio Quality)", the same as format-before.txt
  H2 to 44100 at 14:00:54.127 (w "output device lost")
  H3 to 48000 at 14:24:53.289
  H4 to 44100 at 14:32:25.150
  H5 to 48000 at 14:35:42 (format_update accepted 14:35:42.66)
Four Apply clicks. The human took about 13 min to do H3 (asked 14:11:30).

Order as run. L1 missed the settle rule, so the plan's branch applied: after n#2, H3 and H4 went to pair l (a fresh w2 and l, tag L3) instead of n. So N3 (n's 48 kHz reopen) and N4 were not run. The plan covers n's rate change with n#1 and n#2. The 48 kHz control for n is the baselines b1, b2 and b3. b3 is an extra replicate: b2 had render-line steps during its acquisition.

Definitions: as in the Rerun plan. Settle rule counters are checked from the settle line to the end of the post-window. A counter that moves at the anchor itself, during the re-prime, is listed separately.

Records (times UTC; lock = inferred lock time from first Streaming; settle from the anchor):

| Run | What | Anchor | 1st Str. | Lock | Settle | Rule | ppm +15 s..end | Peak from settled (from +15 s) | target_ms changes before lock | Counters | Pre-window | Void |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| L0 | l cold start, 48 kHz, fresh | 13:53:39.12 admitted | +0.75 s | 9.0 s | +9.7 s up to the step at 13:54:28 (+147.8 s over the whole window) | met up to the step | 7.20..17.82 up to the step | 5.7 ppm up to the step | 1 (+7.7 s 22.85 -> 22.96) | none moved | cold start | no |
| L1 | l, rate change 48 -> 44.1 from steady state | 14:00:54.40 format_update accepted | +0.47 s | n/a (tracking resume) | +22.5 s | NOT MET | -27.76..17.67 (45.4) | 33.9 ppm | none | at the anchor underrun +1, wrong_epoch +8, lost +8, duplicate +2; none from the settle line | CLEAN | no |
| L2 | l cold start, 44.1 kHz, fresh | 14:03:14.83 admitted | +0.70 s | 26.0 s | +26.7 s | NOT MET | -43.13..27.28 (70.4) | 49.5 ppm | 2 (+1.7 s, +5.7 s) | none | cold start | no |
| n#1 | n cold start, 44.1 kHz, fresh | 14:04:40.46 admitted | +0.20 s | 25.0 s | +24.2 s | NOT MET | -285.88..132.10 (418) | 379.6 ppm | 5 (+1.2, +2.2, +8.2, +11.2, +20.2 s; 23.02 -> 25.19) | none | cold start | no |
| n#2 | n cold start, 44.1 kHz, n#1's state (burst memory loaded, entries=1) | 14:06:06.25 admitted | +0.19 s | 25.0 s | +21.2 s | NOT MET | -250.79..123.24 (374) | 344.4 ppm | 5 (+1.2, +2.2, +11.2, +12.2, +16.2 s; 23.31 -> 25.94) | none | cold start | no |
| L3 | l cold start, 44.1 kHz, fresh (second l acquisition at 44.1, run as the branch's base) | 14:08:22.64 admitted | +0.75 s | 26.0 s | +26.7 s | NOT MET | -51.59..11.28 (62.9) | 58.0 ppm | 1 (+7.7 s) | none | cold start | no |
| H3-l | l, rate change 44.1 -> 48, l's 48 kHz control | 14:24:53.55 format_update accepted | +0.83 s | n/a (tracking resume) | +0.8 s up to the step at 14:25:54 (+115.8 s over the whole window) | met up to the step | 8.60..16.42 (7.8) up to the step; -62.68..121.32 over the window | 4.3 ppm up to the step | none | at the re-prime underrun +1 (row 14:24:53.39, between the loss line and the anchor), wrong_epoch +5, lost +5, duplicate +2; none from the settle line | telemetry clean (14:22:23 to 14:24:53: range 6.1 ppm, Streaming, no counter moved; the wake log cannot show a step at 44.1 kHz) | no |
| L1' | l, rate change 48 -> 44.1 from steady state, repeat of L1 (H4) | 14:32:25.42 format_update accepted | +0.96 s | n/a (tracking resume) | +24.0 s | NOT MET | -31.61..16.09 (47.7) | 37.8 ppm | none | at the re-prime underrun +1 (row 14:32:25.39, between the loss line and the anchor), duplicate +2; none from the settle line | CLEAN | no |
| H5-l | l, rate change 44.1 -> 48 | 14:35:42.66 | +0.73 s | n/a | not judged: only 20 s of post-window (the coordinator asked for the stop) | n/a | 6.87..14.31 (from +15 s to +20 s) | n/a | none | at the anchor underrun +1, wrong_epoch +7, lost +7, duplicate +2 | not checked | n/a |
| b1 | n cold start, 48 kHz, fresh | 14:36:13.10 admitted | +0.36 s | 6.0 s | +4.4 s | MET | 83.45..90.61 (7.2) | 4.4 ppm | 1 (+4.4 s) | none | cold start | no |
| b2 | n cold start, 48 kHz, b1's state | 14:37:36.36 admitted | +0.22 s | about 24 to 30 s, inferred from the slew (snap -346.85 -> 24.03 ppm at +24.2 s; from there changes of -13.8, +17.7, +22.2, +8.2, +6.0 and -39.4 ppm/line up to +30.2 s, then 8.0 ppm/line from +31.2 s; the plan's 20-line rule gives 94.0 s) | +93.2 s | NOT MET | -346.85..160.21 (507) | 437.1 ppm | 4 (+1.2, +2.2, +5.2, +11.2 s; 23.35 -> 26.27) | none | cold start | no |
| b3 | n cold start, 48 kHz, b1's state again (extra replicate) | 14:39:55.56 admitted | +0.21 s | 9.0 s | +6.2 s | MET | 82.46..91.31 (8.9) | 5.3 ppm | 2 (+1.2, +4.2 s) | none | cold start | no |

Pre-windows (the 150 s before the loss line):
- L1: 13:58:24.13 to 14:00:54.13. 150 lines, Streaming on all, delta_ppm 7.43..16.76 (9.3 ppm), no counter moved, target_ms 22.96. w wake log: 21426 wakes, median 6.9996 ms, no off-period wake, no wake 0.8 ms off. The last render-line step was 13:54:28.369, 6 min 26 s before H2. CLEAN.
- L1': 14:29:55.15 to 14:32:25.15. delta_ppm 7.92..16.41 (8.5 ppm), Streaming on all, no counter moved. w2 wake log: one pair of off-period wakes at 14:30:55.009/.015 (+1.300 and -1.313 ms, phase move -0.006 ms), so no step by SPEC 5.11; reported, does not void. The live 0.8 ms check counts that pair. The last step ended at 14:26:16.432, 6 min 9 s before H4. CLEAN.

Wake logs (`wake.py`, SPEC 5.11):
- 48 kHz (period 7.000 ms, median interval 6.9991..6.9998 ms):
  - w: one clean step 13:54:28.369 (-1.005 ms interval, phase +0.995 ms), and three no-step pairs of 0.5 ms wakes.
  - w2 after H3: a toggling step from 14:25:54.341 to 14:26:16.432 (103 off-period wakes of about +/-1 ms, phase +0.956 ms), 61 s after H3, and two no-step pairs.
  - b1: none.
  - b2: 11 off-period wakes of about +/-1 ms from 14:37:36.052 to 14:38:16.555. 8 fall inside the acquisition; the first is 0.3 s before "session admitted" (14:37:36.36) and the last two (14:38:08.156, 14:38:16.555) are after the lock. All padding 402 -> 402, net phase move -3.14 ms. Identified as one group; at 3.1 ms it is above the SPEC 5.11 1.5 ms limit.
  - b3: one no-step pair at 14:40:12.
- 44.1 kHz (period 7.0068 ms, median interval 6.9994..6.9998 ms): an off-period wake of about +1.0 ms, padding unchanged, every 1.02 s (median spacing) in every stream: w 219, n#1 83, n#2 135, w2 971 + 191. This is the 309-frame wrap on 1 ms USB frames, as the plan says. As one continuous group it cannot show a step.

Telemetry for the hardware template, over all runs:
  Underruns:            0 in every steady state. +1 at the re-prime of each of l's four rate changes (L1, H3-l, L1', H5; also in the first session). n never moved.
  Overruns:             0
  Re-buffers/re-acq.:   0 / 0
  Restarts:             0
  render_faults:        0
  Target and holds:     target_ms 22.85..26.27; 4 or 5 target changes in each n acquisition, the last at +11 to +20 s
  Trim (ppm):           settled values: n 87.7..93.7 (44.1 kHz 93.6/93.7, 48 kHz 87.7..90.3); l 6.1..12.9
  wrong_epoch per change: 8, 5, 0, 7 (at most 50)

Verdicts by the plan's rules:

* Render acquisition (pair n): MIXED by the letter of the plan.
  - Every 44.1 kHz acquisition was late: n#1 locked 25.0 s after first Streaming, n#2 25.0 s, both missing the settle rule. The two l cold starts at 44.1 kHz (L2 and L3) locked at 26.0 s, against 9.0 s for l's 48 kHz cold start L0.
  - Two of the three 48 kHz cold starts locked well within 15 s and met the rule: b1 6.0 s and b3 9.0 s.
  - One 48 kHz cold start, b2, was late: lock about 24 to 30 s (inferred from the slew), settle +93.2 s. The plan says any late 48 kHz run means the effect is not specific to 44.1 kHz.
  - Reading: b2 is the only 48 kHz acquisition whose wake log has 1 ms render-line steps during the acquisition (8 inside it, 11 in the 40 s group, net -3.1 ms). b1 and b3 have none. Every 44.1 kHz stream has a 1 ms wake jump every 1.02 s. The worker's reading, resting on one 48 kHz run (b2): the late lock follows repeated 1 ms wake jumps during acquisition, not the 44.1 kHz rate. At 44.1 kHz on this DAC those jumps are always present, so there acquisition is always late (about 25 s). At 48 kHz they are occasional (66ca91), so acquisition is late only when steps land in it.
  - Option (a) of the story's decision (a lock-criterion fix) applies to this acquisition path only; the capture rate change is a different mechanism (see the correction note below).
* Capture rate change (pair l): CONFIRMED. L1 missed the settle rule from a clean pre-window (+22.5 s). The repeat at H4, L1', also missed it from a clean pre-window (+24.0 s). The 44.1 -> 48 control (H3-l) settled at +0.8 s and met the rule up to the render-line step 61 s later. In the first session, H3 also met the rule. So the first session's late l and f settle is not explained by the 66ca91 transient alone: 44.1 kHz delays the capture-path settle too. Separately, l's acquisition at 44.1 kHz (L2, L3) locks at 26.0 s, not within 15 s.
* The 66ca91 transient is separated: both rate-change runs had clean pre-windows more than 6 min after the last step, and the cold starts had no earlier state.

(Superseded: a paragraph here said acceptance item 1 was not ticked because N3 was not run. Item 1 was ticked after Gate 2; see the correction note below.)

Notes: an observation, not filed. b2 is a cold start on burst memory (the third load of state-b1-n). Its four target_ms changes up to +11.2 s are like those of n#1 and n#2. Its late lock lines up with the render-line steps, not with the state.

Evidence (scratch, not in the repo; folder `hw-a-rerun\run`):
- analysis-runs.txt (analyze.py runs, every run)
- analysis-runs-upto-step.txt (analyze.py runs --end: L0 up to the 13:54:28 step, H3-l up to the 14:25:54 step)
- analysis-wake.txt (wake.py, every wake log)
- status-L0.txt, status-H4.txt (the live pre-window checks)
- <tag>-<pair>-server.log / -client.log / -wake.csv for tags w, L, L2, n1, n2, w2, L3, b1, b2, b3
- session-log.txt (starts and stops with pids)
- devices/defaults/format-before.txt and -end.txt, format-after-H3.txt

## [opus-worker] 2026-12-14 14:50 UTC · decision
Correction to the hardware report above, after Gate 2 on PR #178 (CHANGES REQUIRED). The measurements stand; the report text was corrected in place where noted. I checked each figure against the logs in hw-a-rerun\run.

1. There are two mechanisms, not one.
   - Acquisition (n#1, n#2, L2, L3): the lock is late, 25.0 to 26.0 s after first Streaming.
   - Capture rate change (L1, L1'): the server resumes in tracking, so no lock is involved. At the 44.1 kHz re-prime the fill lands above the target:
     - L1: fill 23.83 ms against a target of 23.33 ms (+0.50 ms), first row 14:00:54.87.
     - L1': 24.73 ms against 24.10 ms (+0.63 ms), 14:32:26.38.
     - H3-l at 48 kHz: 23.92 ms against 23.88 ms (+0.04 ms).
   - The loop then works the offset off at exactly 8.00 ppm/line:
     - L1: up 6 lines, down 11, up 5, settling at +22.5 s.
     - L1': up 6, down 12, up 5, settling at +24.0 s.
   - Option (a), a fix to the lock criterion, therefore covers only the acquisition path. The capture rate change needs its own look at the re-prime fill offset. The report line "This matches option (a)" is reworded accordingly.
2. b2: the lock is about 24 to 30 s, inferred from the slew.
   - At +24.2 s the trace snaps from -346.85 to 24.03 ppm.
   - Up to +30.2 s it then still moves -13.8, +17.7, +22.2, +8.2, +6.0 and -39.4 ppm per line.
   - From +31.2 s it moves 8.0 ppm per line. Settle is +93.2 s.
   - The 94.0 s in the report was the plan's 20-line rule applied through the tracking slew. Corrected in the table, the verdict list and the 3d1352 pointer.
3. The cause "1 ms wake jumps, not the rate" is the worker's reading. It rests on one 48 kHz run (b2) and is not shown. Marked as such in the report and in the 3d1352 pointer.
4. Smaller fixes, made in place:
   - The off-period pair in the L1' pre-window is +1.300 and -1.313 ms, not +/-0.5 ms. It is still not a step (phase move -0.006 ms).
   - Of b2's 11 off-period wakes, 8 fall inside the acquisition. The first (14:37:36.052) is 0.3 s before "session admitted" (14:37:36.36). The last two (14:38:08.156 and 14:38:16.555) are after the lock.
   - duplicate +2 is added to the H3-l and L1' counter cells.
   - The "up to the step" results for L0 and H3-l (analyze.py runs --end) are now in the evidence file run\analysis-runs-upto-step.txt.
5. Two observations, not filed:
   - Late target rises restart the lock hold. n#1's last target_ms rise is at +20.2 s and it locks at +25.2 s, about 5 s later. n#2 has rises up to +16.2 s and locks at +25.2 s.
   - L2 and L3 have no target_ms change after +5.7 s and +7.7 s, and still lock at +26.7 s. So on that path the criterion itself holds the lock back for about 19 to 21 s.
   - Reviewer's hypothesis, unverified: the residual-variance term σ_r decays about as t^-1.5 while the 1 ms sawtooth keeps σ_e up, so the lock test passes late. A clock-sim case with a 1 ms sawtooth on 1 ms frames would test it.
6. Item 1 is ticked. N3 was superseded by the plan's own branch for an L1 that misses the settle rule: H3 and H4 went to l, and L1 was repeated. The baselines b1 to b3 serve as n's 48 kHz control. Everything else in the item is met, as the report lists.
7. Status: back to ready, assignee removed (owner:human). The user's decision is Q1. 3d1352 and c7b228 stay unchanged in their items and remain blocked by this story.

## [orchestrator] 2026-12-14 14:50 UTC · question
Fix or accept? Fix means two parts: the acquisition lock criterion (needs a clock-sim case with a 1 ms sawtooth on 1 ms frames to find the term first) and the capture re-prime fill offset. Accept means documenting about 25 s to settle at 44.1 kHz on 1 ms-frame USB DACs, and up to about 30 s to lock and about 93 s to settle for a 48 kHz start hit by render-line steps.

## [orchestrator] 2026-12-14 14:59 UTC · decision
Answers Q1 [orchestrator] 2026-12-14 14:50 UTC · Fix or accept? Fix means two parts: the acquisition lock criterion (needs a clock-sim case with a 1 ms sawtooth on 1 ms frames to find the term first) and the capture re-prime fill offset. Accept means documenting about 25 s to settle at 44.1 kHz on 1 ms-frame USB DACs, and up to about 30 s to lock and about 93 s to settle for a 48 kHz start hit by render-line steps.
User decision 2026-12-14: known limit for 0.2.1; both fixes filed for later (d33276, d488bf)

## [orchestrator] 2026-12-14 14:59 UTC · decision
User decision 2026-12-14 (Q1), relayed by the orchestrator: KNOWN LIMIT for 0.2.1. The other choices were "fix before 0.2.1" and "fix capture only". Item 2 is ticked; item 3 is not applicable and ticked.

Fixes filed for later, with no release tag:
- d33276: the acquisition lock criterion under a periodic 1 ms wake.
- d488bf: the capture re-prime fill offset at 44.1 kHz.

SPEC: a PROVISIONAL known-limit paragraph in §5.11, "Slow lock and settle at 44.1 kHz on 1 ms-frame USB DACs", placed after the render-line-step window, where the TH-6 and settle limits are stated. Also an Appendix B.1 row in the style of the 66ca91 render-line-step row.

Release-notes line for 0.2.1, checked against the measurements:
"On USB sound devices that run at 44.1 kHz (seen on the test DAC), a stream takes about 25 seconds to settle after it starts or after the device's sample rate changes, instead of under 15 seconds; sound keeps playing and nothing drops out while it settles. A 48 kHz start that coincides with the device's 1 ms timing steps can likewise take up to about 30 seconds to lock and about 90 seconds to settle. A fix is planned for a later version."

Changes from the proposed line, and the sources:
- "while it settles" is added. Each capture rate change counts 1 underrun at the re-prime itself (L1, H3-l, L1', H5-l; the first session too). That belongs to the device's format change, not to the slow settle: from the settle line on, no counter moved in any run.
- "up to about 30 seconds to lock and about 90 seconds to settle" replaces "about 30 seconds to lock". b2 locked about 24 to 30 s, inferred from the slew, but settled only at +93.2 s. "About 30 s" alone would understate how long it takes to settle. This rests on one run.

Sources for "about 25 seconds":
- 44.1 kHz cold starts: settle +21.2 to +26.7 s, lock 25.0 to 26.0 s (n#1, n#2, L2, L3).
- Capture rate change: settle +22.5 and +24.0 s (L1, L1').
- Render rate change: settle +26.8 s (first session, pair n at H2, 2026-12-13).

## [orchestrator] 2026-12-14 15:04 UTC · decision
Correction to the decision note above (Gate 2 round 2 on PR #178). The earlier release-notes line said "nothing drops out", which overclaimed: each capture rate change itself counts 1 underrun at the re-prime, plus 0 to 8 wrong_epoch/lost and 2 duplicate datagrams (L1, H3-l, L1', H5-l). From the first Streaming line on, no counter moved in any run.

The corrected release-notes line for 0.2.1, in full:

"On USB sound devices that run at 44.1 kHz (seen on the test DAC), a stream takes about 25 seconds to settle after it starts or after the device's sample rate changes, instead of under 15 seconds; apart from the brief break at the rate change itself, sound keeps playing with no further dropouts while it settles. In one test, a 48 kHz start that coincided with the device's 1 ms timing steps took about 30 seconds to lock and about 90 seconds to settle. A fix is planned for a later version."

Also fixed in this round:
- The SPEC 5.11 paragraph and its Appendix B.1 row now name the re-prime counters. They also describe the 44.1 kHz wake pattern as one wake interval about 1 ms longer (8.0 ms) every 1.02 s, and say that the cause is not yet established (d33276, d488bf).
- Character-encoding errors in the correction note (sigma) and in the decision note (section sign) are fixed.

## [orchestrator] 2026-12-14 15:06 UTC · review
Gate 2 (Fable, PR #178): round 1 CHANGES REQUIRED (two mechanisms, b2 lock time, pointer stated as fact, status); round 2 CHANGES REQUIRED (re-prime underrun overclaim, wake wording, item 1 text of 3d1352/c7b228); round 3 APPROVE on 33c1326. Every number re-derived from the raw logs. User decision 2026-12-14: known limit for 0.2.1 (SPEC 5.11 PROVISIONAL paragraph, release-notes line in the 20b6ac correction note); fixes filed as d33276 and d488bf.
