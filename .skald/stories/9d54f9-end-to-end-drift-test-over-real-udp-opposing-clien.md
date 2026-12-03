---
title: "End-to-end drift test over real UDP (opposing client drift)"
status: "in_progress"
rank: 10
tags: ["epic:m1-foundation", "model:opus", "release:0.1.0"]
blocked_by: ["fcf759"]
assignee: "opus-drift"
created_at: "2026-12-03T03:03:36Z"
updated_at: "2026-12-03T03:52:28Z"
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
- [ ] New test, `#[ignore = "timing-sensitive; run in release (CI job skeleton)"]`, watchdog 300 s. It reuses `mix`, `run_mix`, `gate` and `check_window`, which take the drift pair `[f64; 2]` as a parameter (`[0.0, 0.0]` for `two_clients_mix_to_the_wav`); the code is not copied. Scratch directories `drift` and `drift_retry`.
- [ ] Setup as `two_clients_mix_to_the_wav`, except `drift_ppm`: client A (slot 0, 48 kHz stereo, 997 Hz) +100.0; client B (slot 1, 44.1 kHz mono, 440 Hz) -100.0. Drift is applied only through `MockCaptureParams::drift_ppm`; the WAV sink is unchanged (0 ppm). Named constants; state the SPEC §7 M1 item 5 origin in the doc comment.
- [ ] Gate: one new clean-pair condition for both tests. For each slot, `|delta_ppm - drift| <= 16.0` in both samples of the pair (constant `TRIM_TOLERANCE_PPM`; SPEC §5.11 settle and recovery bound), otherwise "trim off the drift". Unchanged: every other condition, `GATE_PAIRS` = 12, `SETTLE` = 20 s, `GATE_DEADLINE` = 120 s, the window, the retry rule (a missed gate fails unless a host stall of 20 ms or more was seen in that attempt, then one more attempt on a fresh server and clients; the `RETRY` line and the `::warning`, with this test's name).
- [ ] After the gate, print for each slot the min and max `delta_ppm` over the 13 gate samples and the largest `|delta_ppm - drift|`.
- [ ] Frequency: `lanmixer-testkit::analysis` gains `tone_frequency_hz(signal, fs, nominal, search_hz)`: the strongest bin within +-`search_hz`, refined by a 3-point parabola on log power (7-term Blackman-Harris). Unit tests at N = 2^18, 48 kHz, two tones at -20 dBFS: 997.0997 Hz with 439.9560 Hz, and 997.0 Hz with 440.0 Hz, each estimate within 0.0005 Hz. If the parabola does not reach that, use an estimator that does and say so.
- [ ] In both records, each tone's estimate is within +-20 ppm of `nominal x (1 + drift x 1e-6)`: 997.0997 +-0.0199 Hz and 439.9560 +-0.0088 Hz (16 ppm gate bound + 4 ppm slew between 1 Hz samples). Print the estimate in Hz and its offset from nominal in ppm. This replaces the +-1 Hz strongest-bin check in both tests (0 ppm: 997 and 440 Hz +-20 ppm). Level and THD+N are measured at the estimated frequency.
- [ ] Unchanged for both tests: level -20.0 +-0.5 dBFS left and right in both records; THD+N at most -90 dB per tone with the other excluded; every 10 ms RMS window within +-1.0 dB; zero `underrun`, `rebuffers` and `render_faults` deltas over the window; the whole-run checks (`render_faults`, `malformed`, `unknown_session`, `limiter_gr_db`, finite samples, peak at most 0.21, anchor within 0.25 s); stop A then B, slots Free within 2 s, shutdown within 1 s, WAV finalized.
- [ ] THD+N rule: if any required evidence row reads above -96 dB, or a largest `|delta_ppm - drift|` in a passed gate is above 16 ppm (it cannot be, by the gate), report and stop; do not change a limit.

### 2. CI
- [ ] `ci.yml`, job `skeleton`: job `timeout-minutes` 20 -> 25. The run step becomes two steps, each `timeout-minutes: 10`, `shell: bash`, same build step before them:
  1. `cargo test --release --locked -p lanmixer --test skeleton -- --include-ignored --test-threads=1 --nocapture --skip two_clients_track_opposing_drift 2>&1 | tee skeleton.log`, then `grep -q "test result: ok. 5 passed; 0 failed; 0 ignored" skeleton.log`;
  2. `cargo test --release --locked -p lanmixer --test skeleton -- --ignored --exact two_clients_track_opposing_drift --test-threads=1 --nocapture 2>&1 | tee skeleton-drift.log`, then `grep -q "test result: ok. 1 passed; 0 failed; 0 ignored" skeleton-drift.log`.
- [ ] Worst case by the limits: step 1 300 + 4 x 60 = 540 s, step 2 300 s; each inside its 10 minutes, 14 minutes of tests inside the 25-minute job. No new job, no change to the `needs` of `ci-ok`, no GitHub settings change.
- [ ] `macos-nightly.yml`: the same two steps and job timeout. `CONTRIBUTING.md`: the `skeleton` paragraph names both steps. Both workflow files pass actionlint.
- [ ] `check` (debug) is unaffected: the new test is ignored there. Confirm `cargo test --workspace --locked` still runs the four non-ignored skeleton tests.

### 3. Error text for `server_addr = "auto"`
- [ ] `crates/lanmixer/src/client/mod.rs`: the message becomes `network.server_addr: "auto" (mDNS discovery) is not available yet (planned for 1.0); set an explicit "IPv4:port"`; the doc comment above says "planned for 1.0" instead of "arrives in M5".
- [ ] `tests/config_cli.rs` `client_server_addr_auto_fails_at_runtime_with_exit_1` also asserts that stderr contains `planned for 1.0` and does not contain `M5`. Nothing else is reworded (SPEC and `config/client.example.toml` are out of scope).

### 4. Evidence in the handoff
Release, final source, nothing else building or running. Each run is the whole file with the two CI commands. For each row give passes, failures, retries, and per two-client test: gate time (min-max), worst THD+N per record, largest `|delta_ppm - drift|`, largest tone offset from the expected frequency (ppm).

| Row | Required |
| :--- | :--- |
| Quiet Windows host, 20 runs | 20 of 20, 0 retries |
| 4 logical CPUs (affinity mask), 10 runs | 10 of 10 |
| 2 logical CPUs (affinity mask), 10 runs | 10 of 10 |
| Linux Docker `rust:1.100`, 5 runs | 5 of 5 |
| 16 busy loops, 5 runs | reported, not required |

- [ ] The table above, with the worst host stall per row, and every retry explained from its log (the reason lines of the missed gate).
- [ ] Quiet runs, measured for the drift test: level error, 10 ms RMS range, `target_ms`, whole-run underruns and rebuffers, anchor error.
- [ ] Mutants, one run each on Windows unless stated, each killed by `two_clients_track_opposing_drift`, naming the assertion or gate reason that fired; revert each:
  - the mock ignores `drift_ppm` (`Timing::new` uses 0): gate deadline, "trim off the drift";
  - the drifts of A and B swapped in the test's setup helper: gate deadline, "trim off the drift";
  - the mock sine prescaled to `f / (1 + d x 1e-6)` so the WAV tones sit at nominal: the frequency assertion (trim and gate pass);
  - the clock loop's trim forced to 0 (tracking disabled): report what fires;
  - the ASRC ratio ignores the trim (nominal ratio only): report what fires;
  - the telemetry `delta_ppm` sign inverted: gate deadline, "trim off the drift";
  - the lock switch disabled (never enters tracking): Windows and Linux Docker, report what fires on each.
- [ ] A mutant that survives is reported with its run count, not explained away.
- [ ] Standard checks, all `--locked`: `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` in debug and in release; `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS="-D warnings"`; `cargo deny check`.
- [ ] "Not run" list (CI jobs, macOS, anything skipped). Commits carry `Skald-Story: 9d54f9`, with the story file in the same commit.

## [claude] 2026-12-03 03:52 UTC · decision
Gate 1 (Fable): READY WITH CHANGES; acceptance replaced. Measured on fcf759 head: +-100 ppm tracked with the right sign, tones at f(1+d), THD+N -104 dB or better, gate at 33 s; the existing strongest-bin frequency check cannot resolve 100 ppm, hence the interpolated estimator. CI: two run steps of 10 minutes each in the skeleton job (840 s worst case by the limits). Human decision made directly in the orchestrator session (AskUserQuestion, 2026-12-02): Q1 yes, the trim-within-16-ppm gate condition applies to both two-client tests. Q2 (orchestrator default): the M5 wording in SPEC lines 250/336 and config/client.example.toml goes to 839bba.
