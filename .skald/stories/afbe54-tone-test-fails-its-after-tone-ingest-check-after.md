---
title: "Tone test fails its after-tone ingest check after a 0.6 s render stall under all-core load"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T12:34:29Z"
updated_at: "2026-12-07T18:44:06Z"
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

- [ ] `ingest_verdict` (or the name chosen) is a pure function in `common/mod.rs` with the rule of R1 in its doc comment; `tone_session` uses it for the after-tone sample; no bound or constant of the existing evidence rules changed
- [ ] `ingest_overrun_needs_a_stall` passes with every row of R2 (StallOverrun needs evidence; Fail without it and for each inconsistent pattern; Clean for all 0)
- [ ] The injected 1500 ms test of R3 passes: `overrun > 0`, `lost == overrun`, `timeline_reset >= 1`, other counters 0, evidence names the WAV driver's file write, the session is a miss with cause overrun, protocol and shutdown checks pass; the 300 ms variant has all counters 0; each within 30 s on idle A; counters, telemetry line and WAV gaps in the handoff
- [ ] `raw_socket_session_writes_the_tone_to_the_wav` has one retry in all (gate or overrun, with evidence); a second miss, or an overrun without evidence, fails; the RETRY, OVERRUN and panic texts name the cause and the evidence; doc comments updated
- [ ] Idle on A: 20 runs of the `server_runtime` binary, 0 failures, no OVERRUN line from the tone test
- [ ] Loaded on A (32 busy loops, exclusive slot): 60 runs of the `server_runtime` binary; no after-tone ingest failure without evidence; every RETRY and OVERRUN line and every failure listed in the handoff; other failures filed as stories
- [ ] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc` with `-D warnings`, `cargo test --workspace` pass on A; CI green (the new tests run on all CI OSes without load)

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
