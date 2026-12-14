---
title: "Lock/settle later than 15 s after a rate change to 44.1 kHz on the Mesh Card (A)"
status: "in_progress"
rank: 10
tags: ["epic:m2-windows", "hw:win-a", "owner:human", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-13T21:37:42Z"
updated_at: "2026-12-14T02:19:19Z"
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

- [ ] Rerun on A at 44.1 kHz by the rerun plan above (human session, 2 to 4 Default Format changes; build of origin/dev c6bd9dd's code). Not void, each from a clean state as the plan defines it: L1 (pair l with the wake-log server w, rate change to 44.1 kHz from 150 s of steady state) and n#2 (pair n alone, cold start at 44.1 kHz), and N3 (n alone, reopen at 48 kHz). Run, or recorded as dropped for time with the reason: L2, n#1, N4 (pair n alone, rate change to 44.1 kHz from 150 s of steady state) and the 48 kHz baselines. A hardware report note on this story has one row per run (first Streaming, inferred lock time, settle time, `delta_ppm` range, `target_ms` changes, counters, wake-log pattern, pre-window clean or void) and the verdict for each path by the plan's rules: render acquisition CONFIRMED, REFUTED or MIXED; capture rate change CONFIRMED, REFUTED or one run only. A run with a render-line step in its pre-window is void and repeated, not judged. At the end the stored Default Format, the six default-endpoint lines and the device list equal the files saved before H1, and no `lanmixer` process is left.
- [ ] Decision recorded by the user: a fix (item 3) or the slower settle accepted as a known limit in the 0.2.1 release notes (and a SPEC 5.11/6.1 note)
- [ ] If fixed: the lock time (TH-6) at a 7.007 ms period with a periodic 1 ms step is within 15 s. This needs a clock-sim regression case for that period on 1 ms frames, and the 44.1 kHz settle check passing on A.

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
