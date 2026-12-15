---
title: "Latency tool: correct envelope-rule claims in SPEC and docs; Gate 2 follow-ups from 1a0079"
status: "done"
rank: 720
tags: ["epic:m2-windows", "model:sonnet", "release:0.2.1"]
blocked_by: []
assignee: "sonnet-worker"
created_at: "2026-12-15T02:34:05Z"
updated_at: "2026-12-15T04:12:14Z"
---
## Requirements

Follow-ups from Gate 2 round 2 of 1a0079 (PR #180). Rewritten at Gate 1 (Fable, 2026-12-14) after checking each item against `dev` (3204a0d): all five stand. None changes a 1a0079 (Latency measurement tool) result. One PR. Files: `crates/lanmixer-testkit/src/latency.rs`, `crates/lanmixer/examples/latency.rs`, `docs/SPEC.md` §7 M2 ("Latency tool" bullet). No change to the tool's arithmetic, its validity rules, its datagrams or SPEC §4.

### 1. Envelope rule: say what it catches

The rule (`TimelineFit::envelope_ns`, `MAX_ENVELOPE_NS` = 0.1 ms) sees a step only when a whole tenth of the run lies on the step's higher side. Three places overstate it: SPEC §7 M2 ("steps of ±0.15 ms and more between 10 % and 90 % of the run are caught, while a step in the first or last 5 % can escape"), the module doc at the top of `latency.rs` ("a step of the line anywhere in the run lifts the tenths on one side of it") and the doc of `TimelineFit::envelope_ns` ("a step of the line anywhere in the run").

* Replace the three texts with these facts: (a) a step of ±0.3 ms or more between 10 % and 90 % of the run is always caught (asserted by `timeline_lower_envelope`); (b) smaller steps can escape: quote the miss rates for ±0.15 ms and ±0.2 ms from the sweep below (the 1a0079 reviewer measured up to 1.3 % and 1.5 % of runs); (c) a step inside the first or the last tenth is caught only when the short end is the lower side: a negative step in the first tenth or a positive step in the last tenth escapes almost always, the opposite signs are caught.
* Add `manual_envelope_step_sweep` (`#[ignore]`) in `latency.rs`: steps of ±0.15, ±0.2, ±0.3 and ±1.0 ms at 2, 5, 8, 10, 20, 30, 40, 50, 60, 70, 80, 90, 92, 95 and 98 % of a 30 s run, blocks 480 and 336, 200 seeds each, using `sim::timeline`. It prints the fraction of runs not flagged per step and position and asserts only (a). The docs quote its output; the handoff note pastes the table.
* Extend `timeline_lower_envelope` (default set): +0.3 ms at 5 % and −0.3 ms at 95 % are flagged, 10 seeds each at both block sizes. If one is not flagged in every seed, drop that assert, leave the case to the sweep and document the measured rate instead of "caught".

### 2. `fit_offset`: test the final drift check

Removing `drift.abs() <= MAX_DRIFT` from the last `if` of `fit_offset` leaves every test green: the only fast peer in `offset_min_round_trip` (5e-3) is already refused by the window filter.

* Add the test `offset_fit_refuses_drift_just_above_the_bound`: `sim::exchanges` over 30 s with drift +1.05e-3, −1.05e-3 and +1.1e-3 gives `None`. At 1.05e-3 the window filter keeps every window (it allows 1 ms plus 1e-3 of the distance from the median window), and at 1.1e-3 it keeps those within 10 s of the median, a majority, so only the final check refuses these. Do not use 1.2e-3 over 30 s: the majority rule refuses it first.
* Also assert that 0.95e-3 gives a fit whose `drift` is within 1e-5 of 0.95e-3.

### 3. `oversize` counter

With `RECV_BUF` = 65,536 no UDP datagram exceeds the buffer, so `oversize` is always 0, yet `listen` prints it. Decision: remove it.

* Remove the `oversize` fields of `ListenNet` and `ListenEnd` and the "{} oversize" part of the "listen: datagrams dropped" line.
* Keep the `oversize(&e)` match arms (WSAEMSGSIZE stays a drop and never an error); in `serve_once` it returns `Served::Invalid` without counting.
* Update `oversize_datagrams_are_dropped_and_counted` (rename it `large_datagrams_are_dropped`) to assert `net.invalid` only.

### 4. Listen idle decision as a pure function

`listen_net_thread` decides inline when to give up (`FIRST_REQUEST_WAIT` 120 s before the first request, `PEER_TIMEOUT` 10 s after one). It is in the Windows-only `platform` module and no test reaches it.

* Move the decision into a pure function outside the `cfg(target_os = "windows")` module, for example `fn listen_idle(since_start: Duration, since_last_request: Option<Duration>) -> bool`, with the two constants beside it, and call it from `listen_net_thread`. No behaviour change.
* Test `listen_idle_waits_120_s_then_10_s`, run on every OS: no request yet: false at 119.999 s, true at 120 s; after a request: false at 9.999 s, true at 10 s, whatever `since_start` is (use 5 s and 500 s).
* The discontinuity baseline taken in `Tap::begin_quiet` needs a capture device and stays untested; this story does not change it.

### 5. Curvature

The envelope rule also flags a bowed line. A rate that changes linearly by `Δ` over a run of `T` seconds bows the time line by about `Δ·T/8`; at 600 s, about 1.3 to 2 ppm of oscillator wander reaches 0.1 ms and makes the run invalid (at 30 s it takes about 27 ppm).

* Add the test `timeline_envelope_flags_curvature`: a jitter-free `Timeline` of 480-frame blocks at 48 kHz over 600 s whose rate changes linearly by `Δ` from start to end. `Δ` = +3 ppm and −3 ppm: `envelope_ns > MAX_ENVELOPE_NS`. `Δ` = +0.5 ppm and −0.5 ppm: `envelope_ns < MAX_ENVELOPE_NS`. Print the envelope for ±1, ±1.5 and ±2 ppm.
* SPEC §7 M2 and the module doc: one sentence with the rule of thumb and the figure for 600 s taken from the test's print.
* The `--duration` help text (`Common::duration` doc comment): add that long runs need a steady clock and give the 600 s figure. `help_lists_modes_and_common_flags` also asserts that `--help` contains "ppm".

## Acceptance

- [x] `cargo test -p lanmixer-testkit timeline_lower_envelope` passes with the two edge cases of requirement 1 (or the note says which was dropped and gives its measured rate).
- [x] `cargo test --release -p lanmixer-testkit -- --ignored --nocapture manual_envelope_step_sweep` passes; its table is in the handoff note, with 0 misses for ±0.3 and ±1.0 ms from 10 % to 90 %.
- [x] SPEC §7 M2, the module doc of `latency.rs` and the doc of `TimelineFit::envelope_ns` state facts (a) to (c) with the sweep's figures; `grep -n "0.15 ms" docs/SPEC.md` no longer shows "±0.15 ms and more ... are caught", and "first or last 5 %" is gone.
- [x] `cargo test -p lanmixer-testkit offset_fit_refuses_drift_just_above_the_bound` passes, and the note records that it fails with the final `drift.abs() <= MAX_DRIFT` check removed (checked locally, not committed).
- [x] The "listen: datagrams dropped" line has no "oversize"; `grep -n "oversize:" crates/lanmixer/examples/latency.rs` finds no struct field; `cargo test -p lanmixer --example latency large_datagrams_are_dropped` passes.
- [x] `cargo test -p lanmixer --example latency listen_idle_waits_120_s_then_10_s` passes (it is not behind `cfg(target_os = "windows")`), and `listen_net_thread` calls the function.
- [x] `cargo test -p lanmixer-testkit timeline_envelope_flags_curvature` passes; SPEC §7 M2, the module doc and the `--duration` help carry the curvature note with the test's 600 s figure; `help_lists_modes_and_common_flags` asserts "ppm".
- [x] `git diff dev --stat` shows only the three files and `.skald/`; no constant, validity rule or datagram layout changed.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS=-D warnings` are clean.

## [fable] 2026-12-15 03:02 UTC · decision
Gate 1 (Fable): APPROVED for kickoff as rewritten. model:sonnet stands: docs, tests and two small refactors in a developer example, each with a named test. One PR, no split, no hardware, no question for the human.

Checked against dev (3204a0d):
1. Item 1 stands: the three texts are at SPEC §7 M2, the module doc and `TimelineFit::envelope_ns`. The reviewer's miss rates are not reproducible from the repository, so the story adds an ignored sweep and the docs quote its output; only the ±0.3 ms claim is asserted.
2. Item 2 stands, with a correction to the story's range: over a 30 s run the window filter keeps a majority only up to about 1.13e-3, so 1.2e-3 is refused by the majority rule, not by the final check. The test uses 1.05e-3 and 1.1e-3.
3. Item 3: decided to remove the counter instead of labelling it. A line that can only print 0 is noise; the WSAEMSGSIZE handling stays.
4. Item 4 stands for the idle decision. The discontinuity baseline in `begin_quiet` cannot be tested without a capture device and is left as it is; a wrapper function around one comparison would test nothing.
5. Item 5 stands. `Δ·T/8` gives 1.3 ppm at 600 s; against the fitted lower line the bound depends on the sign of the bow (about 1.4 ppm when the middle is high, about 2.1 ppm when the ends are), so the docs take the figure from the new test's print. The test's ±3 ppm and ±0.5 ppm cases have a margin of at least 1.4 times on each side.

## [sonnet-worker] 2026-12-15 03:11 UTC · handoff
Handoff (sonnet-worker). Files: crates/lanmixer-testkit/src/latency.rs, crates/lanmixer/examples/latency.rs, docs/SPEC.md (7 M2).

Tests added: manual_envelope_step_sweep (ignored), timeline_envelope_flags_curvature, offset_fit_refuses_drift_just_above_the_bound, listen_idle_waits_120_s_then_10_s; large_datagrams_are_dropped (renamed); timeline_lower_envelope extended (+0.3 ms at 5 %, -0.3 ms at 95 %, 10 seeds, both block sizes: flagged every time, so not dropped). help test asserts "ppm". oversize counter removed; listen_idle/PEER_TIMEOUT/FIRST_REQUEST_WAIT moved into the portable `net` module, listen_net_thread calls listen_idle.

Results: fmt, clippy -D warnings, cargo test --workspace, cargo doc -D warnings all clean (Windows; listen_idle is outside cfg(windows)). With the final `drift.abs() <= MAX_DRIFT` removed locally the drift test fails (drift 0.00105); restored, not committed.

Sweep (release, fraction of runs not flagged, blocks 480 and 336 x 200 seeds = 400 runs per cell):
 at %   -1ms   -0.3   -0.2   -0.15  +0.15  +0.2  +0.3  +1ms
   2   100.0  100.0  100.0  100.0    0      0     0     0
   5   100.0  100.0  100.0  100.0    0      0     0     0
   8   100.0  100.0  100.0  100.0    0      0     0     0
  10     0      0    17.8   17.8     0      0     0     0
 20-80   0      0      0      0      0      0     0     0
  90     0      0      0      0    18.2   18.2    0     0
  92     0      0      0      0    100    100    100   100
  95     0      0      0      0    100    100    100   100
  98     0      0      0      0    100    100    100   100
(values in %). 0 misses for +-0.3 and +-1.0 ms from 10 % to 90 %. Note: my sweep does not reproduce the reviewer's 1.3/1.5 %; it shows 17.8/18.2 % at exactly 10 %/90 % for +-0.15/0.2 ms and 0 from 20 % to 80 %; docs quote my figures.

Curvature, 600 s, 480-frame blocks (envelope): +1 ppm 72 us, -1 48; +1.5 108, -1.5 72; +2 144, -2 96. Threshold ~1.4 ppm (middle high) to ~2.1 ppm (ends high); docs say 1.5 to 2 ppm. 27 ppm at 30 s is the story's figure (Δ·T/8 scaling), not separately measured.

Unmet: none.

## [sonnet-worker] 2026-12-15 04:03 UTC · handoff
Gate 2 round 1 wording fixes: curvature thresholds now +1.4 ppm (rising) / -2.1 ppm (falling) over 600 s and 28 to 42 ppm over 30 s; the 17.8/18.2 % miss rates are per sign at exactly 10 %/90 % (0 % at 10.2/89.8 %); the first/last-tenth "100 %" is stated for 2-8 % and 92-98 % (36 % at 9.5 % for -0.3 ms); 0.3 ms evidence cited from 10 % to 90 %; long module-doc line re-wrapped.
Known test limit: the +0.3 ms at 5 % and -0.3 ms at 95 % asserts in timeline_lower_envelope do not exercise the end tenths; they still pass when the end tenths are excluded (the step is also seen by the other tenths). The end-tenth behaviour is documented from the sweep only.

## [orchestrator] 2026-12-15 04:12 UTC · review
Gate 2 APPROVE (Fable, PR #181, round 2 by a fresh reviewer, head df4cf2c; CI 10/10 green). Round-1 blocker (curvature threshold stated wrong for one sign) fixed in all four places and confirmed by probe (600 s: +1.4 ppm = 100.8 us, -2.1 ppm = 100.8 us; 30 s: +28 = 100.7 us, -42 = 100.9 us). Non-blocking, recorded here rather than fixed: the 9.5 %, 10.2 % and 89.8 % figures quoted in SPEC 7 M2 and the module doc come from ad hoc probe runs; manual_envelope_step_sweep takes integer percents only, so they are not reproducible from the repo as committed. latency.rs:44 uses U+2212 for '-2 ppm' where nearby text uses ASCII hyphen-minus (cosmetic).
