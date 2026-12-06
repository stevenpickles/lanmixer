---
title: "Flaky skeleton test: ingest part missing at first streaming sample (stopped_clients_free_their_slots)"
status: "done"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
assignee: "opus-worker"
released: "0.2.0"
created_at: "2026-12-04T15:03:28Z"
updated_at: "2026-12-06T18:28:00Z"
---
## Requirements

`stopped_clients_free_their_slots` (`crates/lanmixer/tests/skeleton.rs`, about line 836) failed once on windows-latest in PR #84 (a README-only change; run 47358129202, 2026-12-04):

```
assertion `left == right` failed: cycle 3: ingest counters
  left: None
  right: Some(IngestCounters { wrong_epoch: 0, lost: 0, ... })
```

The cycle loop waits until slot 0 is Active and its render part reports Streaming, collecting the first `render` and `ingest` parts it sees. In cycle 3 no telemetry sample up to and including the first Streaming one carried an ingest part for the new generation. The render part (host thread) and the ingest part (network thread) are published independently, so a sample can show the new generation streaming before the network thread's ingest part for it is published. This is most likely a race in the test, not in the product. It did not occur in the 60 previous CI runs, and a rerun passed.

Find the cause and fix it: either the test keeps sampling until both parts are present (bounded by `ACTIVE_WITHIN`), or, if the ingest part can legitimately be missing for a whole streaming sample, document that in SPEC §5.12 and the telemetry docs.

## Acceptance

Root cause
- [x] Handoff states the root cause with evidence, not inference: a stress test in `crates/lanmixer-dsp` (one writer thread publishing an ingest cell in the runtime's pattern: bursts of 10 writes every 10 ms plus a write every 5 ms, same generation throughout; one reader thread) counts `None` reads per million in debug and in release on Windows, before the fix. Same generation means a `None` can only be retry exhaustion. Report both rates and whether they explain 2 CI failures in about 60 debug runs (PR #84 run 47358129202 and the v0.1.0 Release run 47362377971, both `skeleton.rs:836`, cycle 3, `ingest=n/a` on a steady Streaming sample)
- [x] Handoff says whether the 1 Hz sampler and the client's 10 ms block timer are phase-correlated on Windows (the read landing inside a datagram burst), and rules out a tag mismatch: in every reproduced failure the next sample of the same generation has the ingest part
- [x] Reproduce before fixing: at the pre-fix commit, run the debug loop below until it fails or 100 runs pass; report the count. If it does not reproduce, say so and rely on the stress test above

Product (telemetry reader bound)
- [x] `SEQLOCK_RETRIES` (`crates/lanmixer-dsp/src/clock.rs`) and `ClockShared::read_dll` are unchanged (SPEC §5.6.2: one attempt plus four retries on the render thread)
- [x] `SeqCell::read` (`crates/lanmixer-dsp/src/telemetry.rs`) uses its own constant (for example `TELEMETRY_READ_RETRIES`), chosen from the stress measurement so that the debug-build absent rate with the writer running is below 1 in 10^6 reads; spin only, bounded, no sleep, no lock, no allocation. Handoff confirms the only callers of the telemetry cell readers are on the control thread (`ControlSlots::telemetry`); if any real-time caller exists, stop and raise a question
- [x] Docs follow: module docs of `telemetry.rs`, `slot.rs` (the "Orderings" paragraph naming `SEQLOCK_RETRIES`), the `summary_line` doc in `crates/lanmixer/src/server/telemetry.rs` (`n/a` also means the retries ran out), and SPEC §5.12 "Tags and absent parts" (the telemetry reader's bound is separate from the §5.6.2 clock reader's; an absent part remains legal)
- [x] `telemetry/tests.rs`: the stuck-writer test and `a_write_during_a_read_forces_a_retry` use the new constant and still prove that a reader never returns a mixed set and gives up after exactly 1 + bound attempts

Tests: no test may fail because one sample lacks a part (SPEC §5.12 allows it)
- [x] `skeleton.rs` `stopped_clients_free_their_slots`: B's start (`b_start.ingest.expect`, about line 806), each cycle's first reading (lines 814-836) and B's end (`b_end.ingest`, about line 850) each keep sampling, bounded by `ACTIVE_WITHIN`, until a sample of the expected generation has both parts, then apply the unchanged checks (render counters all 0, ingest == `IngestCounters::default()`, B's ingest equal at start and end, generations distinct, no drops). A wrong value in any sample still fails at once; only absence is waited out
- [x] `skeleton.rs` two-client check (about lines 566-575, "the render part is missing"): an absent render part after one was seen is not a failure by itself. Replace with: every Active slot published a render part, and no slot has an absent render or ingest part in two consecutive samples of one generation
- [x] `skeleton.rs` gate (`unclean_slot`, "no render part" / "no ingest part") and `Samples::streaming`: absence may delay but must not fail. Handoff gives the worst-case cost of one absent sample (gate: up to 13 s against `GATE_DEADLINE` 120 s; `client_reconnects_after_a_server_restart_on_the_same_port`: 1 s against `RECONNECT_WITHIN` 8 s) and the measured margin; if the reconnect margin is under 2 s, the 8 s check must not depend on a single 1 Hz telemetry sample (use the client's own stats, or a non-telemetry signal)
- [x] `server_runtime.rs` (about lines 460-467: `slot.render.expect("a render part")`, `slot.ingest == Some(default)` on the single `last` sample): poll until a sample after the tone's end has both parts, then the unchanged checks
- [x] Audit listed in the handoff: every read of `.ingest`, `.render`, `telemetry()` or a summary line in tests that run with a live writer thread (`crates/lanmixer/tests/skeleton.rs`, `server_runtime.rs`, `render_host.rs`, unit tests in `crates/lanmixer/src/server/runtime.rs`, `mixer_state.rs`, `telemetry.rs`), each marked "tolerates absence", "fixed" or "single-threaded, deterministic"
- [x] The wait-for-both-parts helper takes its samples through a seam and has a unit test that feeds it: a sample with the ingest part absent then present (passes, uses the second), a sample with nonzero counters (fails at once), and absence until the limit (fails with a message that says "absent", not a counter mismatch)
- [x] No counter check is weakened or removed; `git diff` of the assertions is quoted in the handoff

Verification (lighter stress: human decision 2026-12-04)
- [x] Windows, debug, after the fix: `cargo test --locked -p lanmixer --test skeleton --test server_runtime` (default test threads, as the CI `check` job runs it) 100 consecutive times with 0 failures; at least 50 of them with all cores loaded by a second concurrent copy of the same loop or a busy loop per core. Log kept; counts in the handoff
- [x] Windows, release, after the fix: `cargo test --release --locked -p lanmixer --test skeleton --test server_runtime` 50 consecutive times with 0 failures, and the CI `skeleton` job's two commands (`--include-ignored --test-threads=1`, with and without `two_clients_track_opposing_drift`) 2 times each with 0 failures
- [x] The lanmixer-dsp stress test from "Root cause" runs in CI in a bounded form (under 5 s) and asserts no mixed read; its absent-rate figures after the fix, debug and release, are in the handoff
- [x] CI green on all required checks for the PR
- [x] `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --release --locked`; `cargo doc --workspace --no-deps --locked` with `RUSTDOCFLAGS=-D warnings`

## Changelog

The 1 Hz telemetry summary no longer shows `ingest=n/a` for a streaming client when the read happened to overlap a burst of datagrams; an absent part is now rare and only under heavy host load.

## [claude] 2026-12-04 15:14 UTC · context
Gate 3 (Fable, PR #85) re-reading of the failure, which replaces the hypothesis in Requirements: the failing sample was steady state (`gen=4 state=streaming fill_ms=51.95 target_ms=52.00 ... ingest=n/a`), at least 52 ms into streaming, and the network thread publishes the ingest part after every datagram and every 5 ms poll (`runtime/net.rs`, `SlotNet::publish`), so "not yet published" is ruled out. Most likely the reader's seqlock retries ran out while overlapping an ingest write (`SEQLOCK_RETRIES = 4`, `SeqCell::read` in `crates/lanmixer-dsp/src/telemetry.rs`). SPEC §5.12 allows an absent part when "the retries ran out", so this is a test bug: `skeleton.rs:836` assumes the first Streaming sample always has an ingest part, and the same assumption is in `render.expect("a render part")` and `b_start.ingest.expect(...)` (about line 805). Fix: keep sampling until both parts are present; optionally review whether the retry bound is enough in debug builds. Product impact: at worst one `ingest=n/a` in a 1 Hz log line. Not reproduced.

## [claude] 2026-12-04 15:15 UTC · context
Correction to the Gate 3 note above (PR #86 Gate 2): `SEQLOCK_RETRIES` is defined at `crates/lanmixer-dsp/src/clock.rs:153`; only `SeqCell::read` is in `crates/lanmixer-dsp/src/telemetry.rs`. `SlotNet::publish` is in `crates/lanmixer/src/server/runtime/net.rs`.

## [claude] 2026-12-04 16:24 UTC · decision
Gate 1 (Fable, 2026-12-04): Acceptance replaced. Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-04): fix the product too (a separate, larger retry bound for the non-real-time telemetry reader; SEQLOCK_RETRIES and the render-thread clock reader unchanged), make the tests tolerate an absent part, and use the lighter stress proof (100 debug runs, half under load, plus 50 release runs, instead of 300 + 100).

## [opus-worker] 2026-12-04 18:18 UTC · handoff
Handoff (opus-worker). Code commit f5d9b2d; this note and the ticks in the story commit after it. Machine: Windows 11, 32 logical CPUs; another worker built in a sibling worktree throughout. Logs are in the worktree's `target/logs/` (not tracked).

## Root cause (measured)

`SeqCell::read` used the render thread's clock bound (`SEQLOCK_RETRIES` = 4, five attempts, about 0.1 us). The network thread publishes the ingest cell after every datagram (a burst of 10 per 10 ms block) and every 5 ms poll. A read that starts inside a burst runs out of attempts.

Stress test `crates/lanmixer-dsp/tests/telemetry_stress.rs` (one writer: 10-publish burst every 10 ms plus a publish every 5 ms, one generation; one reader reading without pause), before the fix:

| build | idle | all cores busy | reads starting inside a burst |
| :--- | :--- | :--- | :--- |
| debug | 332 per million (20191 / 60.8 M) | 885 per million | 59-68 % absent |
| release | 0.12-0.4 per million | 0.17 per million | 1.5-6 % absent |

With the generation fixed, every one of these is retry exhaustion.

Phase correlation (temporary instrumentation, not committed: timestamps of the last ingest write before and the first after each 1 Hz control-thread read; 410 reads in 10 debug runs of the CI loop): 15.6 % of reads were followed by an ingest write within 50 us (4.6 % within 10 us), against about 1.5 % for a random phase; the time since the previous write was flat (1.4 % within 50 us). So on Windows the 1 Hz sampler (control thread, 5 ms sleep tick) lands just before a write cluster about 10 times more often than chance: the control, wake-timer and client sender threads wake on the same timer ticks. Uniform phase alone predicts about 0.1-0.2 failures in 60 CI runs (about 6 critical ingest reads per run x 3.3e-4); with the measured 10x enrichment about 1-2, matching the 2 seen.

In situ, pre-fix, `--nocapture` logs of 100 + 5 debug runs: 8 Active+Streaming slot groups with `ingest=n/a` out of 2895 (2.8e-3 per read). In all 7 that had a later sample of the same client and generation, that sample had the ingest part (caveat: tests run in parallel, so client/gen is not unique to one server). No tag mismatch was seen among retries in the instrumented runs (5 tag misses, all on samples taken right after admission, before the first publish).

Correction to the AC: the v0.1.0 Release run 47362377971 failed at cycle 2 (gen=3), not cycle 3. Both CI failures were the only sample of that session, already steady Streaming (fill 51.95-52.00 ms).

## Reproduction (pre-fix c6cbd35, debug, the AC's command with `--nocapture`)

- Loop 1: 26 passes, then run 27 failed unrelated (see Failures) while I ran all-core busy loops.
- Loop 2: 4 passes, then run 5 failed unrelated (same cause).
- Loop 3 (did not stop on failure): run 52 reproduced it: `stopped_clients_free_their_slots` `skeleton.rs:836` "cycle 1: ingest counters, left: None", on the only gen=2 sample (`state=streaming fill_ms=51.98 ... ingest=n/a`). The test panics there, so that failure has no next sample; see the in-situ data above. 99 pass / 1 fail.

## Product

- `SEQLOCK_RETRIES` and `ClockShared::read_dll` unchanged.
- `TELEMETRY_READ_RETRIES = 16_384` (pub, in telemetry.rs), spin only. Sweep (debug, 20-60 s each): 64 retries 2.7/M idle; 256 and 1024: 0 idle, 3.2/M (1024) with all cores busy; 4096: 0 idle, 0.04-0.7/M busy; 16384: 0 idle, 0-0.06/M busy. A stuck-writer read costs about 0.31 ms debug, 0.22 ms release at 16384 (20 / 14 ns per attempt). Only two threads write cells, one at a time, so a sample spins that long for at most two parts.
- After the fix (final constant), 60 s runs: debug 0 / 131.9 M idle, 3 / 52.6 M (0.057 per million) all cores busy; release 0 / 3.68 G idle, 0 / 1.75 G busy.
- Callers: `IngestTelemetryCell::read` and `RenderTelemetryCell::read` are pub(crate) and called only from `SlotTelemetrySnapshot::read` <- `ControlSlots::telemetry` <- `MixerState::telemetry` <- `read_sample`/`log_summary` (control thread's 1 Hz summary, `runtime/control.rs`), plus tests (`mixer.rs` test calls a cell directly). No real-time caller.
- `read_with` gained an attempt hook; the stuck-writer test now asserts exactly 1 + bound attempts and no word load, and `a_write_during_a_read_forces_a_retry` asserts 2 attempts for one interfering write and 1 + bound for a write in every attempt.

## Tests

`common/parts.rs::until_parts(source, id, of, ready, check)`: skips samples not `of` the session, runs `check` on every sample's present parts (an Err fails at once), returns the first sample with both parts and `ready`; at the source's end the error names the absent part(s). `SampleSource` is the seam (`Samples` + limit in skeleton.rs, `poll_samples` + limit in server_runtime.rs, a `Vec` iterator in `tests/telemetry_parts.rs`, which has the three AC unit tests). The new test file keeps the skeleton CI grep counts unchanged.

Worst-case cost of one absent sample: gate (skeleton two-client): a part absent from one sample makes its two pairs unclean, so the gate opens at most 13 samples (about 13 s) later, against `GATE_DEADLINE` 120 s; an absent render part no longer resets the 20 s settle run (it did before through `run_key`). Reconnect: `Samples::streaming` waits one more sample (1 s); measured reconnect 1.02-1.25 s over 215 debug and release runs, margin at least 6.75 s, so the 8 s check needs no other signal. `binaries_reach_a_streaming_summary`: an absent render part delays the log line by 1 s against 20 s.

## Audit (tests with a live writer thread)

skeleton.rs
- `Samples::until/active/free/all_free`, `assert_no_drops`: no part read (state, generation, globals) - tolerates absence.
- `Samples::streaming` (reconnect test, twice): tolerates absence (delay 1 s).
- `gate`/`unclean_slot`/`run_key`: fixed (run kept across an absent render part); unclean pairs delay only.
- `mix` whole-run loop: fixed (absent from two consecutive samples of a session fails; each slot must publish a render part).
- `mix` last-render printout (`find_map`): tolerates absence (print only).
- `mix` gate trims and first/last `render.expect`: gate samples all passed `unclean_slot`, which requires both parts - deterministic given the gate.
- `stopped_clients_free_their_slots`: B start, each cycle, B end - fixed.
- `client_role_stops_on_request`: active/free only - tolerates absence.
- `binaries_reach_a_streaming_summary`: summary line `state=streaming` - tolerates absence (delay).
server_runtime.rs
- `render`/`clean_pair`/`gate`: absent -> pair unclean -> delay - tolerates absence.
- `tone_session` sample after the tone: fixed.
- drop counters (`malformed`, `unknown_session`), `at_ns` waits: globals only - tolerates absence.
render_host.rs: `mixer.renderer(0).telemetry()` reads the renderer, not a cell - single-threaded, deterministic.
src/server/runtime.rs unit tests: no telemetry part read.
src/server/runtime/net.rs: tests at 490-539 single-threaded, deterministic; `wakes_run_the_gated_poll_and_count_nothing` (live loop thread) asserts `None` before any publish and then waits for `Some` - tolerates absence.
src/server/mixer_state.rs, src/server/telemetry.rs unit tests: single-threaded, deterministic.
lanmixer-dsp: `telemetry/tests.rs` `seqlock_two_threads_never_tear` counts misses - tolerates absence; other telemetry tests, `mixer.rs` test and `tests/mixer.rs` single-threaded, deterministic.

## Assertions (git diff c6cbd35..f5d9b2d)

No counter check removed or weakened; every one now also applies to every sample read while waiting:
```
-        let r = render.expect("a render part");
-        assert_eq!(counters, [0; 5], "cycle {cycle}: render counters");
-        assert_eq!(ingest, Some(IngestCounters::default()), "cycle {cycle}: ingest counters");
+            |t| { ... fresh_session(t) }   // common/parts.rs:
+        if counters != [0; 5] { return Err(format!("render counters {counters:?} ..., expected all 0")) }
+        Some(i) if i != IngestCounters::default() => Err(format!("ingest counters {i:?}, expected all 0"))
-    let b_start = samples.streaming(1, ACTIVE_WITHIN).expect("B streams");
+    let b_start = until_parts(.., is_streaming, |_| Ok(())) ... ;
     let b_ingest = b_start.ingest.expect("B's ingest part");          (unchanged)
-    let b_end = *samples.log.last().and_then(|s| s.slot(1)).expect("slot 1");
+    let b_end = until_parts(.., |t| { Active in b_start.generation else Err; Some(i) if i != b_ingest => Err })
     assert_eq!(b_end.slot_state, SlotState::Active);                   (unchanged)
     assert_eq!(b_end.generation, b_start.generation, "B's generation"); (unchanged)
     assert_eq!(b_end.ingest, Some(b_ingest), "B's ingest counters");    (unchanged)
-                None => assert_ne!(*seen, Some(t.generation), "slot {id}: the render part is missing: {line}"),
+                assert!(!(r && render), "slot {id}: the render part is absent from two consecutive samples: {line}");
+                assert!(!(n && ingest), "slot {id}: the ingest part is absent from two consecutive samples: {line}");
     assert_eq!(r.render_faults, 0, "slot {id}: {line}");                (unchanged)
server_runtime.rs:
-    let last = last.expect("a sample after the tone");
+    let (last, slot) = until_parts(.., |t| { Active else Err; ingest != default => Err; (pending_overflow, render_faults) != (0, 0) => Err })
     assert_eq!(slot.slot_state, SlotState::Active);                    (unchanged)
     let r = slot.render.expect("a render part");                       (unchanged)
     assert_eq!(slot.ingest, Some(IngestCounters::default()));          (unchanged)
telemetry/tests.rs:
-    assert_eq!(got, Some([2; 9]));
+    assert_eq!((got, attempts), (Some([2; 9]), 2));
-    assert_eq!(attempts, 1 + SEQLOCK_RETRIES);
+    assert_eq!((attempts, writes), (1 + TELEMETRY_READ_RETRIES, attempts));
+    assert_eq!((got, attempts, loads), (None, 1 + TELEMETRY_READ_RETRIES, 0));
```
The only relaxation is the AC's own: a part absent from one sample is no longer a failure in the two-client run check.

## Verification

- Debug, the AC command at f5d9b2d (loop A): 100 / 100 consecutive passes. Runs 1-49 ran beside a second concurrent copy of the same loop (loop B, its own worktree and target dir, `--nocapture`: 50 / 50 passes); all 100 also ran beside a third copy at the pre-fix commit and, for runs 50-100, the release loop. These copies do not load all 32 cores; see "All cores busy" below.
- Release (copy worktree at f5d9b2d): 50 / 50 passes. CI skeleton commands: the `--include-ignored --test-threads=1 --skip two_clients_track_opposing_drift` command and the `--ignored --exact two_clients_track_opposing_drift` command, 2 times each: 4 / 4 passed with the CI grep lines (gate after 33-34 s, worst host stall 1-2.3 ms).
- Post-fix in situ: 0 `ingest=n/a` among 1636 (debug) and 1624 (release) Active+Streaming slot groups.
- Bounded stress test `telemetry_reads_are_never_mixed` (1.5 s) runs in CI's `cargo test --workspace`; it asserts no mixed read and that `k` never goes backwards.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps --locked`: clean. `cargo test --workspace --locked`: 671 passed, 0 failed; `--release`: 671 passed, 0 failed.
- All cores busy (one busy loop per logical CPU): 10 / 10 extra debug runs of the AC command at f5d9b2d, each with one busy loop per logical CPU (32) for its whole length, passed; 0 `ingest=n/a` among 650 Active+Streaming slot groups. (Pre-fix, the same load broke two unrelated timing checks; see Failures.)

## Failures seen, all analysed

1. Pre-fix loop 1 run 27, `raw_socket_session_writes_the_tone_to_the_wav` (server_runtime.rs:522): 930 ms WAV gap against a 243.8 ms limit (worst host stall 213.8 ms), under my 32 busy loops. Not telemetry: the slot reached `state=stalled fill_ms=985`, the stall monitor's own sleep did not see the starvation of the sender and server threads.
2. Pre-fix loop 2 run 5, `client_role_stops_on_request`: `shutdown took 1.80 s` against 1 s, under the same busy loops. Not telemetry.
3. Pre-fix loop 3 run 52: the reproduction above.
Filed e00bda (release:0.2.1) for 1 and 2; no threshold changed.

## Unsure

- The phase-correlation numbers come from 410 instrumented reads on one machine; CI VMs may differ (likely worse: slower debug writes, more preemption).
- The cycle check now applies the fresh-session counter checks to every sample up to the first with both parts (was: the first part seen); stricter, as the AC says, but a legitimate underrun in that second could now fail it.
- B's end now uses a new sample (up to 1 s later) instead of the last logged one.
- 16384 is above the 4096 that already met the AC's bound; chosen for margin under load at a cost of about 0.3 ms per absent read on the control thread.

## [claude] 2026-12-04 18:23 UTC · decision
Gate 2 (Fable, PR #89, 2026-12-04): APPROVE WITH NITS. Nit 1 applied in this Done commit with Fable's value: `tone_session`'s `Polled` limit in tests/server_runtime.rs goes from 2500 to 3500 ms, so waiting out one absent sample keeps margin. The other nits are in the new triage story (release 0.2.1).

Fable's three confirmations, accepted by the orchestrator as recommended (within the Acceptance; the human may revisit): (1) the load proof is enough for the lighter stress: 49 runs beside a second loop, all 100 beside a third, plus 10 runs with 32 busy loops, all passing; no more stress on Computer A now. (2) TELEMETRY_READ_RETRIES = 16384, not 4096, for margin under load (about 0.3 ms per stuck read on the control thread). (3) The stricter cycle check (zero counters on every sample read while waiting) is intended. The CI-green item is ticked because the merge requires ci-ok.
