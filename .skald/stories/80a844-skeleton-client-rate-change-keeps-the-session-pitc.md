---
title: "Skeleton: client_rate_change_keeps_the_session pitch check fails during a legitimate rate-loop slew"
status: "done"
rank: 80
tags: ["epic:m2-windows", "model:opus", "release:0.2.1", "triage"]
blocked_by: []
assignee: "claude"
created_at: "2026-12-07T01:45:37Z"
updated_at: "2026-12-07T03:48:32Z"
---
## Requirements

Gate 1 (Fable, 2026-12-06) rewrote this section; the evidence is under `## Evidence`.

**Verdict of the analysis: a test-design defect, not a regression.** `client_rate_change_keeps_the_session` (`crates/lanmixer/tests/skeleton.rs`, added by fc1f21 / PR #102) measures the tone's pitch in a fixed window (2^16 frames ending 0.5 s before the stop, 5 s after the capture fault) and requires 997 ±1 Hz, which is ±1003 ppm. The clock loop is allowed to run at the ±2000 ppm acquisition clamp (SPEC §5.6.3) whenever the fill is away from the target: after a re-prime, and after `observed_burst` rises and moves the target (§5.6.4). One late capture wake-up of a few ms on the host raises `observed_burst`, the target follows, and the loop slews at -2000 ppm for `step / 2000 ppm` (4 s for an 8 ms step). If that covers more than half of the analysis window the test fails; if it covers all of it the result is 997 x (1 - 0.002) = 995.006 Hz, which is why separate runs print the same number. The server behaved as specified in every failed run. Nothing merged between PR #102 and PR #106 changed this path; the test was marginal from the day it was added.

Change the test only. Do not change the clock loop, any SPEC §5 threshold or gain, the mock, or the client.

1. **Measure pitch in a settled window, and wait for one.** After the stream is Streaming again at 44.1 kHz, keep sampling the 1 Hz telemetry until three consecutive samples of slot 0 are *settled*, then stop the client and server at once (within 100 ms of the third sample) and analyse the same tail as now (2^16 frames ending 0.5 s before the stop; the three samples span at least 1.9 s, so the tail lies inside them). *Settled* means, for all three samples: Streaming, `|delta_ppm| <= 500` (the TH-9 tracking clamp, half of the ±1 Hz tolerance), `target_ms` equal in all three, and `underrun`, `rebuffers`, `reacquires` unchanged across them. Keep the existing minimum of 5 s after the fault (so the "stays Streaming" check still covers at least as much time as today).
2. **Deadline.** If no settled window exists 25 s after the stream is Streaming again, fail with a message that prints the post-change telemetry lines. A rise of `observed_burst` needs a new maximum each time, so repeated slews die out; a loop that is still off after 25 s is a lasting error, which is what this check exists to catch. The whole test must stay inside the 60 s `LIMIT` watchdog.
3. **Keep the bound.** In the settled window the assertion stays 997 ±1 Hz and -20 ±1 dBFS, on both channels. Do not widen it. The click check (largest step over the whole WAV) and every other assertion of the test stay as they are, and stay over the whole run, slew included.
4. **Make the decision testable without a server.** Put the window choice in a pure function in `skeleton.rs` next to the test (for example `settled_tail(&[SlotTelemetrySnapshot or a small struct]) -> Option<range>`), and the pitch verdict in a second pure function. Add unit tests in `skeleton.rs` (plain `#[test]`, not ignored, so they run in the `check` and `skeleton` CI jobs; update the `7 passed` count that `ci.yml` and `macos-nightly.yml` grep for) that feed them the four recorded timelines under `## Evidence`.
5. **Log what happened.** Print one line saying how long the test waited for the settled window and the `target_ms` / `burst_ms` / `delta_ppm` of its three samples.
6. **Attribute the long interval (diagnostic, no assertion).** At the end of the test print the client mock capture's worst wake-up overshoot (the `DriverDelays` record that the WAV driver already prints through `driver_text` in `tests/common/mod.rs`), if it can be read from the test without changing `lanmixer-audio`. If it needs a change outside `skeleton.rs`, skip this item and say so in the closing note. Purpose: four of the five burst rises seen in CI came 1 to 3 s after the 44.1 kHz restart and none in the 48 kHz phase; the print shows whether the late burst is the host (a late mock wake-up) or the client.
7. **Docs.** No SPEC change is expected (the test is not named in SPEC, and SPEC §5.6.4 already says the hint is the hello's `capture_block_frames` read at the new `fs_in`, which is the 10.88 ms seen after the change). If the worker finds a SPEC sentence that describes this test's window, update it.

**Overlap with a00397** (render-gap rule in the clock DLL; touches `skeleton.rs` and `lanmixer-dsp/src/clock.rs`): this story edits only the body of `client_rate_change_keeps_the_session`, new items placed directly next to it, and the two `N passed` counts in the workflows. It must not touch `clock.rs`, the gate section of `skeleton.rs` (`// ---- gate`), `Samples`, `tests/common/mod.rs` or the two-client tests. This story merges first (it is the one keeping `dev` red); a00397 then merges `dev` and re-runs. If a00397 changes how fast the loop returns to the setpoint, the settled-window rule here needs no change.

**Not in scope:** the macOS nightly's `wrong_epoch` +11 and `dropped_frames` 960 (b1a48d). The macOS 998.99 Hz itself is the same defect with the other sign (+2000 ppm, fill above the target after the re-prime), and this change covers it.

## Acceptance

- [x] Unit tests in `skeleton.rs` (not ignored) feed the window-choice function the four failing timelines under `## Evidence` (ubuntu 13.34 ms, windows 18.97 and 18.69 ms, `check` 17.90 ms) and it reports no settled window at the point where the old test measured; fed a clean timeline (three samples at `target_ms` 52.02 with `|delta_ppm|` under 500) it reports one; a `target_ms` change between the samples, a sample at ±501 ppm, and a sample that is not Streaming each give none.
- [x] A unit test of the pitch verdict: 997.03 Hz passes; 995.006 Hz, 998.994 Hz, 1085.2 Hz (44.1 kHz audio read as 48 kHz) and 916.0 Hz (the reverse) fail. The bound in the code is still ±1 Hz.
- [x] A unit test or a forced run shows the deadline path: with no settled window the test fails after the deadline with a message that contains the telemetry lines (it does not pass and does not hang until the watchdog).
- [x] On A, release build, `cargo test --release -p lanmixer --test skeleton -- --exact client_rate_change_keeps_the_session --test-threads=1 --nocapture`: 20 passes in a row idle, then 10 in a row with 32 busy-loop processes running (the load that failed 1 of 10 at Gate 1). If a loaded run fails at the deadline, do not loosen the settled rule or the deadline: record its telemetry in a `--kind question` note. The closing note gives the waits printed by requirement 5 (minimum, median, maximum) for both sets.
- [x] On A, `cargo test --workspace` (debug, the `check` job's command) passes 5 times in a row.
- [x] The diff touches only `crates/lanmixer/tests/skeleton.rs` (the rate-change test and new items next to it), the `N passed` counts in `.github/workflows/ci.yml` and `.github/workflows/macos-nightly.yml`, and `.skald/`; nothing under `crates/*/src`, no change to `tests/common/mod.rs`, the gate section, or the two-client tests (requirement 6 excepted only if it needs no such change).
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass; on the PR, `check`, `skeleton`, `clock-sim` and `pipeline-sim` are green on Windows and Ubuntu, and the `skeleton` logs show the requirement 5 line.
- [x] After the merge (not a blocker for the PR): the next macOS nightly or a dispatch of `macos-nightly.yml` is checked; if this test still fails there, the failing assertion and its log lines are recorded on b1a48d (macOS nightly red: no-alloc failure in render_host tests).

## Evidence

Pulled at Gate 1 with `gh run view <id> --log` / `--log-failed`. Each line is the 1 Hz telemetry of slot 0 as `burst_ms/delta_ppm` (`target_ms` in brackets where it changes); `|` is the "Streaming at 44.1 kHz" line.

Failures (all with `wrong_epoch` +0, `dropped_frames` 0, `underrun` 0, `lost` 0):
- Run 47730380266 attempt 1 (PR #106 branch, 146c189), `skeleton (ubuntu-latest)`, release: `10.03/35 10.03/2 10.03/-20 10.41/17 10.88/-63 | 10.88/16 13.34/-2000 [52.02 -> 55.26] 13.34/-1627 13.34/105` gives 995.097 Hz. Attempt 2 of the same run passed.
- Run 47731673594 (dev, PR #105 merge, 3ca2f02), `skeleton (windows-latest)`, release: `10.73/-534 10.73/-34 10.73/5 10.73/51 10.88/35 | 10.88/-30 10.88/74 10.88/-12 18.97/-2000 [52.02 -> 60.00] 18.97/-2000` gives 995.031 Hz.
- Run 47732516978 (dev, PR #106 merge, 968a216), `skeleton (windows-latest)`, release: `10.42/-241 10.42/27 10.42/-15 10.71/8 10.88/26 | 10.88/6 18.69/-2000 [52.02 -> 60.00] 18.69/-2000 18.69/-2000 18.69/-2000` gives 995.006 Hz.
- Run 47733219546 (PR #108 branch, 02ce405), `check (ubuntu-latest)` (the debug `cargo test --workspace` step, which also runs this test, in parallel with the other skeleton tests; `skeleton (ubuntu-latest)` and `skeleton (windows-latest)` passed in that run): `10.04/-63 10.04/116 10.88/27 10.88/-2 10.88/1 10.88/132 | 17.90/-2000 [52.02 -> 60.00] 17.90/-2000 17.90/-2000 17.90/-2000` gives 995.006 Hz.
- macOS nightly dispatch 47727918206: 998.99 Hz, `wrong_epoch` +11, client `dropped_frames` 960 (see b1a48d (macOS nightly red: no-alloc failure in render_host tests)). 998.99 Hz is +2000 ppm over the whole window.

Passes, for the rate: in the 10 other completed runs pulled at Gate 1 (from the PR #102 merge, 4969dd2, to PR #108's 02ce405; 20 `skeleton` jobs) this test passed in every `skeleton` job with 996.94 to 997.04 Hz. One of them had the same burst rise too late to matter: run 47730861907 `skeleton (windows-latest)`, `... | 10.88/-62 10.88/-49 10.88/-74 10.88/38 15.68/-2000` gives 997.018 Hz. So 5 burst rises of 2.4 to 8 ms in the 24 logged runs of this test, all of them 1 to 5 s after the 44.1 kHz restart and none in the 48 kHz phase, 4 of them early enough to fail the test. (Two more runs show a smaller rise, to 11.71 and 12.25 ms, in the first sample after the change; both passed.)

No merge changed the path: PR #105 (3ca2f02) changed comments in `lanmixer-audio/src/mock*`, a test comment and the line breaks of two `ci.yml` commands; PR #106 (968a216) added a `None` hook branch before the sender's park and moved `ReopenLog`; PR #107 (d508eff) is the burst state file, which the skeleton tests switch off (`StateDir::None`); PR #103 and #104 do not touch the client, the clock or the mock.

On A (Windows 11, 32 logical CPUs, release build, 2026-12-06):
- 6 runs idle: all pass, 996.98 to 997.03 Hz, `burst_ms` 10.88 after the change and no rise.
- 10 runs with 32 busy-loop processes: 9 pass, 1 fails with 998.994 Hz (`... 21.62/2000 | 22.27/2000 24.05/2000 24.05/2000 24.05/-250`), the positive clamp. Under that load the loop sits at ±2000 ppm for several seconds after the start and after the re-prime in most runs.

## [fable] 2026-12-07 02:25 UTC · decision
Gate 1 verdict: APPROVED for kickoff after the rewrite of Requirements and Acceptance. No split. No question for the human.

Finding: test-design defect, no regression in shipped code.
- The failed runs (three `skeleton` jobs and one `check` job, timelines under `## Evidence`) all show the same thing: `observed_burst` rises by 2.4 to 8 ms one to three seconds after the 44.1 kHz restart, the target follows (52.02 to 55.26 or 60.00 ms), and the loop slews at the -2000 ppm acquisition clamp, as SPEC §5.6.3 and §5.6.4 say it should. `wrong_epoch` +0, no loss, no underrun, no dropped frames. The pitch tolerance of ±1 Hz is ±1003 ppm, half of the clamp, so a slew over more than half of the 1.37 s window fails it.
- The repeated 995.006 Hz is not a systematic timing fault: it is 997 x (1 - 0.002), the clamp held over the whole window. Any slew that covers the window prints it.
- No merge between PR #102 and PR #106 changed the path (PR #105: comments and `ci.yml` line breaks; PR #106: a `None` hook branch and a module move; PR #107: state file, off in these tests). The test passed 20 of 23 `skeleton` jobs since it was added and one more run had the same burst rise too late to matter, so it was marginal from the start, at roughly 1 failure in 6 runs.
- The story text assumed an occasional slew. That holds, but the slew is not rare on CI runners, and it also has a second form: on A under full CPU load the fill is above the target after the re-prime and the loop runs at +2000 ppm, giving 998.994 Hz. That matches the macOS nightly's 998.99 Hz, so the macOS pitch failure is this defect too. The macOS `wrong_epoch` +11 and `dropped_frames` 960 are not explained by it and stay with b1a48d.
- `burst_ms` 10.88 after the change is the hello's 480-frame block read at 44.1 kHz. SPEC §5.6.4 specifies that (fc1f21 D8). Not a defect.

Decisions:
1. Option (a) of the filed story, made strict: wait for three consecutive settled 1 Hz samples (`|delta_ppm| <= 500`, the TH-9 tracking clamp; equal `target_ms`; Streaming; no new underrun, rebuffer or reacquire), stop at once and measure the same tail with the same ±1 Hz bound. Fail at a 25 s deadline.
2. Rejected (b), widening to the clamp (about ±2.5 Hz): a loop pinned at the clamp for good after a rate change would pass it, and that is the lasting error this check is for. Rejected (c), compensating by `delta_ppm`: the telemetry is 1 Hz and a partial slew inside a 1.37 s window cannot be reconstructed from it.
3. No SPEC §5 threshold, gain or clamp changes, and nothing under `crates/*/src`. The 500 ppm in the settled rule is a test condition taken from TH-9, not a new product threshold.
4. One open observation, kept as a diagnostic print and not as a blocker: all five burst rises seen in CI fall in the 44.1 kHz phase and none in the 48 kHz phase. The code read at Gate 1 gives no cause for that (the mock's wall-clock driver is one `thread::sleep` per block at either rate, the sender is woken by the capture callback, no timer fires 2 s after a re-open), and 6 idle runs on A show no rise at all. If the print of requirement 6 shows the late interval is not a late mock wake-up, the worker files a story for the client; it does not fix it here.
5. Order with a00397: this story first, edits confined to the rate-change test; a00397 merges `dev` afterwards.

## [opus-worker] 2026-12-07 02:56 UTC · handoff
Handoff (opus-worker): test-only fix, ready for Gate 2.

Files changed
- `crates/lanmixer/tests/skeleton.rs`, section 5 (capture rate change) only:
  - `client_rate_change_keeps_the_session`: after Streaming at 44.1 kHz the test takes 1 Hz samples until the last three are settled (`settled_tail`) and at least 5 s (`AFTER_FAULT`) have passed since the fault, then stops at once and analyses the same tail (2^16 frames ending 0.5 s before the stop) with the same 997 ±1 Hz / -20 ±1 dBFS bound on both channels (`tone_miss`). No settled window within `SETTLE_DEADLINE` (25 s from Streaming again) fails with every post-change telemetry line. The stays-Streaming, render_faults, wrong_epoch, client-stats and click checks are unchanged and still cover the whole run.
  - New items next to the test: `RateSample`, `settled_tail` (pure window choice), `settle` (the wait, with an injectable sample source and readiness check), `tone_miss` (pure pitch/level verdict), consts `SETTLED_SAMPLES` 3, `SETTLED_PPM` 500 (TH-9, a test condition), `PITCH_TOLERANCE_HZ` 1.0, `LEVEL_TOLERANCE_DB` 1.0, `AFTER_FAULT` 5 s, `SETTLE_DEADLINE` 25 s.
  - Requirement 6 (diagnostic): `MockCapture` has no public `DriverDelays` accessor (only `WavSink` has one), so reading the mock's record would need a `lanmixer-audio` change; skipped as the story says. Instead the test's own `FaultingMock` (section 5, used only by this test) now wraps the capture callback and records the longest interval between consecutive callback wake-up times (`BlockInfo::timestamp_ns`) per opening (`CaptureGaps`, relaxed atomics, no allocation or lock in the callback). It is printed at the end of the test. This is the same quantity seen from the client side: a long interval is a late mock wake-up (host scheduling).
  - Four new plain `#[test]` unit tests: `settled_window_absent_in_the_failed_ci_runs` (the four `## Evidence` timelines give no settled window at the old measuring point, through both `settled_tail` and `settle`; the ubuntu timeline plus two in-clamp samples does settle), `settled_window_needs_three_settled_samples` (clean 52.02 ms window and the ±500 ppm boundary pass; a target change, ±501 ppm, not Streaming, no render part, a new underrun/re-buffer/re-acquisition in any of the three samples, and only two samples fail), `settle_fails_at_the_deadline_with_the_samples` (a source that runs dry, as `Samples::until` does at the deadline, gives an error holding every sample line), `tone_miss_keeps_the_one_hertz_bound` (997.03, 996.01, 997.99 pass; 995.006, 998.994, 1085.2, 916.0, 995.99, 998.01, -21.5 dBFS and NaN fail).
- `.github/workflows/ci.yml`, `.github/workflows/macos-nightly.yml`: skeleton count 7 -> 11 passed (and "seven" -> "eleven" in the comment above it).
- Nothing under `crates/*/src`, `tests/common/mod.rs`, the gate section, `Samples` or the two-client tests. No SPEC sentence describes this test's window (grep), so no doc change.

Results on A (Windows 11, 32 logical CPUs)
- Release, `cargo test --release -p lanmixer --test skeleton -- --exact client_rate_change_keeps_the_session --test-threads=1 --nocapture`:
  - 20/20 idle pass. Wait for the settled window (requirement 5 line, from Streaming at 44.1 kHz): min 4.0 s, median 4.5 s, max 7.0 s. Pitch 996.955-997.034 Hz. Settled target_ms 52.02-53.27, burst_ms 10.82-12.03, |delta_ppm| <= 86. Stop 21-38 ms after the third sample.
  - 10/10 with 32 busy-loop pwsh processes (all 32 stopped afterwards, 0 left). Wait: min 4.0 s, median 5.5 s, max 10.0 s. Pitch 996.546-997.249 Hz. Settled target_ms 60.00 (70.79 once), burst_ms 20.0-47.0, |delta_ppm| <= 471. Stop 51-130 ms after the third sample (two runs 126 and 130 ms, slightly over the 100 ms aimed for; the tail ends 0.5 s before the stop, so it stays inside the observed span). No deadline failure, so no question note.
- Requirement 6 diagnostic: idle, the longest capture interval is 10.4-11.6 ms in both phases and the burst stayed at 10.8-12.0 ms. Under load it is 18.7-32.8 ms at 48 kHz and 19.3-47.4 ms at 44.1 kHz and tracks `burst_ms` (e.g. 47.40 ms interval / burst 46.97 ms; 31.45 / 31.13; 29.50 / 30.03). So on A the burst rises are late mock wake-ups (host scheduling), not the client; no client story filed. The CI runs' own attribution will show in the next `skeleton` logs.
- Debug `cargo test --workspace` (the `check` job command): 5/5 in a row, 0 failures.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo doc --workspace --no-deps` (RUSTDOCFLAGS=-D warnings): clean. Full release skeleton step command (`--include-ignored --skip drift --skip stall`), release: "test result: ok. 11 passed; 0 failed; 0 ignored" (the new grep count matches).

Unmet / for the orchestrator
- Acceptance 7 (PR CI jobs green, requirement 5 line in the `skeleton` logs) and 8 (macOS after merge) need the PR; not ticked.

## [fable] 2026-12-07 03:04 UTC · decision
Gate 2 (fresh Fable, PR #110 head ef96a51, 2026-12-07): APPROVE, no blocking findings. CI run 47738978531 is green on all ten checks. Both skeleton logs show `11 passed ... 2 filtered out` and the requirement 5 line (Ubuntu: settled after 5.0 s, 997.002 Hz; Windows: 4.0 s, 997.009 Hz); item 7 ticked on that evidence.

Checked:
- The settled rule cannot hide a real defect. The whole-run checks are unchanged. A wrong rate still fails the unchanged ±1 Hz / ±1 dBFS checks. A loop pinned at the clamp never settles and fails at the deadline. A missing re-announce is still caught by `format_updates == 1`.
- The stop delay is harmless up to about 0.5 s (the tail ends 0.5 s before the WAV end).
- The unit tests use the four CI timelines sample for sample.
- `FaultingMock` adds only two relaxed atomics per block.
- The scope is section 5 of `skeleton.rs` only.

Non-blocking findings, filed as a triage story:
- The 100 ms stop aim is printed, not asserted.
- `SETTLE_DEADLINE` (25 s) would mask a much slower settle; compare the printed waits after a00397.
- The deadline unit test covers `settle`'s dry-source path, not the live closure.

Merge order with PR #109: if this merges first, #109 must resolve its workflow conflict to `11 passed`, with three `--skip` lines and the comment saying "eleven".
Item 8 (macOS after merge) remains for the orchestrator.

## [claude] 2026-12-07 03:48 UTC · context
Item 8 (orchestrator, 2026-12-07): macOS nightly dispatch 47742699748 on dev f4e93d3, after PRs #109 and #110 merged.
- `client_rate_change_keeps_the_session` passed on macos-latest, with a settled window of 997.273 Hz at -20.00 dBFS and a largest step of 0.01307.
- The run still failed, for reasons already tracked on b1a48d:
  - The render_host no-alloc tests failed.
  - `two_clients_mix_to_the_wav` missed the gate twice, with host-stall evidence (WAV driver sleep and 2 ms monitor overran by about 150 ms).
