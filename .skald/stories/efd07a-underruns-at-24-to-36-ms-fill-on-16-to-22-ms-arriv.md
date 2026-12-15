---
title: "Underruns at 24 to 36 ms fill on 16 to 22 ms arrival gaps (2026-12-14 C-to-A session)"
status: "done"
rank: 720
tags: ["epic:m2-windows", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-14T20:49:46Z"
updated_at: "2026-12-15T04:23:59Z"
---
## Requirements

Rewritten at Gate 1 (Fable, 2026-12-14). The original report is kept below under "Report (2026-12-14)". This story is the code PR: a deterministic reproduction, the fix and the SPEC text, all done on A with no hardware run. The hardware confirmation on the C to A path is story 71e115 and does not block this PR.

### Finding of Gate 1 (the worker reproduces it first; it is not to be assumed)

`fill_ms` is not the margin before an underrun, and the arrival gap is not what drains the ring.

* `fill_ms` (SPEC §5.6.2, §5.12) is `Ŵ(t) − R`, with `Ŵ` the line through the *earliest* burst points (the write index after a burst). It is the fill just after an on-time burst. Before the next burst the ring holds one burst period `P` less (10 ms here), and less again by that burst's *lateness* against the line.
* The low watermark (§5.5.1) is tested on the raw `W − R`. At `B` = 336, 48 kHz, `W_low` = 466 frames = 9.71 ms.
* So a locked stream underruns when a burst's lateness exceeds the **allowance** `fill_ms − P − W_low`.
* Lateness accumulates over consecutive long intervals: each interval adds `interval − P`. `observed_burst_ms` (§5.6.4, `BurstEstimator` in `crates/lanmixer-dsp/src/clock.rs`) is the largest *single* interval, so it does not see this, and the target does not rise after such an episode. The same episode underruns again each time it recurs.

The three cases, from A's Npcap capture (per-datagram arrival time minus `frame_index / 48000`, detrended, against the typical burst):

| Case | `fill_ms` | Allowance | Largest lateness (intervals) | Verdict |
| :--- | :--- | :--- | :--- | :--- |
| 1, L1 20:28:22 | 35.94 | 35.94 − 10 − 9.71 = 16.2 ms | 20.8 ms (three consecutive intervals of 15.25, 21.13 and 14.37 ms) | **Defect.** `burst_ms` was 21.56 before and after, so the target stayed at 35.94 ms |
| 2, L1 20:25:52 | 23.78 | 23.77 − 19.71 = 4.1 ms | 6.0 ms (intervals of 13.42, 15.61, 15.97 ms, 80 to 90 ms apart) | By design: the first hold of an unseeded session before the lock (§5.6.4 "Behaviour", §5.5.2 pre-lock refill). One underrun, one re-buffer, target raised |
| 3, D0 20:05:38 | 24.40 | 24.38 − 19.71 = 4.7 ms | 12.5 ms (one interval of 22.41 ms) | By design, as case 2 |

Case 1 episode, the test vector of this story. Burst-to-burst arrival intervals at A's NIC from seq 154840 (last datagram of a burst to the first of the next; the 10 datagrams of a burst arrive within 0.02 ms), in ms:

```
15.25, 21.13, 14.37, 1.25, 0.06, 13.34, 4.64, 12.04, 7.87
```

The lateness of these nine bursts is 5.3, 16.4, 20.8, 12.0, 2.1, 5.4, 0.0, 2.1 and 0.0 ms (the running sum of `interval − 10`). The raw fill before the second burst was about 9.5 ms and before the third about 5.1 ms, both below `W_low`.

In both L sessions and D0 (about 20 minutes of audio) this is the only episode whose depth (period plus carried lateness, 30.8 ms) exceeds the session's largest single interval by more than 1 ms (24.87 ms in L1).

### 1. Reproduction (before any change to `src/`)

In `crates/lanmixer-dsp/tests/clock_sim/` (timing model in `sim.rs`, runs and checks beside `holds.rs`):

* Add a scripted *episode* to the client timing model: from the first burst at or after `at_s`, burst `i` of the episode is delivered whole at `intervals[i]` after the last datagram delivered before it. Unlike `sim::Hold`, overdue bursts are not released together at the end; each waits for its own interval. The existing `Hold` and every existing run keep their timing bit for bit (the episode has its own state and draws nothing from an RNG).
* Add the run **"consecutive holds"**: the hold-run model (48 kHz in and out, capture 480 as 10 datagrams of 48 frames, render 336, the §5.11 jitter budget, drift +21 and −21 ppm, unseeded), 300 s, with:
  * one `Hold` of 15.96 ms at t = 30 s (sets the target as in L1, about 35.7 ms);
  * one `Hold` of 21.56 ms at t = 60 s (as in L1: no underrun, no target change);
  * the case 1 episode at t = 90 s, 150 s and 210 s.
* Run it on the unchanged `src/`, seeds 1 to 20 at both drifts (Gate 1 amendment, 2026-12-15). The low watermark is tested only at block starts, every 7 ms at `B` = 336, and the dip below `W_low` lasts at most 4.6 ms, so an episode becomes an underrun only when a block start falls inside the dip (about two in three). The baseline is therefore:
  * at every episode of every run, the ring's lowest raw fill before a late burst arrives (the read position carried forward at the nominal rate from the last block start to the arrival) is below `W_low`;
  * at least half of the 60 episodes at each drift underrun;
  * in every run there is no target change at or after 65 s, and `observed_burst_ms` is 21.56 ms at the end.

  Re-buffers at an episode are reported, not judged: a few seeds re-buffer at 90 s by the existing rules. The run's report prints the per-episode lowest raw fill.
* **If the unchanged code does not meet this baseline, stop.** The finding above is then wrong. Write a `--kind blocker` note with the table and make no estimator change. (Measured by the worker on 2026-12-15: the baseline holds; see the blocker note and the Gate 1 amendment below.)

### 2. Fix: `observed_burst_ms` counts carried lateness

`BurstEstimator` (`crates/lanmixer-dsp/src/clock.rs`), fed from `ArrivalClock::on_post`:

* New state `late_ns`: the lateness of the write index after the last accepted datagram, against the earliest recent arrivals.
* `on_arrival` also takes the audio time the datagram added, `audio_ns = frames_written × 10⁹ / fs_in` (from `Arrival::frames_written` and the clock's `fs_in`).
* For an arrival with a valid interval `iv` that was not idle before:
  * `carry = late_ns − CARRY_DEADBAND_NS`, saturating at 0;
  * the value recorded in the 600 s window is `min(iv + carry, BURST_MAX_NS)` instead of `iv`;
  * the period median keeps the raw `iv` (the `recent` list is unchanged);
  * then `late_ns = min(BURST_MAX_NS, (late_ns + iv) − audio_ns − iv × LATE_LEAK)`, saturating at 0.
* `late_ns = 0` at the first arrival, on `clear`, when the interval is not valid (it spans a `Gap`, `Reset` or stall) and when the record was idle before the arrival.
* `CARRY_DEADBAND_NS` = 2 ms: the minimum head (§5.6.4) already covers lateness of that size, and with it every run whose bursts stay within 2 ms of the line keeps its `observed_burst_ms` exactly. `LATE_LEAK` = 1000 ppm (the DLL rate bound, §5.6.2): a sender clock up to 1000 ppm slow does not accumulate lateness. Both are *provisional* (Appendix B.1).
* Integer arithmetic on fixed-size state. No allocation, lock or blocking call: this runs on the network thread (PLAN §6 item 11).
* Nothing else changes: the window length, the head rule, the target rules, the re-buffer rules, `W_low`, the PI and DLL constants, the burst seed, the burst memory format, the wire protocol and the telemetry fields.

Effect on the episode: the third burst records 14.34 + 14.37 = 28.71 ms (jitter-free arithmetic), `required_frames` becomes 1379 + 466 + 48 = 1893, and with the 10 ms head the target is 2373 frames (49.44 ms). Its allowance, 29.7 ms, covers the 20.8 ms episode. The first episode of a new depth still underruns once (nothing has seen it yet), then re-buffers by the refill rule (§5.5.2); a recurrence is covered, and the burst memory carries the value to the next session.

### 3. SPEC and docs (same PR)

* §5.6.4: the definition of `observed_burst_ms` (largest interval plus carried lateness), the two constants, why (the finding above in two sentences), the unchanged 50 ms bound, the "Behaviour" paragraph (consecutive long intervals) and the note that the period median uses raw intervals.
* §5.6.2 "Fill" and §5.12 `fill_ms`: one sentence each saying it is the fill just after an on-time burst, and that the margin before an underrun is `fill − period − W_low` of lateness. §5.12 `burst_ms`: it includes carried lateness.
* §5.6.2 "Shift": its tolerance uses the new `observed_burst_ms`; say so in the same sentence. No rule change.
* §1.2: "largest arrival interval (the server-side `observed_burst_ms`)" follows the new definition.
* §7 M1 item 5 "Hold runs": the "consecutive holds" run and its asserts. §5.11 TH-16: its 300 s.
* Appendix B.1: rows for `CARRY_DEADBAND_NS` and `LATE_LEAK` with the measured figures.
* `docs/design/clock-asrc.md`: where it describes the burst estimator or the floor.
* A `## Changelog` section in this story (one or two sentences for users).

### Out of scope

* Covering the *first* episode of a new depth (a larger standing head or margin). That is a latency decision for the human; file a story if the data asks for it.
* Any hardware run. Any change on C. The off-grid gaps themselves (6db9dc).
* Telemetry additions.

## Acceptance

- [x] `cargo test -p lanmixer-dsp --test clock_sim holds_consecutive` (new, default set, seed 1, +21 ppm) passes with these asserts, which are the run's checks for every seed and drift: up to t = 65 s at most two underruns and two re-buffers; none from 65 s to 90 s; from 90 s to the end at most two underruns and at most one re-buffer in total, all within 5 s after the start of one episode (the first episode, or a later one while the setpoint is still ramping to the raised target), and no underrun after that re-buffer; `reacquires == 0`; from 95 s `target_frames` constant, `target_ms` within 48.5 to 50.5 ms and `target_capped` false; every block from 95 s Streaming in tracking, except in that one 5 s window; TH-9, TH-11 and TH-12 over the run. If the measured target is outside the band, the note shows the arithmetic and the band is moved, not made wider than 2 ms.
- [x] The handoff note gives the baseline of requirement 1 on the unchanged `src/` over seeds 1 to 20 at both drifts: the lowest raw fill is below `W_low` at 120 of 120 episodes; at least 30 of 60 episodes underrun at each drift; no target change at or after 65 s and `observed_burst_ms` 21.56 ms in 40 of 40 runs. It also quotes the seed 1 tables before and after the fix.
- [x] `full_holds` (`--ignored`, release) includes the new run over seeds 1 to 20 at both drifts and passes; the note gives the count of underruns and re-buffers per run.
- [x] `cargo test -p lanmixer-dsp --test pipeline_sim holds_consecutive_no_output_gap` (new, default set, 997 Hz tone, seed 1, +21 ppm): from t = 95 s no output frame has a concealment gain below 1 and the tone has no run of zeros of 1 ms or more; `render_faults == 0`; TH-14 over the run.
- [x] New unit tests in `crates/lanmixer-dsp/src/clock/tests.rs`, each named in the note: (a) the episode vector after 10 s of on-time 10-datagram bursts gives `observed_ns` between 28.3 and 29.3 ms; (b) on-time bursts (10 × 48 frames every 10 ms, and single 128-frame datagrams) give exactly the largest raw interval; (c) one hold of 23.5 ms released at once (the `sim::Hold` shape) gives exactly 23.5 ms; (d) a sender 900 ppm slow for 600 s of active time gives at most its largest raw interval plus 0.05 ms; (e) an invalid interval, an idle arrival and `clear` each reset the carry; (f) the value never exceeds 50 ms (an episode of ten 30 ms intervals).
- [x] Every existing test passes with no assert changed: `cargo test --workspace`, and the release sets `cargo test --release --locked -p lanmixer-dsp --test clock_sim -- --ignored full_holds` and `--test pipeline_sim -- --ignored --nocapture release_set`. Any printed figure of an existing run that changed is listed in the note with its SPEC line updated; if an existing assert had to change, the story goes back to Gate 1 with a question instead.
- [x] The allocation harness covers the new path: `cargo test -p lanmixer-dsp --test clock_ingest` passes, and the note names the test in it that runs `ArrivalClock::on_post` under `assert_no_alloc` (add the episode to it if none feeds a late burst).
- [x] SPEC §1.2, §5.6.2, §5.6.4, §5.11 (TH-16), §5.12, §7 M1 item 5 and Appendix B.1 and `docs/design/clock-asrc.md` are updated as in requirement 3; the story has a `## Changelog` section.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` are clean.

## Report (2026-12-14)

The original body, kept as evidence. Its premise ("the ring should hold more than the 10 to 12 ms of extra lateness") compares the fill with the gap; the Requirements above give the right comparison.

### Found by

Story 315a83 (2026-12-14 C-to-A session, build `e280ac2`; A server on "Speakers (Mesh Card)", period 336; C client in loopback, 1 ms datagrams sent in bursts of 10 every 10 ms). Logs in the orchestrator scratchpad `c-session\` (`d0\`, `l\`); they are not committed.

### What was seen

Three underruns on A's LAN server. Each came with an arrival gap at A's NIC (Npcap, sequence continuous across the gap, so nothing was lost) much shorter than the fill the server reported. The wake log shows no render stall: no wake of 10.5 ms or more, padding 402 throughout.

1. **L1, 20:28:22 UTC, steady state (2.6 min into a fresh session, after lock):** `underrun` 1 to 2, no re-buffer, at `fill_ms=35.94 target_ms=setpoint_ms=35.94 burst_ms=15.96`, `delta_ppm` -24. A's capture has one gap of 21.1 ms at 20:28:22.310 (seq 154849 to 154850, on the 30 s grid of A's NIC holds). The recorder on A (loopback of the Mesh Card into a WAV) has a **3.69 ms zero run** at that moment, so the underrun was audible output, not just a counter.
2. **L1, 20:25:52, 5 s after admission, during acquisition:** `underrun` and `rebuffers` 0 to 1, with `fill_ms` about 23.8 before, `burst_ms` 11.06 to 15.96 and target 23.77 to 35.94. The largest gaps at A's NIC were 13 to 16 ms (20:25:52.22 to .39); none was 20 ms or more. The recorder WAV has a 17.69 ms zero run there.
3. **D0, 20:05:37.5 to 38.4, 10 s after admission, after the trim had settled (delta_ppm -16 to -24):** `underrun` and `rebuffers` 0 to 1 at `fill_ms` 24.40, `burst_ms` 11.91 to 22.40, target 24.38 to 43.12. Gap at A's NIC: 22.4 ms at 20:05:38.341 (seq 10289 to 10290), off the grid.

With 10-packet bursts every 10 ms, the ring should hold more than the 10 to 12 ms of extra lateness these gaps add when the fill is 24 to 36 ms. So either the fill figure overstates the real margin before a render read, or the server saw a longer gap than the NIC (the "after the filter" class of 315a83). For example, the receive thread or the ring hand-off might be late.

## Changelog

The adaptive buffer now accounts for several late network bursts in a row, not only the single longest gap, so a recurring run of late bursts no longer causes an audible dropout each time. The first such run can still drop out once while the buffer grows (by about 14 ms on a 10 ms sender).

## [opus-worker] 2026-12-14 20:51 UTC
Possibly the same mechanism as observation 1 of 315a83: on 2026-12-06 at 12:50:16 a local loopback run on C (server on 127.0.0.1, WAV backend) logged underrun 1, rebuffers 1 with the target raising 25.94 -> 36.00 ms, lost 0, late 0. No arrival or wake data exist for that run.

## [opus-worker] 2026-12-14 20:59 UTC
Wake-log and telemetry evidence (Gate 2 round 1, PR #179). The exact lines are copied here because the scratch logs can be cleared. C was the sender in all three cases (tag `hw:win-c` added).

**D0, before the underrun of 20:05:38.** `d0\wake.log` (format `t_wake_ns,t_done_ns,padding,frames,timed_out`; UTC computed from the header's `unix_ns` and `monotonic_ns`). It has 14 wake intervals that alternate between 8.0 and 6.0 ms from 20:05:37.199 to 20:05:38.269, with padding 402 and 336 frames throughout. These are the only wakes outside 6.2..7.8 ms during the D0 session (20:05:28 to 20:07:59). Outside the session the log has 10 more: at the open (20:01:52), 7 between 20:04:40 and 20:04:44, and the step at 20:05:09. `identify_steps.py` finds no step in this group: the phase is unchanged, each 8 ms wake is followed by a 6 ms one within 2 to 4 wakes, and no wake is 10.5 ms or longer.

```
# open unix_ns=1797278512413069700 monotonic_ns=239284600 device="Speakers (Mesh Card)" fs=48000 period_frames=336 buffer_frames=738
225025868100,225025891000,402,336,0   # 20:05:37.199 UTC, interval 8.00 ms
225052864100,225052886600,402,336,0   # 20:05:37.226 UTC, interval 6.03 ms
225060862800,225060885400,402,336,0   # 20:05:37.234 UTC, interval 8.00 ms
225094844200,225094866700,402,336,0   # 20:05:37.268 UTC, interval 6.00 ms
225179856400,225179873300,402,336,0   # 20:05:37.353 UTC, interval 7.99 ms
225570844700,225570863400,402,336,0   # 20:05:37.744 UTC, interval 5.99 ms
225585847600,225585868400,402,336,0   # 20:05:37.759 UTC, interval 7.98 ms
225605840000,225605857100,402,336,0   # 20:05:37.779 UTC, interval 6.00 ms
225900850200,225900869000,402,336,0   # 20:05:38.074 UTC, interval 7.97 ms
225934849100,225934871800,402,336,0   # 20:05:38.108 UTC, interval 6.00 ms
225977859500,225977882700,402,336,0   # 20:05:38.151 UTC, interval 8.01 ms
226011859200,226011882300,402,336,0   # 20:05:38.185 UTC, interval 6.01 ms
226068842900,226068860300,402,336,0   # 20:05:38.242 UTC, interval 8.01 ms
226095854400,226095877000,402,336,0   # 20:05:38.269 UTC, interval 6.01 ms
```

D0 telemetry (server, A clock; the tail of each line is cut after `duplicate`):

```
2026-12-14T20:05:37.448150Z ... state=streaming fill_ms=24.40 target_ms=24.38 setpoint_ms=24.38 burst_ms=11.91 target_capped=false delta_ppm=-16.60 underrun=0 rebuffers=0 restarts=0 reacquires=0 pending_overflow=0 render_faults=0 wrong_epoch=0 lost=0 late=0 duplicate=0
2026-12-14T20:05:38.445502Z ... state=streaming fill_ms=43.12 target_ms=43.12 setpoint_ms=43.12 burst_ms=22.40 target_capped=false delta_ppm=-23.73 underrun=1 rebuffers=1 restarts=0 reacquires=0 pending_overflow=0 render_faults=0 wrong_epoch=0 lost=0 late=0 duplicate=0
```

A's NIC (Npcap): `20:05:38.341 gap 22.4 ms seq 10289->10290 (continuous) frames 48`.

**The two L1 cases.** `l\wake-1.log` has **no** wake interval outside 6.5..7.5 ms from 20:25:42 to 20:25:53 or from 20:28:12 to 20:28:23 (checked with the same script; 0 lines). Telemetry:

```
2026-12-14T20:25:51.682490Z ... fill_ms=23.78 target_ms=23.77 setpoint_ms=23.77 burst_ms=11.06 target_capped=false delta_ppm=7.51 underrun=0 rebuffers=0 ...
2026-12-14T20:25:52.683014Z ... fill_ms=35.43 target_ms=35.94 setpoint_ms=35.94 burst_ms=15.96 target_capped=false delta_ppm=-2000.00 underrun=1 rebuffers=1 ...
2026-12-14T20:28:21.682541Z ... fill_ms=35.94 target_ms=35.94 setpoint_ms=35.94 burst_ms=21.56 target_capped=false delta_ppm=-24.13 underrun=1 rebuffers=1 ...
2026-12-14T20:28:22.685326Z ... fill_ms=35.94 target_ms=35.94 setpoint_ms=35.94 burst_ms=21.56 target_capped=false delta_ppm=-24.43 underrun=2 rebuffers=1 ...
```

NIC gaps: `20:25:52.223 13.4 ms seq 4769->4770`, `20:25:52.313 15.6 ms seq 4859->4860`, `20:25:52.393 16.0 ms seq 4939->4940` (all continuous); `20:28:22.310 21.1 ms seq 154849->154850 (continuous)`.

**Correction to the body:** for case 1 (20:28:22), `burst_ms` was **21.56**, not 15.96 (15.96 was its value after the re-buffer of 20:25:52).

## [orchestrator] 2026-12-14 21:01 UTC · decision
The user's decision (2026-12-14, through the orchestrator): this story stays in 0.2.1 (release:0.2.1 kept).

## [orchestrator] 2026-12-14 21:09 UTC · review
Correction (Gate 2 round 2 finding 10, PR #179): the D0 wake log has 8 off-band wakes outside the session, not 10: one at 20:01:52 (open), six from 20:04:40 to 20:04:44, one at 20:05:09 (render line step). The 14 in-session lines are correct.

## [fable] 2026-12-15 03:01 UTC · decision
Gate 1 (Fable): APPROVED for kickoff as rewritten. model:opus (clock and ingest arithmetic). One PR, no hardware.

Verdict on the question "can the cause be found and fixed from A alone": yes. A's Npcap captures of the session (still in the orchestrator scratch, not committed) settle it without C.

1. Cause. `fill_ms` is the fill just after an on-time burst; the margin before the low watermark is `fill − period − W_low` of burst lateness (16.2 ms in case 1, 4.1 and 4.7 ms in cases 2 and 3), not `fill − gap`. In case 1 three consecutive intervals of 15.25, 21.13 and 14.37 ms put a burst 20.8 ms late. `observed_burst_ms` is the largest single interval (21.56 ms then), so the target did not cover it and did not rise after it. Cases 2 and 3 are the specified first hold of an unseeded session (lateness 6.0 and 12.5 ms against 4.1 and 4.7 ms).
2. No evidence of a late receive thread, a ring hand-off delay or a wrong fill figure: `burst_ms` did not move in case 1, so the server saw no interval above 21.56 ms, and the arithmetic from the NIC times alone puts the raw fill at 9.5 and 5.1 ms against `W_low` 9.71 ms. The worker's first step is still the reproduction on unchanged code; if it does not underrun, the story stops with a blocker note.
3. Fix chosen: the estimator records `interval + carried lateness` (dead-band 2 ms, leak 1000 ppm), both provisional. Considered and not taken: (a) the arrival DLL's `Ŵ(t_k) − W` as the depth, because the DLL is unreliable before its first windows and is shifted and re-phased by the timeline rules; (b) no dead-band, because it moves `observed_burst_ms` by the jitter in every existing run and would force a re-measurement of most §7 M1 figures in this PR; (c) a larger standing head, because that is a latency decision (see 5).
4. Scope decisions. The hw:win-a and hw:win-c tags are removed: the PR needs no device, and Gate 2 item 7 must not wait for a C session. Hardware confirmation is 71e115 (blocked by this story). A mock client on A with injected delays was considered for a hardware reproduction on A and rejected: the pipeline simulation runs the same ingest, clock and mixer code deterministically, the cause is in arrival times and not in A's threads, and an injecting sender would be new code with no other use.
5. For the human's information, not a question: this follows the recorded decision "continuity wins over latency by default" (2026-12-06). After such an episode the target on this path is about 49.4 ms for the next 600 s (L1 ran at 35.94 ms; its largest single interval, 24.87 ms, would give 45.6 ms). `server.max_target_ms` still caps it. The first episode of a new depth still underruns once; covering it would need a standing margin and is out of scope.
6. The story's original instruction "do not change the clock loop's tuning without a decision" is kept: no PI, DLL, head, window or watermark value changes.

## [opus-worker] 2026-12-15 03:19 UTC · blocker
Blocker (opus-worker): the literal baseline of acceptance item 2 does not hold, so per requirement 1 and the kickoff instruction I stopped before any `src/` change. The finding itself is confirmed; the miss comes from where the render blocks land, not from the arithmetic. A decision on the baseline criterion is needed (Q below).

What is committed (tests only; `src/` unchanged):
* `crates/lanmixer-dsp/tests/clock_sim/sim.rs`: `sim::Episode` (`Config::episodes`). From the first datagram at or after `at_s` that starts a new burst (0.5 ms after the previous one in the unmodified timing), burst `i` is delivered whole `intervals_ns[i]` after the last datagram delivered before it; afterwards datagrams never arrive before the last delivered one. It has its own state, draws nothing from an RNG and is skipped entirely when `episodes` is empty, so every existing run keeps its timing (all six existing hold tests and `holds_no_output_gap` pass unchanged).
* `holds.rs`: `HoldRun::Consecutive` ("consecutive holds", 300 s, holds of 15.96 ms at 30 s and 21.56 ms at 60 s, the case 1 episode at 90, 150 and 210 s) with the acceptance item 1 asserts (`consecutive_checks`). It is not yet in `HoldRun::ALL` (so `full_holds` is unchanged), and `holds_consecutive` in `main.rs` is `#[ignore]` while blocked; both are one-line changes when the fix lands.
* `pipeline_sim/harness.rs`: the new `Trace::episodes` field only.

Baseline, unchanged `src/`, `holds_consecutive` (seed 1, release):

| drift | underruns (s) | rebuffers (s) | target changes after lock | observed_burst at end | min raw above W_low (ms) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| +21 ppm | 30.01 90.04 210.04 | 30.02 | 30.02 s 23.29 -> 35.94 | 21.560 ms | -4.734 |
| -21 ppm | 30.01 150.04 210.05 | 30.01 | 30.01 s 23.48 -> 35.94 | 21.560 ms | -3.817 |

So seed 1 underruns at two of the three episodes at each drift (no underrun at 150 s at +21 ppm, none at 90 s at -21 ppm). No re-buffer and no target change at any episode.

Why, from seeds 1 to 20 at both drifts (a temporary probe, not committed): per episode, the lowest raw fill at a block start against `W_low`, and the underruns:
* At every episode the ring does fall below `W_low`, by up to the predicted 20.8 - 16.2 = 4.6 ms (the deepest reading is -4.95 ms). The underrun is tested only at block starts (every 7 ms at B = 336), so a block lands inside that last 4.6 ms before the late burst in roughly 4.6/7 of the episodes. Where none does, the lowest block-start reading is +0.0 to +2.5 ms.
* Episodes with an underrun: 40 of 60 at +21 ppm and 42 of 60 at -21 ppm (about 2/3, as the phase argument predicts). Seeds that underrun at all three episodes: 5 of 20 at +21 ppm (8, 9, 10, 11, 20) and 4 of 20 at -21 ppm (8, 12, 17, 19).
* In all 40 runs: `target changes after 65 s` = 0 and `observed_burst` at the end = 21.560 ms. The target never rises after an episode, which is the defect.
* A few episodes also re-buffer (by the existing rules, not by a target change): +21 seeds 4, 17 and 18 and -21 seeds 8 and 19 at 90 s. So "no re-buffer at any episode" does not hold for every seed either.

For information (the fix applied as requirement 2 specifies, then reverted; not committed): `holds_consecutive` seed 1 passes every item 1 assert at both drifts. +21 ppm: underrun and re-buffer at 90.04/90.05 s, target 35.94 -> 49.52 ms, none after, `observed_burst` 29.163 ms. -21 ppm: no underrun at 90 s, target 35.94 -> 49.44 ms at 90.04 s by the ramp (max |delta-d| 61.94 ppm in that ramp; the run has no 16 ppm assert), none after, `observed_burst` 28.821 ms. The six existing hold tests also passed with it. Not run with the fix: the full sets, the unit tests, pipeline_sim, the docs.

Q for Gate 1: which baseline criterion replaces "at least one underrun at each of 90, 150 and 210 s"? Options I can see:
(a) Per episode, the raw fill falls below `W_low` (by the lateness minus the allowance), measured as the ring's minimum just before each late burst arrives rather than at block starts; plus at least one underrun over the three episodes, and no target change at or after 65 s with `observed_burst` 21.56 ms. That is the finding stated without the render-phase sampling.
(b) Keep the wording but run the baseline (item 2 only) on a seed that underruns at all three at +21 ppm (seed 8, 10 or 20); items 1 and 4 keep seed 1.
(c) Make the episode a little deeper so the dip exceeds one render period (7 ms). That moves away from the L1 vector, so I do not recommend it.
I recommend (a), or (b) as the smallest change.

## [opus-worker] 2026-12-15 03:19 UTC · question
Q (from the blocker note above): seed 1 of "consecutive holds" underruns at only two of the three episodes on unchanged src (render-phase sampling of a 4.6 ms dip at B = 336). Which baseline criterion replaces "at least one underrun at each of 90, 150 and 210 s" in requirement 1 and acceptance item 2: (a) per-episode raw fill below W_low plus at least one underrun and no target change after 65 s, (b) the same wording on a seed that underruns at all three (8, 10 or 20 at +21 ppm), or (c) a deeper episode? Worker recommends (a) or (b).

## [fable] 2026-12-15 03:55 UTC · decision
Gate 1 amendment (Fable, 2026-12-15): option (a), over seeds 1 to 20 at both drifts instead of seed 1 alone. The story is unblocked; go on to requirement 2.

1. My criterion "at least one underrun at each episode" was wrong, not the finding. The dip below `W_low` lasts at most 20.8 − 16.2 = 4.6 ms and the watermark is sampled every 7 ms, so about two episodes in three underrun. The worker's 40 of 60 and 42 of 60 match that, and L1 itself was one such sample.
2. New baseline (requirement 1, acceptance item 2): lowest raw fill before a late burst below `W_low` at 120 of 120 episodes; at least 30 of 60 episodes underrun at each drift; no target change at or after 65 s and `observed_burst_ms` 21.56 ms in 40 of 40 runs. The worker's probe already shows the last two; the first needs the ring minimum at the burst's arrival, not the block-start reading, printed by the run's report.
3. Not (b): picking a seed that underruns three times hides the sampling and says less than the aggregate. Not (c): it leaves the L1 vector.
4. "No re-buffer at any episode" is dropped from the baseline; re-buffers there are reported only (seeds +21: 4, 17, 18; −21: 8, 19).
5. Acceptance item 1 is also corrected, because the same sampling applies after the fix. When the first episode does not underrun (seed 1 at −21 ppm), the target still rises at once but the setpoint ramps at 0.05 ms/s, about 270 s for 13.5 ms, so a later episode can underrun once and re-buffer. The asserts now allow at most two underruns and one re-buffer in total from 90 s on, inside one 5 s window after one episode, and none after that re-buffer. The target asserts from 95 s are unchanged. Items 3 and 4 follow item 1 as written; if seed 1 at +21 ppm in `pipeline_sim` shows a gap after 95 s, that is a finding, not a wording problem.
6. The worker's committed test code (`sim::Episode`, `HoldRun::Consecutive`) is accepted as the reproduction; `consecutive_checks` takes the item 1 wording above.

## [fable] 2026-12-15 03:55 UTC · decision
Answers Q1 [opus-worker] 2026-12-15 03:19 UTC · Q (from the blocker note above): seed 1 of "consecutive holds" underruns at only two of the three episodes on unchanged src (render-phase sampling of a 4.6 ms dip at B = 336). Which baseline criterion replaces "at least one underrun at each of 90, 150 and 210 s" in requirement 1 and acceptance item 2: (a) per-episode raw fill below W_low plus at least one underrun and no target change after 65 s, (b) the same wording on a seed that underruns at all three (8, 10 or 20 at +21 ppm), or (c) a deeper episode? Worker recommends (a) or (b).
Option (a), judged over seeds 1 to 20 at both drifts: raw fill below W_low at every episode, at least half of the episodes underrun at each drift, no target change at or after 65 s with observed_burst_ms 21.56 ms. Requirement 1 and acceptance items 1 and 2 are rewritten; see the Gate 1 amendment note. Unblocked: go on to the fix.

## [opus-worker] 2026-12-15 04:09 UTC · handoff
Handoff (opus-worker): requirement 1 (reproduction, amended baseline), requirement 2 (fix) and requirement 3 (SPEC and docs) are done. Acceptance items 1 to 9 are met; numbers below. No hardware run; nothing touched outside the worktree.

Files changed
* `crates/lanmixer-dsp/src/clock.rs`: `BurstEstimator` keeps `late_ns`; `on_arrival(t, idle_before, interval_valid, audio_ns)` records `min(iv + max(0, late − CARRY_DEADBAND_NS), 50 ms)` in the window and the raw `iv` in the period median, then `late = min(50 ms, max(0, late + iv − audio − iv·LATE_LEAK_PPM/10⁶))`; `late = 0` at the first arrival, on `clear`, on an invalid interval and on an idle arrival. New constants `CARRY_DEADBAND_NS` (2 ms) and `LATE_LEAK_PPM` (1000), both provisional; `late_ns()` accessor. `ArrivalClock::on_post` passes `frames_written × 10⁹ / fs_in` (u128, checked division). Integer, fixed-size state; no allocation, lock or blocking call.
* `crates/lanmixer-dsp/src/clock/tests.rs`: the six new unit tests below; the existing `BurstEstimator` tests pass `NO_CARRY` (`u64::MAX` audio, so lateness stays 0 and they record raw intervals as before) as the new fourth argument. No assert changed.
* `tests/clock_sim/sim.rs`: `Episode` (committed earlier) plus `Trace::episode_min_raw`, the per-episode lowest raw fill above `W_low` just before a datagram arrives (read position of the last Streaming block start carried forward at the nominal rate; not from a block that re-buffers). Inert when a run has no episodes.
* `tests/clock_sim/holds.rs`: `HoldRun::Consecutive` in `HoldRun::ALL`; `consecutive_checks` follows the amended item 1 wording; report rows "event window", "episode min raw above W_low", "observed_burst at the end".
* `tests/clock_sim/main.rs`: `holds_consecutive` in the default set (no longer ignored).
* `tests/pipeline_sim/{checks,main,harness}.rs`: `holds_consecutive_no_output_gap`.
* `tests/clock_ingest.rs`: `per_datagram_and_per_block_paths_do_not_allocate` now also feeds a late episode (intervals 15, 21, 14 ms, then the backlog back to back), so `ArrivalClock::on_post` runs the carry path under `assert_no_alloc`.
* `docs/SPEC.md`: §1.2, §5.6.2 (Fill, Shift), §5.6.4 (definition, "Carried lateness" bullet with the two constants and the why, 50 ms bound, raw period median, "Behaviour"), §5.11 TH-16, §5.12 (`fill_ms`, `burst_ms`), §7 M1 item 5 ("consecutive holds", "consecutive no output gap"), Appendix B.1 (two rows). `docs/design/clock-asrc.md`: later-change notes at the burst merge and at §4.8. Story: `## Changelog`.

Item 2, baseline on the unchanged `src/` (seeds 1 to 20, both drifts, release):
* Lowest raw fill before a late burst below `W_low` at 120 of 120 episodes (−4.35 to −10.13 ms; the −8 to −10 ms readings are the five runs that re-buffer at 90 s, where the setpoint was still ramping to 35.94 ms so the fill was lower before the episode).
* Episodes that underran: 40 of 60 at +21 ppm, 42 of 60 at −21 ppm.
* No target change at or after 65 s and `observed_burst_ms` 21.560 ms at the end in 40 of 40 runs.
* Re-buffers at an episode (reported only): +21 ppm seeds 4, 17, 18 and −21 ppm seeds 8, 19, all at 90 s.

Seed 1, unchanged `src/`:
| drift | episode min raw above W_low (ms) | underruns (s) | rebuffers (s) | target changes after lock | observed_burst end |
| :--- | :--- | :--- | :--- | :--- | :--- |
| +21 | −4.626 −4.619 −4.967 | 30.01 90.04 210.04 | 30.02 | 30.02 s 23.29→35.94 | 21.560 ms |
| −21 | −4.502 −4.601 −4.647 | 30.01 150.04 210.05 | 30.01 | 30.01 s 23.48→35.94 | 21.560 ms |

Seed 1, with the fix (`holds_consecutive`, passes):
| drift | episode min raw above W_low (ms) | underruns (s) | rebuffers (s) | target changes after lock | target from 95 s | observed_burst end |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| +21 | −4.626 8.964 8.616 | 30.01 90.04 | 30.02 90.05 | 30.02 s 23.29→35.94; 90.05 s 35.94→49.52 | 49.52 ms | 29.163 ms |
| −21 | −4.502 −1.604 1.353 | 30.01 | 30.01 | 30.01 s 23.48→35.94; 90.04 s 35.94→49.44 | 49.44 ms | 28.821 ms |
At −21 ppm the first episode did not underrun, the target rose at once and the setpoint ramps (max |δ − d| 61.94 ppm in that ramp; the run has no 16 ppm assert); the 150 s episode dipped 1.6 ms below `W_low` but no block start fell in it. Target band check (item 1): 48.5–50.5 ms holds (measured 49.44–49.90 ms over 40 runs), close to the story's 49.44 ms arithmetic, so the band was not moved.

Item 3, `full_holds` (release, seven runs × 20 seeds × 2 drifts): passes. "consecutive holds" underruns/re-buffers over the whole run (including the holds at 30 s and 60 s):
+21 ppm, seeds 1–20: 2/2, 2/2, 2/2, 1/1, 2/2, 2/2, 1/1, 2/2, 3/2, 2/2, 3/2, 1/1, 2/2, 1/1, 2/2, 2/2, 1/1, 1/1, 2/2, 2/2.
−21 ppm, seeds 1–20: 1/1, 1/1, 1/1, 3/2, 1/1, 2/2, 1/1, 1/1, 2/2, 2/2, 3/2, 2/2, 2/2, 2/2, 2/2, 1/1, 2/2, 2/2, 1/1, 3/2.
From 90 s: 9 runs no event; 29 runs one re-buffer (and one underrun, two in 5 runs) at the first episode; 2 runs (+21 ppm seeds 15, 19) at the 150 s episode, while the setpoint was still ramping. `observed_burst_ms` 28.71–29.43 ms; target 49.44–49.90 ms.

Item 4, `holds_consecutive_no_output_gap` (pipeline_sim, seed 1, +21 ppm, debug): passes. Gaps 30.012 s 22.96 ms and 90.044 s 29.96 ms only (none from 95 s); zero runs ≥ 1 ms 30.012 s 19.00 ms and 90.044 s 26.00 ms only; underrun/rebuffers 2/2; render_faults 0; max level step 1 (TH-14). On the unchanged `src/` the same run had gaps at 90.044 s and 210.045 s (3 underruns, 1 re-buffer).

Item 5, unit tests in `src/clock/tests.rs`:
(a) `carried_lateness_records_the_episode_depth`: 28.749584 ms (band 28.3–29.3); the period median stays below 10 ms.
(b) `carried_lateness_leaves_on_time_streams_exact`: 10 × 48 frames every 10 ms and single 128-frame datagrams record exactly their largest raw interval; lateness ends at 0.
(c) `carried_lateness_keeps_a_released_hold_exact`: 23.5 ms exactly.
(d) `carried_lateness_leaks_a_slow_sender`: 900 ppm slow for 600 s of active time, at most the largest raw interval + 0.05 ms.
(e) `carried_lateness_resets`: invalid interval, idle arrival and `clear` each give `late_ns() == 0`; the next interval records raw.
(f) `carried_lateness_is_capped_at_50_ms`: ten 30 ms intervals reach and never exceed 50 ms.

Item 6: `cargo test --workspace` passes (0 failures). Release: `--test clock_sim -- --ignored full_holds` passes; `--test pipeline_sim -- --ignored --nocapture release_set` passes. No existing assert changed. Printed figures compared before/after the fix (sorted table rows, release): `release_set` identical; clock_sim default set and `full_holds` identical except the new run; pipeline_sim default set identical except the new run and the report-only dcf2fb "pre-lock chain: pauses 30-70 ms" printout (its asserted 30-45 ms run is identical). There, seed 1: underrun 27, rebuffers 1, restarts 43 unchanged; "at acq clamp" 7.11 → 7.05 s, "last rise" 15.88 → 23.87 s, "last UR − rise" 13.56 → 5.57 s, "max target" and "target end" 72.71 → 72.96 ms; in its Priming-entry listing the "target 1 s after" column moved by up to 0.25 ms (for example seed 3: 68.10 → 68.35 ms). No SPEC or doc line quotes these figures, so none needed updating.

Item 7: `cargo test -p lanmixer-dsp --test clock_ingest` passes; `per_datagram_and_per_block_paths_do_not_allocate` runs `ArrivalClock::on_post` (through `ArrivalClock::hook`) under `assert_no_alloc` and now includes the late episode.

Item 8: SPEC sections and the design doc as listed above; `## Changelog` added.

Item 9: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` are clean.

Unmet or open: none against the acceptance. For Gate 2's attention: (1) the 5 s event window can fall at a later episode while the setpoint still ramps (2 of 40 runs), as the amendment foresaw; (2) the −21 ppm runs without a re-buffer at 90 s ramp the setpoint at up to about 62 ppm |δ − d|, the existing ramp behaviour, not asserted here.

## [orchestrator] 2026-12-15 04:23 UTC · review
Gate 2 APPROVE (Fable, PR #182, round 1, head a352d67; CI green). Every reset path checked; full_holds rows of the six existing runs and the pipeline_sim release_set are identical to origin/dev; baseline figures reproduced; 12 of 14 mutations caught; RT path allocation-free. The setpoint ramp at about 62 ppm is the existing 0.05 ms/s ramp signature, not a pitch problem. Non-blocking findings filed as 766004.
