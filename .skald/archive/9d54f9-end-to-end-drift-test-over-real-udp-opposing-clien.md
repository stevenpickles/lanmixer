---
title: "End-to-end drift test over real UDP (opposing client drift)"
status: "done"
rank: 420
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["fcf759"]
assignee: "opus-drift"
released: "0.1.0"
created_at: "2026-12-03T03:03:36Z"
updated_at: "2026-12-04T15:04:22Z"
---
## Requirements

From an external review of the 0.1.0 feature set, fact-checked by Fable (2026-12-02): clock drift between clients is tested only in simulation (`clock_sim`, the pipeline sim). Every real-UDP test runs at 0 ppm (`crates/lanmixer/tests/skeleton.rs`). The mock source already has `client.mock.drift_ppm` (±1000, SPEC §3.6; `config.rs:306`, wired at `client/mod.rs:412`).

Human decision (AskUserQuestion, 2026-12-02): add an end-to-end drift test to 0.1.0.

Scope:
1. A skeleton-style test over localhost UDP with two clients at opposing drift (for example +100 and -100 ppm), release mode, in the CI `skeleton` job. It reuses the existing gate (settle rule, clean pairs) and checks lock, pitch, level, THD+N and zero underruns/rebuffers in the window, as `two_clients_mix_to_the_wav` does. The expected tone frequencies shift by the drift; derive them from it.
2. Cosmetic: the `server_addr = "auto"` runtime error (`client/mod.rs:154-157`) says "until M5"; use the public roadmap wording (1.0).

Gate 1 sets the exact limits and the CI time budget (the skeleton step's 10-minute limit must still hold).

## Acceptance

Set at Gate 1 (Fable). Human decision 2026-12-02: the trim condition applies to both two-client tests (drift 0 and the drift test). Test-only, except the one error string in section 3. No DSP, runtime-logic, SPEC or dependency change. If unmodified code fails a check below, do not loosen or tune it: report the measured values and stop (`--kind question`). Work in a worktree on `feature/9d54f9/...` from `dev` after fcf759 is merged; do not push. Do not run timing rows while anything is compiling.

### 1. Test `two_clients_track_opposing_drift` (`crates/lanmixer/tests/skeleton.rs`)
- [x] New test, `#[ignore = "timing-sensitive; run in release (CI job skeleton)"]`, watchdog 300 s. It reuses `mix`, `run_mix`, `gate` and `check_window`, which take the drift pair `[f64; 2]` as a parameter (`[0.0, 0.0]` for `two_clients_mix_to_the_wav`); the code is not copied. Scratch directories `drift` and `drift_retry`.
- [x] Setup as `two_clients_mix_to_the_wav`, except `drift_ppm`: client A (slot 0, 48 kHz stereo, 997 Hz) +100.0; client B (slot 1, 44.1 kHz mono, 440 Hz) -100.0. Drift is applied only through `MockCaptureParams::drift_ppm`; the WAV sink is unchanged (0 ppm). Named constants; state the SPEC §7 M1 item 5 origin in the doc comment.
- [x] Gate: one new clean-pair condition for both tests. For each slot, `|delta_ppm - drift| <= 16.0` in both samples of the pair (constant `TRIM_TOLERANCE_PPM`; SPEC §5.11 settle and recovery bound), otherwise "trim off the drift". Unchanged: every other condition, `GATE_PAIRS` = 12, `SETTLE` = 20 s, `GATE_DEADLINE` = 120 s, the window, the retry rule (a missed gate fails unless a host stall of 20 ms or more was seen in that attempt, then one more attempt on a fresh server and clients; the `RETRY` line and the `::warning`, with this test's name).
- [x] After the gate, print for each slot the min and max `delta_ppm` over the 13 gate samples and the largest `|delta_ppm - drift|`.
- [x] Frequency: `lanmixer-testkit::analysis` gains `tone_frequency_hz(signal, fs, nominal, search_hz)`: the strongest bin within +-`search_hz`, refined by a 3-point parabola on log power (7-term Blackman-Harris). Unit tests at N = 2^18, 48 kHz, two tones at -20 dBFS: 997.0997 Hz with 439.9560 Hz, and 997.0 Hz with 440.0 Hz, each estimate within 0.0005 Hz. If the parabola does not reach that, use an estimator that does and say so.
- [x] In both records, each tone's estimate is within +-20 ppm of `nominal x (1 + drift x 1e-6)`: 997.0997 +-0.0199 Hz and 439.9560 +-0.0088 Hz (16 ppm gate bound + 4 ppm slew between 1 Hz samples). Print the estimate in Hz and its offset from nominal in ppm. This replaces the +-1 Hz strongest-bin check in both tests (0 ppm: 997 and 440 Hz +-20 ppm). Level and THD+N are measured at the estimated frequency.
- [x] Unchanged for both tests: level -20.0 +-0.5 dBFS left and right in both records; THD+N at most -90 dB per tone with the other excluded; every 10 ms RMS window within +-1.0 dB; zero `underrun`, `rebuffers` and `render_faults` deltas over the window; the whole-run checks (`render_faults`, `malformed`, `unknown_session`, `limiter_gr_db`, finite samples, peak at most 0.21, anchor within 0.25 s); stop A then B, slots Free within 2 s, shutdown within 1 s, WAV finalized.
- [x] THD+N rule: if any required evidence row reads above -96 dB, or a largest `|delta_ppm - drift|` in a passed gate is above 16 ppm (it cannot be, by the gate), report and stop; do not change a limit.

### 2. CI
- [x] `ci.yml`, job `skeleton`: job `timeout-minutes` 20 -> 25. The run step becomes two steps, each `timeout-minutes: 10`, `shell: bash`, same build step before them:
  1. `cargo test --release --locked -p lanmixer --test skeleton -- --include-ignored --test-threads=1 --nocapture --skip two_clients_track_opposing_drift 2>&1 | tee skeleton.log`, then `grep -q "test result: ok. 5 passed; 0 failed; 0 ignored" skeleton.log`;
  2. `cargo test --release --locked -p lanmixer --test skeleton -- --ignored --exact two_clients_track_opposing_drift --test-threads=1 --nocapture 2>&1 | tee skeleton-drift.log`, then `grep -q "test result: ok. 1 passed; 0 failed; 0 ignored" skeleton-drift.log`.
- [x] Worst case by the limits: step 1 300 + 4 x 60 = 540 s, step 2 300 s; each inside its 10 minutes, 14 minutes of tests inside the 25-minute job. No new job, no change to the `needs` of `ci-ok`, no GitHub settings change.
- [x] `macos-nightly.yml`: the same two steps and job timeout. `CONTRIBUTING.md`: the `skeleton` paragraph names both steps. Both workflow files pass actionlint.
- [x] `check` (debug) is unaffected: the new test is ignored there. Confirm `cargo test --workspace --locked` still runs the four non-ignored skeleton tests.

### 3. Error text for `server_addr = "auto"`
- [x] `crates/lanmixer/src/client/mod.rs`: the message becomes `network.server_addr: "auto" (mDNS discovery) is not available yet (planned for 1.0); set an explicit "IPv4:port"`; the doc comment above says "planned for 1.0" instead of "arrives in M5".
- [x] `tests/config_cli.rs` `client_server_addr_auto_fails_at_runtime_with_exit_1` also asserts that stderr contains `planned for 1.0` and does not contain `M5`. Nothing else is reworded (SPEC and `config/client.example.toml` are out of scope).

### 4. Evidence in the handoff
Release, final source, nothing else building or running. Each run is the whole file with the two CI commands. For each row give passes, failures, retries, and per two-client test: gate time (min-max), worst THD+N per record, largest `|delta_ppm - drift|`, largest tone offset from the expected frequency (ppm).

| Row | Required |
| :--- | :--- |
| Quiet Windows host, 20 runs | 20 of 20, 0 retries |
| 4 logical CPUs (affinity mask), 10 runs | 10 of 10 |
| 2 logical CPUs (affinity mask), 10 runs | 10 of 10 |
| Linux Docker `rust:1.100`, 5 runs | 5 of 5 |
| 16 busy loops, 5 runs | reported, not required |

- [x] The table above, with the worst host stall per row, and every retry explained from its log (the reason lines of the missed gate).
- [x] Quiet runs, measured for the drift test: level error, 10 ms RMS range, `target_ms`, whole-run underruns and rebuffers, anchor error.
- [x] Mutants, one run each on Windows unless stated, each killed by `two_clients_track_opposing_drift`, naming the assertion or gate reason that fired; revert each:
  - the mock ignores `drift_ppm` (`Timing::new` uses 0): gate deadline, "trim off the drift";
  - the drifts of A and B swapped in the test's setup helper: gate deadline, "trim off the drift";
  - the mock sine prescaled to `f / (1 + d x 1e-6)` so the WAV tones sit at nominal: the frequency assertion (trim and gate pass);
  - the clock loop's trim forced to 0 (tracking disabled): report what fires;
  - the ASRC ratio ignores the trim (nominal ratio only): report what fires;
  - the telemetry `delta_ppm` sign inverted: gate deadline, "trim off the drift";
  - the lock switch disabled (never enters tracking): Windows and Linux Docker, report what fires on each.
- [x] A mutant that survives is reported with its run count, not explained away.
- [x] Standard checks, all `--locked`: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` in debug and in release; `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS="-D warnings"`; `cargo deny check`.
- [x] "Not run" list (CI jobs, macOS, anything skipped). Commits carry `Skald-Story: 9d54f9`, with the story file in the same commit.

## Changelog

A client configured with `server_addr = "auto"` now says that mDNS discovery is planned for 1.0.

## [claude] 2026-12-03 03:52 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced. Measured on fcf759 head: +-100 ppm tracked with the right sign, tones at f(1+d), THD+N -104 dB or better, gate at 33 s; the existing strongest-bin frequency check cannot resolve 100 ppm, hence the interpolated estimator. CI: two run steps of 10 minutes each in the skeleton job (840 s worst case by the limits). Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-02): Q1 yes, the trim-within-16-ppm gate condition applies to both two-client tests. Q2 (orchestrator default): the M5 wording in SPEC lines 250/336 and config/client.example.toml goes to 839bba.

## [opus-drift] 2026-12-03 05:40 UTC · handoff
Handoff (opus-drift). Code in 9d46d90; this note and the ticks in the next commit. Logs: the session scratchpad sk9d (quiet.*, cpu4.*, cpu2.*, linux.*, busy.*, mut.*).

What changed
- `analysis::tone_frequency_hz(signal, fs, nominal, search_hz)`: strongest bin within +-search_hz, 3-point parabola on ln power (BH7). The parabola reaches the bound, so no other estimator was needed. Unit test at N = 2^18, 48 kHz, two tones at -20 dBFS: errors 997.0997 +1.1e-5, 439.9560 -1.8e-4, 997.0 -4.7e-5, 440.0 -1.3e-5 Hz (bound 5e-4). Two panic tests: the tone outside the search range (not a local maximum), and a search range below DC. Before the parabola (strongest bin only) the accuracy test failed (997.0997 read 997.0093, off by -0.090 Hz), and so did the out-of-range test.
- skeleton.rs: `two_clients_track_opposing_drift` (A +100 ppm, B -100 ppm; constants `DRIFT_A_PPM`/`DRIFT_B_PPM` with the SPEC 7 M1 item 5 origin). Both two-client tests share `two_clients(name, dirs, drift)` -> `mix` -> `run_mix`/`gate`/`check_window`, all taking `[f64; 2]` (0 ppm for the mix test). Drift goes only through `MockCaptureParams::drift_ppm`. Gate: new condition "trim off the drift" (`TRIM_TOLERANCE_PPM` = 16, both samples, each slot), checked after "trim slew", so the existing reason lines are unchanged. After the gate it prints min/max trim over the 13 samples and the largest |trim - drift|. Frequency: `tone_frequency_hz` at nominal x (1 + d x 1e-6), +-5 Hz search, +-20 ppm (`FREQUENCY_TOLERANCE_PPM`). It prints Hz, ppm from nominal and ppm from expected. Level and THD+N are measured at the estimate. `strongest` is removed.
- CI: skeleton job 25 min, two 10-min bash steps (the given commands, wrapped with `\`); macOS nightly the same; CONTRIBUTING names both steps. actionlint 1.7.7 (Docker, with shellcheck): clean.
- client/mod.rs error and doc text "planned for 1.0"; config_cli asserts "planned for 1.0" and no "M5". The new assertion failed before the change (stderr "...not available until M5...").

Evidence (release, final source 9d46d90, whole file with the two CI commands per run; nothing else building)
| Row | Result | Retries | mix: gate s / worst THD+N / max abs(trim-d) / max tone offset | drift: gate s / worst THD+N / max abs(trim-d) / max tone offset | Worst host stall |
| :--- | :--- | :--- | :--- | :--- | :--- |
| Quiet Windows, 20 | 20/20 | 0 | 33-89 / -105.35 dB / 7.59 ppm / 6.62 ppm | 33-34 / -103.30 dB / 7.09 ppm / 5.75 ppm | 43.5 ms (mix, run 6) |
| 4 logical CPUs (mask 0xF), 10 | 10/10 | 0 | 33-34 / -103.55 / 5.37 / 4.36 | 33-34 / -101.10 / 7.70 / 6.68 | 11.3 ms |
| 2 logical CPUs (mask 0x3), 10 | 10/10 | 0 | 33-34 / -102.29 / 5.65 / 4.79 | 33-34 / -103.73 / 8.12 / 4.82 | 17.5 ms |
| Linux Docker rust:1.100, 5 | 5/5 | 0 | 34 / -113.71 / 2.25 / 1.70 | 33-34 / -115.46 / 1.62 / 1.57 | 2.2 ms |
| 16 busy loops (Windows), 5 | 5/5 | 0 | 33-34 / -105.03 / 5.86 / 5.75 | 33-34 / -107.46 / 6.82 / 5.57 | 12.1 ms |
No retries in any row, so there is no missed gate to explain. Quiet run 6 of the mix test: a 43.5 ms host stall at 27.4 s caused one rebuffer and one reacquire on both slots. The gate restarted its settle run and passed in the same attempt at 89 s; the window counter deltas were 0 and the run passed. Its gate log shows one "trim off the drift" line during the recovery (0 ppm test). Every THD+N is <= -101.1 dB (rule: -96), and every largest |trim - drift| is <= 8.12 ppm (gate bound 16).
Quiet drift-test measurements (20 runs): level error 0.0000 dB (max abs, L and R, both records), 10 ms RMS -0.387 to +0.281 dB, target_ms 52.00-53.75, whole-run underrun 0 and rebuffers 0 in every run, anchor error -0.017 to -0.003 s.

Mutants (one run each of two_clients_track_opposing_drift, Windows unless stated; all reverted, tree clean)
- mock ignores drift_ppm (capture Timing::new gets 0.0): killed, gate deadline 120 s; reasons: 112x "trim off the drift", 7x "trim slew".
- drifts swapped in run_mix: killed, gate deadline; 110x "trim off the drift", 7x "trim slew", 2x target_ms.
- mock sine prescaled f/(1+d): killed by the frequency assertion "record 0, 997 Hz: frequency -96.02 ppm from the expected" (gate passed at 33 s with trim within 4.77/10.99 ppm; the tones read +3.97/+9.91 ppm from nominal).
- clock-loop trim forced to 0 (PiLoop delta = 0 in update and at the lock switch): killed, gate deadline; 117x "trim frozen", 2x target_ms.
- ASRC ratio ignores the trim (ratio(..., 0.0)): killed, gate deadline; 118x "trim outside the tracking clamp", 1x target_ms.
- telemetry delta_ppm sign inverted (render.rs): killed, gate deadline; 113x "trim off the drift", 6x "trim slew".
- lock switch disabled (hold never reaches the bound): Windows killed, gate deadline; 87x "trim slew", 3x "trim off the drift", 3x target_ms, 1x not settled. Linux Docker killed by THD+N: the gate passed at 56 s, then "record 0, 997 Hz: THD+N -78.88 dB" (record 1: -73.09 dB), with the frequencies within 1.6 ppm.
No mutant survived.

Standard checks (all --locked, Windows): fmt --check ok; clippy --workspace --all-targets -D warnings ok; cargo test --workspace debug ok (skeleton: 4 passed, 2 ignored) and release ok; doc -D warnings ok; cargo deny check ok (advisories, bans, licenses, sources).

Not run: the GitHub CI jobs (nothing pushed); macOS (nightly workflow edited, not run); Linux clippy/doc/deny (Linux was only the evidence row and the lock-switch mutant); the 0-ppm test under the mutants (the acceptance names only the drift test). The 2-CPU mask 0x3 is logical CPUs 0-1 (possibly SMT siblings of one core).

## [claude] 2026-12-03 05:48 UTC · context
Correction (Fable, Gate 2 nit 1): in quiet run 6 the single 'trim off the drift' line is the first pair at start-up (slot 1 at -433 ppm before lock), not during the recovery. The 89 s gate came from a rebuffer at about 27 s (43.5 ms stall) and a reacquire about 48 s later, each restarting the settle; every post-stall reason was an existing condition, so the new trim condition did not delay that gate. Nit 2: the code commit 9d46d90 did not carry the story file (it came in 1b21770); accepted without a history rewrite.

## [claude] 2026-12-03 05:48 UTC · decision
Gate 2 approved by Fable (PR #80, round 1, head 1b21770): no blockers; evidence and mutant logs match the handoff; estimator bias at most 0.41 ppm over a fractional-bin sweep; CI green (gate 33 s, no retries). Nits in triage 78419d (0.2.0).
