---
title: "Telemetry: count stall-initiated timeline restarts (uncounted breaks)"
status: "done"
rank: 220
tags: ["epic:m1-foundation", "lane:a-load", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-02T20:47:56Z"
updated_at: "2026-12-07T15:11:00Z"
---
## Requirements

Found in 0e1b25 (Gate 2 evidence for PR #76): some audible breaks appear in no telemetry counter. Rewritten at Gate 1 (2026-12-07) against `dev` after v0.2.0; the story is still open (nothing on `dev` counts these breaks; `crates/lanmixer/tests/skeleton.rs` line 593 still says so).

### Mechanism (read from the code at Gate 1; the worker confirms it with tests 1 and 2 below)

* `SlotIngest::poll` (`crates/lanmixer-dsp/src/ingest.rs`) sets `new_timeline` when no datagram was accepted for 50 ms. The next accepted datagram takes `Action::Start { forced: false }`: it pushes a `Reset` and counts nothing (`timeline_reset` counts only `forced` starts). `RESET_STREAM`, an epoch change, a `late_run` resync and a `restart_request` take the same uncounted path.
* On the render side (`PlcCore::apply_event`, `crates/lanmixer-dsp/src/plc.rs`; SPEC 5.5.3) a same-generation `Reset` that reaches a stream in **Streaming** plays to `at`, fades out and goes to Priming: at least 10 ms of silence, with no `underrun` and no `rebuffers` count. This is the uncounted break.
* If the buffer drained first, the stream is already in Concealing (or Stalled) when the `Reset` arrives: `underrun` counted the break, and the `Reset` adds no second one. So the uncounted case needs audio still in the ring when the restart arrives: a fill above the gap (a target above 50 ms), or a host stall that freezes the render thread together with the sender (the 0e1b25 runs: clients and server in one process).
* The network loop (`crates/lanmixer/src/server/runtime/net.rs`) handles one datagram before each poll pass, so a stall of the network thread alone, with datagrams queued in the socket, starts no timeline.

### Change

Add one per-session render counter, `restarts`: the number of same-generation `Reset`s that took effect while the stream was in Streaming (the timeline ended under an audible stream). It includes a `Reset` with `at <= R` (SPEC 5.5.3 "Late events"), one applied while a low-watermark fade is latched but the state is still Streaming, and the `Reset` that ends a final segment after a re-buffer (also when the segment ends in its entry block). It excludes a `Reset` applied in Priming, Concealing, Stalled or Idle, a foreign-generation `Reset`, and every `EndOfStream`.

With it, every loss of an audible stream inside a session is counted once on the render thread: `underrun` (entry into Concealing), `rebuffers` (re-buffer) or `restarts` (timeline end in Streaming). The states exclude each other, so no break has two of these counts. `timeline_reset` stays what it is, an ingest count of a cause; a forced start that reaches a Streaming slot counts `timeline_reset` and `restarts`, one each, and the SPEC says so.

1. `crates/lanmixer-dsp/src/plc.rs`: `BlockPlan` gets `restarted: bool`, set by the block in which such a `Reset` takes effect (at most once per block). No behaviour change: no state, fade, discard or cause changes.
2. `crates/lanmixer-dsp/src/render.rs`: `SlotRenderer` keeps `restarts: u64` (wrapping, next to `underrun` and `rebuffers`), and `SlotTelemetry` gets `restarts`.
3. `crates/lanmixer-dsp/src/telemetry.rs`: `RENDER_COUNTERS` 5 to 6, with `restarts` as the last counter word (after `render_faults`); encode, decode, the publisher's per-generation baseline, `RenderSample::restarts`, the module doc table. The cell stays within its 128-byte alignment unit (13 words of 8 bytes); assert it if no assertion exists.
4. `crates/lanmixer/src/server/telemetry.rs`: the 1 Hz summary prints `restarts=N` directly after `rebuffers=N`.
5. Test consumers in `crates/lanmixer/tests/`: `common/parts.rs` (the render counter list), `server_runtime.rs` (the tone test's break count `underrun + rebuffers` becomes `underrun + rebuffers + restarts`), `skeleton.rs` (the gate's zero-delta list gets `restarts`; the doc comment at line 593 is corrected; the meter condition stays). Change only these lines there: 495628 (draft PR #128) edits the same three files.
6. SPEC: 5.12 (the counter list, and one sentence that the three render counts are exclusive and how `timeline_reset` relates), 5.5.3 (`Reset` in Streaming, "Late events" and the final segment: counts `restarts`), 5.3.4 "Output" (a restart that arrives while audio is still buffered is counted as `restarts`), the TH-14 or 5.11 text only if it lists the counters by name. `docs/hw-report-template.md` line 21 gets `restarts`.
7. Add a `## Changelog` section to this story (the summary line has a new field).

Real-time rules: the counter is a plain `u64` on the render thread, published with the existing cell write; no allocation, lock or new atomic.

Not in scope: any change to concealment, ingest or stall behaviour; an ingest-side cause counter; a `locked` flag (5fdf58 item 2); the M5 control API.

Nearby open stories: 495628 (PR #128: `runtime.rs`, `runtime/net.rs`, tests `common/mod.rs`, `server_runtime.rs`, `skeleton.rs`): no blocker, merge `dev` before the PR if #128 lands first. 498115 (wake-thread counters in `Waker`/`NetStats`): global network counters, a different part; if it adds text to SPEC 5.12 the two edits are in different paragraphs. 5fdf58 (tone test nits) and 0ceaa0 (re-buffer path removal) touch the same tests; no dependency.

Machines: A only. Tests 1 to 9 are deterministic and need no quiet machine; acceptance item 6 is timing-sensitive and runs on A when no other timing batch runs (`lane:a-load`). No C step and no human step.

## Acceptance

- [x] Mechanism confirmed or corrected in the handoff note, with the evidence of tests 1 and 2: `crates/lanmixer-dsp/tests/render_scenarios.rs` `sender_gap_with_audio_left_counts_one_restart` (a sender gap of 50 to 100 ms that fires the 50 ms rule while the ring still holds audio, by a fill above the gap or by no render block during the gap: `(underrun, rebuffers, restarts) == (0, 0, 1)`, `timeline_reset == 0`, a Streaming to Priming block with cause `Reset`, and at least 10 ms of level 0) and `sender_gap_after_drain_counts_one_underrun` (60 ms gap at the normal fill, and a 200 ms gap that passes through Stalled: `(1, 0, 0)` each)
- [x] No double count, same file: `reset_stream_in_streaming_counts_one_restart` (`RESET_STREAM`: `(0, 0, 1)`, `timeline_reset == 0`); `forced_timeline_start_in_streaming_counts_restart_and_timeline_reset` (`restarts == 1` and `timeline_reset == 1`, `underrun == 0`); `session_start_eos_and_new_session_count_no_restart` (first prime, EOS then a new timeline from Idle, a new session: `restarts == 0`); `final_segment_reset_counts_rebuffer_and_restart` (`rebuffers == 1`, `restarts == 1`); the existing re-buffer and underrun tests there assert `restarts == 0`
- [x] `plc.rs` unit tests: `restarted` is set in exactly one block per such `Reset`, and never for a `Reset` applied in Priming, Concealing, Stalled or Idle, a foreign-generation `Reset` or an `EndOfStream`; every existing plan assertion passes unchanged
- [x] Telemetry: `crates/lanmixer-dsp/src/telemetry/tests.rs` round-trips `restarts`, and it counts from 0 for a new generation (baseline test); `tests/telemetry_stress.rs` passes; the summary test in `crates/lanmixer/src/server/telemetry.rs` expects `rebuffers=9 restarts=N reacquires=10`
- [x] SPEC 5.12, 5.5.3 and 5.3.4 updated as in Requirements item 6; `docs/hw-report-template.md` has the field; the story has a `## Changelog` section
- [x] On A with no other timing batch running: `cargo test --release -p lanmixer --test server_runtime` and `--test skeleton` pass 5 of 5 quiet runs each, and the tone test under the 7 s stall pattern of 0e1b25 is run 8 times; the handoff lists per run the gaps in the WAV and `underrun`, `rebuffers`, `restarts`, and states whether any gap is still uncounted (if one is, stop and report the run instead of widening a limit)
- [x] Mutants, each killed by a named test: `restarted` never set; set for a `Reset` applied in Concealing; `restarts` not baselined per generation; `restarts` missing from the summary line
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and the no-alloc tests (`no_alloc_smoke`, the `net.rs` `handler_and_poll_do_not_allocate`) green; CI green on the PR

## Changelog

The server's 1 Hz telemetry summary has a new per-client field, `restarts`: the number of times the stream's timeline was restarted while audio was still playing (for example after a sender or host stall of 50 ms or more with audio still buffered). Together with `underrun` and `rebuffers`, every audible break in a session is now counted exactly once.

## [fable] 2026-12-07 10:50 UTC · decision
Gate 1 (Fable, 2026-12-07): APPROVE with a rewritten body. Checked against `dev` at 8277d17 plus PRs #115 to #129, by reading code only (machine A is reserved; nothing was built or run).

Not stale: `IngestCounters` and the render cell have no count for a timeline end under an audible stream, and `tests/skeleton.rs` still documents the hole.

Decisions:
1. The counter is on the render thread, not the network thread, and is named `restarts`: same-generation `Reset`s that take effect in Streaming. Reason: the story asks that a break is counted exactly once whichever path it takes. An ingest count of "50 ms rule fired, then a timeline started" would count the common sender gap twice (the buffer drains first, so `underrun` already has it) and would miss the same break when `RESET_STREAM`, an epoch change, a late-run resync or a `restart_request` starts the timeline. On the render side the three exits from an audible stream (Concealing, re-buffer, timeline end) exclude each other.
2. The title's "stall-initiated" is therefore one cause among several; the title is kept for traceability.
3. `timeline_reset` is unchanged and can accompany a `restarts` count (cause on ingest, break on render); the SPEC states it.
4. The final segment after a re-buffer counts `rebuffers` and then `restarts`: two dips, two counts.
5. No split: one PR (dsp counter, telemetry word, summary, SPEC, tests). An ingest-side cause counter is out of scope and not filed; file it only if the runs of acceptance item 6 show a need.
6. No blocker set. 495628 (PR #128) edits the same three test files in other places; the worker keeps its edits there to the named lines and merges `dev` first if #128 has landed. 498115, 5fdf58 and 0ceaa0 are near but independent.
7. Tagged `lane:a-load`: acceptance item 6 is timing-sensitive on A. Moved to `ready`; a worker starts when A is free.

Read from the code, not measured: the mechanism section of the body. The worker's tests 1 and 2 confirm or correct it; the 0e1b25 figure (two uncounted silences of about 16 ms) is from that story's saved run.

## [opus-worker] 2026-12-07 14:35 UTC
Progress (opus-worker, 2026-12-07): code, SPEC, docs and deterministic tests done; acceptance items 1-5 and 7 met. Item 6 (loaded/quiet release batches on A) waits for machine A; item 8 needs CI on the PR (fmt, clippy -D warnings, doc -D warnings and `cargo test --workspace` are green locally, including no_alloc_smoke, net.rs handler_and_poll_do_not_allocate and telemetry_stress).

Mechanism: confirmed as written at Gate 1, with one correction (below).
* `sender_gap_with_audio_left_counts_one_restart`: a host freeze of 60, 70 and 100 ms (no render block, no datagram, then the network poll pass before the next datagram) and a 60 ms sender gap at a 100 ms target. Each gives (underrun, rebuffers, restarts) = (0, 0, 1), timeline_reset 0, one Streaming -> Priming block with cause Reset (non-new-session rebind), the only block whose restarts count changed, then level 0 until the Priming exit: 636 frames (13.3 ms) at 60 and 70 ms, 4956 frames at 100 ms, 3744 frames at the 100 ms target.
* `sender_gap_after_drain_counts_one_underrun`: 60 ms and 200 ms (passes through Stalled) sender gaps at the default fill: (1, 0, 0) each; the Reset is applied in Concealing or Stalled.
* Correction: the Requirements' case "a Reset applied while a low-watermark fade is latched but the state is still Streaming" cannot happen. A latched watermark fade always ends in Concealing (`finish_fade`, Pending::Conceal), and only a Front fade applies the event. The Reset then counts nothing more if `at <= R + debt` (`reset_during_a_latched_watermark_fade_counts_the_underrun_only`: underrun 1, restarts 0). If `at > R + debt`, check 1 resumes a final segment and the Reset ends it in Streaming: underrun then restarts, two dips (`resumed_final_segment_reset_counts_underrun_and_restart`).

Implementation: `PlcCore::apply_event` sets `BlockPlan::restarted` when a Reset of the bound generation is applied while the state is Streaming (reachable only from `finish_fade`). The renderer counts it in a plain u64 next to underrun and rebuffers. The render telemetry cell now has 6 counters (restarts last); it is still 128 bytes (asserted). The 1 Hz summary prints restarts after rebuffers.

Mutants (each killed): restarted never set (plc same_generation_reset_in_streaming_sets_restarted_in_one_block; render_scenarios sender_gap_with_audio_left_counts_one_restart); set in Concealing (plc restarted_only_for_a_same_generation_reset_in_streaming; render_scenarios sender_gap_after_drain_counts_one_underrun); restarts not baselined (telemetry counters_are_per_session_across_two_generations); missing from the summary (server telemetry formats_every_name_and_skips_free_slots).

Side observation, not changed: in render_scenarios the release block of `new_session` can count an underrun (ingest drops the old session's datagrams while the renderer fades out); no restart is counted there.

## [opus-worker] 2026-12-07 14:44 UTC · handoff
Handoff (opus-worker, 2026-12-07). Branch feature/2161ad/restart-counter, code commit 2209bf9 (the earlier progress note has the mechanism evidence, implementation summary and mutants). Acceptance items 1 to 7 met. Item 8 is met locally; CI is pending on the PR, which has not been pushed.

Files changed: crates/lanmixer-dsp/src/{plc.rs, render.rs, telemetry.rs, telemetry/tests.rs}, crates/lanmixer-dsp/tests/render_scenarios.rs, crates/lanmixer/src/server/telemetry.rs, crates/lanmixer/tests/{common/parts.rs, server_runtime.rs, skeleton.rs}, docs/SPEC.md (5.3.4 Output, 5.5.3, 5.6.2 device reopen sentence, 5.12), docs/hw-report-template.md, this story (Changelog).

Tests added: plc.rs, 5 table tests plus a `restarted` invariant in the seeded TH-14 property test; render_scenarios.rs, 6 scenarios plus `restarts == 0` in the existing underrun and re-buffer tests; telemetry tests, the counter word layout plus `restarts` in the round-trip, baseline and seqlock stress tests; the summary test expects `rebuffers=9 restarts=13 reacquires=10`.

Local checks: fmt, clippy -D warnings, doc -D warnings and `cargo test --workspace` are green (41 test binaries, 0 failed; includes no_alloc_smoke, net.rs handler_and_poll_do_not_allocate and telemetry_stress).

Item 6, run on A with nothing else running (coordinator confirmed):
* Quiet: `cargo test --release -p lanmixer --test server_runtime` passed 5 of 5 (12 to 19 s; the tone test's STALLS line showed 0 stalls, 0 gaps and 0 breaks each time). `--test skeleton` passed 5 of 5 (13 passed, 4 ignored, 11 s each).
* Stall pattern: I wrote an injector in the scratchpad, not in the repo (`stallgen`, Rust). It starts the release `server_runtime` test exe (`raw_socket_session_writes_the_tone_to_the_wav --exact --nocapture`) with process affinity 0xF (CPUs 0 to 3). Every 7 s it runs 4 busy threads of its own process, each pinned to one of those CPUs at THREAD_PRIORITY_TIME_CRITICAL, for a random 30 to 70 ms. It changes no machine settings and no priority of any other process. Check: the test's own 2 ms monitor saw each injected stall at the 7 s spacing, at the target length within 2 ms or slightly under it (for example targets 31/69/34/52/61 ms gave monitor overshoots 30/67/32/51/60 ms in run 1). The only other overshoot in all 8 runs was one of 14 ms (run 1).
* 8 of 8 runs passed, with no retry. The counters below are the final ones and include the one underrun for the tone's end; breaks in the tone = underrun + rebuffers + restarts - 1.

| Run | Injected stalls (ms, every 7 s) | Gaps in WAV (ms) | underrun, rebuffers, restarts | Breaks in tone | Uncounted gap |
| --- | --- | --- | --- | --- | --- |
| 1 | 31, 69, 34, 52, 61 | 20, 50, 10 | 3, 0, 1 | 3 | none |
| 2 | 34, 69, 52, 67 | 20, 30 | 3, 0, 0 | 2 | none |
| 3 | 57, 46, 56 | 60, 60 | 3, 1, 0 | 3 | none |
| 4 | 60 (70 after the tone) | 50 | 2, 0, 0 | 1 | none |
| 5 | 42, 38, 52, 49 | 30, 20, 30 | 3, 0, 1 | 3 | none |
| 6 | 45, 64, 52 | 40, 40 | 2, 0, 1 | 2 | none |
| 7 | 68, 49, 51 | 60, 60 | 3, 1, 0 | 3 | none |
| 8 | 41, 61, 67, 47, 65, 68 | 30, 40, 20, 10 | 4, 0, 1 | 4 | none |

No gap is uncounted: in every run, the number of gaps is at most the number of counted breaks. Runs 3 and 7 have one more break than gaps, because a re-buffer from Concealing follows an underrun inside the same silence (two counts, one gap; that is the existing re-buffer path, story 0ceaa0). `restarts` counted 4 breaks, in runs 1, 5, 6 and 8. Before this story those 4 would have been gaps with no count, the 0e1b25 signature.

Unmet: CI on the PR (item 8). No human step is needed. Discovered, not filed (minor): in render_scenarios, the release block of `new_session` can count an underrun on the old session.

## [fable] 2026-12-07 14:52 UTC · review
Gate 2 round 1 (Fable, fresh reviewer), PR #131 at c6032ef: CHANGES REQUIRED.

1. BLOCKING: one silence counts both `underrun` and `restarts`. In Concealing (underrun counted), a same-generation `Reset` with `at <= R + debt` arriving in the same block as enough new-timeline audio to cover the debt: `conceal_checks` check 1 (`plc.rs` ~818) enters Streaming (`Resumed`) with 0 rendered frames, then `finish_fade` (`plc.rs` ~1063) applies the Reset with `state == Streaming` and sets `restarted` (`apply_event`, `plc.rs` ~896). Reproduced with a scratch scenario: `Rig::new(default)`, `run_ms(1500)`, `stall_ms(ms)`, `run_ms(700)` gives `(1, 0, 1)` with one silence for holds 45 to 60 ms at the default target (45 to 70 ms at 30 ms, 45 to 80 ms at 40 ms); the counting block is `before=Concealing, after=Priming, cause=Reset, render_frames=0`. Missed because the TH-14 property invariant (`plc.rs` ~3257) accepts it, the tone test only checks gaps <= breaks, and the A runs freeze sender and renderer together. Fix: in the `Pending::Front` branch of `finish_fade`, set `restarted` only if `plan.before == Streaming || plan.render_frames > 0` (or equivalent); tighten the property invariant; add a `render_scenarios` test (`stall_ms(55)` at the default target gives `(1, 0, 0)`) and a `plc.rs` table case; correct SPEC 5.12 "Breaks" and 5.5.3.
2. NON-BLOCKING: SPEC 5.12 "Breaks" omits the resumed final segment from Concealing (`at > R + debt`: underrun then restarts) as a two-count case, and should name the designed uncounted exits (device reopen 5.6.2, `EndOfStream`, release).
3. NON-BLOCKING: the worker's correction to the Requirements (a latched low-watermark fade always ends in Concealing) is right.
4. NON-BLOCKING: `server_runtime.rs` tone test prints "N underruns" for what is now underrun + rebuffers + restarts - 1; rename to "breaks".

Fine: real-time safety (plain `u64` with `wrapping_add`, one `bool` in `BlockPlan`), cell layout (104 of 128 bytes, asserted), no Streaming exit uncounted, named tests assert what the items say, fmt/clippy clean, `cargo test -p lanmixer-dsp` green, scope. The stall injector matches the 0e1b25 pattern and the handoff table matches the 8 logs; it is a whole-process freeze so it cannot show finding 1. The `new_session` release-block underrun is real behaviour within the old session's fade-out; no story needed.

## [opus-worker] 2026-12-07 15:02 UTC · handoff
Handoff, Gate 2 round 1 fixes (opus-worker, 2026-12-07), on top of 11dde44.

Finding 1 (blocking), fixed in plc.rs `finish_fade`: the `Pending::Front` branch sets `restarted` only for a same-generation Reset and only if `plan.before == Streaming || plan.render_frames > 0`. `apply_event` no longer sets it. A Streaming entered from Concealing in the same block whose Reset fade ends at frame 0 now counts no restart; that silence is the `underrun`. The state machine is unchanged. The TH-14 property invariant now reads `restarted == (before == Streaming || render_frames > 0) && rebind of the same generation` (was `|| refill_history`). The run also asserts that the seeded runs reach this case, through a new coverage count (7 cases over the 4 seeds).

New tests:
* plc.rs `resume_that_ends_at_frame_0_counts_no_restart`: Concealing, Reset at `at <= R + debt` together with 10000 frames; the block resumes (refill_history), renders 0 frames, applies the Reset; no restart, one underrun.
* render_scenarios `late_burst_with_a_reset_below_the_debt_counts_one_underrun`: `stall_ms(55)` at the default target gives (1, 0, 0) with one silence, and the counting block is the resume-at-frame-0 path (before=Concealing, refill_history, render_frames 0). Sweep of holds 30 to 90 ms in 5 ms steps at the default target and at 30 and 40 ms (39 runs): restarts 0 in every run, one silence and one underrun each. The holds of 30 and 35 ms give (1, 1, 0) at all three targets: the existing re-buffer from Concealing, one silence with two counts.

Finding 2: SPEC 5.12 "Breaks" is rewritten. It defines `restarts` with the played-something condition. It lists the counts by silence: one silence and one count; one silence and two counts (underrun, then a re-buffer from Concealing); two dips and two counts (the final segment after a re-buffer: rebuffers then restarts; a final segment resumed from Concealing: underrun then restarts). It names the designed exits that count nothing: device reopen, EndOfStream and release (a release fade can still count an underrun in the old session). SPEC 5.5.3 ("if in Streaming" and "Late events") states the exception.

Finding 4: the tone test labels are "breaks" now: the STALLS line (`ToneCounts::breaks`, and its unit test), the gap-count and phase-step messages, the `tone:` line and two doc comments.

Checks: fmt, clippy -D warnings, doc -D warnings and `cargo test --workspace` are green (41 test binaries, 0 failed). Mutants re-run, all 5 killed: the new one ("restarted set for a resume that ends at frame 0") is killed by the plc table test, the render_scenarios sweep and the TH-14 property test. The 4 earlier mutants were retargeted to the new code site and are still killed by the same named tests.

Stall-injector batch: not re-run; the fix cannot change its counts. The fix only removes a restart that shares one silence with an underrun, so such a run would have shown more counted breaks than gaps. The 4 runs with a restart (1, 5, 6, 8) had exactly as many breaks as gaps (3/3, 3/3, 2/2, 4/4), so none of their restarts was that case. The only runs with breaks > gaps (3 and 7) have no restart; their extra count is a re-buffer. The quiet release runs had no breaks.

Unmet: CI on the PR (item 8).

## [fable] 2026-12-07 15:08 UTC · review
Gate 2 round 2 (Fable), PR #131 at 0b60cbf: APPROVE, conditional on CI green.

Finding 1 fixed: `restarted` set only in `finish_fade`'s `Pending::Front` branch for a same-generation Reset with `plan.before == Streaming || plan.render_frames > 0` (`render_frames` is assigned before `finish_fade`); the set in `apply_event` removed; no state, fade or discard change. Property invariant uses `render_frames > 0` and asserts the frame-0 resume case is reached. `resume_that_ends_at_frame_0_counts_no_restart` asserts the exact path; `late_burst_with_a_reset_below_the_debt_counts_one_underrun` gives (1, 0, 0) at 55 ms and the 39-run sweep (reviewer re-ran it) has `restarts == 0` and one silence with one underrun throughout; 30 and 35 ms holds give (1, 1, 0) via the existing 0ceaa0 path, which the SPEC now lists.
Finding 2 fixed: SPEC 5.12 "Breaks" and 5.5.3 match the code. Finding 4 fixed.

Stall-injector batch needs no re-run: in runs 1, 5, 6 and 8 the 1 Hz telemetry shows each `restarts` increment at a stall where `underrun` did not change (28 s, 21 s, 14 s, 35 s), so all four were restarts with audio buffered, which the fix does not touch.

Local: fmt and clippy clean; `cargo test -p lanmixer-dsp` green; `stalls_line` passes.

Non-blocking: the sweep leaves `rebuffers` unconstrained; tighten when 0ceaa0 removes the underrun-then-re-buffer path.

## [orchestrator] 2026-12-07 15:10 UTC
CI run 47849272587 on 0b60cbf: all 10 checks green, ci-ok success.
