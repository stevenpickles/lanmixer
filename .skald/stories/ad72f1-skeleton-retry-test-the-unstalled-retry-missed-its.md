---
title: "Skeleton retry test: the unstalled retry missed its gate on Windows CI with only a 45 ms host stall"
status: "done"
rank: 260
tags: ["epic:m1-foundation", "model:opus", "release:0.2.1"]
blocked_by: []
assignee: "opus-worker"
created_at: "2026-12-07T20:12:01Z"
updated_at: "2026-12-07T21:00:11Z"
---
## Found by

CI run 47906700837 (PR #136, f28662, which touches only `lanmixer-dsp` tests), job `skeleton (windows-latest)`, step "End-to-end render-stall tests (release)", 2026-12-07 about 20:10 UTC. A re-run of the failed job was started.

## What the log shows

`two_clients_retry_after_a_render_stall` (`crates/lanmixer/tests/skeleton.rs:820`) panicked: "gate missed twice: after 120.0052564s (render-side stall: a WAV driver file write took 2000.6 ms ending 72.0 s in), then after 120.0048919s (host stall: a 2 ms monitor sleep overran by 44.9148ms; WAV driver: worst wake-up overshoot 43.0 ms ending 31.4 s in, longest render callback 1.7 ms ending 31.4 s in, longest file write 0.5 ms ending 56.8 s in; worst monitor overshoot 44.9148ms)".

The first attempt is stalled on purpose and is meant to miss. The retry attempt is meant to open its gate; here it ran 120 s without opening it. The same test passed (with its expected single RETRY) on both OSes in the other CI runs of the day, e.g. 47906648153.

## Evidence copied from the log (orchestrator)

Retry attempt (`stall_retry`, second 120 s): 123 telemetry samples. Gate reasons: 90 "trim off the drift", 10 "trim slew", 9 "not settled", 1 "target_ms". Monitor: 10 overshoots of 10 ms or more, 2 of 20 ms or more, all but two between 30.9 and 31.5 s (`STALL at 30948 over 34`, `STALL at 31417 over 44`), then 33737 and 55460 over 10. WAV driver worst wake 43.0 ms at 31.4 s, worst write 0.5 ms. Whole run: underrun 0, rebuffers 0, reacquires 0 on both slots.

The full step log is saved as session scratchpad `ad72f1-ci.log` (may be cleared).

## Cause (Gate 1, from the log and the code)

A test-criterion problem, not a product defect. The server did what SPEC §5.6.3 and §5.6.4 say.

Per-sample values of the retry attempt (client 0 | client 1):

| Sample | c0 fill / target / setpoint / burst ms, trim ppm | c1 fill / target / setpoint / burst ms, trim ppm | Gate |
| :--- | :--- | :--- | :--- |
| 31 | 51.98 / 52.00 / 52.00 / 10.94, -8.2 | 52.01 / 52.02 / 52.02 / 10.91, -5.1 | (settling, clean pairs counting) |
| 32 | 51.98 / **66.23** / 52.00 / **42.49**, -8.9 | 52.01 / 52.02 / 52.02 / **36.69**, -4.6 | target_ms |
| 33 | 52.00 / 66.23 / 52.05 / **48.72**, -12.8 | 52.02 / 52.02 / 52.02 / 36.69, -3.3 | |
| 34 | 52.03 / 66.23 / 52.10 / 48.72, -20.4 | | trim off the drift |
| 40 | 52.29 / 66.23 / 52.40 / 48.72, -50.3 | | trim off the drift |
| 122 (last) | 56.50 / 66.23 / 56.50 / 48.72, -52.1 | 52.01 / 52.02 / 52.02 / 36.69, -2.9 | trim off the drift |

1. At 30.9 to 31.5 s the whole host stopped for 35 to 45 ms at a time (monitor overshoots of 34 and 44.9 ms, WAV driver wake overshoot 43.0 ms at 31.4 s). The in-process senders were held too, so the server accepted one datagram interval of 42.49 ms and then one of 48.72 ms from client 0 (period 10.9 ms), and one of 36.69 ms from client 1. Both are under 50 ms, so they count as `observed_burst_ms` (§5.6.4: the largest interval in the trailing 600 s).
2. Client 0: `required_frames` = burst 42.49 + `W_low` 12.73 + 1 ms = 56.22 ms, above the 52.00 ms target, so the after-lock rise rule fired: head = 1.5 x excess capped at 10 ms, target = 56.22 + 10 = **66.23 ms**. (The later 48.72 ms interval needs 62.45 ms, inside the new target: no second rise.) Client 1: 36.69 + 13.73 = 50.42 ms, below its 52.02 ms target: no rise. Both match the log to 0.01 ms.
3. After the first lock a target rise moves only the setpoint, at 0.05 ms/s, with the trim about 50 ppm off the drift (§5.6.3). 14.23 ms at 0.05 ms/s is **285 s**. The log shows exactly that: setpoint 52.05, 52.10, ... 56.50 at +0.05 per sample, client 0's trim at -45 to -66 ppm, fill on the setpoint, no underrun, no re-buffer, no re-acquire. The audio was continuous.
4. The gate needs `|trim - drift| <= 16 ppm` (`TRIM_TOLERANCE_PPM`), so it could not open before 31 + 285 s; the attempt had 89 s left. The comment on `GATE_DEADLINE` already says this ("a rise of R ms closes the gate for about 20·R s").
5. Why it failed instead of retrying: the miss did have valid host-stall evidence (44.9 ms on the 2 ms monitor, over `common::STALL` = 20 ms). In the three other two-client tests that buys one retry. In this test the single retry is used up by the first attempt, which is stalled on purpose, so the unstalled attempt has no allowance for a real host stall.

Scale of the exposure: with `target_latency_ms = 50` and 10 ms blocks, any single arrival interval above 38.3 ms after the first lock (a host stall of about 28 ms that holds a sender or the network thread) raises the target by at least 10 ms and closes the gate for at least 200 s, that is for the rest of any attempt. `SPEC` behaviour (story c11f29, human decision 2026-12-06: continuity wins over latency) is not reopened here.

## Requirements

One PR, one worker, `crates/lanmixer/tests/skeleton.rs` plus two doc/CI files. No product code and no SPEC change. Not changed: `TRIM_TOLERANCE_PPM`, `GATE_PAIRS`, `SETTLE`, `GATE_DEADLINE`, `FREQUENCY_TOLERANCE_PPM`, `common::STALL`, `common::DRIVER_STALL`, `host_stall`, and every check of `mix`.

- **R1. The retry test's unstalled attempt gets the same single host-stall retry the other two-client tests have.** The attempt stalled by `REPEATED_STALLS` is a fixture that must miss; it no longer uses up the host-stall allowance of the unstalled attempt.
  - `two_clients_retry_after_a_render_stall` only: attempt 1 (`stall`, `REPEATED_STALLS`) must miss with the render-side evidence, as today. Attempt 2 (`stall_retry`, unstalled): a pass ends the test; a miss with no host stall (`Miss::evidence` is `None`) fails as today; a miss with a host stall writes a second `RETRY` line (and the `::warning` under GitHub Actions) and runs attempt 3 (`stall_retry2`, unstalled, fresh server and clients). A miss of attempt 3 fails whatever its evidence; the panic lists all three misses.
  - The three other tests keep at most two attempts, unchanged.
  - Put the decision in a pure function (for example: given the stalls of each attempt and the outcomes so far, the next step is `Pass`, `Retry(why)` or `Fail(message)`) so that it is unit-tested without running servers. `two_clients` still returns the first retry's reason, and the test still asserts that it names the render-side stall.
  - The watchdog: the retry test gets its own limit for three attempts (3 x `GATE_DEADLINE` plus start, stop and analysis: 440 s); `LIMIT_TWO_CLIENTS` (300 s) stays for the others. `.github/workflows/ci.yml`, step "End-to-end render-stall tests (release)": `timeout-minutes` 12 becomes 16, and the comment above the step says that a second `RETRY` in the retry test is a host stall in its unstalled attempt.
- **R2. An attempt whose gate cannot open any more ends as a miss at once.** In `gate`, for each sample after both slots stream: for each slot that is Streaming with a render part, `ramp_ms = |target_ms - setpoint_ms|`. If `ramp_ms >= 0.5` and `ramp_ms / 0.05` seconds is at least the time left to `GATE_DEADLINE`, print `gate: slot N target T ms, setpoint S ms: the ramp needs X s, Y s are left; the attempt ends as a miss` and return the miss. 0.05 ms/s is the setpoint rate of SPEC §5.6.3 (a named constant with that reference). The rule is safe: while the setpoint ramps the trim is about 50 ppm off the drift, outside `TRIM_TOLERANCE_PPM`, so no run of `GATE_PAIRS` clean pairs can end before the ramp does. The decision is a pure function with a unit test. It applies to all four two-client tests; a miss still needs host-stall evidence to be retried. (In the failed run this ends the attempt at about 33 s instead of 120 s.)
- **R3. A miss says why the gate stayed shut.** `Miss::record` (printed in the `attempt` line and in the panic) also carries the count of each gate reason of the attempt, and each change of a slot's `target_ms` while Streaming: slot, seconds into the gate, old and new target, and `burst_ms`. For the failed run that is `gate reasons: trim off the drift 90, trim slew 10, not settled 9, target_ms 1; target changes: slot 0 at 31.x s 52.00 -> 66.23 ms (burst_ms 42.49)`.
- **R4. Docs.** The doc comments of `GATE_DEADLINE` (add: one arrival interval above about 38 ms after the first lock, that is a host stall of about 28 ms that holds a sender, raises the target by 10 ms or more and closes the gate for the rest of the attempt; story ad72f1), of `two_clients`, of `two_clients_retry_after_a_render_stall` and of `LIMIT_TWO_CLIENTS`; `CONTRIBUTING.md` (the paragraph on the render-stall tests, about lines 158-168: one `RETRY` line is expected in the retry test, a second one means a host stall cost its unstalled attempt).

## Acceptance
- [x] R1: unit tests of the pure decision (not `#[ignore]`, run by `cargo test -p lanmixer --test skeleton`) cover: retry test, [injected miss with evidence, pass] passes with one retry; [injected miss, miss with host stall, pass] passes with two retries; [injected miss, miss without host stall] fails; [injected miss, miss with host stall, miss with host stall] fails; a plain test [miss with host stall, miss with host stall] fails after two attempts (no third); [miss without evidence] fails at once.
- [x] R1: `two_clients_retry_after_a_render_stall` still fails if its first attempt passes or if the first retry's reason does not name the render-side stall (code unchanged or equivalent; stated in the handoff).
- [x] R2: a unit test of the ramp rule with the values of the failed run (target 66.23, setpoint 52.05, 87 s left: miss, 283.6 s needed), a 3 ms rise with 100 s left (no miss), a 3 ms rise with 59 s left (miss), `ramp_ms` 0.49 with 1 s left (no miss), and a falling target (setpoint above target by 14 ms, 87 s left: miss).
- [x] R3: a unit test of the text for a list of reasons and one target change; the format is as in R3.
- [x] `git diff origin/dev` changes none of the constants named under "Not changed", nothing under `crates/*/src`, and not `docs/SPEC.md`.
- [x] The retry test's watchdog limit is 440 s and the CI step's `timeout-minutes` is 16; `CONTRIBUTING.md` and the doc comments of R4 are updated.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` pass on A (single runs; no load or timing batch on A).
- [x] CI green on Ubuntu and Windows; in both logs of the step "End-to-end render-stall tests (release)": `test result: ok. 2 passed`, and the retry test shows its expected first `RETRY` line. (One local release run of the two render-stall tests on A is optional and only when the orchestrator says A is free.)

## [fable] 2026-12-07 20:25 UTC · decision
Gate 1 (Fable): APPROVE with the requirements written. Verdict on the failure: a test-criterion problem, not a product defect. No split; one worker, one PR, tests and docs only; finishable on A alone with CI as the timing evidence.

Cause (details in the body, "Cause"): a 35 to 45 ms stop of the whole CI host at 30.9 to 31.5 s of the unstalled attempt held the in-process senders, so client 0's largest arrival interval went from 10.9 to 42.49 ms. By §5.6.4 that put `required_frames` (56.22 ms) above the 52.00 ms target and the after-lock rise set the target to 66.23 ms (10 ms head). By §5.6.3 the setpoint then ramps at 0.05 ms/s with the trim about 50 ppm off the drift: 14.23 ms takes 285 s. The log shows the setpoint at +0.05 ms per sample and the trim at -45 to -66 ppm to the end, fill on the setpoint, 0 underruns, 0 re-buffers. The gate's 16 ppm trim bound cannot hold during the ramp, so the gate could not open in the 89 s left. Every number in the log is reproduced by the SPEC formulas to 0.01 ms (client 1's 36.69 ms interval needs 50.42 ms, under its 52.02 ms target, so it did not rise). The two questions of the story: the retry attempt injects nothing (`stalls.1` is `None`); the `RENDER_GAP` rule of §5.6.2 is about the render side and is not involved, the arrival side took the stall.

Decisions:
1. Not a product change. The rise and the slow ramp are the c11f29 design (human decision 2026-12-06, continuity over latency). Not reopened.
2. The miss had valid host-stall evidence (44.9 ms monitor overshoot, bound 20 ms). It failed only because this test's one retry is spent on its deliberately stalled attempt. R1 gives the unstalled attempt the same single host-stall retry the other three tests have (a third attempt, this test only). This is the "second retry" the story reserved for Gate 1: allowed, because no attempt is excused without measured evidence, no natural attempt gets more than one retry, and the other tests keep two attempts.
3. No bound is loosened: `TRIM_TOLERANCE_PPM`, `GATE_PAIRS`, `SETTLE`, `GATE_DEADLINE`, the frequency tolerance and the evidence bounds stay. Rejected: accepting pairs during a setpoint ramp (the tone is 50 ppm off there; it would need wider trim and frequency bounds).
4. R2 (early miss when the ramp cannot end before the deadline) changes when a miss is declared, never whether: during a ramp no clean run can complete. It keeps three attempts inside the CI step (the failed run's second attempt would have ended at 33 s) and applies to all four tests.
5. R3 makes the next such miss explain itself (reason counts and target changes in the record); this analysis needed the saved log.
6. Watchdog 440 s for the retry test, CI step timeout 12 to 16 min (worst case: recover 2 attempts plus retry 3 attempts, about 10.5 min, plus start).
7. `model:opus` kept as filed.
No question for the human. For information only: on any host, one arrival interval above about 38 ms after lock costs 14 ms of added latency for about 620 s on that client; that is the SPEC'd trade.

## [opus-worker] 2026-12-07 20:35 UTC · handoff
Handoff (opus-worker): ad72f1 implemented; tests and docs only.

Files changed:
- crates/lanmixer/tests/skeleton.rs
  - R1: `two_clients` now takes a list of attempts `(dir, Option<Stalls>)` and loops until the pure `next_step(name, plan, outcomes) -> Next {Pass, Retry(why), Fail(message)}` says pass or fail. `Stalls::must_miss()` (= `every.is_some()`) marks the fixture attempt, whose miss does not count; of the other attempts the first host-stall miss is retried, a second one fails whatever its evidence, a miss without evidence fails at once (same message as before). Retry test: `stall`, `stall_retry`, `stall_retry2`; the other three tests keep two attempts. Each retry prints `RETRY` (and the `::warning` under GitHub Actions). `two_clients` still returns the first retry's reason; `two_clients_retry_after_a_render_stall`'s `expect` and its "render-side stall: a WAV driver file write took" assertion are unchanged (acceptance 2: still fails if the first attempt passes, since `next_step` returns Pass and `why` is None, or if the first reason is not the render-side stall). Panic lists every miss with its evidence, plus the last one's record (`gate missed twice: ...` / `gate missed 3 times: ...`).
  - Watchdog: new `LIMIT_RETRY_TEST` = 440 s, used when a test has more than two attempts; `LIMIT_TWO_CLIENTS` 300 s unchanged for the others.
  - R2: `SETPOINT_RATE_MS_S` = 0.05 (SPEC §5.6.3 "Setpoint rate"), `RAMP_MIN_MS` = 0.5, pure `ramp_miss(id, target_ms, setpoint_ms, left) -> Option<String>`; `gate` checks each streaming slot with a render part once both slots streamed and ends the attempt as a miss with the line of R2. Before the first lock the clock sets setpoint = target (clock.rs), so the rule cannot fire on acquisition.
  - R3: `Shut { reasons: BTreeMap<&str, usize>, changes: Vec<TargetChange> }` with `Display` (`gate reasons: ...; target changes: slot 0 at 31.4 s 52.00 -> 66.23 ms (burst_ms 42.49)`, reasons by count descending, "none" when empty). `gate` fills it (every "gate: not clean" reason incl. "not settled"; each target_ms change between two streaming samples of the same generation, seconds since the gate began). `Mixed.shut`; `Miss::record` and the `attempt` line end with it.
  - R4 doc comments: `GATE_DEADLINE` (the 38 ms / 28 ms host stall, +10 ms target, gate shut for the rest of the attempt, story ad72f1), `two_clients`, `two_clients_retry_after_a_render_stall`, `LIMIT_TWO_CLIENTS` (+ `LIMIT_RETRY_TEST`).
  - Tests added (not ignored): `the_retry_tests_unstalled_attempt_has_its_own_host_stall_retry` (all six R1 cases of acceptance 1, plus plain test with a 3-entry plan still stops at two, and a fixture pass), `a_ramp_that_outlasts_the_deadline_ends_the_attempt` (66.23/52.05/87 s -> miss, "needs 283.6 s"; 3 ms/100 s no miss; 3 ms/59 s miss; 0.49 ms/1 s no miss; falling 14 ms/87 s miss), `a_miss_records_the_gate_reasons_and_target_changes` (exact R3 text).
- .github/workflows/ci.yml: render-stall step `timeout-minutes` 12 -> 16, comment says a second `RETRY` in the retry test is a host stall in its unstalled attempt. Also NEEDED beyond the story's file list: the first end-to-end step greps "14 passed"; the three new unit tests make it 17, so the grep and its comment ("seventeen", worst cases 600/300/740 s) were updated.
- .github/workflows/macos-nightly.yml: the same three changes (it mirrors the skeleton job and would otherwise fail on "14 passed"). Third CI/doc file, not in the story's list; necessary.
- CONTRIBUTING.md: render-stall paragraph: one `RETRY` expected in the retry test, a second means a host stall cost its unstalled attempt (third attempt, story ad72f1); the early ramp miss line and the reasons/target-change record.

Not changed (checked with git diff origin/dev): TRIM_TOLERANCE_PPM, GATE_PAIRS, SETTLE, GATE_DEADLINE (value), FREQUENCY_TOLERANCE_PPM, common::STALL, common::DRIVER_STALL, host_stall, every check of `mix`; nothing under crates/*/src; docs/SPEC.md untouched.

Results on A (single runs, debug): cargo fmt --all --check ok; cargo clippy --workspace --all-targets --locked -- -D warnings ok; cargo test -p lanmixer --test skeleton: 16 passed, 4 ignored; cargo test --workspace --locked: every test binary ok, 0 failed (skeleton 16 passed, 4 ignored); cargo doc --workspace --no-deps with -D warnings: ok.

Unmet / for the orchestrator:
- Acceptance 8 (CI green on Ubuntu and Windows, `test result: ok. 2 passed` and the first `RETRY` line in the render-stall step) needs the PR's CI run. No local release run of the render-stall tests was done.
- Note: the skeleton job-level timeout stays 40 min; the step limits now add to 12 + 10 + 16 = 38 min plus build. Only a run where every step hits its worst case would exceed it. Not changed (outside the story); a follow-up could raise the job timeout to 45 if wanted.

## [opus-worker] 2026-12-07 20:50 UTC · handoff
Handoff (opus-worker), Gate 2 round 1 fixes. Merged origin/dev first (conflict only in this story file, add/add: kept the branch's version, which holds Gate 1's requirements).

1 (blocking). New pure predicate `ramp_may_end(stall, injected, elapsed)`: false for an attempt that must miss (`Stalls::must_miss`, the retry test's fixture, which ends by `StallStep::Miss` with its write evidence); false before `len + STALL_END_MARGIN` (2 s + 5 s) after the last injected stall (`gate` now tracks `last_injected`), so a ramp miss never returns while the WAV driver may still be in the injected write; true otherwise and in unstalled attempts. Test `the_ramp_rule_waits_out_injected_stalls`: fixture never (before, inside, long after a stall); single stall yes before it, no at 0 s / 1 s / window - 1 ms after it, yes at the window; unstalled always.
2. `ramp_miss` doc: "barring a re-buffer", with the reason (an underrun with the setpoint 1 ms or more below the target re-buffers, SPEC §5.5.2, and the new start of Streaming puts the setpoint on the target; the rule does not wait for that, an attempt it ends is a miss retried only with host-stall evidence).
3. `missed_text`: a miss without evidence now reads `no host stall (<evidence_bounds(false)>)` on attempts 2 and 3 too; the unit test expects it.
4. The target check of `gate` is the pure `target_step(slots, elapsed, both, may_end, targets, changes)`, called before the pair check. Test `the_target_step_records_changes_and_ends_on_the_failed_runs_ramp` uses samples 31-34 of CI 47906700837 (both clients): sample 31 nothing; sample 32 ends with "slot 0 target 66.23 ms, setpoint 52.00 ms: the ramp needs 284.6 s, 88.0 s are left" and records "slot 0 at 32.0 s 52.00 -> 66.23 ms (burst_ms 42.49)"; with `both` false or `may_end` false no miss and the change still recorded once; both slots' changes recorded in the sample that ends the attempt; a non-streaming slot is skipped and keeps its last target.
Docs: `gate` doc names `ramp_may_end`; CONTRIBUTING says the ramp miss does not apply to the retry test's stalled attempt nor within 5 s after an injected stall ends.
CI count: the two new unit tests make the first end-to-end step 19 passed (ci.yml and macos-nightly.yml grep and comment updated). Job timeout 40 min left as is.

Results on A (debug, single runs): cargo fmt --all --check ok; clippy --workspace --all-targets --locked -D warnings ok; cargo test -p lanmixer --test skeleton 18 passed, 4 ignored; cargo doc --workspace --no-deps with -D warnings ok. Acceptance 8 (CI) left unticked.

## [fable] 2026-12-07 20:50 UTC · review
Gate 2 round 1 (Fable), PR #139: CHANGES REQUIRED.

CI run 47913380863 green on both OSes (first step 17 passed, render-stall step 2 passed with one RETRY naming the render-side write), but no host stall occurred, so the ramp rule and the third attempt were not exercised. `next_step`, `ramp_miss` and the `Shut` text are correct; the ramp arithmetic matches `clock.rs`; the 14 → 17 count change in ci.yml and macos-nightly.yml is correct and necessary; the 40-minute job timeout need not be raised (watchdog worst case under 30 min).

1. BLOCKING: the ramp rule also ended stalled attempts. (a) In the fixture attempt, a host stall of about 28 ms between first lock and the first injected write would end it before the 2 s write was recorded, failing the render-side assert or "no host stall"; contradicts R1. (b) In any stalled attempt, a ramp miss within the 2 s after an injection would return while the driver was still blocked (what `STALL_END_MARGIN` and `stall_fits` prevent).
2. `ramp_miss` doc: add "barring a re-buffer".
3. `next_step`: a no-evidence miss on attempt 2 or 3 dropped the `evidence_bounds(false)` text.
4. The wiring in `gate` was untested; suggested a pure step function tested on the failed run's samples 31 to 34.
5. Job timeout: optional, no action.

## [fable] 2026-12-07 20:59 UTC · review
Gate 2 round 2 (Fable), PR #139 at 4f946e9: APPROVE, no blocking findings.

Finding 1 resolved: `ramp_may_end` is false for any `must_miss` attempt and until `len + STALL_END_MARGIN` (7 s) after the last injection; `last_injected` is set before `target_step` in the same sample, so the injecting sample cannot end the attempt; a deferred miss stays within the 300 s and 440 s watchdogs. Round 1 items 2-4 done; the two new tests assert exact boundaries and text and would fail on round 1's behaviour. Count 17 → 19 correct (18 plain, 4 ignored, 3 skipped). Local: fmt passes; skeleton (debug) 18 passed, 4 ignored.

CI run 47916027146 on 4f946e9: all 10 checks pass; on both OSes the first step 19 passed, drift 1 passed, render-stall 2 passed with exactly one RETRY naming the render-side write (192 s, 193 s). Windows fixture attempt took a real 24.8 ms host stall and still ended by "repeated stalls no longer fit" at 118 s with both write and monitor evidence. Windows `recover` logged a 52.02 → 56.01 ms target rise before lock; the rule did not fire, gate opened 18 s after the stall. No CI run has yet fired the ramp rule or a third attempt; those paths rest on the unit tests.

Story-file merge (4f3b1aa) kept the branch's Gate 1 rewrite; dropped from dev's as-filed text: the original "This story" question (answered by the Gate 1 decision note), a sentence whose figures remain in the panic quote and evidence, and client 1's delta_ppm range of -1.4 to -2.9 ppm at the end of the retry attempt (recorded here).

Non-blocking: a CONTRIBUTING line over the wrap width and a stray line break in the `ramp_miss` doc (both fixed by the orchestrator); job timeout 40 min, raising to 45 optional (left as is).

## [orchestrator] 2026-12-07 20:59 UTC · review
CI at 4f946e9 (run 47916027146): green on Ubuntu and Windows, all jobs (see the round 2 note). The final commit changes only comment wrapping in CONTRIBUTING.md and skeleton.rs and the story file.
