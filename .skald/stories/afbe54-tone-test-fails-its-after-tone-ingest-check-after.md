---
title: "Tone test fails its after-tone ingest check after a 0.6 s render stall under all-core load"
status: "done"
rank: 250
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T12:34:29Z"
updated_at: "2026-12-07T20:11:41Z"
---
## Requirements

Rewritten at Gate 1 (2026-12-07, against `dev` at 8277d17). Test code only: `crates/lanmixer/tests/server_runtime.rs` and `crates/lanmixer/tests/common/mod.rs`. Nothing under `crates/*/src` changes, no SPEC change (the evidence rules live in the test docs), no existing bound or constant changes (`STALL`, `SENDER_STALL`, `DRIVER_STALL`, `GATE_PAIRS`, `GATE_DEADLINE`, `tone_gap_limit`, `stall_events`, the shutdown limits).

### The failure (as found, and what the log shows)

495628's loaded batch 1 on A (Windows 11, 32 logical CPUs, 32 busy loops, debug, `cargo test --locked --no-fail-fast -p lanmixer --test server_runtime` at 7d614aa), run 27 of 150, the only failure: `raw_socket_session_writes_the_tone_to_the_wav` panicked at `server_runtime.rs:762` (the sample read after the tone): "ingest counters IngestCounters { wrong_epoch: 0, lost: 249, late: 0, duplicate: 0, timeline_reset: 1, overrun: 249, event_overflow: 0 }, expected all 0". Same attempt: WAV driver worst wake-up overshoot 27.6 ms (ending 18.2 s in), longest render callback 615.1 ms (ending 19.0 s in), longest file write 14.3 ms; worst monitor overshoot 241.98 ms; worst sender pause 62.14 ms; telemetry underrun=18, rebuffers=0, target_ms 41.83 before and 67.19 after (burst_ms 18.10 to 43.46), one sample with `fill_ms=n/a`.

Gate 1 read the log of that run (session scratchpad, `495628-runs/b1/run27.log`; it may be gone later, so the figures are here):

* The slot ring holds 57,600 frames (SPEC §5.3.1), 1.2 s at 48 kHz. With about 42 ms in it, a datagram is dropped for `overrun` (SPEC §5.5.2 step 6) only once the render side is about 1.16 s behind the sender, and 249 dropped 1 ms datagrams put it about 1.4 s behind. The one 615 ms render callback does not explain that by itself; the story's first text ("the ring overran after 0.6 s") was wrong about the ring.
* The test's own threads show a host-wide episode from 17.7 s to 19.4 s into the attempt: the tone sender has 44 pauses of 20 ms or more in it, 1354 ms in total (it ran about once per 33 ms for 1.3 s), and the 2 ms monitor has 16 overshoots of 20 ms or more, 674 ms in total (worst 242 ms at 18.1 s). Outside the episode the run has one monitor overshoot of 20 ms and one sender pause of 21 ms in 50 s.
* `lost` = `overrun` = 249 and `timeline_reset` = 1 are what SPEC §5.5.2 steps 5 and 6 give for one streak of datagrams dropped for space: the next accepted datagram shows the gap, starts a timeline and adds the streak to `lost`. `late`, `duplicate`, `wrong_epoch` and `event_overflow` are 0: loopback lost and reordered nothing.

So this is a consequence of a host stall that the test measured, not a loopback loss and not a server defect that the record shows (decision D1 below). The after-tone check has no evidence rule; the gate and the gap checks have (stories 9e8f77, e00bda, 326842).

### R1. The rule: an overrun with a measured stall ends the attempt as a miss (one retry in all)

A pure function in `common/mod.rs` beside `host_stall_or_sender`, with a doc comment that states the rule and why (the figures above), e.g. `ingest_verdict(counters, evidence: Option<&str>) -> IngestVerdict`:

* **Clean**: all counters 0.
* **StallOverrun**: `overrun > 0`, `lost == overrun`, `timeline_reset <= overrun`, `wrong_epoch == late == duplicate == event_overflow == 0`, and `evidence` is `Some`. The evidence is exactly what a missed gate uses today: `host_stall_or_sender(monitor worst, Some(sender worst), driver, start_ns)` (a monitor overshoot of `STALL`, a sender pause of `SENDER_STALL`, or a WAV driver sleep overrun or file write of `DRIVER_STALL` or more; never the render callback).
* **Fail** (with a message that names the counters and the part of the rule that failed): everything else. In particular any `lost` or `timeline_reset` without `overrun`, `lost != overrun`, any `late`, `duplicate`, `wrong_epoch` or `event_overflow`, and an overrun pattern without evidence (the message then carries `evidence_bounds(true)`).

`lost == overrun` keeps the old claim "loopback loses and reorders nothing" in the stalled case: every datagram counted lost is one the server dropped for space. A streak still running when the tone ends gives `lost < overrun` and fails: the conservative side; say so in the doc.

In `tone_session`, the sample read after the tone uses the verdict in place of "all 0" (in the `until_parts` closure and in the `assert_eq!` after it):

* Clean: as today.
* Fail: panic as today, with the verdict's message.
* StallOverrun: the checks that do not depend on the audio still run and must pass (slot Active, `pending_overflow` and `render_faults` 0, `malformed` and `unknown_session` 0, the client goodbye, the slot reuse, `stop_server` with its shutdown bound, the goodbye at shutdown). The WAV checks (span, gap length, gap count, phase steps, the steady part) are skipped for this attempt: the tone has a hole of `overrun` ms that the gap rules do not model. The attempt then returns a miss (`ToneMiss` with a cause: gate or overrun, the counters, and the evidence), and writes one uncaptured line for the log, e.g. `OVERRUN <name>: overrun N, lost N, timeline_reset K; <evidence>; monitor n >= 20ms sum X ms, sender n >= 20ms sum Y ms` (the sums and counts of the overshoots and pauses of `STALL` or more, from `Overshoots::count_sum`), so later work on the evidence has the episode's size.

`raw_socket_session_writes_the_tone_to_the_wav` keeps **one** retry for the whole test: a miss of either cause with evidence allows one more attempt on a fresh server; that attempt must pass every check (a second miss of either cause fails, and so does a miss without evidence, which for an overrun is already a Fail). The RETRY line and the panic messages name the cause. Update the doc comments of the test, of `tone_session` and of `ToneMiss` ("No other check is retried" becomes the two causes; what is skipped on an overrun attempt and why).

### R2. Unit test of the rule (no server)

`ingest_overrun_needs_a_stall` in `server_runtime.rs`, beside `tone_gap_limit_needs_a_stall`:

* the counters of run 27 (lost 249, timeline_reset 1, overrun 249) with evidence: StallOverrun; without evidence: Fail, and the message contains the bounds text;
* all 0: Clean, with and without evidence;
* with evidence, each of these is Fail: lost 250 / overrun 249; lost 248 / overrun 249; lost 1, overrun 0; timeline_reset 1, overrun 0; overrun 249, lost 249 with `late` 1, with `duplicate` 1, with `wrong_epoch` 1, with `event_overflow` 1; timeline_reset 250 with overrun 249.

### R3. A deterministic overrun, by fault injection (no load needed)

`inject_wav_sink_stall` (`lanmixer_audio::mock`, story 8e80f2; used by `skeleton.rs`) blocks the WAV driver once after a file write and records it as the driver's `output` delay. A new test in `server_runtime.rs`, e.g. `an_injected_render_stall_overruns_the_ring_and_is_a_miss`, runs one tone session on a fresh server (reuse the pieces of `tone_session`; a parameter or a smaller helper, the worker's choice), waits for the first Streaming sample, injects a stall, and does not use the 90 s gate: it waits (limit 15 s) for the telemetry sample that shows the outcome with the slot Streaming and a fill again, ends the tone, reads the after-tone sample and applies R1.

* Stall 1500 ms (more than the 1.2 s ring less the fill): `overrun > 0`, `lost == overrun`, `timeline_reset >= 1`, the other four 0; the driver's record gives evidence that names the file write; the verdict is StallOverrun and the session returns a miss with cause overrun; the protocol and shutdown checks of R1 pass. Print the counters, the telemetry line and what the WAV shows (gaps in ms), and put them in the handoff.
* Stall 300 ms (well inside the ring): all ingest counters 0 (Clean). This pins "a stall shorter than the ring does not overrun".

Each of the two must finish within 30 s on idle A. If the 1500 ms run does not show `lost == overrun` and `timeline_reset <= overrun`, stop and write a `--kind blocker` note with the counters: the rule's shape is then wrong and is not to be loosened without a decision.

### R4. Runs on A (agent-run, no human step, no machine C)

* Idle: 20 runs of `cargo test --locked -p lanmixer --test server_runtime` (whole binary): 0 failures, no `OVERRUN` line and no RETRY for an overrun from the tone test.
* Loaded (the method of e00bda and 495628: 32 busy loops, debug, `--locked`; exclusive `lane:a-load` slot from the orchestrator; check before and after that no other cargo, rustc or test process runs and that no busy loop is left): 60 runs of the whole `server_runtime` binary. Report per run pass or fail, every `RETRY` and `OVERRUN` line, and the count of attempts with and without evidence. Required: no failure at the after-tone ingest check without printed evidence text in the message. The event was 1 in 150, so the batch is a regression check, not a reproduction; R3 is the reproduction. A failure of another check is recorded and filed, not fixed here.

### Out of scope (recorded)

* The WAV checks after an overrun (what a hole of `overrun` ms and the timeline reset look like in the gap rules) are not modelled; R3 records what the WAV shows.
* The driver's record keeps only the worst delay per kind, so it cannot show a lag that builds up over several callbacks; the render callback stays "never evidence".
* Shutdown under load (495628, 11a734) and the idle-loop period (498115).

## Acceptance

- [x] `ingest_verdict` (or the name chosen) is a pure function in `common/mod.rs` with the rule of R1 in its doc comment; `tone_session` uses it for the after-tone sample; no bound or constant of the existing evidence rules changed
- [x] `ingest_overrun_needs_a_stall` passes with every row of R2 (StallOverrun needs evidence; Fail without it and for each inconsistent pattern; Clean for all 0)
- [x] The injected 1500 ms test of R3 passes: `overrun > 0`, `lost == overrun`, `timeline_reset >= 1`, other counters 0, evidence names the WAV driver's file write, the session is a miss with cause overrun, protocol and shutdown checks pass; the 300 ms variant has all counters 0; each within 30 s on idle A; counters, telemetry line and WAV gaps in the handoff
- [x] `raw_socket_session_writes_the_tone_to_the_wav` has one retry in all (gate or overrun, with evidence); a second miss, or an overrun without evidence, fails; the RETRY, OVERRUN and panic texts name the cause and the evidence; doc comments updated
- [x] Idle on A: 20 runs of the `server_runtime` binary, 0 failures, no OVERRUN line from the tone test
- [x] Loaded on A (32 busy loops, exclusive slot): 60 runs of the `server_runtime` binary; no after-tone ingest failure without evidence; every RETRY and OVERRUN line and every failure listed in the handoff; other failures filed as stories
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A; CI green (the new tests run on all CI OSes without load)

## [fable] 2026-12-07 16:17 UTC · decision
Gate 1 verdict: APPROVE as a test-rule fix, no split, no product story (checked against `dev` at 8277d17: `tests/server_runtime.rs`, `tests/common/mod.rs`, `lanmixer-audio` `mock/engine.rs` and `mock.rs`, `lanmixer-dsp` `ingest.rs` and `ringbuf.rs`, SPEC §5.3.1 and §5.5.2, and the log of the failing run; no code run, machine A was in an exclusive timing batch). Opus and `lane:a-load` stay.

Decisions:
* D1, test rule and not a product issue. The failing run's own test threads measured a host-wide episode of 1.7 s (sender: 44 pauses of 20 ms or more, 1354 ms in total; monitor: 16 overshoots of 20 ms or more, 674 ms, worst 242 ms), and the counters are exactly what SPEC §5.5.2 gives for one streak of datagrams dropped for space (`lost == overrun`, one `timeline_reset`, nothing late, duplicated or reordered). The render path is the only server code in the 615 ms callback; `render_host.rs` has no lock or blocking call in it (only a `try_recv`), and a callback that long in a window where a test thread at the same priority ran once per 33 ms is preemption. Nothing in the record points at a server defect, so no investigation story is filed.
* D2, correction of the story's premise: the slot ring is 1.2 s at 48 kHz, not about 0.6 s. An overrun needs the render side about 1.16 s behind, and 249 drops about 1.4 s. No single record of the run is that long (callback 615 ms, monitor 242 ms, sender 62 ms): the lag built up over the episode. So the rule proposed in the story ("a stall at least as long as the ring's capacity in the monitor or the driver record") would not have excused this run, and a rule on summed overshoots would be fitted to one observation.
* D3, the rule: retry, not excuse. An overrun pattern with the evidence that a missed gate already accepts (`host_stall_or_sender`, unchanged bounds) ends the attempt as a miss, and the test's single retry must then pass every check on a fresh server. Every passing run therefore still contains one attempt with all ingest counters 0, an unloaded host has no evidence and fails as today, and no new threshold is invented. The evidence is weaker than the lag an overrun needs (20 ms against about 1.1 s); that is accepted because it only buys a second attempt, exactly as for the gate, and the OVERRUN line prints the episode's sums so the evidence can be tightened later with data.
* D4, the pattern is checked, not only the evidence: `lost == overrun`, `timeline_reset <= overrun`, the other four 0. A loss without an overrun, a reorder or a duplicate fails even with a stall.
* D5, the WAV checks are skipped on an overrun attempt (the gap rules do not model the hole); the protocol and shutdown checks still run. The retry attempt runs everything.
* D6, reproduction by `inject_wav_sink_stall` (1500 ms overruns, 300 ms does not), so the path is tested on every CI OS without load; the loaded batch on A (60 runs, about 1 h in the exclusive slot) is a regression check only, because the event was 1 in 150.
* D7: test code only, no SPEC change, finishable on A alone this week; machine C is not needed.

No question for the human.

## [opus-worker] 2026-12-07 19:53 UTC · handoff
Handoff (opus-worker). Branch feature/afbe54/tone-ingest-stall; code in 7f02a84. Test code only (`crates/lanmixer/tests/common/mod.rs`, `crates/lanmixer/tests/server_runtime.rs`). No change under `crates/*/src`, no SPEC change, and no existing bound or constant changed.

## What changed
* `common::ingest_verdict(&IngestCounters, Option<&str>) -> IngestVerdict {Clean, StallOverrun, Fail(msg)}` is a pure function. Its doc comment gives the R1 rule, the ring arithmetic and the run-27 figures, and says that a streak still running when the tone ends (`lost < overrun`) fails, which is the conservative side. A Fail message names the counters and the part of the rule that failed; an overrun without evidence carries `evidence_bounds(true)`.
* `tone_session(name, Drive)` applies the verdict to the sample read after the tone, in the `until_parts` closure and after it. The evidence is `host_stall_or_sender(monitor worst, Some(sender worst), driver, start_ns)`, the same as for a missed gate.
* On StallOverrun the attempt still checks: slot Active, `pending_overflow` and `render_faults` 0, `malformed` and `unknown_session` 0, the client goodbye, the slot reuse, `stop_server` with its bound, and the goodbye at shutdown. It skips the WAV checks (it prints the gaps and the STALLS line first), writes an uncaptured `OVERRUN <name>: overrun N, lost N, timeline_reset K; <evidence>; monitor n >= 20ms sum X ms, sender n >= 20ms sum Y ms; tone ... gaps (ms) [...]` line, and returns `ToneMiss{cause: Overrun(counters)}`.
* `MissCause {Gate, Overrun(Box<IngestCounters>)}`. The counters are boxed because clippy's `result_large_err` rejects the larger `Err`. `ToneMiss::cause_text` names the cause in the RETRY line and the panic texts.
* `raw_socket_session_writes_the_tone_to_the_wav` keeps one retry in all, for either cause with evidence. A second miss of either cause fails, and so does a miss without evidence (for an overrun, the verdict already fails it). Doc comments of the test, `tone_session` and `ToneMiss` are updated.
* `Drive::Inject(dur)` with `inject_and_wait`: wait for the first Streaming sample, call `inject_wav_sink_stall`, then wait (limit 15 s) for a sample taken at least the stall plus 500 ms after the injection that shows slot 0 streaming with a fill; print it as an uncaptured `INJECT` line; end the tone. This mode has no gate and no steady part. A Clean injected attempt still runs the WAV whole-run checks.
* New tests: `ingest_overrun_needs_a_stall` (every row of R2), `an_injected_render_stall_overruns_the_ring_and_is_a_miss` (1500 ms) and `an_injected_render_stall_inside_the_ring_does_not_overrun` (300 ms).

## R3, idle A (repro.sh: each injection test run alone, 3 times)
* 1500 ms: rc 0 in 3 of 3, 5.64 to 5.65 s per cargo invocation (5.36 s inside the test). Counters: overrun 313, 311, 312 with lost equal to overrun each time, timeline_reset 1, wrong_epoch, late, duplicate and event_overflow 0. Evidence: "render-side stall: a WAV driver file write took 1500.2 ms ending 2.6 s in". Monitor and sender had nothing of 20 ms or more. Telemetry line (run 1): `state=streaming fill_ms=23.77 target_ms=23.75 burst_ms=4.84 delta_ppm=21.93 underrun=0 rebuffers=0 restarts=1 reacquires=0 pending_overflow=0 render_faults=0 wrong_epoch=0 lost=313 late=0 duplicate=0 timeline_reset=1 overrun=313 event_overflow=0`. The WAV shows one gap of 500 to 510 ms (STALLS: 0 stall events, 1 gap, 1 break; the break is `restarts=1`). Tone: 3999 ms sent, 3480 ms loud, span 3980 ms. The lost tone (about 310 ms) is shorter than the gap, so about 200 ms of the gap is the timeline reset's re-prime and fade, not lost audio.
* 300 ms: rc 0 in 3 of 3, 3.61 to 3.66 s (3.35 s inside the test). All ingest counters 0, no gaps, 0 breaks; the WAV driver's worst write was 300.1 to 300.4 ms; the WAV whole-run checks passed.
* Across the 20 idle runs below (the whole binary, with other tests alongside), the 1500 ms test always showed overrun 310 to 313 with lost equal to overrun and timeline_reset 1, and gaps of 500 or 510 ms.

## R4 idle: 20 runs of the `server_runtime` binary on A
20 of 20 pass (rc 0), 13 to 16 s each. No RETRY. Each run has exactly one OVERRUN line, from `inject_1500`, and none from the tone test. No busy loops (unloaded).

## R4 loaded: 60 runs, 32 busy loops (100 % CPU), exclusive slot, commit 7f02a84
* Before: no cargo, rustc, test or stallgen process, and no busy loop. After: "busy loops left after stop: 0", and I checked again.
* 59 of 60 runs pass. The tone test passed in all 60, with 0 RETRY lines and 0 OVERRUN lines from it, so no attempt needed evidence (0 attempts with evidence, 0 without).
* All 60 OVERRUN lines come from `inject_1500`. Under load: overrun 306 to 333 with lost equal to overrun, timeline_reset 1; WAV gaps 700 to 820 ms plus some 10 to 20 ms gaps; the sender saw pauses of 20 ms or more in 3 of 60 runs (sums 29, 42 and 251 ms). `inject_300` was clean in 60 of 60. The two injection tests took 3.7 to 7.0 s each under load.
* No after-tone ingest failure of any kind.
* Run 31 failed 9 other tests in one host episode:
  * 8 shutdown-bound failures, each shutdown 1.50 to 2.51 s with the time in `device stop` (1.48 to 2.49 s); the monitor had no credited stall over 20.3 ms. This is the open problem of story 11a734 (WAV sink stop), already filed, so I did not file it again.
  * `a_session_survives_device_loss_and_reopen`: "not Streaming again after 5.0 s". This is new, filed as **3148b6**.
  * In the same run the tone test passed, with a 333.5 ms WAV write in its record.
  * Log: session scratchpad `afbe54-runs/loaded/run31.log`.

## 11a734 run 189 (the 90 ms gap)
My rule does not cover it. It failed the gap limit (90 ms against 80 ms); its ingest counters were 0 and it had no evidence (monitor worst 16.3 ms, sender worst 17.8 ms). Filed as **5286d5**.

## Checks
On A: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` and `cargo test --workspace` (the two injection tests skipped in that run, then run in the batches above) all pass.

## Unmet
* Acceptance item 7: CI has not run (not pushed), so item 7 stays open.
* The 30 s budget for each injection test is measured (5.7 s and 3.7 s on idle A), not asserted, to keep CI from flaking.

## [fable] 2026-12-07 20:02 UTC · review
Gate 2 (Fable), PR #135 at 6c533cb: APPROVE, no blocking findings, conditional on CI.

Checked: test-only diff (two test files and story files); no bound, constant, RT code or `unsafe` changed. `ingest_verdict` matches R1; `tone_session` applies the same `host_stall_or_sender` evidence as a missed gate; the overrun path still runs the slot, render, protocol, goodbye, reuse and shutdown checks and skips only the WAV checks; one retry in all; R2 rows all present; R3 asserts as stated. The injected stall is per device, so it cannot stall other tests' sinks. Local run: the three new tests pass (1500 ms: overrun 312, lost 312, timeline_reset 1, gap [500], 5.36 s; 300 ms clean, 3.36 s). Every figure in the story matches the repro, idle and loaded logs (loaded 59/60 rc 0, 0 RETRY, 60 OVERRUN lines all from inject_1500, overrun 306-333 with lost equal; run 31 as described).

Non-blocking findings, and what was done:
1. Docs still said "missed gate only" for the WAV driver evidence (server_runtime.rs module doc and `tone_session` doc; common/mod.rs `evidence_bounds` and `STALL`). Fixed by the orchestrator: "a miss (a missed gate or an ingest overrun)".
2. The 300 ms test could pass if the stall were never applied. Fixed by the orchestrator: `inject_and_wait` now asserts that the WAV driver record has a file write of at least the injected stall (the three new tests pass with it).
3. The "idle" batch began with the host at 29 % CPU (`idle/summary.txt`); the 20/20 result stands, since extra load only makes it harder.
4. `OVERRUN inject_1500` lines now appear in every run. Fixed by the orchestrator: CONTRIBUTING.md says that line is expected and an `OVERRUN tone` line means a host stall cost an attempt.
5. R3's 30 s budget is measured (5.4 s and 3.4 s; at most 7.0 s loaded), not asserted, to avoid CI flakes. Accepted.
6. Run 31's eight slow device stops coincided with a live injected 1.5 s stall in another test. The per-device mechanism and the tone test's own un-injected 333.5 ms write point to a host file-I/O episode, but one run cannot exclude a link through the catch-up of about 150 back-to-back writes after the stall. Noted on be2d1b.

## [orchestrator] 2026-12-07 20:11 UTC · review
CI at b98e118 (run 47906648153): green on Ubuntu and Windows, all jobs. No `SHUTDOWN SLOW`, `SHUTDOWN ALLOWANCE` or `OVERRUN tone` lines; the only RETRY lines are the expected ones of `two_clients_retry_after_a_render_stall` (one per OS).
