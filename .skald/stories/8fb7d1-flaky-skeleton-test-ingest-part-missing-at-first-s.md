---
title: "Flaky skeleton test: ingest part missing at first streaming sample (stopped_clients_free_their_slots)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.2.0"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-04T15:03:28Z"
updated_at: "2026-12-04T16:24:51Z"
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
- [ ] Handoff states the root cause with evidence, not inference: a stress test in `crates/lanmixer-dsp` (one writer thread publishing an ingest cell in the runtime's pattern: bursts of 10 writes every 10 ms plus a write every 5 ms, same generation throughout; one reader thread) counts `None` reads per million in debug and in release on Windows, before the fix. Same generation means a `None` can only be retry exhaustion. Report both rates and whether they explain 2 CI failures in about 60 debug runs (PR #84 run 47358129202 and the v0.1.0 Release run 47362377971, both `skeleton.rs:836`, cycle 3, `ingest=n/a` on a steady Streaming sample)
- [ ] Handoff says whether the 1 Hz sampler and the client's 10 ms block timer are phase-correlated on Windows (the read landing inside a datagram burst), and rules out a tag mismatch: in every reproduced failure the next sample of the same generation has the ingest part
- [ ] Reproduce before fixing: at the pre-fix commit, run the debug loop below until it fails or 100 runs pass; report the count. If it does not reproduce, say so and rely on the stress test above

Product (telemetry reader bound)
- [ ] `SEQLOCK_RETRIES` (`crates/lanmixer-dsp/src/clock.rs`) and `ClockShared::read_dll` are unchanged (SPEC §5.6.2: one attempt plus four retries on the render thread)
- [ ] `SeqCell::read` (`crates/lanmixer-dsp/src/telemetry.rs`) uses its own constant (for example `TELEMETRY_READ_RETRIES`), chosen from the stress measurement so that the debug-build absent rate with the writer running is below 1 in 10^6 reads; spin only, bounded, no sleep, no lock, no allocation. Handoff confirms the only callers of the telemetry cell readers are on the control thread (`ControlSlots::telemetry`); if any real-time caller exists, stop and raise a question
- [ ] Docs follow: module docs of `telemetry.rs`, `slot.rs` (the "Orderings" paragraph naming `SEQLOCK_RETRIES`), the `summary_line` doc in `crates/lanmixer/src/server/telemetry.rs` (`n/a` also means the retries ran out), and SPEC §5.12 "Tags and absent parts" (the telemetry reader's bound is separate from the §5.6.2 clock reader's; an absent part remains legal)
- [ ] `telemetry/tests.rs`: the stuck-writer test and `a_write_during_a_read_forces_a_retry` use the new constant and still prove that a reader never returns a mixed set and gives up after exactly 1 + bound attempts

Tests: no test may fail because one sample lacks a part (SPEC §5.12 allows it)
- [ ] `skeleton.rs` `stopped_clients_free_their_slots`: B's start (`b_start.ingest.expect`, about line 806), each cycle's first reading (lines 814-836) and B's end (`b_end.ingest`, about line 850) each keep sampling, bounded by `ACTIVE_WITHIN`, until a sample of the expected generation has both parts, then apply the unchanged checks (render counters all 0, ingest == `IngestCounters::default()`, B's ingest equal at start and end, generations distinct, no drops). A wrong value in any sample still fails at once; only absence is waited out
- [ ] `skeleton.rs` two-client check (about lines 566-575, "the render part is missing"): an absent render part after one was seen is not a failure by itself. Replace with: every Active slot published a render part, and no slot has an absent render or ingest part in two consecutive samples of one generation
- [ ] `skeleton.rs` gate (`unclean_slot`, "no render part" / "no ingest part") and `Samples::streaming`: absence may delay but must not fail. Handoff gives the worst-case cost of one absent sample (gate: up to 13 s against `GATE_DEADLINE` 120 s; `client_reconnects_after_a_server_restart_on_the_same_port`: 1 s against `RECONNECT_WITHIN` 8 s) and the measured margin; if the reconnect margin is under 2 s, the 8 s check must not depend on a single 1 Hz telemetry sample (use the client's own stats, or a non-telemetry signal)
- [ ] `server_runtime.rs` (about lines 460-467: `slot.render.expect("a render part")`, `slot.ingest == Some(default)` on the single `last` sample): poll until a sample after the tone's end has both parts, then the unchanged checks
- [ ] Audit listed in the handoff: every read of `.ingest`, `.render`, `telemetry()` or a summary line in tests that run with a live writer thread (`crates/lanmixer/tests/skeleton.rs`, `server_runtime.rs`, `render_host.rs`, unit tests in `crates/lanmixer/src/server/runtime.rs`, `mixer_state.rs`, `telemetry.rs`), each marked "tolerates absence", "fixed" or "single-threaded, deterministic"
- [ ] The wait-for-both-parts helper takes its samples through a seam and has a unit test that feeds it: a sample with the ingest part absent then present (passes, uses the second), a sample with nonzero counters (fails at once), and absence until the limit (fails with a message that says "absent", not a counter mismatch)
- [ ] No counter check is weakened or removed; `git diff` of the assertions is quoted in the handoff

Verification (lighter stress: human decision 2026-12-04)
- [ ] Windows, debug, after the fix: `cargo test --locked -p lanmixer --test skeleton --test server_runtime` (default test threads, as the CI `check` job runs it) 100 consecutive times with 0 failures; at least 50 of them with all cores loaded by a second concurrent copy of the same loop or a busy loop per core. Log kept; counts in the handoff
- [ ] Windows, release, after the fix: `cargo test --release --locked -p lanmixer --test skeleton --test server_runtime` 50 consecutive times with 0 failures, and the CI `skeleton` job's two commands (`--include-ignored --test-threads=1`, with and without `two_clients_track_opposing_drift`) 2 times each with 0 failures
- [ ] The lanmixer-dsp stress test from "Root cause" runs in CI in a bounded form (under 5 s) and asserts no mixed read; its absent-rate figures after the fix, debug and release, are in the handoff
- [ ] CI green on all required checks for the PR
- [ ] `cargo fmt --all --check`; `cargo clippy --workspace --all-targets --locked -- -D warnings`; `cargo test --workspace --locked` (debug) and `cargo test --workspace --release --locked`; `cargo doc --workspace --no-deps --locked` with `RUSTDOCFLAGS=-D warnings`

## [claude] 2026-12-04 15:14 UTC · context
Gate 3 (Fable, PR #85) re-reading of the failure, which replaces the hypothesis in Requirements: the failing sample was steady state (`gen=4 state=streaming fill_ms=51.95 target_ms=52.00 ... ingest=n/a`), at least 52 ms into streaming, and the network thread publishes the ingest part after every datagram and every 5 ms poll (`runtime/net.rs`, `SlotNet::publish`), so "not yet published" is ruled out. Most likely the reader's seqlock retries ran out while overlapping an ingest write (`SEQLOCK_RETRIES = 4`, `SeqCell::read` in `crates/lanmixer-dsp/src/telemetry.rs`). SPEC §5.12 allows an absent part when "the retries ran out", so this is a test bug: `skeleton.rs:836` assumes the first Streaming sample always has an ingest part, and the same assumption is in `render.expect("a render part")` and `b_start.ingest.expect(...)` (about line 805). Fix: keep sampling until both parts are present; optionally review whether the retry bound is enough in debug builds. Product impact: at worst one `ingest=n/a` in a 1 Hz log line. Not reproduced.

## [claude] 2026-12-04 15:15 UTC · context
Correction to the Gate 3 note above (PR #86 Gate 2): `SEQLOCK_RETRIES` is defined at `crates/lanmixer-dsp/src/clock.rs:153`; only `SeqCell::read` is in `crates/lanmixer-dsp/src/telemetry.rs`. `SlotNet::publish` is in `crates/lanmixer/src/server/runtime/net.rs`.

## [claude] 2026-12-04 16:24 UTC · decision
Gate 1 (Fable, 2026-12-04): Acceptance replaced. Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-04): fix the product too (a separate, larger retry bound for the non-real-time telemetry reader; SEQLOCK_RETRIES and the render-thread clock reader unchanged), make the tests tolerate an absent part, and use the lighter stress proof (100 debug runs, half under load, plus 50 release runs, instead of 300 + 100).
